//! Standard uninstaller execution.
//!
//! Validates registered uninstall commands, rejects shell wrappers and arbitrary
//! script invocations, tokenizes arguments safely, and executes vendor uninstallers
//! with timeout, exit code tracking (including restart requirement 3010), and cancellation.
//! Destruction commands require backend-generated, expiring, single-use plans.

use crate::uninstall_process;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedUninstallCommand {
    pub executable: String,
    pub arguments: Vec<String>,
    pub is_msi: bool,
    pub is_valid: bool,
    pub rejection_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredUninstallPlan {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub raw_command: String,
    pub command: ParsedUninstallCommand,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPlan {
    pub plan_id: String,
    pub app_id: String,
    pub app_name: String,
    pub executable: String,
    pub arguments: Vec<String>,
    pub is_msi: bool,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUninstallItemPlan {
    pub app_id: String,
    pub app_name: String,
    pub raw_command: String,
    pub executable: String,
    pub arguments: Vec<String>,
    pub is_msi: bool,
    pub is_valid: bool,
    pub rejection_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredBatchUninstallPlan {
    pub plan_id: String,
    pub items: Vec<BatchUninstallItemPlan>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUninstallPlan {
    pub plan_id: String,
    pub items: Vec<BatchUninstallItemPlan>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallExecutionResult {
    pub app_id: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub restart_required: bool,
    pub message: String,
    pub elapsed_ms: u64,
}

/// Classifies a finished vendor process exit code without consulting inventory.
/// Returns `(status, exit_code, restart_required)`, where status is
/// `completed`, `cancelled`, `not_installed`, or `failed`.
/// `not_installed` (Windows Installer 1605/1614) is not a final user-facing
/// status: reconciliation must combine it with a complete live inventory check.
pub fn classify_exit(code: i32) -> (String, Option<i32>, bool) {
    let restart_required = code == 3010 || code == 1641;
    let status = match code {
        0 | 3010 | 1641 => "completed",
        1602 => "cancelled",
        1605 | 1614 => "not_installed",
        _ => "failed",
    };
    (status.to_string(), Some(code), restart_required)
}

/// Reconciles an exit code with a complete live inventory observation.
/// A nonzero exit does not by itself disprove removal: if the application is
/// gone, removal is verified. Conversely, exit 0 never proves removal while the
/// application is still registered. Restart requests are never verified removal.
pub fn reconcile_status(
    code: Option<i32>,
    app_still_registered: bool,
    restart_required: bool,
) -> (String, String) {
    if restart_required {
        return (
            "restart_required".into(),
            "The uninstaller requested a restart. Removal is not yet verified; restart Windows and refresh the inventory."
                .into(),
        );
    }

    let Some(code) = code else {
        return if app_still_registered {
            (
                "failed".into(),
                "The uninstaller timed out and the application is still registered. Removal is not verified."
                    .into(),
            )
        } else {
            (
                "completed".into(),
                "The uninstaller timed out, but the application is no longer registered. Removal is verified."
                    .into(),
            )
        };
    };

    let (classification, _, _) = classify_exit(code);
    if classification == "cancelled" {
        return (
            "cancelled".into(),
            "Uninstallation was cancelled. Removal is not verified.".into(),
        );
    }

    if !app_still_registered {
        let message = match classification.as_str() {
            "not_installed" => "Windows Installer reports the product is not installed, and it is absent from the inventory. Removal is verified.".to_string(),
            _ => format!(
                "The uninstaller exited with code {code}, but the application is no longer registered. Removal is verified. Residual files may remain; review them separately."
            ),
        };
        return ("completed".into(), message);
    }

    match classification.as_str() {
        "not_installed" => (
            "remaining".into(),
            "Windows Installer reports the product is not installed, but the inventory still lists it. Refresh after any vendor windows finish."
                .into(),
        ),
        "completed" => (
            "remaining".into(),
            "The uninstaller exited but removal is not verified. The application is still registered. Refresh after any vendor windows finish."
                .into(),
        ),
        _ => (
            "failed".into(),
            format!(
                "The uninstaller exited with code {code} and the application is still registered. Removal is not verified."
            ),
        ),
    }
}

/// Waits for a vendor uninstaller's background work to remove the registration.
/// Returns true when `still_registered` becomes false within `attempts` checks.
/// The first check is immediate; later checks are separated by 500 ms.
pub fn verify_after_exit(
    mut still_registered: impl FnMut() -> bool,
    attempts: u32,
) -> bool {
    let attempts = attempts.max(1);
    for attempt in 0..attempts {
        if !still_registered() {
            return true;
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    false
}

pub fn is_forbidden_shell(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "cmd.exe"
            | "pwsh.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "bash.exe"
            | "sh.exe"
            | "reg.exe"
            | "regedit.exe"
            | "rundll32.exe"
            | "mshta.exe"
    ) || lower.starts_with("pwsh")
        || (lower.starts_with("power") && lower.ends_with(".exe"))
}

/// Parses and validates a raw uninstall command string.
pub fn parse_uninstall_command(raw_command: &str) -> ParsedUninstallCommand {
    let trimmed = raw_command.trim();
    if trimmed.is_empty() {
        return ParsedUninstallCommand {
            executable: String::new(),
            arguments: Vec::new(),
            is_msi: false,
            is_valid: false,
            rejection_reason: Some("No uninstall command recorded for this application.".into()),
        };
    }

    // Resolve executable and arguments, handling both quoted and unquoted paths with spaces.
    let (raw_exe, args) = extract_executable_and_args(trimmed);
    if raw_exe.is_empty() {
        return ParsedUninstallCommand {
            executable: String::new(),
            arguments: Vec::new(),
            is_msi: false,
            is_valid: false,
            rejection_reason: Some("Could not extract executable from command string.".into()),
        };
    }

    // Check for MSI uninstaller
    let exe_name = Path::new(&raw_exe)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&raw_exe)
        .to_ascii_lowercase();

    if exe_name == "msiexec.exe" || exe_name == "msiexec" {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let system_msiexec = format!("{windir}\\System32\\msiexec.exe");

        // Normalize /I (install) or /X (uninstall) to /x
        let mut normalized_args = Vec::new();
        let mut has_uninstall_switch = false;
        for arg in args {
            if arg.eq_ignore_ascii_case("/i") {
                normalized_args.push("/x".into());
                has_uninstall_switch = true;
            } else if arg.starts_with("/i") || arg.starts_with("/I") {
                normalized_args.push(format!("/x{}", &arg[2..]));
                has_uninstall_switch = true;
            } else {
                if arg.eq_ignore_ascii_case("/x") || arg.starts_with("/x") || arg.starts_with("/X") {
                    has_uninstall_switch = true;
                }
                normalized_args.push(arg);
            }
        }
        if !has_uninstall_switch {
            normalized_args.insert(0, "/x".into());
        }

        // Clean up dangerous shell arguments
        normalized_args.retain(|arg| !matches!(arg.as_str(), "|" | ">" | ">>" | "<" | "&" | "&&" | ";" | "^"));

        return ParsedUninstallCommand {
            executable: system_msiexec,
            arguments: normalized_args,
            is_msi: true,
            is_valid: true,
            rejection_reason: None,
        };
    }

    // Refuse forbidden shell interpreters
    if is_forbidden_shell(&exe_name) {
        return ParsedUninstallCommand {
            executable: raw_exe.clone(),
            arguments: args,
            is_msi: false,
            is_valid: false,
            rejection_reason: Some(format!(
                "Executing shell wrapper {exe_name} is refused for security."
            )),
        };
    }

    // Verify executable exists and has .exe extension
    let exe_path = PathBuf::from(&raw_exe);
    let resolved_path = if exe_path.exists() {
        exe_path
    } else {
        let with_exe = exe_path.with_extension("exe");
        if with_exe.exists() {
            with_exe
        } else {
            return ParsedUninstallCommand {
                executable: raw_exe.clone(),
                arguments: args,
                is_msi: false,
                is_valid: false,
                rejection_reason: Some(format!("Uninstaller executable not found: {raw_exe}")),
            };
        }
    };

    let extension = resolved_path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension != "exe" {
        return ParsedUninstallCommand {
            executable: resolved_path.to_string_lossy().to_string(),
            arguments: args,
            is_msi: false,
            is_valid: false,
            rejection_reason: Some(format!(
                "Non-executable uninstaller format (.{extension}) is refused."
            )),
        };
    }

    // Clean up arguments: remove any dangerous pipe, redirection, or chaining syntax
    let mut safe_args = args;
    safe_args.retain(|arg| !matches!(arg.as_str(), "|" | ">" | ">>" | "<" | "&" | "&&" | ";" | "^"));

    let canonical_exe = match std::fs::canonicalize(&resolved_path) {
        Ok(c) => c.to_string_lossy().to_string(),
        Err(_) => resolved_path.to_string_lossy().to_string(),
    };

    ParsedUninstallCommand {
        executable: canonical_exe,
        arguments: safe_args,
        is_msi: false,
        is_valid: true,
        rejection_reason: None,
    }
}

/// Extracts executable and arguments from a command string.
/// Handles quoted executables as well as unquoted paths with spaces where an existing file ends in .exe.
fn extract_executable_and_args(cmd: &str) -> (String, Vec<String>) {
    let trimmed = cmd.trim();
    if trimmed.starts_with('"') {
        let tokens = tokenize_command(trimmed);
        if tokens.is_empty() {
            (String::new(), Vec::new())
        } else {
            (tokens[0].clone(), tokens[1..].to_vec())
        }
    } else {
        // If unquoted, check if the first tokenized executable exists.
        let tokens = tokenize_command(trimmed);
        if tokens.is_empty() {
            return (String::new(), Vec::new());
        }
        let first = &tokens[0];
        if Path::new(first).exists() || Path::new(&format!("{first}.exe")).exists() {
            return (first.clone(), tokens[1..].to_vec());
        }

        // If not, search for the first occurrence of .exe in trimmed string
        let lower = trimmed.to_ascii_lowercase();
        if let Some(idx) = lower.find(".exe") {
            let exe_end = idx + 4;
            let candidate_exe = trimmed[..exe_end].trim();
            if Path::new(candidate_exe).exists() {
                let remainder = trimmed[exe_end..].trim();
                let remaining_args = if remainder.is_empty() {
                    Vec::new()
                } else {
                    tokenize_command(remainder)
                };
                return (candidate_exe.to_string(), remaining_args);
            }
        }

        (tokens[0].clone(), tokens[1..].to_vec())
    }
}

/// Tokenizes a Windows command line with quotes and whitespace.
pub fn tokenize_command(cmd: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = cmd.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
            }
            ' ' | '\t' if !in_quotes => {
                if !current.is_empty() {
                    tokens.push(current);
                    current = String::new();
                }
            }
            '\\' => {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    current.push('\\');
                }
            }
            _ => {
                current.push(c);
            }
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

/// Creates a single-use, backend-verified uninstall plan with a 10-minute expiration.
pub fn create_uninstall_plan(
    app: &crate::apps::InstalledApp,
    quiet: bool,
) -> Result<StoredUninstallPlan, String> {
    let raw_cmd = if quiet && app.quiet_uninstall_string.is_some() {
        app.quiet_uninstall_string.as_ref().unwrap()
    } else if app.uninstall_string.is_some() {
        app.uninstall_string.as_ref().unwrap()
    } else {
        return Err(format!("No registered uninstall command found for {}.", app.name));
    };

    let parsed = parse_uninstall_command(raw_cmd);
    if !parsed.is_valid {
        return Err(parsed.rejection_reason.unwrap_or_else(|| "Invalid uninstaller command.".into()));
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let nonce = crate::leftovers::generate_crypto_nonce(6);
    let plan_id = format!("uninst-{}-{}-{}-{}", now, std::process::id(), app.id.replace(|c: char| !c.is_ascii_alphanumeric(), "_"), nonce);

    Ok(StoredUninstallPlan {
        plan_id,
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        raw_command: raw_cmd.clone(),
        command: parsed,
        expires_at: now + 600, // 10 minutes TTL
    })
}

/// Converts a stored plan to an outward-facing plan without sensitive execution secrets.
pub fn to_public_plan(plan: &StoredUninstallPlan) -> UninstallPlan {
    UninstallPlan {
        plan_id: plan.plan_id.clone(),
        app_id: plan.app_id.clone(),
        app_name: plan.app_name.clone(),
        executable: plan.command.executable.clone(),
        arguments: plan.command.arguments.clone(),
        is_msi: plan.command.is_msi,
        expires_at: plan.expires_at,
    }
}

/// Selects the only command a batch may run for an application. The batch
/// queue is deliberately limited to registered Win32 uninstallers: Store
/// packages have their own package plan, Steam games are removed by Steam, and
/// portable or broken entries have no vendor command at all.
pub fn batch_uninstall_command<'a>(
    app: &'a crate::apps::InstalledApp,
    quiet: bool,
) -> Result<&'a str, String> {
    if app.is_protected {
        return Err("Windows-protected applications cannot be batch uninstalled.".into());
    }
    match app.source.as_str() {
        "store" => return Err("Store packages must be removed individually.".into()),
        "steam" => {
            return Err("Steam games are removed through Steam, not the batch queue.".into())
        }
        "portable" => {
            return Err(
                "Portable applications have no registered uninstaller. Use Remove files and settings from the application row."
                    .into(),
            )
        }
        "win32" => {}
        _ => return Err("This application source is not supported by batch uninstall.".into()),
    }
    match app.uninstall_support.as_str() {
        "store_managed" => return Err("Store-managed packages must be removed individually.".into()),
        "manual_only" => {
            return Err(
                "No uninstaller is registered. Use Remove files and settings from the application row.".into(),
            )
        }
        "missing" => {
            return Err(
                "No uninstaller is registered. Use Remove listing from the application row.".into(),
            )
        }
        "silent_only" if !quiet => {
            return Err(
                "Only a quiet uninstaller is registered. Enable silent mode or remove it individually."
                    .into(),
            )
        }
        _ => {}
    }

    if quiet {
        if let Some(command) = app.quiet_uninstall_string.as_deref() {
            return Ok(command);
        }
    }
    app.uninstall_string
        .as_deref()
        .ok_or_else(|| "No uninstall command was recorded.".to_string())
}

/// Creates a single-use batch confirmation plan with server-side validation and 10-minute expiration.
pub fn create_batch_uninstall_plan(
    selected_apps: &[crate::apps::InstalledApp],
    quiet: bool,
) -> Result<StoredBatchUninstallPlan, String> {
    if selected_apps.is_empty() {
        return Err("Select at least one application to uninstall.".into());
    }
    if selected_apps.len() > 32 {
        return Err("Select at most 32 applications for batch uninstall.".into());
    }

    let mut items = Vec::new();

    for app in selected_apps {
        let raw_cmd = match batch_uninstall_command(app, quiet) {
            Ok(command) => command,
            Err(reason) => {
                items.push(BatchUninstallItemPlan {
                    app_id: app.id.clone(),
                    app_name: app.name.clone(),
                    raw_command: String::new(),
                    executable: String::new(),
                    arguments: Vec::new(),
                    is_msi: false,
                    is_valid: false,
                    rejection_reason: Some(reason),
                });
                continue;
            }
        };

        let parsed = parse_uninstall_command(raw_cmd);
        items.push(BatchUninstallItemPlan {
            app_id: app.id.clone(),
            app_name: app.name.clone(),
            raw_command: raw_cmd.to_string(),
            executable: parsed.executable,
            arguments: parsed.arguments,
            is_msi: parsed.is_msi,
            is_valid: parsed.is_valid,
            rejection_reason: parsed.rejection_reason,
        });
    }

    // A batch must never silently run a subset of what the user selected.
    if items.iter().any(|item| !item.is_valid) {
        let rejected = items
            .iter()
            .filter(|item| !item.is_valid)
            .map(|item| {
                format!(
                    "{} ({})",
                    item.app_name,
                    item.rejection_reason
                        .as_deref()
                        .unwrap_or("invalid uninstaller command")
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "Deselect applications without a usable batch uninstaller: {rejected}."
        ));
    }
    if items.is_empty() {
        return Err(format!(
            "{} has no usable batch uninstaller.",
            selected_apps
                .first()
                .map(|app| app.name.as_str())
                .unwrap_or("The selected application")
        ));
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let nonce = crate::leftovers::generate_crypto_nonce(6);
    let plan_id = format!("batch-{}-{}-{}-{}", now, std::process::id(), items.len(), nonce);

    Ok(StoredBatchUninstallPlan {
        plan_id,
        items,
        expires_at: now + 600, // 10 minutes TTL
    })
}

/// Converts a stored batch plan to an outward-facing plan for frontend review.
pub fn to_public_batch_plan(stored: &StoredBatchUninstallPlan) -> BatchUninstallPlan {
    BatchUninstallPlan {
        plan_id: stored.plan_id.clone(),
        items: stored.items.clone(),
        expires_at: stored.expires_at,
    }
}

fn timeout_result(app_id: &str, timeout_secs: u64, elapsed_ms: u64) -> UninstallExecutionResult {
    UninstallExecutionResult {
        app_id: app_id.to_string(),
        exit_code: None,
        status: "failed".into(),
        restart_required: false,
        message: format!(
            "Uninstaller timed out after {timeout_secs} seconds and was stopped. Removal is not verified."
        ),
        elapsed_ms,
    }
}

/// Executes a validated uninstaller process and waits for completion.
pub fn execute_uninstaller(
    app_id: &str,
    cmd: &ParsedUninstallCommand,
    cancel: &AtomicBool,
    timeout_secs: u64,
) -> Result<UninstallExecutionResult, String> {
    if !cmd.is_valid {
        return Err(cmd
            .rejection_reason
            .clone()
            .unwrap_or_else(|| "The uninstaller command is invalid.".into()));
    }

    let started = Instant::now();
    let mut running = match uninstall_process::launch(&cmd.executable, &cmd.arguments)? {
        uninstall_process::Launch::Started(running) => running,
        uninstall_process::Launch::PermissionDeclined => {
            return Ok(UninstallExecutionResult {
                app_id: app_id.to_string(),
                exit_code: None,
                status: "cancelled".into(),
                restart_required: false,
                message: "Windows asked for permission to uninstall and the answer was no.".into(),
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }
    };
    let mut family = uninstall_process::Family::of(running.id());

    let timeout = Duration::from_secs(timeout_secs.clamp(10, 1800));
    let poll_interval = Duration::from_millis(250);

    loop {
        if cancel.load(Ordering::Relaxed) {
            running.stop();
            return Ok(UninstallExecutionResult {
                app_id: app_id.to_string(),
                exit_code: None,
                status: "cancelled".into(),
                restart_required: false,
                message: "Uninstallation was cancelled by user.".into(),
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        family.refresh();
        match running.try_wait()? {
            Some(code) => {
                // The first process often only starts the real uninstaller.
                family.wait(
                    || crate::apps::registration_present(app_id) != Some(false),
                    timeout.saturating_sub(started.elapsed()),
                );
                let (classification, _, restart_required) = classify_exit(code);
                // `not_installed` is resolved by reconciliation against inventory;
                // this result alone must not claim removal verified.
                let status_str = if classification == "not_installed" {
                    "failed".to_string()
                } else {
                    classification
                };
                let message = match code {
                    0 => "Uninstaller completed successfully.".to_string(),
                    3010 => "Uninstaller finished; a system restart is required to complete removal.".to_string(),
                    1641 => "Uninstaller finished; a system restart has been initiated.".to_string(),
                    1602 => "Uninstallation was cancelled by the user in the installer wizard.".to_string(),
                    1603 => "Fatal error during uninstallation (error 1603). The uninstaller may require elevated privileges or has missing files.".to_string(),
                    1618 => "Another installation is already in progress. Please wait for it to complete.".to_string(),
                    1605 => "Windows Installer reports this product is not currently installed (error 1605).".to_string(),
                    1614 => "Windows Installer reports this product is already uninstalled (error 1614).".to_string(),
                    other => format!("Uninstaller exited with code {other}."),
                };
                return Ok(UninstallExecutionResult {
                    app_id: app_id.to_string(),
                    exit_code: Some(code),
                    status: status_str,
                    restart_required,
                    message,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                });
            }
            None => {
                if started.elapsed() > timeout {
                    running.stop();
                    return Ok(timeout_result(
                        app_id,
                        timeout.as_secs(),
                        started.elapsed().as_millis() as u64,
                    ));
                }
                std::thread::sleep(poll_interval);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_paths_and_arguments() {
        let cmd = r#""C:\Program Files\Vendor\app.exe" /S /D="C:\Program Files\Vendor""#;
        let tokens = tokenize_command(cmd);
        assert_eq!(tokens.len(), 3);
        assert_eq!(tokens[0], r#"C:\Program Files\Vendor\app.exe"#);
        assert_eq!(tokens[1], "/S");
        assert_eq!(tokens[2], r#"/D=C:\Program Files\Vendor"#);
    }

    #[test]
    fn normalizes_msi_uninstallers() {
        let parsed = parse_uninstall_command("msiexec.exe /I{12345678-ABCD-EF01-2345-6789ABCDEF01}");
        assert!(parsed.is_valid);
        assert!(parsed.is_msi);
        assert!(parsed.arguments.iter().any(|arg| arg.starts_with("/x")));
    }

    #[test]
    fn rejects_forbidden_shell_wrappers() {
        let parsed = parse_uninstall_command("cmd.exe /c echo dangerous");
        assert!(!parsed.is_valid);
        assert!(parsed.rejection_reason.unwrap().contains("refused"));

        let parsed_ps = parse_uninstall_command("powershell.exe -Command Remove-Item C:\\");
        assert!(!parsed_ps.is_valid);
    }

    #[test]
    fn rejects_empty_commands() {
        let parsed = parse_uninstall_command("   ");
        assert!(!parsed.is_valid);
    }

    #[test]
    fn strips_dangerous_chaining_characters() {
        let parsed = parse_uninstall_command("msiexec.exe /x {GUID} & calc.exe | notepad.exe");
        assert!(parsed.is_valid);
        assert!(!parsed.arguments.iter().any(|a| a == "&" || a == "|"));
    }

    fn test_command(arguments: &[&str]) -> ParsedUninstallCommand {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        ParsedUninstallCommand {
            executable: format!("{windir}\\System32\\cmd.exe"),
            arguments: arguments.iter().map(|arg| arg.to_string()).collect(),
            is_msi: false,
            is_valid: true,
            rejection_reason: None,
        }
    }

    #[test]
    fn phase2_completion_codes_classify_installer_outcomes() {
        assert_eq!(classify_exit(0).0, "completed");
        assert_eq!(classify_exit(3010).0, "completed");
        assert!(classify_exit(3010).2);
        assert!(classify_exit(1641).2);
        assert_eq!(classify_exit(1602).0, "cancelled");
        assert_eq!(classify_exit(1605).0, "not_installed");
        assert_eq!(classify_exit(1614).0, "not_installed");
        assert_eq!(classify_exit(1603).0, "failed");

        // A nonzero "not installed" code is verification only when inventory agrees.
        let (status, message) = reconcile_status(Some(1605), false, false);
        assert_eq!(status, "completed");
        assert!(message.contains("Removal is verified"));

        // Exit 0 never proves removal while the app is registered.
        let (status, _) = reconcile_status(Some(0), true, false);
        assert_eq!(status, "remaining");

        // Restart is never verified removal.
        let (status, _) = reconcile_status(Some(3010), false, true);
        assert_eq!(status, "restart_required");
    }

    #[test]
    fn phase2_completion_partial_success_reconciles_against_inventory() {
        let (status, message) = reconcile_status(Some(1603), false, false);
        assert_eq!(status, "completed");
        assert!(message.contains("code 1603"));
        assert!(message.contains("Removal is verified"));

        let (status, _) = reconcile_status(Some(1603), true, false);
        assert_eq!(status, "failed");

        let (status, _) = reconcile_status(Some(1605), true, false);
        assert_eq!(status, "remaining");

        let (status, _) = reconcile_status(Some(1602), false, false);
        assert_eq!(status, "cancelled");

        let (status, _) = reconcile_status(None, true, false);
        assert_eq!(status, "failed");
        let (status, _) = reconcile_status(None, false, false);
        assert_eq!(status, "completed");
    }

    #[test]
    fn phase2_completion_settle_window_polls_without_sleeping_first() {
        let immediate = Instant::now();
        assert!(verify_after_exit(|| false, 3));
        assert!(immediate.elapsed() < Duration::from_millis(300));

        let mut checks = 0;
        let absent = verify_after_exit(
            || {
                checks += 1;
                checks < 3
            },
            4,
        );
        assert!(absent);
        assert_eq!(checks, 3);

        let mut always = 0;
        assert!(!verify_after_exit(
            || {
                always += 1;
                true
            },
            2
        ));
        assert_eq!(always, 2);
    }

    fn batch_app(
        id: &str,
        source: &str,
        support: &str,
        uninstall: Option<&str>,
        quiet: Option<&str>,
    ) -> crate::apps::InstalledApp {
        crate::apps::InstalledApp {
            id: id.into(),
            name: format!("{id}.exe"),
            version: None,
            publisher: None,
            install_location: None,
            install_date: None,
            uninstall_string: uninstall.map(str::to_string),
            quiet_uninstall_string: quiet.map(str::to_string),
            display_icon: None,
            estimated_size: None,
            hive: source.into(),
            scope: "user".into(),
            architecture: "x64".into(),
            is_protected: false,
            source: source.into(),
            uninstall_support: support.into(),
            confidence: "confirmed".into(),
            detection_reason: None,
            registry_key_name: None,
        }
    }

    #[test]
    fn batch_accepts_only_registered_win32_uninstallers() {
        let registered = batch_app(
            "registered",
            "win32",
            "standard",
            Some(r"C:\Windows\System32\notepad.exe /S"),
            None,
        );
        assert!(batch_uninstall_command(&registered, false).is_ok());

        let quiet_only = batch_app(
            "quiet",
            "win32",
            "silent_only",
            None,
            Some(r"C:\Windows\System32\notepad.exe /quiet"),
        );
        assert!(batch_uninstall_command(&quiet_only, true).is_ok());
        assert!(batch_uninstall_command(&quiet_only, false)
            .unwrap_err()
            .contains("quiet uninstaller"));

        for app in [
            batch_app("steam", "steam", "store_managed", Some("steam://uninstall/1"), None),
            batch_app("portable", "portable", "manual_only", None, None),
            batch_app("broken", "win32", "missing", None, None),
        ] {
            assert!(batch_uninstall_command(&app, true).is_err(), "{} must be refused", app.id);
        }
    }

    #[test]
    fn mixed_batch_is_rejected_instead_of_silently_skipping_invalid_apps() {
        let registered = batch_app(
            "registered",
            "win32",
            "standard",
            Some(r"C:\Windows\System32\notepad.exe /S"),
            None,
        );
        let missing = batch_app("missing", "win32", "missing", None, None);
        let error = create_batch_uninstall_plan(&[registered, missing], false)
            .expect_err("a mixed batch must not produce a partial plan");
        assert!(error.contains("missing.exe"), "unexpected error: {error}");
        assert!(
            error.contains("Remove listing from the application row"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn phase2_completion_timeout_result_is_reported_not_lost() {
        let result = timeout_result("fixture", 10, 10_500);
        assert_eq!(result.status, "failed");
        assert_eq!(result.exit_code, None);
        assert!(result.message.contains("timed out"));
        assert!(!result.restart_required);

        // Exercise the real exit path, including 1605/3010, with a harmless test-only command.
        let cancel = AtomicBool::new(false);
        let missing = execute_uninstaller("fixture", &test_command(&["/c", "exit 1605"]), &cancel, 10)
            .expect("vendor exit must be a result, not a transport error");
        assert_eq!(missing.exit_code, Some(1605));
        assert_eq!(missing.status, "failed");
        assert!(missing.message.contains("1605"));

        let reboot = execute_uninstaller("fixture", &test_command(&["/c", "exit 3010"]), &cancel, 10)
            .expect("reboot exit must be a result");
        assert_eq!(reboot.status, "completed");
        assert!(reboot.restart_required);
    }
}
