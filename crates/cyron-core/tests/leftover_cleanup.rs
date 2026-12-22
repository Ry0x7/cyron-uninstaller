//! Leftover cleanup against real, throwaway files, keys, services and tasks.
//!
//! Every fixture belongs to a made-up program with a random name. Cases that
//! need administrator rights are skipped, and say so, in an ordinary session;
//! GitHub's Windows runners have them.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use cyron_core::apps::{AppInventory, InstalledApp};
use cyron_core::leftover_cleanup::{
    self, ChosenItem, CleanupOutcome, CleanupRequest, ItemState, Reason, RunningProgram,
};
use cyron_core::leftover_guard::{Installed, RemovedProgram};
use cyron_core::{cleanup, leftover_store, leftovers, process};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_NONE};
use winreg::{RegKey, RegValue};

/* ---------------------------------------------------------------- fixtures */

struct Fixture {
    name: String,
    folder: PathBuf,
    scratch: PathBuf,
    root: PathBuf,
    elevated: bool,
}

impl Fixture {
    fn new(base: &Path, root: Option<PathBuf>) -> Self {
        let name = format!("CyronFixture{}", leftovers::generate_crypto_nonce(5));
        let scratch = local().join("Temp").join(format!("{name}-scratch"));
        fs::create_dir_all(&scratch).unwrap();
        let elevated = root.is_some();
        let root = root.unwrap_or_else(|| scratch.join("quarantine"));
        fs::create_dir_all(&root).unwrap();
        let folder = base.join(&name);
        fs::create_dir_all(folder.join("data")).unwrap();
        fs::write(folder.join("app.txt"), b"program").unwrap();
        fs::write(folder.join("data").join("notes.txt"), b"notes!").unwrap();
        Self { name, folder, scratch, root, elevated }
    }

    /// In this account's own AppData, removed without extra rights.
    fn user() -> Self {
        Self::new(&local(), None)
    }

    /// In Program Files, removed with administrator rights.
    fn machine() -> Option<Self> {
        if !cyron_core::mft::is_elevated() {
            println!("SKIPPED: needs an administrator session");
            return None;
        }
        let root = leftover_store::prepare_protected().expect("protected store");
        Some(Self::new(Path::new(r"C:\Program Files"), Some(root)))
    }

    fn program(&self) -> RemovedProgram {
        RemovedProgram {
            app_id: format!("machine-64|{}", self.name),
            name: self.name.clone(),
            install_location: Some(self.folder.to_string_lossy().into_owned()),
            ..Default::default()
        }
    }

    fn folder_item(&self) -> ChosenItem {
        item("folder", "directory", &self.folder.to_string_lossy())
    }

    fn remove(&self, items: Vec<ChosenItem>) -> CleanupOutcome {
        self.remove_closing(items, Vec::new())
    }

    fn remove_closing(&self, items: Vec<ChosenItem>, close: Vec<RunningProgram>) -> CleanupOutcome {
        let request =
            CleanupRequest { program: self.program(), items, close, ..Default::default() };
        leftover_cleanup::run(&request, &self.root, self.elevated, &nothing_installed(), &|_| {})
            .expect("run")
    }

    fn put_back(&self, outcome: &CleanupOutcome) -> cleanup::RestoreReport {
        leftover_cleanup::put_back(&self.root, &outcome.run_ids[0], self.elevated).expect("put back")
    }

    fn icacls(&self, path: &Path, arguments: &[&str]) {
        let output = Command::new("icacls").arg(path).args(arguments).output().unwrap();
        assert!(output.status.success(), "icacls {arguments:?}: {output:?}");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only this fixture's own randomly named folders.
        for folder in [&self.folder, &self.scratch] {
            if fs::symlink_metadata(folder).is_ok() && fs::remove_dir_all(folder).is_err() {
                let quiet = |program: &str, arguments: &[&str]| {
                    let _ = Command::new(program)
                        .args(arguments)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                };
                let path = folder.to_string_lossy();
                quiet("takeown", &["/f", &path, "/r", "/d", "y"]);
                quiet("icacls", &[&path, "/reset", "/t", "/c", "/q"]);
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

fn local() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
}

fn item(id: &str, kind: &str, path: &str) -> ChosenItem {
    ChosenItem { id: id.into(), kind: kind.into(), path: path.into(), seen: None }
}

fn nothing_installed() -> Installed {
    Installed::from_inventory(&AppInventory { apps: Vec::new(), warnings: Vec::new() })
}

/// Windows' own PowerShell, without the newer one's modules in its way.
fn powershell() -> Command {
    let mut command = Command::new("powershell");
    command.env_remove("PSModulePath");
    command
}

fn security(path: &Path) -> String {
    let script = format!("(Get-Acl -LiteralPath '{}').Sddl", path.display());
    let output = powershell().args(["-NoProfile", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[track_caller]
fn assert_removed(outcome: &CleanupOutcome) {
    for item in &outcome.items {
        assert_eq!(item.state, ItemState::Removed, "{item:?}");
    }
}

/// A separate process that keeps `file` open and lets nobody else near it.
struct Holder(Child);

impl Holder {
    fn open(file: &Path) -> Self {
        let script = format!(
            "$f=[IO.File]::Open('{}','Open','Read','None'); 'open'; Start-Sleep 120",
            file.display()
        );
        let mut child = powershell()
            .args(["-NoProfile", "-Command", &script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::{BufRead, BufReader};
        let mut line = String::new();
        BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "open");
        Self(child)
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn junction(link: &Path, target: &Path) {
    let output = Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(link).arg(target).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

/* ------------------------------------------------------------ this account */

#[test]
fn a_folder_goes_and_comes_back_whole() {
    let fixture = Fixture::user();
    fs::create_dir(fixture.folder.join("empty")).unwrap();
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&outcome);
    assert_eq!((outcome.files_removed(), outcome.bytes_removed()), (2, 13));
    assert!(!fixture.folder.exists());

    let listed = cleanup::list_quarantine(&fixture.root);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file_count, 2);
    assert_eq!(listed[0].app_name.as_deref(), Some(fixture.name.as_str()));

    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.failed), (2, 0), "{:?}", report.errors);
    assert_eq!(fs::read(fixture.folder.join(r"data\notes.txt")).unwrap(), b"notes!");
    assert!(fixture.folder.join("empty").is_dir());
    assert!(cleanup::list_quarantine(&fixture.root).is_empty());
    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 0, "batch folder removed");
}

#[test]
fn read_only_and_hidden_files_go_too_and_can_be_deleted_for_good() {
    let fixture = Fixture::user();
    let file = fixture.folder.join("app.txt");
    assert!(Command::new("attrib").args(["+r", "+h", "+s"]).arg(&file).status().unwrap().success());
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&outcome);
    let report = cleanup::purge_batch(&fixture.root, &outcome.run_ids[0]).unwrap();
    assert_eq!(report.removed_files, 2);
    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 0);
}

#[test]
fn an_open_file_waits_and_names_the_program_while_the_rest_goes() {
    let fixture = Fixture::user();
    let open = fixture.folder.join(r"data\notes.txt");
    let holder = Holder::open(&open);
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    let result = &outcome.items[0];
    assert_eq!(result.state, ItemState::Waiting, "{result:?}");
    assert_eq!(result.reason, Some(Reason::InUse), "{result:?}");
    assert_eq!((result.files_removed, result.files_left), (1, 1), "{result:?}");
    assert!(
        result.in_use_by.iter().any(|name| name.to_lowercase().contains("powershell")),
        "{result:?}"
    );
    assert!(open.exists() && !fixture.folder.join("app.txt").exists());

    drop(holder);
    let again = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&again);
    assert!(!fixture.folder.exists());

    // Two entries in Recently removed, in either order, give everything back.
    fixture.put_back(&outcome);
    fixture.put_back(&again);
    assert_eq!(fs::read(&open).unwrap(), b"notes!");
    assert_eq!(fs::read(fixture.folder.join("app.txt")).unwrap(), b"program");
}

#[test]
fn a_program_that_still_runs_is_closed_only_when_the_review_named_it() {
    let fixture = Fixture::user();
    let program = fixture.folder.join("app.exe");
    fs::copy(r"C:\Windows\System32\ping.exe", &program).unwrap();
    let mut child = Command::new(&program)
        .args(["-n", "120", "127.0.0.1"])
        .current_dir(fixture.folder.join("data"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));

    // Its working folder is held open, so without closing it that stays.
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_eq!(outcome.items[0].reason, Some(Reason::InUse), "{:?}", outcome.items[0]);
    assert!(child.try_wait().unwrap().is_none(), "closed without being asked to");
    fixture.put_back(&outcome);

    let running = RunningProgram {
        pid: child.id(),
        creation_time: process::get_process_creation_time(child.id()).unwrap(),
        name: "app.exe".into(),
    };
    let outcome = fixture.remove_closing(vec![fixture.folder_item()], vec![running]);
    assert_removed(&outcome);
    assert!(child.wait().is_ok());
    assert!(!fixture.folder.exists());
}

#[test]
fn a_running_program_from_elsewhere_is_never_closed() {
    let fixture = Fixture::user();
    let mut child = Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
    let running = RunningProgram {
        pid: child.id(),
        creation_time: process::get_process_creation_time(child.id()).unwrap(),
        name: "ping.exe".into(),
    };
    fixture.remove_closing(vec![fixture.folder_item()], vec![running]);
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
}

#[test]
fn links_are_never_followed() {
    let fixture = Fixture::user();
    let victim = fixture.scratch.join("victim");
    fs::create_dir(&victim).unwrap();
    fs::write(victim.join("keep.txt"), b"keep").unwrap();
    junction(&fixture.folder.join("link"), &victim);

    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&outcome);
    assert_eq!(outcome.files_removed(), 2, "the linked file isn't counted");
    assert_eq!(fs::read(victim.join("keep.txt")).unwrap(), b"keep");
    fixture.put_back(&outcome);
    assert_eq!(fs::read(fixture.folder.join(r"link\keep.txt")).unwrap(), b"keep");

    // Deleting for good removes the link, not what it points at.
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    cleanup::purge_batch(&fixture.root, &outcome.run_ids[0]).unwrap();
    assert_eq!(fs::read(victim.join("keep.txt")).unwrap(), b"keep");
}

#[test]
fn a_folder_that_is_or_goes_through_a_link_is_kept() {
    let fixture = Fixture::user();
    let real = fixture.scratch.join(&fixture.name);
    fs::rename(&fixture.folder, &real).unwrap();
    junction(&fixture.folder, &real);
    for path in [fixture.folder.clone(), fixture.folder.join("data")] {
        let outcome = fixture.remove(vec![item("x", "directory", &path.to_string_lossy())]);
        assert_eq!(outcome.items[0].state, ItemState::Kept, "{:?}", outcome.items[0]);
        assert_eq!(outcome.items[0].reason, Some(Reason::Link));
        assert!(outcome.run_ids.is_empty());
    }
    assert_eq!(fs::read(real.join("app.txt")).unwrap(), b"program");
    fs::remove_dir(&fixture.folder).unwrap();
}

#[test]
fn a_folder_replaced_after_the_review_is_kept() {
    let fixture = Fixture::user();
    let (plan, _) = leftovers::scan_app_leftovers(
        &fixture.program().app_id,
        &fixture.name,
        None,
        Some(&fixture.folder.to_string_lossy()),
    );
    let mut chosen = plan.request(&["cand-0".into()]).items;
    assert!(chosen[0].seen.is_some());
    fs::rename(&fixture.folder, fixture.scratch.join("old")).unwrap();
    fs::create_dir(&fixture.folder).unwrap();
    fs::write(fixture.folder.join("mine.txt"), b"mine").unwrap();
    let outcome = fixture.remove(std::mem::take(&mut chosen));
    assert_eq!(outcome.items[0].reason, Some(Reason::Changed), "{:?}", outcome.items[0]);
    assert!(fixture.folder.join("mine.txt").exists());
}

#[test]
fn put_back_never_replaces_or_goes_through_a_new_link() {
    let fixture = Fixture::user();
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    // The program was installed again.
    fs::create_dir(&fixture.folder).unwrap();
    fs::write(fixture.folder.join("app.txt"), b"new").unwrap();
    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.skipped), (1, 1), "{report:?}");
    assert_eq!(fs::read(fixture.folder.join("app.txt")).unwrap(), b"new");
    assert_eq!(fs::read(fixture.folder.join(r"data\notes.txt")).unwrap(), b"notes!");

    // One file of a folder that has become a link in the meantime.
    fs::remove_dir_all(&fixture.folder).unwrap();
    assert_eq!(fixture.put_back(&outcome).restored, 1);
    fs::create_dir(fixture.folder.join("data")).unwrap();
    fs::write(fixture.folder.join(r"data\notes.txt"), b"notes!").unwrap();
    let holder = Holder::open(&fixture.folder.join("app.txt"));
    let partly = fixture.remove(vec![fixture.folder_item()]);
    drop(holder);
    let elsewhere = fixture.scratch.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::remove_dir_all(&fixture.folder).unwrap();
    junction(&fixture.folder, &elsewhere);
    let report = fixture.put_back(&partly);
    assert_eq!(report.restored, 0, "{report:?}");
    assert!(report.failed > 0);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    fs::remove_dir(&fixture.folder).unwrap();
    // Once the link is gone it works.
    assert_eq!(fixture.put_back(&partly).failed, 0);
}

#[test]
fn very_long_paths_are_no_obstacle() {
    let fixture = Fixture::user();
    let mut deep = PathBuf::from(format!(r"\\?\{}", fixture.folder.display()));
    for _ in 0..6 {
        deep.push("a".repeat(60));
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("deep.txt"), b"deep").unwrap();
    // An open file forces the one-by-one path.
    let holder = Holder::open(&fixture.folder.join("app.txt"));
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    drop(holder);
    assert_eq!(outcome.files_removed(), 2, "{:?}", outcome.items[0]);
    assert_eq!(fixture.put_back(&outcome).failed, 0);
    assert_eq!(fs::read(deep.join("deep.txt")).unwrap(), b"deep");
    fs::remove_dir_all(format!(r"\\?\{}", fixture.folder.display())).unwrap();
}

#[test]
fn installed_programs_and_windows_are_left_alone() {
    let fixture = Fixture::user();
    let app = |name: &str, location: &Path| InstalledApp {
        id: "machine-64|other".into(),
        name: name.into(),
        version: None,
        publisher: None,
        install_location: Some(location.to_string_lossy().into_owned()),
        install_date: None,
        uninstall_string: None,
        quiet_uninstall_string: None,
        display_icon: None,
        estimated_size: None,
        hive: "machine-64".into(),
        scope: "machine".into(),
        architecture: "x64".into(),
        is_protected: false,
        source: "win32".into(),
        uninstall_support: "standard".into(),
        confidence: "confirmed".into(),
        detection_reason: None,
        registry_key_name: None,
    };
    let run = |app: InstalledApp, warnings: Vec<String>, items: Vec<ChosenItem>| {
        let request = CleanupRequest { program: fixture.program(), items, ..Default::default() };
        let installed = Installed::from_inventory(&AppInventory { apps: vec![app], warnings });
        leftover_cleanup::run(&request, &fixture.root, false, &installed, &|_| {})
    };
    // Another program lives inside the folder.
    let outcome = run(app("Other", &fixture.folder.join("data")), vec![], vec![fixture.folder_item()]).unwrap();
    assert_eq!(outcome.items[0].reason, Some(Reason::StillInstalled));
    // The same program, updated under a new entry.
    assert!(run(app(&format!("{} 2.0", fixture.name), Path::new(r"C:\x\y")), vec![], vec![fixture.folder_item()]).is_err());
    // Windows couldn't list everything.
    assert!(run(app("Other", Path::new(r"C:\x\y")), vec!["denied".into()], vec![fixture.folder_item()]).is_err());
    assert!(fixture.folder.join("app.txt").exists());

    let windows = [
        ("directory", r"C:\Windows\System32"),
        ("directory", r"C:\Program Files"),
        ("directory", r"C:\Program Files\Common Files"),
        ("directory", r"C:\PROGRA~1\Common Files"),
        ("directory", r"C:\ProgramData\Microsoft"),
        ("file", r"C:\Windows\notepad.exe"),
        ("registry_key", r"HKLM\SOFTWARE\Microsoft"),
        ("registry_key", r"HKLM\SYSTEM\CurrentControlSet\Services\Dhcp"),
        ("registry_value", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion|ProductName"),
    ];
    let items = windows
        .iter()
        .enumerate()
        .map(|(index, (kind, path))| item(&index.to_string(), kind, path))
        .collect();
    let outcome = run(app("Other", Path::new(r"C:\x\y")), vec![], items).unwrap();
    for result in &outcome.items {
        assert_eq!(result.state, ItemState::Kept, "{result:?}");
        assert_eq!(result.files_removed, 0);
    }
    assert!(outcome.run_ids.is_empty());
}

#[test]
fn settings_of_every_type_come_back_exactly() {
    let fixture = Fixture::user();
    let path = format!(r"Software\{}", fixture.name);
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = user.create_subkey(&path).unwrap();
    key.set_value("text", &"line one\r\nline \"two\" \\").unwrap();
    key.set_value("", &"default").unwrap();
    key.set_value("number", &7u32).unwrap();
    key.set_value("list", &vec!["a", "b"]).unwrap();
    key.set_raw_value("none=odd", &RegValue { bytes: vec![1u8, 2, 3].into(), vtype: REG_NONE }).unwrap();
    key.create_subkey(r"Inner\Deep").unwrap().0.set_value("wide", &9u64).unwrap();
    let read = |key: &RegKey| -> Vec<(String, Vec<u8>)> {
        key.enum_values().map(|value| value.unwrap()).map(|(name, value)| (name, value.bytes.to_vec())).collect()
    };
    let before = read(&key);
    drop(key);

    let outcome = fixture.remove(vec![item("k", "registry_key", &format!(r"HKCU\{path}"))]);
    assert_removed(&outcome);
    assert!(user.open_subkey(&path).is_err());
    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.failed), (1, 0), "{report:?}");
    assert_eq!(read(&user.open_subkey(&path).unwrap()), before);
    let deep: u64 = user.open_subkey(format!(r"{path}\Inner\Deep")).unwrap().get_value("wide").unwrap();
    assert_eq!(deep, 9);

    // A key that came back by itself is not replaced.
    let outcome = fixture.remove(vec![item("k", "registry_key", &format!(r"HKCU\{path}"))]);
    user.create_subkey(&path).unwrap().0.set_value("text", &"newer").unwrap();
    assert_eq!(fixture.put_back(&outcome).skipped, 1);
    let text: String = user.open_subkey(&path).unwrap().get_value("text").unwrap();
    assert_eq!(text, "newer");
    user.delete_subkey_all(&path).unwrap();
}

/* ----------------------------------------------------------- administrator */

const OWNER_ONLY: &str = r"NT SERVICE\TrustedInstaller";

/// Only TrustedInstaller may do anything, like Windows' own files.
fn lock_down(fixture: &Fixture) {
    // Files first: a locked folder can't be looked into any more.
    for (name, rights) in [(r"data\notes.txt", ""), ("app.txt", ""), ("data", "(OI)(CI)"), ("", "(OI)(CI)")] {
        let path = if name.is_empty() { fixture.folder.clone() } else { fixture.folder.join(name) };
        fixture.icacls(&path, &["/setowner", OWNER_ONLY, "/q"]);
        fixture.icacls(&path, &["/inheritance:r", "/grant:r", &format!("{OWNER_ONLY}:{rights}F"), "/q"]);
    }
}

#[test]
fn files_owned_by_trusted_installer_go_and_keep_their_rules() {
    let Some(fixture) = Fixture::machine() else { return };
    lock_down(&fixture);
    let before = security(&fixture.folder);
    assert!(
        fs::rename(&fixture.folder, fixture.scratch.join("moved")).is_err(),
        "the fixture isn't really blocked"
    );
    assert!(fs::read_dir(&fixture.folder).is_err(), "the fixture is readable");

    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&outcome);
    assert_eq!(outcome.files_removed(), 2);
    assert!(!fixture.folder.exists());

    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.failed), (2, 0), "{report:?}");
    assert_eq!(security(&fixture.folder), before);
    assert!(fs::read_dir(&fixture.folder).is_err(), "still locked down after coming back");

    let outcome = fixture.remove(vec![fixture.folder_item()]);
    let report = leftover_cleanup::purge(&fixture.root, &outcome.run_ids[0], true).unwrap();
    assert_eq!(report.removed_files, 2);
    assert!(!fixture.root.join(&outcome.run_ids[0]).exists());
}

#[test]
fn files_of_another_account_that_deny_everyone_go() {
    let Some(fixture) = Fixture::machine() else { return };
    let file = fixture.folder.join(r"data\notes.txt");
    fixture.icacls(&file, &["/setowner", r"NT AUTHORITY\SYSTEM", "/q"]);
    fixture.icacls(&file, &["/deny", "*S-1-1-0:F", "/q"]);
    fixture.icacls(&fixture.folder.join("data"), &["/deny", "*S-1-1-0:(OI)(CI)F", "/q"]);
    assert!(fs::read(&file).is_err());
    // One open file elsewhere, so that every file is handled on its own.
    let holder = Holder::open(&fixture.folder.join("app.txt"));
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_eq!(outcome.files_removed(), 1, "{:?}", outcome.items[0]);
    assert!(!fixture.folder.join("data").exists());
    drop(holder);
    assert_removed(&fixture.remove(vec![fixture.folder_item()]));
    assert!(!fixture.folder.exists());
}

#[test]
fn a_service_is_stopped_removed_and_registered_again() {
    let Some(fixture) = Fixture::machine() else { return };
    let program = fixture.folder.join("service.exe");
    fs::copy(example("disposable_service.exe"), &program).unwrap();
    let held = fixture.folder.join(r"data\notes.txt");
    let command = format!("\"{}\" {} \"{}\"", program.display(), fixture.name, held.display());
    let sc = |arguments: &[&str]| Command::new("sc").args(arguments).output().unwrap();
    let created = sc(&["create", &fixture.name, "binPath=", &command, "start=", "demand", "DisplayName=", "Fixture service"]);
    assert!(created.status.success(), "{created:?}");
    assert!(sc(&["description", &fixture.name, "Kept after undo"]).status.success());
    assert!(sc(&["start", &fixture.name]).status.success());
    let started = Instant::now();
    while !String::from_utf8_lossy(&sc(&["query", &fixture.name]).stdout).contains("RUNNING") {
        assert!(started.elapsed() < Duration::from_secs(20), "service didn't start");
        std::thread::sleep(Duration::from_millis(200));
    }

    let (plan, report) = leftovers::scan_app_leftovers(
        &fixture.program().app_id,
        &fixture.name,
        None,
        Some(&fixture.folder.to_string_lossy()),
    );
    let service = report.candidates.iter().find(|c| c.kind == "service").expect("service found");
    assert_eq!((service.path.as_str(), service.label.as_deref()), (fixture.name.as_str(), Some("Fixture service")));

    // Without the service item its file stays in use.
    let blocked = fixture.remove(vec![fixture.folder_item()]);
    assert_eq!(blocked.items[0].reason, Some(Reason::InUse), "{:?}", blocked.items[0]);
    fixture.put_back(&blocked);

    let ids: Vec<String> = plan.candidates.iter().map(|candidate| candidate.id.clone()).collect();
    let outcome = fixture.remove(plan.request(&ids).items);
    assert_removed(&outcome);
    assert!(!fixture.folder.exists());
    assert!(!sc(&["query", &fixture.name]).status.success(), "service still registered");

    let report = fixture.put_back(&outcome);
    assert_eq!(report.failed, 0, "{report:?}");
    let shown = String::from_utf8_lossy(&sc(&["qc", &fixture.name]).stdout).into_owned();
    assert!(shown.contains("Fixture service") && shown.contains("service.exe"), "{shown}");
    let text = String::from_utf8_lossy(&sc(&["qdescription", &fixture.name]).stdout).into_owned();
    assert!(text.contains("Kept after undo"), "{text}");
    assert!(sc(&["start", &fixture.name]).status.success(), "restored service starts");
    sc(&["stop", &fixture.name]);
    assert!(sc(&["delete", &fixture.name]).status.success());
    std::thread::sleep(Duration::from_secs(1));
}

#[test]
fn a_scheduled_task_goes_and_comes_back() {
    let Some(fixture) = Fixture::machine() else { return };
    let task = format!(r"\{}\Update", fixture.name);
    let program = fixture.folder.join("app.exe");
    let schtasks = |arguments: &[&str]| Command::new("schtasks").args(arguments).output().unwrap();
    let created = schtasks(&[
        "/create", "/tn", &task, "/tr", &format!("\"{}\" /quiet", program.display()), "/sc",
        "daily", "/st", "03:00", "/ru", "SYSTEM", "/f",
    ]);
    assert!(created.status.success(), "{created:?}");
    let (_, report) = leftovers::scan_app_leftovers(
        &fixture.program().app_id,
        &fixture.name,
        None,
        Some(&fixture.folder.to_string_lossy()),
    );
    assert!(
        report.candidates.iter().any(|c| c.kind == "scheduled_task" && c.path == task),
        "{:?}",
        report.candidates
    );
    let outcome = fixture.remove(vec![item("t", "scheduled_task", &task), fixture.folder_item()]);
    assert_removed(&outcome);
    assert!(!schtasks(&["/query", "/tn", &task]).status.success());
    let report = fixture.put_back(&outcome);
    assert_eq!(report.failed, 0, "{report:?}");
    let xml = String::from_utf8_lossy(&schtasks(&["/query", "/tn", &task, "/xml"]).stdout).into_owned();
    assert!(xml.contains("app.exe") && xml.contains("S-1-5-18"), "{xml}");

    // Someone else's task is refused, even by name.
    let other = fixture.remove(vec![
        item("o", "scheduled_task", r"\Microsoft\Windows\Defrag\ScheduledDefrag"),
        fixture.folder_item(),
    ]);
    let refused = other.items.iter().find(|item| item.id == "o").unwrap();
    assert_ne!(refused.state, ItemState::Removed);
    assert!(schtasks(&["/delete", "/tn", &task, "/f"]).status.success());
    let _ = schtasks(&["/delete", "/tn", &format!(r"\{}", fixture.name), "/f"]);
}

#[test]
fn a_locked_machine_key_goes_and_comes_back() {
    let Some(fixture) = Fixture::machine() else { return };
    let path = format!(r"SOFTWARE\{}", fixture.name);
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    machine.create_subkey(format!(r"{path}\Inner")).unwrap().0.set_value("kept", &"yes").unwrap();
    let script = format!(
        "$k='HKLM:\\{path}'; $a=Get-Acl $k; $a.SetAccessRuleProtection($true,$false); \
         $a.Access | % {{ [void]$a.RemoveAccessRule($_) }}; \
         $a.AddAccessRule((New-Object Security.AccessControl.RegistryAccessRule('NT AUTHORITY\\SYSTEM','FullControl','ContainerInherit','None','Allow'))); \
         Set-Acl $k $a"
    );
    let output = powershell().args(["-NoProfile", "-Command", &script]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(machine.open_subkey_with_flags(&path, KEY_ALL_ACCESS).is_err(), "the key isn't locked");

    let outcome = fixture.remove(vec![item("k", "registry_key", &format!(r"HKLM\{path}"))]);
    assert_removed(&outcome);
    assert!(machine.open_subkey(&path).is_err());
    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.failed), (1, 0), "{report:?}");
    let kept: String = machine.open_subkey(format!(r"{path}\Inner")).unwrap().get_value("kept").unwrap();
    assert_eq!(kept, "yes");
    machine.delete_subkey_all(&path).unwrap();
}

#[test]
fn a_machine_startup_entry_goes_and_comes_back() {
    let Some(fixture) = Fixture::machine() else { return };
    let run = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(run, KEY_ALL_ACCESS).unwrap();
    let command = format!("\"{}\" -tray", fixture.folder.join("app.exe").display());
    key.set_value(&fixture.name, &command).unwrap();
    let entry = item("r", "registry_value", &format!(r"HKLM\{run}|{}", fixture.name));
    let outcome = fixture.remove(vec![entry, fixture.folder_item()]);
    assert_removed(&outcome);
    assert!(key.get_raw_value(&fixture.name).is_err());
    assert_eq!(fixture.put_back(&outcome).failed, 0);
    assert_eq!(key.get_value::<String, _>(&fixture.name).unwrap(), command);
    key.delete_value(&fixture.name).unwrap();
}

#[test]
fn another_drive_keeps_contents_times_and_rules() {
    let Some(drive) = ["D:\\", "E:\\", "F:\\"].iter().map(Path::new).find(|drive| {
        cleanup::get_available_disk_space(drive).is_ok_and(|free| free != u64::MAX && free > 1 << 20)
            && fs::create_dir_all(drive.join("CyronFixtures")).is_ok()
    }) else {
        println!("SKIPPED: this PC has one drive");
        return;
    };
    if !cyron_core::mft::is_elevated() {
        println!("SKIPPED: needs an administrator session");
        return;
    }
    let root = leftover_store::prepare_protected().unwrap();
    let fixture = Fixture::new(&drive.join("CyronFixtures"), Some(root));
    let file = fixture.folder.join("app.txt");
    fs::write(format!("{}:extra", file.display()), b"stream").unwrap();
    lock_down(&fixture);
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_removed(&outcome);
    assert!(!fixture.folder.exists());
    let report = fixture.put_back(&outcome);
    assert_eq!((report.restored, report.failed), (2, 0), "{report:?}");
    // Not compared with a look taken before: nobody can see into the locked
    // folder then. The folder itself is made again with ordinary rules.
    const INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
    let rules = security(&file);
    assert!(rules.starts_with(&format!("O:{INSTALLER}G:")), "{rules}");
    assert!(rules.ends_with(&format!("D:PAI(A;;FA;;;{INSTALLER})")), "{rules}");
    let _ = Command::new("takeown").args(["/f"]).arg(&fixture.folder).args(["/r", "/d", "y"]).output();
    fixture.icacls(&fixture.folder, &["/reset", "/t", "/q"]);
    assert_eq!(fs::read(&file).unwrap(), b"program");
    assert_eq!(fs::read(format!("{}:extra", file.display())).unwrap(), b"stream");
}

/* ------------------------------------------------------------------- store */

#[test]
fn a_store_someone_else_made_is_not_trusted() {
    if std::env::var_os("CYRON_TEST_STORE").is_none() || !cyron_core::mft::is_elevated() {
        println!("SKIPPED: replaces Cyron's store, so it runs only where CYRON_TEST_STORE is set");
        return;
    }
    let store = leftover_store::store_folder();
    if store.exists() {
        fs::rename(&store, store.with_extension(leftovers::generate_crypto_nonce(4))).unwrap();
    }
    fs::create_dir_all(store.join("Recently removed")).unwrap();
    fs::write(store.join("Recently removed").join("planted.txt"), b"x").unwrap();
    assert!(leftover_store::protected_root().is_none(), "a folder with inherited rules was trusted");
    let root = leftover_store::prepare_protected().unwrap();
    assert!(!root.join("planted.txt").exists());
    assert_eq!(leftover_store::protected_root(), Some(root));
}

fn example(name: &str) -> PathBuf {
    let mut folder = std::env::current_exe().unwrap();
    folder.pop();
    for parent in folder.ancestors() {
        let candidate = parent.join("examples").join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!("build the examples first: {name}");
}

#[test]
fn files_shared_for_delete_are_not_in_the_way() {
    let fixture = Fixture::user();
    let file = fixture.folder.join("app.txt");
    let _open = fs::OpenOptions::new().read(true).share_mode(7).open(&file).unwrap();
    let outcome = fixture.remove(vec![fixture.folder_item()]);
    assert_eq!(outcome.files_removed(), 2, "{:?}", outcome.items);
}
