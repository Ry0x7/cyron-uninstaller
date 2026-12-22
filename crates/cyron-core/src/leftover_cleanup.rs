//! Removes a program's leftovers and puts them back.
//!
//! One run moves files into a batch (see [`crate::leftover_store`]), records
//! registry keys, services and tasks before deleting them, and says for every
//! chosen item what happened: removed, still waiting and why, or kept.
//!
//! The same code runs in the window's process for things this account owns
//! and, with `elevated` set, inside the helper Windows asked permission for.
//! Every check runs here, right before the change, whatever the scan or the
//! request said.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cleanup::{self, BatchManifest, ManifestItem, RestoreReport};
use crate::leftover_guard::{self as guard, Installed, Places, RemovedProgram};
use crate::leftover_store::{SavedKey, SavedValue, UndoRecord, UNDO_FILE};
use crate::leftover_system as system;
use crate::secure_fs::{self, BackupRights, FsError, Handle, Refusal, Stat};
use crate::secure_reg::{self, RegRefusal};

pub const PROGRESS_EVENT: &str = "cyron-leftover-progress";

/* ------------------------------------------------------------------- types */

/// The object a scan saw, so a folder swapped in after the review is noticed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenObject {
    pub volume: u32,
    pub index: u64,
    pub created: u64,
}

impl From<Stat> for SeenObject {
    fn from(stat: Stat) -> Self {
        Self { volume: stat.volume, index: stat.index, created: stat.created }
    }
}

/// One thing the person chose to remove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChosenItem {
    pub id: String,
    /// directory, file, registry_key, registry_value, service or scheduled_task.
    pub kind: String,
    /// The path. A registry value is `key|name`, a service its name.
    pub path: String,
    #[serde(default)]
    pub seen: Option<SeenObject>,
}

/// A running program from the leftover folder that the review named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningProgram {
    pub pid: u32,
    pub creation_time: u64,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupRequest {
    pub program: RemovedProgram,
    pub items: Vec<ChosenItem>,
    pub close: Vec<RunningProgram>,
    /// The program's own uninstaller is missing or doesn't work, so its entry
    /// in Windows' list is itself one of the leftovers.
    pub without_uninstaller: bool,
    /// The items are entries of several programs that point at nothing: only
    /// startup entries and entries in Windows' list, each proven broken again
    /// right before it goes. `program` is then only a title.
    pub broken_entries: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemState {
    /// Gone from its place, and in Recently removed.
    Removed,
    /// Some or all of it is still there, for a reason that can pass.
    Waiting,
    /// Left alone on purpose.
    Kept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// Windows wants an administrator's permission.
    NeedsPermission,
    /// Another program has it open; `in_use_by` names it when known.
    InUse,
    /// Refused even with administrator rights, usually by security software.
    Refused,
    /// The program, or another one that uses this, is installed.
    StillInstalled,
    /// Windows or other programs need it.
    Protected,
    /// It is reached through a link.
    Link,
    /// It isn't what the review showed any more.
    Changed,
    /// Recently removed is full, or the drive is.
    NoRoom,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemOutcome {
    pub id: String,
    pub kind: String,
    pub path: String,
    pub state: ItemState,
    pub reason: Option<Reason>,
    /// Programs that have it open.
    pub in_use_by: Vec<String>,
    pub files_removed: u64,
    pub bytes_removed: u64,
    pub files_left: u64,
    /// The first technical message, for Show details.
    pub detail: Option<String>,
}

impl ItemOutcome {
    fn new(item: &ChosenItem) -> Self {
        Self {
            id: item.id.clone(),
            kind: item.kind.clone(),
            path: item.path.clone(),
            state: ItemState::Removed,
            reason: None,
            in_use_by: Vec::new(),
            files_removed: 0,
            bytes_removed: 0,
            files_left: 0,
            detail: None,
        }
    }

    pub fn blocked(item: &ChosenItem, reason: Reason, detail: impl Into<String>) -> Self {
        let mut outcome = Self::new(item);
        outcome.block(reason, detail.into());
        outcome
    }

    fn block(&mut self, reason: Reason, detail: String) {
        self.files_left += 1;
        // The first problem is shown, except that a file in use is the one
        // the person can do something about.
        if self.reason.is_none() || (reason == Reason::InUse && self.reason != Some(Reason::InUse)) {
            self.state = match reason {
                Reason::Protected | Reason::StillInstalled | Reason::Link | Reason::Changed => {
                    ItemState::Kept
                }
                _ => ItemState::Waiting,
            };
            self.reason = Some(reason);
            self.detail = Some(detail);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupOutcome {
    pub app_id: String,
    pub app_name: String,
    /// Batches in Recently removed, at most one per place.
    pub run_ids: Vec<String>,
    pub items: Vec<ItemOutcome>,
}

impl CleanupOutcome {
    pub fn files_removed(&self) -> u64 {
        self.items.iter().map(|item| item.files_removed).sum()
    }
    pub fn bytes_removed(&self) -> u64 {
        self.items.iter().map(|item| item.bytes_removed).sum()
    }
    pub fn count(&self, state: ItemState) -> usize {
        self.items.iter().filter(|item| item.state == state).count()
    }
    pub fn waiting(&self) -> impl Iterator<Item = &ItemOutcome> {
        self.items.iter().filter(|item| item.state == ItemState::Waiting)
    }
}

/// Sent while a run works through its items.
#[derive(Debug, Clone)]
pub struct CleanupStep {
    pub done: usize,
    pub total: usize,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/* --------------------------------------------------------------------- run */

/// Runs a request into a new batch under `root`.
///
/// `elevated` means this process has administrator rights and `root` is the
/// protected store. `Err` means nothing was touched.
pub fn run(
    request: &CleanupRequest,
    root: &Path,
    elevated: bool,
    installed: &Installed,
    progress: &dyn Fn(CleanupStep),
) -> Result<CleanupOutcome, String> {
    let mut outcome = CleanupOutcome {
        app_id: request.program.app_id.clone(),
        app_name: request.program.name.clone(),
        ..Default::default()
    };
    if request.items.is_empty() {
        return Ok(outcome);
    }
    if !installed.complete() {
        return Err(
            "Windows didn't give Cyron its full list of programs, so Cyron can't be sure this one is gone. Try again in a moment.".into(),
        );
    }
    if let Some(name) = installed.still_there(&request.program, request.without_uninstaller) {
        return Err(format!("{name} is still installed. Uninstall it first."));
    }

    let mut run = Run::start(request, root, elevated, installed)?;
    run.close_programs();
    let total = request.items.len();
    // What keeps files open goes first, settings that describe the rest last.
    const ORDER: [&str; 6] = [
        "service",
        "scheduled_task",
        "registry_value",
        "directory",
        "file",
        "registry_key",
    ];
    let mut items: Vec<&ChosenItem> = request.items.iter().collect();
    items.sort_by_key(|item| ORDER.iter().position(|kind| *kind == item.kind).unwrap_or(ORDER.len()));
    for (done, item) in items.into_iter().enumerate() {
        progress(CleanupStep { done, total });
        let result = run.remove(item);
        outcome.items.push(result);
    }
    progress(CleanupStep { done: total, total });
    if let Some(run_id) = run.finish()? {
        outcome.run_ids.push(run_id);
    }
    Ok(outcome)
}

struct Run<'a> {
    request: &'a CleanupRequest,
    installed: &'a Installed,
    places: Places,
    elevated: bool,
    /// Comparison keys of the folders being removed.
    folders: Vec<String>,
    run_id: String,
    root: PathBuf,
    batch: PathBuf,
    /// Held for the whole run, so the batch can't be swapped for a link.
    batch_handle: Handle,
    journal: fs::File,
    stored: Vec<ManifestItem>,
    undo: UndoRecord,
}

impl<'a> Run<'a> {
    fn start(
        request: &'a CleanupRequest,
        root: &Path,
        elevated: bool,
        installed: &'a Installed,
    ) -> Result<Self, String> {
        let run_id = format!(
            "leftovers-{}-{}",
            now(),
            crate::leftovers::generate_crypto_nonce(6)
        );
        // A user's AppData may sit behind a link on purpose. The protected
        // store may not.
        let root = if elevated {
            root.to_path_buf()
        } else {
            fs::canonicalize(root)
                .map_err(|error| format!("Recently removed isn't available: {error}"))?
        };
        let batch = root.join(&run_id);
        let batch_handle = secure_fs::open_or_create_folder(&batch, &mut Vec::new())
            .map_err(|error| format!("Recently removed isn't available: {error}"))?;
        let batch = batch_handle
            .real_path(&batch)
            .map_err(|error| format!("Recently removed isn't available: {error}"))?;
        // Opened as a child of the held folder would be nicer, but the folder
        // can't be swapped while `batch_handle` holds it.
        let journal = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(batch.join(cleanup::JOURNAL_FILE))
            .map_err(|error| format!("Recently removed isn't available: {error}"))?;
        let places = Places::read();
        let folders = request
            .items
            .iter()
            .filter(|item| item.kind == "directory")
            .filter(|item| guard::check_folder(Path::new(&item.path), &places).is_ok())
            .map(|item| guard::long_key(Path::new(&item.path)))
            .collect();
        let run = Self {
            request,
            installed,
            places,
            elevated,
            folders,
            run_id,
            root,
            batch,
            batch_handle,
            journal,
            stored: Vec::new(),
            undo: UndoRecord { program: request.program.clone(), ..Default::default() },
        };
        run.undo.save(&run.batch)?;
        run.write_manifest()?;
        Ok(run)
    }

    fn write_manifest(&self) -> Result<(), String> {
        let created_at = now();
        cleanup::write_manifest(
            &self.batch,
            &BatchManifest {
                run_id: self.run_id.clone(),
                created_at,
                expires_at: created_at + cleanup::RETENTION_DAYS * 86_400,
                target_ids: vec![self.request.program.app_id.clone()],
                items: self.stored.clone(),
                registry_backup: None,
                registry_key_path: None,
                hive: None,
                subkey_name: None,
                app_id: Some(self.request.program.app_id.clone()),
                backup_sha256: None,
                backup_size_bytes: None,
            },
        )
    }

    /// Saves what was moved. An empty batch is removed again.
    fn finish(self) -> Result<Option<String>, String> {
        let nothing = self.stored.is_empty() && self.undo.settings() == 0 && self.undo.folders.is_empty();
        if nothing {
            let Self { batch, batch_handle, journal, .. } = self;
            drop(journal);
            drop(batch_handle);
            for name in [cleanup::JOURNAL_FILE, cleanup::MANIFEST, UNDO_FILE] {
                let _ = fs::remove_file(batch.join(name));
            }
            let _ = fs::remove_dir(&batch);
            return Ok(None);
        }
        // The journal and undo record already hold everything, so a manifest
        // that can't be written loses nothing.
        let _ = self.undo.save(&self.batch);
        let _ = self.write_manifest();
        Ok(Some(self.run_id))
    }

    fn close_programs(&self) {
        for program in &self.request.close {
            let (name, path) = crate::process::query_process_info(program.pid);
            let ours = path.as_deref().is_some_and(|path| {
                let path = guard::long_key(Path::new(path));
                self.folders.iter().any(|folder| path.starts_with(&format!("{folder}\\")))
            });
            if ours && !crate::process::is_critical_process(program.pid, &name, path.as_deref()) {
                crate::process::terminate_single_process(program.pid, program.creation_time, true);
            }
        }
    }

    fn remove(&mut self, item: &ChosenItem) -> ItemOutcome {
        let mut outcome = ItemOutcome::new(item);
        if self.request.broken_entries && !matches!(item.kind.as_str(), "registry_value" | "registry_key") {
            outcome.block(Reason::Protected, "Only broken entries go this way.".into());
            return outcome;
        }
        match item.kind.as_str() {
            "directory" | "file" => self.remove_path(item, &mut outcome),
            "registry_key" => self.remove_key(item, &mut outcome),
            "registry_value" => self.remove_value(item, &mut outcome),
            "service" => self.remove_service(item, &mut outcome),
            "scheduled_task" => self.remove_task(item, &mut outcome),
            _ => outcome.block(Reason::Other, format!("Unknown kind {}", item.kind)),
        }
        outcome
    }

    /* ------------------------------------------------------------- files */

    /// Denied means "ask for permission" to an ordinary process and "Windows
    /// won't" to one that already has it.
    fn denied(&self) -> Reason {
        if self.elevated {
            Reason::Refused
        } else {
            Reason::NeedsPermission
        }
    }

    fn reason(&self, error: &FsError) -> Reason {
        match error.refusal {
            Refusal::Link => Reason::Link,
            Refusal::Denied => self.denied(),
            Refusal::InUse => Reason::InUse,
            Refusal::Unsupported => Reason::Protected,
            Refusal::Missing | Refusal::Exists | Refusal::NotEmpty => Reason::Changed,
            Refusal::OtherVolume | Refusal::Other => {
                // Disk full or quota.
                if matches!(error.code, 112 | 39 | 1295) {
                    Reason::NoRoom
                } else {
                    Reason::Other
                }
            }
        }
    }

    fn remove_path(&mut self, item: &ChosenItem, outcome: &mut ItemOutcome) {
        let path = PathBuf::from(&item.path);
        let is_folder = item.kind == "directory";
        // Refuse Windows' own places, by name and by what the name really
        // leads to, before opening a single file in them.
        let allowed = if is_folder {
            guard::check_folder(&path, &self.places)
        } else {
            guard::check_file(&path, &self.places)
        };
        if let Err(why) = allowed {
            return outcome.block(Reason::Protected, why);
        }
        match secure_fs::open(&path, 0) {
            Ok(handle) => {
                if let Err((reason, why)) = self.check_object(item, &path, &handle, is_folder) {
                    return outcome.block(reason, why);
                }
            }
            Err(error) if error.refusal == Refusal::Missing => return,
            Err(error) => return outcome.block(self.reason(&error), error.to_string()),
        }
        let survey = {
            let _rights = self.elevated.then(BackupRights::acquire);
            match secure_fs::survey(&path) {
                Ok(survey) => survey,
                // Someone else removed it already. That is what was wanted.
                Err(error) if error.refusal == Refusal::Missing => return,
                Err(error) => return outcome.block(self.reason(&error), error.to_string()),
            }
        };
        // Half a folder moved here and half by the helper would be two entries
        // to undo, so a folder that needs permission waits as a whole.
        if survey.needs_permission && !self.elevated {
            outcome.files_left = survey.files.saturating_sub(1);
            return outcome.block(
                Reason::NeedsPermission,
                format!("{} has files this account may not remove.", path.display()),
            );
        }
        if let Err(why) = cleanup::ensure_quarantine_capacity(&self.root, survey.bytes) {
            return outcome.block(Reason::NoRoom, why);
        }

        let _rights = self.elevated.then(BackupRights::acquire);
        let list = if is_folder { secure_fs::ACCESS_LIST } else { 0 };
        let mut held_open = false;
        let handle = match secure_fs::open(&path, secure_fs::ACCESS_DELETE | list) {
            Ok(handle) => handle,
            Err(error) if error.refusal == Refusal::Missing => return,
            // A program is standing in the folder. What is in it can still go.
            Err(error) if error.refusal == Refusal::InUse && is_folder => {
                held_open = true;
                match secure_fs::open(&path, list) {
                    Ok(handle) => handle,
                    Err(_) => return self.path_blocked(outcome, &error),
                }
            }
            Err(error) => return self.path_blocked(outcome, &error),
        };
        if let Err((reason, why)) = self.check_object(item, &path, &handle, is_folder) {
            return outcome.block(reason, why);
        }

        if held_open {
            return self.empty_folder(handle, &path, 0, true, outcome);
        }
        let name = path.file_name().unwrap_or_default().to_os_string();
        match self.store(&handle, &path, &name, survey.bytes, survey.files) {
            Ok(()) => {
                outcome.files_removed = survey.files;
                outcome.bytes_removed = survey.bytes;
            }
            // Something inside is open, or it is on another drive: take what
            // can be taken and name what is left.
            Err(error) if is_folder && error.refusal != Refusal::NotEmpty => {
                self.empty_folder(handle, &path, 0, false, outcome);
            }
            Err(error) if error.refusal == Refusal::OtherVolume => {
                drop(handle);
                match secure_fs::open(&path, secure_fs::copy_access())
                    .and_then(|source| self.copy_across(source, &path, survey.bytes))
                {
                    Ok(()) => {
                        outcome.files_removed = 1;
                        outcome.bytes_removed = survey.bytes;
                    }
                    Err(error) => self.path_blocked(outcome, &error),
                }
            }
            Err(error) => self.path_blocked(outcome, &error),
        }
    }

    /// Everything that must hold for the opened object, not for its name.
    fn check_object(
        &self,
        item: &ChosenItem,
        path: &Path,
        handle: &Handle,
        is_folder: bool,
    ) -> Result<(), (Reason, String)> {
        let failed = |error: FsError| (self.reason(&error), error.to_string());
        let stat = handle.stat(path).map_err(failed)?;
        if stat.is_link() {
            return Err((Reason::Link, format!("{} is a link.", path.display())));
        }
        if stat.is_dir() != is_folder || item.seen.is_some_and(|seen| seen != SeenObject::from(stat)) {
            return Err((
                Reason::Changed,
                format!("{} was replaced after you reviewed it.", path.display()),
            ));
        }
        let real = handle.real_path(path).map_err(failed)?;
        if cleanup::normalize_key(&real) != cleanup::normalize_key(path) {
            return Err((
                Reason::Link,
                format!("{} is really {}.", path.display(), real.display()),
            ));
        }
        if !is_folder {
            if !guard::names_program(&real, &self.request.program) {
                return Err((
                    Reason::Protected,
                    format!("{} isn't tied to {}.", real.display(), self.request.program.name),
                ));
            }
            return guard::check_file(&real, &self.places).map_err(|why| (Reason::Protected, why));
        }
        guard::check_folder(&real, &self.places).map_err(|why| (Reason::Protected, why))?;
        let key = cleanup::normalize_key(&real);
        if !guard::belongs_to(&key, &self.request.program) {
            return Err((
                Reason::Protected,
                format!("{} isn't tied to {}.", real.display(), self.request.program.name),
            ));
        }
        if let Some(name) =
            self.installed
                .user_of(&key, &self.request.program, self.request.without_uninstaller)
        {
            return Err((Reason::StillInstalled, format!("{name} uses {}.", real.display())));
        }
        Ok(())
    }

    fn path_blocked(&self, outcome: &mut ItemOutcome, error: &FsError) {
        let reason = self.reason(error);
        if reason == Reason::InUse && outcome.in_use_by.len() < 5 {
            for user in users_of(&error.path) {
                if !outcome.in_use_by.contains(&user) {
                    outcome.in_use_by.push(user);
                }
            }
        }
        outcome.block(reason, error.to_string());
    }

    /// Writes the journal, then moves an object into the batch whole. A folder
    /// keeps its own and its files' owners and permissions this way.
    fn store(
        &mut self,
        handle: &Handle,
        original: &Path,
        name: &std::ffi::OsStr,
        bytes: u64,
        files: u64,
    ) -> Result<(), FsError> {
        let item = self.journal(original, name, bytes)?;
        let stored = PathBuf::from(&item.stored_path);
        let stored_name = stored.file_name().unwrap_or_default().to_os_string();
        // A failed move leaves a journal line without a file, which reading
        // the batch ignores.
        handle.move_into(&self.batch_handle, &stored_name, original)?;
        if files != 1 {
            self.undo.counts.insert(stored_name.to_string_lossy().into_owned(), files);
        }
        self.stored.push(item);
        Ok(())
    }

    fn journal(
        &mut self,
        original: &Path,
        name: &std::ffi::OsStr,
        bytes: u64,
    ) -> Result<ManifestItem, FsError> {
        let unwritable = |code: i32| FsError {
            refusal: Refusal::Other,
            code,
            path: original.to_path_buf(),
        };
        // A path that isn't valid text couldn't be put back from the record.
        let (Some(original_text), Some(name)) = (original.to_str(), name.to_str()) else {
            return Err(unwritable(123));
        };
        let short: String = name.chars().take(80).collect();
        let stored = self
            .batch
            .join(format!("{}-{}", self.stored.len() + 1, short.trim_end_matches(['.', ' '])));
        let item = ManifestItem {
            original_path: original_text.to_string(),
            stored_path: stored.to_string_lossy().into_owned(),
            size: bytes,
        };
        cleanup::append_journal_entry_file(&mut self.journal, &item).map_err(|_| unwritable(112))?;
        Ok(item)
    }

    fn copy_across(&mut self, source: Handle, original: &Path, bytes: u64) -> Result<(), FsError> {
        let name = original.file_name().unwrap_or_default().to_os_string();
        let item = self.journal(original, &name, bytes)?;
        let stored_name = PathBuf::from(&item.stored_path)
            .file_name()
            .unwrap_or_default()
            .to_os_string();
        secure_fs::copy_file_into(&source, &self.batch_handle, &stored_name, self.elevated, original)?;
        match source.delete(original) {
            Ok(()) => {
                self.stored.push(item);
                Ok(())
            }
            Err(error) => {
                // The original stayed, so the copy must not look like a
                // removed file.
                let _ = secure_fs::delete_tree(&self.batch_handle, &stored_name, original);
                Err(error)
            }
        }
    }

    /// Moves everything out of a folder one by one, then deletes the folder.
    /// With `held_open` another program keeps the folder itself, so only its
    /// contents can go.
    fn empty_folder(
        &mut self,
        folder: Handle,
        path: &Path,
        depth: usize,
        held_open: bool,
        outcome: &mut ItemOutcome,
    ) {
        let entries = match folder.entries(path) {
            Ok(entries) if depth < 128 => entries,
            Ok(_) => return outcome.block(Reason::Other, format!("{} is too deep.", path.display())),
            Err(error) => return self.path_blocked(outcome, &error),
        };
        let left_before = outcome.files_left;
        for entry in entries {
            let shown = path.join(&entry.name);
            let is_folder = entry.is_dir() && !entry.is_link();
            let list = if is_folder { secure_fs::ACCESS_LIST } else { 0 };
            let child = match folder.child(&entry.name, secure_fs::ACCESS_DELETE | list, &shown) {
                Ok(child) => child,
                Err(error) if error.refusal == Refusal::Missing => continue,
                Err(error) => {
                    // A folder held open can still be emptied.
                    if is_folder && error.refusal == Refusal::InUse {
                        if let Ok(inner) = folder.child(&entry.name, secure_fs::ACCESS_LIST, &shown) {
                            self.empty_folder(inner, &shown, depth + 1, true, outcome);
                            continue;
                        }
                    }
                    self.path_blocked(outcome, &error);
                    continue;
                }
            };
            let survey = if is_folder {
                secure_fs::survey(&shown).unwrap_or_default()
            } else {
                secure_fs::Survey {
                    files: 1,
                    bytes: if entry.is_link() { 0 } else { entry.size },
                    ..Default::default()
                }
            };
            match self.store(&child, &shown, &entry.name, survey.bytes, survey.files) {
                Ok(()) => {
                    outcome.files_removed += survey.files;
                    outcome.bytes_removed += survey.bytes;
                }
                Err(_) if is_folder => self.empty_folder(child, &shown, depth + 1, false, outcome),
                Err(error) if error.refusal == Refusal::OtherVolume && !entry.is_link() => {
                    drop(child);
                    let copied = folder
                        .child(&entry.name, secure_fs::copy_access(), &shown)
                        .and_then(|source| self.copy_across(source, &shown, entry.size));
                    match copied {
                        Ok(()) => {
                            outcome.files_removed += 1;
                            outcome.bytes_removed += entry.size;
                        }
                        Err(error) => self.path_blocked(outcome, &error),
                    }
                }
                Err(error) => self.path_blocked(outcome, &error),
            }
        }
        if held_open {
            return outcome.block(
                Reason::InUse,
                format!("{} is open in another program.", path.display()),
            );
        }
        if outcome.files_left != left_before {
            return;
        }
        self.undo.folders.push(path.to_string_lossy().into_owned());
        let saved = self.undo.save(&self.batch);
        let deleted = saved
            .map_err(|why| (Reason::NoRoom, why))
            .and_then(|()| folder.delete(path).map_err(|error| (self.reason(&error), error.to_string())));
        if let Err((reason, why)) = deleted {
            self.undo.folders.pop();
            // An empty folder someone is standing in is no loss, but it is
            // still there, so say so.
            outcome.block(reason, why);
        }
    }

    /* ---------------------------------------------------------- settings */

    fn reg_reason(&self, refusal: RegRefusal) -> Reason {
        match refusal {
            RegRefusal::Denied => self.denied(),
            RegRefusal::Link => Reason::Link,
            RegRefusal::Exists | RegRefusal::Missing => Reason::Changed,
            RegRefusal::Other(_) => Reason::Other,
        }
    }

    fn remove_key(&mut self, item: &ChosenItem, outcome: &mut ItemOutcome) {
        if let Err(why) = guard::check_key(&item.path) {
            return outcome.block(Reason::Protected, why);
        }
        if let Err(why) = self.check_key_owner(&item.path) {
            return outcome.block(Reason::Protected, why);
        }
        if !self.elevated && secure_reg::exists(&item.path) && !secure_reg::can_delete(&item.path) {
            return outcome.block(
                Reason::NeedsPermission,
                format!("{} can only be changed by an administrator.", item.path),
            );
        }
        let rights = self.elevated.then(BackupRights::acquire).flatten();
        let has_rights = rights.is_some();
        let tree = match secure_reg::read_tree(&item.path, has_rights) {
            Ok(tree) => tree,
            Err(RegRefusal::Missing) => return,
            Err(error) => return outcome.block(self.reg_reason(error), format!("{}: {error}", item.path)),
        };
        self.undo.keys.push(SavedKey { path: item.path.clone(), tree: tree.clone() });
        if let Err(why) = self.undo.save(&self.batch) {
            self.undo.keys.pop();
            return outcome.block(Reason::NoRoom, why);
        }
        if let Err(error) = secure_reg::delete_tree(&item.path, has_rights) {
            // Half a key is worse than none: put back what already went.
            if secure_reg::merge_tree(&item.path, &tree, has_rights).is_ok() {
                self.undo.keys.pop();
                let _ = self.undo.save(&self.batch);
            }
            outcome.block(self.reg_reason(error), format!("{}: {error}", item.path));
        }
    }

    /// The entry in Windows' own list only goes with its program, and other
    /// keys must carry the program's name.
    fn check_key_owner(&self, path: &str) -> Result<(), String> {
        if self.request.broken_entries {
            return crate::leftovers::check_entry_is_broken(path);
        }
        let lower = path.to_ascii_lowercase();
        let program = &self.request.program;
        let ours = if lower.contains(r"\currentversion\uninstall\") {
            let entry = program.app_id.split_once('|').map_or(program.app_id.as_str(), |(_, name)| name);
            lower.rsplit('\\').next() == Some(entry.to_ascii_lowercase().as_str())
        } else {
            guard::belongs_to(&lower, program)
        };
        if ours {
            Ok(())
        } else {
            Err(format!("{path} isn't tied to {}.", program.name))
        }
    }

    fn remove_value(&mut self, item: &ChosenItem, outcome: &mut ItemOutcome) {
        let Some((key, name)) = item.path.split_once('|').filter(|(key, _)| guard::is_startup_key(key))
        else {
            return outcome.block(Reason::Protected, format!("{} isn't a startup entry.", item.path));
        };
        let value = match secure_reg::read_value(key, name, false) {
            Ok(value) => value,
            Err(RegRefusal::Missing) => return,
            Err(error) => return outcome.block(self.reg_reason(error), format!("{key}: {error}")),
        };
        let command = secure_reg::RegTree { values: vec![value.clone()], ..Default::default() }
            .string_value(name)
            .unwrap_or_default();
        if crate::system::is_critical_startup_entry(name, &command)
            || !system::startup_is_leftover(&command, &self.folders)
        {
            return outcome.block(Reason::Changed, format!("{name} starts a program that is still here."));
        }
        if !self.elevated && !secure_reg::can_write(key) {
            return outcome.block(
                Reason::NeedsPermission,
                format!("{key} can only be changed by an administrator."),
            );
        }
        self.undo.values.push(SavedValue { path: key.to_string(), value });
        if let Err(why) = self.undo.save(&self.batch) {
            self.undo.values.pop();
            return outcome.block(Reason::NoRoom, why);
        }
        if let Err(error) = secure_reg::delete_value(key, name, false) {
            self.undo.values.pop();
            let _ = self.undo.save(&self.batch);
            outcome.block(self.reg_reason(error), format!("{key}: {error}"));
        }
    }

    fn remove_service(&mut self, item: &ChosenItem, outcome: &mut ItemOutcome) {
        if !self.elevated {
            return outcome.block(
                Reason::NeedsPermission,
                format!("The service {} can only be removed by an administrator.", item.path),
            );
        }
        let saved = match system::save_service(&item.path, &self.folders) {
            Ok(saved) => saved,
            Err(why) => return outcome.block(Reason::Changed, why),
        };
        self.undo.services.push(saved);
        if let Err(why) = self.undo.save(&self.batch) {
            self.undo.services.pop();
            return outcome.block(Reason::NoRoom, why);
        }
        if let Err(error) = system::remove_service(&item.path) {
            self.undo.services.pop();
            let _ = self.undo.save(&self.batch);
            outcome.block(Reason::Refused, format!("The service {}: {error}", item.path));
        }
    }

    fn remove_task(&mut self, item: &ChosenItem, outcome: &mut ItemOutcome) {
        let saved = match system::save_task(&item.path, &self.folders) {
            Ok(saved) => saved,
            Err(why) => return outcome.block(if self.elevated { Reason::Changed } else { Reason::NeedsPermission }, why),
        };
        self.undo.tasks.push(saved);
        if let Err(why) = self.undo.save(&self.batch) {
            self.undo.tasks.pop();
            return outcome.block(Reason::NoRoom, why);
        }
        if let Err(code) = system::remove_task(&item.path) {
            self.undo.tasks.pop();
            let _ = self.undo.save(&self.batch);
            let reason = if code == 5 { self.denied() } else { Reason::Other };
            outcome.block(
                reason,
                format!("The scheduled task {}: {}", item.path, std::io::Error::from_raw_os_error(code)),
            );
        }
    }
}

/// Names of the programs that have a file open, the way people know them.
fn users_of(path: &Path) -> Vec<String> {
    if path.is_dir() {
        return Vec::new();
    }
    crate::explorer::find_locking_processes(path)
        .unwrap_or_default()
        .into_iter()
        .map(|process| match process.window_title.filter(|title| !title.trim().is_empty()) {
            Some(title) if title.chars().count() <= 60 => format!("{title} ({})", process.name),
            _ => process.name,
        })
        .take(5)
        .collect()
}

/* --------------------------------------------------------------------- undo */

const MAX_ERRORS: usize = 20;

/// Puts a leftover batch back: files with their old owner and permissions,
/// then settings, services and tasks. Nothing that exists is ever replaced.
/// Whatever can't go back stays in the batch.
pub fn put_back(root: &Path, run_id: &str, elevated: bool) -> Result<RestoreReport, String> {
    let (batch, batch_handle, manifest, undo) = open_batch(root, run_id, elevated)?;
    let mut undo = undo;
    let places = Places::read();
    let mut report = RestoreReport {
        run_id: run_id.to_string(),
        restored: 0,
        skipped: 0,
        failed: 0,
        errors: Vec::new(),
    };
    let mut remaining = Vec::new();
    {
        let _rights = elevated.then(BackupRights::acquire);
        for item in manifest.items {
            let original = PathBuf::from(&item.original_path);
            let stored = PathBuf::from(&item.stored_path);
            let name = stored.file_name().unwrap_or_default().to_os_string();
            let files = undo.counts.get(name.to_string_lossy().as_ref()).copied().unwrap_or(1);
            let result = check_restore(&stored, &original, &batch, &places)
                .and_then(|()| move_back(&batch_handle, &name, &original, elevated));
            match result {
                Ok(()) => {
                    report.restored += files;
                    undo.counts.remove(name.to_string_lossy().as_ref());
                }
                Err(why) => {
                    // Part of a folder can be back already.
                    let left = secure_fs::survey(&stored).map_or(files, |rest| rest.files.min(files));
                    undo.counts.insert(name.to_string_lossy().into_owned(), left);
                    report.restored += files - left;
                    if why.exists {
                        report.skipped += left;
                    } else {
                        report.failed += left;
                    }
                    push_error(&mut report, why.text);
                    remaining.push(item);
                }
            }
        }
        if remaining.is_empty() {
            for folder in std::mem::take(&mut undo.folders) {
                let path = PathBuf::from(&folder);
                if guard::check_folder(&path, &places).is_ok() || is_start_menu(&path) {
                    let _ = secure_fs::open_or_create_folder(&path, &mut Vec::new());
                }
            }
        }
    }
    put_back_settings(&mut undo, elevated, &mut report);

    if remaining.is_empty() && undo.settings() == 0 && undo.folders.is_empty() {
        drop(batch_handle);
        remove_batch_files(&batch);
    } else {
        undo.save(&batch)?;
        save_remaining(&batch, manifest.run_id, manifest.created_at, manifest.target_ids, remaining)?;
    }
    Ok(report)
}

fn put_back_settings(undo: &mut UndoRecord, elevated: bool, report: &mut RestoreReport) {
    let mut settle = |result: Result<(), (bool, String)>| match result {
        Ok(()) => {
            report.restored += 1;
            false
        }
        Err((exists, why)) => {
            if exists {
                report.skipped += 1;
            } else {
                report.failed += 1;
            }
            push_error(report, why);
            true
        }
    };
    let explain = |path: &str, error: RegRefusal| {
        (error == RegRefusal::Exists, format!("{path} wasn't put back: {error}."))
    };
    {
        let held = elevated.then(BackupRights::acquire).flatten();
        let rights = held.is_some();
        undo.keys.retain(|saved| {
            settle(if guard::check_key(&saved.path).is_err() {
                Err((false, format!("{} isn't a program's own key.", saved.path)))
            } else {
                secure_reg::restore_tree(&saved.path, &saved.tree, rights)
                    .map_err(|error| explain(&saved.path, error))
            })
        });
    }
    undo.values.retain(|saved| {
        settle(if !guard::is_startup_key(&saved.path) {
            Err((false, format!("{} isn't a startup list.", saved.path)))
        } else {
            secure_reg::restore_value(&saved.path, &saved.value, false)
                .map_err(|error| explain(&saved.path, error))
        })
    });
    undo.services
        .retain(|saved| settle(system::restore_service(saved).map_err(|why| (false, why))));
    undo.tasks
        .retain(|saved| settle(system::restore_task(saved).map_err(|why| (false, why))));
}

struct PutBackError {
    exists: bool,
    text: String,
}

impl From<FsError> for PutBackError {
    fn from(error: FsError) -> Self {
        Self { exists: error.refusal == Refusal::Exists, text: format!("{error}.") }
    }
}

fn push_error(report: &mut RestoreReport, why: String) {
    if report.errors.len() < MAX_ERRORS {
        report.errors.push(why);
    }
}

fn is_start_menu(path: &Path) -> bool {
    cleanup::normalize_key(path).contains(r"\microsoft\windows\start menu\programs\")
}

fn check_restore(
    stored: &Path,
    original: &Path,
    batch: &Path,
    places: &Places,
) -> Result<(), PutBackError> {
    let refuse = |text: String| Err(PutBackError { exists: false, text });
    let in_batch = stored
        .parent()
        .is_some_and(|parent| cleanup::normalize_key(parent) == cleanup::normalize_key(batch));
    if !in_batch {
        return refuse(format!("{} isn't in this batch.", stored.display()));
    }
    // A file goes back into a program folder; a shortcut into its own place.
    let parent = original.parent().unwrap_or(original);
    if guard::check_folder(original, places).is_ok()
        || guard::check_folder(parent, places).is_ok()
        || guard::check_file(original, places).is_ok()
    {
        Ok(())
    } else {
        refuse(format!("{} isn't a program folder.", original.display()))
    }
}

/// Moves `name` out of `batch`, or out of a folder in it, to `original`. A
/// folder that exists again is filled up; a file that exists stays as it is.
fn move_back(
    batch: &Handle,
    name: &std::ffi::OsStr,
    original: &Path,
    elevated: bool,
) -> Result<(), PutBackError> {
    let (Some(parent), Some(original_name)) = (original.parent(), original.file_name()) else {
        return Err(PutBackError { exists: false, text: "That path has no folder.".into() });
    };
    let object = batch.child(name, secure_fs::ACCESS_DELETE, original)?;
    let stat = object.stat(original)?;
    let folder = secure_fs::open_or_create_folder(parent, &mut Vec::new())?;
    let _pin = folder.pin(parent)?;
    match object.move_into(&folder, original_name, original) {
        Err(error) if error.refusal == Refusal::Exists && stat.is_dir() && !stat.is_link() => {
            drop((object, _pin, folder));
            let access = secure_fs::ACCESS_DELETE | secure_fs::ACCESS_LIST;
            let source = batch.child(name, access, original)?;
            let mut problem = None;
            for entry in source.entries(original)? {
                if let Err(why) = move_back(&source, &entry.name, &original.join(&entry.name), elevated) {
                    // A real failure says more than a file that is there already.
                    if problem.as_ref().is_none_or(|first: &PutBackError| first.exists && !why.exists) {
                        problem = Some(why);
                    }
                }
            }
            match problem {
                None => Ok(source.delete(original)?),
                Some(why) => Err(why),
            }
        }
        Err(error) if error.refusal == Refusal::OtherVolume && !stat.is_dir() => {
            drop(object);
            let source = batch.child(name, secure_fs::copy_access(), original)?;
            secure_fs::copy_file_into(&source, &folder, original_name, elevated, original)?;
            // The file is back. A copy that lingers in the batch costs only space.
            let _ = source.delete(original);
            Ok(())
        }
        other => Ok(other?),
    }
}

/// Deletes a leftover batch for good.
pub fn purge(root: &Path, run_id: &str, elevated: bool) -> Result<cleanup::PurgeReport, String> {
    let (batch, batch_handle, manifest, mut undo) = open_batch(root, run_id, elevated)?;
    let mut report = cleanup::PurgeReport {
        run_id: run_id.to_string(),
        removed_files: 0,
        freed_bytes: 0,
    };
    let mut remaining = Vec::new();
    {
        let _rights = elevated.then(BackupRights::acquire);
        for item in manifest.items {
            let stored = PathBuf::from(&item.stored_path);
            let name = stored.file_name().unwrap_or_default();
            match secure_fs::delete_tree(&batch_handle, name, &stored) {
                Ok(files) => {
                    report.removed_files += files;
                    report.freed_bytes += item.size;
                    undo.counts.remove(name.to_string_lossy().as_ref());
                }
                Err(error) if error.refusal == Refusal::Missing => {}
                Err(_) => remaining.push(item),
            }
        }
    }
    if remaining.is_empty() {
        drop(batch_handle);
        remove_batch_files(&batch);
    } else {
        save_remaining(&batch, manifest.run_id, manifest.created_at, manifest.target_ids, remaining)?;
    }
    Ok(report)
}

fn open_batch(
    root: &Path,
    run_id: &str,
    elevated: bool,
) -> Result<(PathBuf, Handle, BatchManifest, UndoRecord), String> {
    let missing = || format!("No quarantine batch named {run_id} was found.");
    if run_id.is_empty()
        || run_id.len() > 80
        || !run_id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("The quarantine batch id is not valid.".into());
    }
    let batch = root.join(run_id);
    let batch = if elevated {
        batch
    } else {
        fs::canonicalize(&batch).map_err(|_| missing())?
    };
    let handle = secure_fs::open(&batch, secure_fs::ACCESS_LIST).map_err(|_| missing())?;
    let batch = handle.real_path(&batch).map_err(|_| missing())?;
    let manifest = cleanup::read_manifest(&batch).ok_or_else(missing)?;
    let undo = UndoRecord::read(&batch).ok_or_else(missing)?;
    Ok((batch, handle, manifest, undo))
}

fn save_remaining(
    batch: &Path,
    run_id: String,
    created_at: u64,
    target_ids: Vec<String>,
    items: Vec<ManifestItem>,
) -> Result<(), String> {
    let manifest = BatchManifest {
        run_id,
        created_at,
        expires_at: created_at + cleanup::RETENTION_DAYS * 86_400,
        app_id: target_ids.first().cloned(),
        target_ids,
        items,
        registry_backup: None,
        registry_key_path: None,
        hive: None,
        subkey_name: None,
        backup_sha256: None,
        backup_size_bytes: None,
    };
    cleanup::write_manifest(batch, &manifest)
}

fn remove_batch_files(batch: &Path) {
    for name in [cleanup::JOURNAL_FILE, cleanup::MANIFEST, UNDO_FILE] {
        let _ = fs::remove_file(batch.join(name));
    }
    // Only succeeds when nothing unexpected is left inside.
    let _ = fs::remove_dir(batch);
}
