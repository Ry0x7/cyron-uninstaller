//! Leftovers that couldn't be removed yet, and trying them again.
//!
//! The list is only a reminder in a file the user can change. Trying again
//! goes through the same checks as the first time.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::leftover_cleanup::{
    self, ChosenItem, CleanupOutcome, CleanupRequest, CleanupStep, ItemState, Reason,
    RunningProgram,
};
use crate::leftover_guard::{Installed, RemovedProgram};
use crate::leftover_helper::{self, HelperError};
use crate::{leftover_system, secure_fs, secure_reg};

const FILE: &str = "leftovers-waiting.json";
const LIMIT: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingItem {
    pub item: ChosenItem,
    pub reason: Reason,
    #[serde(default)]
    pub in_use_by: Vec<String>,
    #[serde(default)]
    pub detail: Option<String>,
    /// Size now, not when it was put on the list.
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingLeftovers {
    pub program: RemovedProgram,
    pub since: u64,
    pub items: Vec<WaitingItem>,
    #[serde(default)]
    pub without_uninstaller: bool,
    /// Programs running from its folder right now.
    #[serde(skip)]
    pub running: Vec<String>,
}

/* ------------------------------------------------------------------ remove */

/// Removes what this account may, then asks Windows once for the rest.
/// Without an answer the rest stays marked as needing permission.
pub fn remove(
    request: &CleanupRequest,
    quarantine_root: &Path,
    data_dir: &Path,
    installed: &Installed,
    progress: &dyn Fn(CleanupStep),
) -> Result<CleanupOutcome, String> {
    if crate::mft::is_elevated() {
        return leftover_helper::clean(request, data_dir).map_err(String::from);
    }
    let mut outcome = leftover_cleanup::run(request, quarantine_root, false, installed, progress)?;
    let rest = needs_helper(request, &outcome, &|program| {
        crate::process::get_process_creation_time(program.pid) == Some(program.creation_time)
    });
    if rest.items.is_empty() {
        return Ok(outcome);
    }
    match leftover_helper::clean(&for_helper(rest, secure_reg::current_user_sid()), data_dir) {
        Ok(second) => merge(&mut outcome, second),
        // Said No: the items already say they need permission.
        Err(HelperError::Declined) => {}
        Err(HelperError::Failed(why)) => {
            for item in &mut outcome.items {
                if item.reason == Some(Reason::NeedsPermission) {
                    item.detail = Some(why.clone());
                }
            }
        }
    }
    Ok(outcome)
}

/// The part of a request that only an administrator can finish.
fn needs_helper(
    request: &CleanupRequest,
    outcome: &CleanupOutcome,
    still_running: &dyn Fn(&RunningProgram) -> bool,
) -> CleanupRequest {
    let denied = |id: &str| {
        outcome
            .items
            .iter()
            .any(|item| item.id == id && item.reason == Some(Reason::NeedsPermission))
    };
    let close: Vec<RunningProgram> =
        request.close.iter().filter(|program| still_running(program)).cloned().collect();
    // A service, or a program running as administrator, can be what keeps a
    // file open. The helper stops those, so it tries that file as well.
    let frees_files = !close.is_empty()
        || request.items.iter().any(|item| item.kind == "service" && denied(&item.id));
    let in_use = |id: &str| {
        frees_files
            && outcome
                .items
                .iter()
                .any(|item| item.id == id && item.reason == Some(Reason::InUse))
    };
    CleanupRequest {
        items: request
            .items
            .iter()
            .filter(|item| denied(&item.id) || in_use(&item.id))
            .cloned()
            .collect(),
        close,
        ..request.clone()
    }
}

/// The helper may run as another administrator, whose HKCU is someone else's.
fn for_helper(mut request: CleanupRequest, sid: Option<String>) -> CleanupRequest {
    if let Some(sid) = sid {
        for item in &mut request.items {
            if item.kind.starts_with("registry_") {
                if let Some(rest) = item.path.strip_prefix("HKCU\\") {
                    item.path = format!("HKU\\{sid}\\{rest}");
                }
            }
        }
    }
    request
}

fn merge(outcome: &mut CleanupOutcome, second: CleanupOutcome) {
    outcome.run_ids.extend(second.run_ids);
    for later in second.items {
        if let Some(first) = outcome.items.iter_mut().find(|item| item.id == later.id) {
            // An item the first pass emptied partly keeps that count.
            let (files, bytes, path) =
                (first.files_removed, first.bytes_removed, first.path.clone());
            *first = later;
            first.files_removed += files;
            first.bytes_removed += bytes;
            first.path = path;
        }
    }
}

/* -------------------------------------------------------------------- list */

fn load(data_dir: &Path) -> Vec<WaitingLeftovers> {
    fs::read(data_dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store(data_dir: &Path, list: &[WaitingLeftovers]) -> Result<(), String> {
    let path = data_dir.join(FILE);
    let temp = data_dir.join("leftovers-waiting.tmp");
    let json = serde_json::to_vec_pretty(list).map_err(|error| error.to_string())?;
    fs::create_dir_all(data_dir)
        .and_then(|()| fs::write(&temp, json))
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|error| format!("Cyron couldn't save what is still waiting: {error}"))
}

/// Replaces what was waiting for this program with what waits now.
pub fn remember(
    data_dir: &Path,
    request: &CleanupRequest,
    outcome: &CleanupOutcome,
) -> Result<(), String> {
    let mut list = load(data_dir);
    let tried: Vec<&str> = request.items.iter().map(|item| item.path.as_str()).collect();
    let mut items = Vec::new();
    // Items of an earlier run that this one didn't try still wait.
    if let Some(index) = list.iter().position(|w| w.program.app_id == request.program.app_id) {
        let earlier = list.remove(index);
        items.extend(earlier.items.into_iter().filter(|w| !tried.contains(&w.item.path.as_str())));
    }
    for result in outcome.items.iter().filter(|item| item.state == ItemState::Waiting) {
        let Some(item) = request.items.iter().find(|item| item.id == result.id) else { continue };
        items.push(WaitingItem {
            item: item.clone(),
            reason: result.reason.unwrap_or(Reason::Other),
            in_use_by: result.in_use_by.clone(),
            detail: result.detail.clone(),
            bytes: 0,
        });
    }
    if !items.is_empty() {
        // Ids come from different scans; make them unique again.
        for (index, waiting) in items.iter_mut().enumerate() {
            waiting.item.id = format!("wait-{index}");
        }
        list.insert(
            0,
            WaitingLeftovers {
                program: request.program.clone(),
                since: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
                items,
                without_uninstaller: request.without_uninstaller,
                running: Vec::new(),
            },
        );
        list.truncate(LIMIT);
    }
    store(data_dir, &list)
}

/// What still waits. Anything that is gone by now leaves the list.
pub fn list(data_dir: &Path) -> Vec<WaitingLeftovers> {
    let mut list = load(data_dir);
    let count = |list: &[WaitingLeftovers]| list.iter().map(|w| w.items.len()).sum::<usize>();
    let before = count(&list);
    for waiting in &mut list {
        waiting.items.retain_mut(|waiting| match waiting.item.kind.as_str() {
            "directory" | "file" => match secure_fs::survey(Path::new(&waiting.item.path)) {
                Ok(survey) => {
                    waiting.bytes = survey.bytes;
                    true
                }
                Err(error) => error.refusal != secure_fs::Refusal::Missing,
            },
            "registry_key" => secure_reg::exists(&waiting.item.path),
            "registry_value" => waiting.item.path.split_once('|').is_some_and(|(key, name)| {
                secure_reg::read_value(key, name, false) != Err(secure_reg::RegRefusal::Missing)
            }),
            "service" => leftover_system::service_exists(&waiting.item.path),
            "scheduled_task" => leftover_system::task_exists(&waiting.item.path),
            _ => false,
        });
        waiting.running = names(&running(waiting));
    }
    list.retain(|waiting| !waiting.items.is_empty());
    if count(&list) != before {
        let _ = store(data_dir, &list);
    }
    list
}

pub fn forget(data_dir: &Path, app_id: &str) -> Result<(), String> {
    let mut list = load(data_dir);
    list.retain(|waiting| waiting.program.app_id != app_id);
    store(data_dir, &list)
}

/// The request that tries some of a program's waiting items again.
pub fn request(
    data_dir: &Path,
    app_id: &str,
    ids: &[String],
    close_running: bool,
) -> Option<CleanupRequest> {
    let waiting = load(data_dir).into_iter().find(|w| w.program.app_id == app_id)?;
    Some(CleanupRequest {
        close: if close_running { running(&waiting) } else { Vec::new() },
        items: waiting
            .items
            .into_iter()
            .map(|waiting| waiting.item)
            .filter(|item| ids.contains(&item.id))
            .collect(),
        program: waiting.program,
        without_uninstaller: waiting.without_uninstaller,
        broken_entries: false,
    })
}

fn running(waiting: &WaitingLeftovers) -> Vec<RunningProgram> {
    let folders: Vec<PathBuf> = waiting
        .items
        .iter()
        .filter(|waiting| waiting.item.kind == "directory")
        .map(|waiting| PathBuf::from(&waiting.item.path))
        .collect();
    if folders.is_empty() {
        return Vec::new();
    }
    crate::process::discover_app_processes_with_candidates(&waiting.program.app_id, &folders)
        .1
        .into_iter()
        .filter(|process| !process.is_critical && process.pid != std::process::id())
        .map(|process| RunningProgram {
            pid: process.pid,
            creation_time: process.creation_time,
            name: process.name,
        })
        .collect()
}

fn names(programs: &[RunningProgram]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for program in programs {
        if !names.contains(&program.name) {
            names.push(program.name.clone());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leftover_cleanup::ItemOutcome;

    fn item(id: &str, kind: &str, path: &str) -> ChosenItem {
        ChosenItem { id: id.into(), kind: kind.into(), path: path.into(), seen: None }
    }

    fn request(items: Vec<ChosenItem>) -> CleanupRequest {
        CleanupRequest {
            program: RemovedProgram { app_id: "a".into(), name: "Acme".into(), ..Default::default() },
            items,
            ..Default::default()
        }
    }

    fn outcome(items: Vec<ItemOutcome>) -> CleanupOutcome {
        CleanupOutcome { app_id: "a".into(), items, ..Default::default() }
    }

    #[test]
    fn the_helper_gets_only_what_was_denied() {
        let ask = request(vec![
            item("0", "directory", r"C:\Program Files\Acme"),
            item("1", "directory", r"C:\Users\a\AppData\Local\Acme"),
        ]);
        let result = outcome(vec![
            ItemOutcome::blocked(&ask.items[0], Reason::NeedsPermission, "no"),
            ItemOutcome::blocked(&ask.items[1], Reason::InUse, "open"),
        ]);
        let rest = needs_helper(&ask, &result, &|_| true);
        assert_eq!(rest.items, vec![ask.items[0].clone()]);
    }

    #[test]
    fn a_blocked_service_or_running_program_sends_files_in_use_along() {
        let mut ask = request(vec![
            item("0", "service", "AcmeUpdate"),
            item("1", "directory", r"C:\Users\a\AppData\Local\Acme"),
        ]);
        let result = outcome(vec![
            ItemOutcome::blocked(&ask.items[0], Reason::NeedsPermission, "no"),
            ItemOutcome::blocked(&ask.items[1], Reason::InUse, "open"),
        ]);
        assert_eq!(needs_helper(&ask, &result, &|_| true).items.len(), 2);

        ask.items.remove(0);
        ask.close = vec![RunningProgram { pid: 1, creation_time: 2, name: "acme.exe".into() }];
        assert_eq!(needs_helper(&ask, &result, &|_| true).items.len(), 1);
        assert!(needs_helper(&ask, &result, &|_| false).items.is_empty());
    }

    #[test]
    fn the_helper_is_told_whose_settings_they_are() {
        let ask = request(vec![
            item("0", "registry_key", r"HKCU\Software\Acme"),
            item("1", "registry_key", r"HKLM\Software\Acme"),
            item("2", "directory", r"HKCU\odd"),
        ]);
        let sent = for_helper(ask, Some("S-1-5-21-7".into()));
        assert_eq!(sent.items[0].path, r"HKU\S-1-5-21-7\Software\Acme");
        assert_eq!(sent.items[1].path, r"HKLM\Software\Acme");
        assert_eq!(sent.items[2].path, r"HKCU\odd");
    }

    #[test]
    fn both_passes_add_up() {
        let ask = request(vec![item("0", "directory", r"C:\x\Acme\y")]);
        let mut first = ItemOutcome::blocked(&ask.items[0], Reason::InUse, "open");
        first.files_removed = 3;
        let mut total = outcome(vec![first]);
        let mut later = ItemOutcome::blocked(&ask.items[0], Reason::Refused, "no");
        later.files_removed = 2;
        merge(&mut total, outcome(vec![later]));
        assert_eq!(total.items[0].files_removed, 5);
        assert_eq!(total.items[0].reason, Some(Reason::Refused));
    }

    #[test]
    fn the_waiting_list_follows_what_happened() {
        let dir = std::env::temp_dir()
            .join(format!("cyron-waiting-{}", crate::leftovers::generate_crypto_nonce(6)));
        fs::create_dir_all(dir.join("Acme")).unwrap();
        fs::write(dir.join("Acme").join("a.txt"), b"abc").unwrap();
        let here = dir.join("Acme").to_string_lossy().into_owned();
        let ask = request(vec![
            item("0", "directory", &here),
            item("1", "directory", r"C:\nowhere\at\all"),
        ]);
        let blocked = outcome(vec![
            ItemOutcome::blocked(&ask.items[0], Reason::InUse, "open"),
            ItemOutcome::blocked(&ask.items[1], Reason::InUse, "open"),
        ]);
        remember(&dir, &ask, &blocked).unwrap();
        // The second one is gone, so only the first still waits.
        let waiting = list(&dir);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].items.len(), 1);
        assert_eq!(waiting[0].items[0].bytes, 3);
        // Trying it again and succeeding clears it.
        let again = super::request(&dir, "a", &["wait-0".into()], false).unwrap();
        remember(&dir, &again, &outcome(Vec::new())).unwrap();
        assert!(list(&dir).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
