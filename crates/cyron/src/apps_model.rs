//! The rules behind Apps, kept free of GPUI and cyron-core so they can be
//! unit-tested on any machine.
//!
//! The screen turns every program the backend reports into an `AppFacts`, and
//! this module decides how it can be removed, what can be queued together,
//! what the filters show, the order, and the words for each outcome. It only
//! chooses and describes: removing still goes through the backend's
//! single-use plans.

use std::cmp::Ordering;

/// Where a program came from, in the words of the filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Program,
    Store,
    Game,
    Portable,
}

impl Source {
    pub fn from_backend(source: &str) -> Self {
        match source {
            "store" => Self::Store,
            "steam" => Self::Game,
            "portable" => Self::Portable,
            _ => Self::Program,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Program => "Program",
            Self::Store => "Store app",
            Self::Game => "Steam game",
            Self::Portable => "Portable app",
        }
    }
}

/// The one way Cyron removes a given program when someone presses its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// Run the program's own uninstaller.
    Uninstaller,
    /// Ask Windows to remove the Store package for this account.
    Windows,
    /// Hand over to Steam, which owns the game's files.
    Steam,
    /// The program is gone; only its line in Windows' list is left.
    ListingOnly,
    /// No uninstaller exists: Cyron looks for the files itself.
    FilesOnly,
    /// Part of Windows. Never removed.
    Protected,
}

impl Removal {
    pub fn button(self) -> &'static str {
        match self {
            Self::Uninstaller | Self::Windows | Self::Steam => "Uninstall",
            Self::ListingOnly => "Clear entry",
            Self::FilesOnly => "Remove",
            Self::Protected => "Part of Windows",
        }
    }

    pub fn allowed(self) -> bool {
        self != Self::Protected
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppFacts {
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub location: Option<String>,
    pub size: Option<u64>,
    /// `yyyymmdd`, so it sorts as a number.
    pub installed: Option<u32>,
    pub everyone: bool,
    pub source: Source,
    pub removal: Removal,
    /// A registered uninstaller, normal or silent.
    pub has_command: bool,
    /// Only a silent uninstaller is registered.
    pub silent_only: bool,
}

/// Picks the removal route from the backend's words. Broken and Store entries
/// have only one possible route, so no button can ask for another.
pub fn removal_for(protected: bool, source: &str, support: &str) -> Removal {
    if protected {
        return Removal::Protected;
    }
    match (source, support) {
        ("store", _) => Removal::Windows,
        ("steam", _) => Removal::Steam,
        ("portable", _) | (_, "manual_only") => Removal::FilesOnly,
        (_, "missing") => Removal::ListingOnly,
        _ => Removal::Uninstaller,
    }
}

/// Reads the registry's install date: `20260314` or `2026-03-14`.
pub fn install_day(raw: Option<&str>) -> Option<u32> {
    let digits: String = raw?.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 8 {
        return None;
    }
    digits.parse().ok()
}

/// Why a program can't be ticked for removing several at once, or `None`
/// when it can. The backend refuses the same ones; this only says it sooner.
pub fn queue_block(app: &AppFacts) -> Option<&'static str> {
    match app.removal {
        Removal::Protected => Some("This is part of Windows."),
        Removal::Windows => Some("Store apps are removed one at a time."),
        Removal::Steam => Some("Steam removes its own games."),
        Removal::ListingOnly => Some("Only an old entry is left. Clear it from its own row."),
        Removal::FilesOnly => Some("This app has no uninstaller. Remove it from its own row."),
        Removal::Uninstaller if !app.has_command => {
            Some("Windows has no uninstaller on record for this app.")
        }
        Removal::Uninstaller => None,
    }
}

/// The backend accepts at most this many programs in one queue.
pub const QUEUE_LIMIT: usize = 32;

/* ------------------------------------------------------------ list */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Programs,
    Store,
    Games,
    Broken,
}

impl Filter {
    pub const ALL: [Filter; 5] = [
        Filter::All,
        Filter::Programs,
        Filter::Store,
        Filter::Games,
        Filter::Broken,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Programs => "Programs",
            Self::Store => "Store apps",
            Self::Games => "Games",
            Self::Broken => "Broken",
        }
    }

    pub fn keeps(self, app: &AppFacts) -> bool {
        let broken = app.removal == Removal::ListingOnly;
        match self {
            Self::All => true,
            Self::Programs => {
                matches!(app.source, Source::Program | Source::Portable) && !broken
            }
            Self::Store => app.source == Source::Store,
            Self::Games => app.source == Source::Game,
            Self::Broken => broken,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Name,
    Largest,
    Newest,
    Publisher,
}

impl SortBy {
    pub const ALL: [SortBy; 4] = [
        SortBy::Name,
        SortBy::Largest,
        SortBy::Newest,
        SortBy::Publisher,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Largest => "Largest first",
            Self::Newest => "Newest first",
            Self::Publisher => "Publisher",
        }
    }
}

/// Lower case with common Latin accents dropped, so `cafe` finds `Café`.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .collect()
}

fn matches(app: &AppFacts, needle: &str) -> bool {
    needle.is_empty()
        || fold(&app.name).contains(needle)
        || [&app.publisher, &app.location]
            .into_iter()
            .flatten()
            .any(|text| fold(text).contains(needle))
}

fn by_name(a: &AppFacts, b: &AppFacts) -> Ordering {
    fold(&a.name).cmp(&fold(&b.name)).then_with(|| a.id.cmp(&b.id))
}

/// The positions in `apps` to show, in order. Programs without the sorted
/// value always come last, whichever way the list runs.
pub fn visible(apps: &[AppFacts], query: &str, filter: Filter, sort: SortBy) -> Vec<usize> {
    let needle = fold(query.trim());
    let mut shown: Vec<usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, app)| filter.keeps(app) && matches(app, &needle))
        .map(|(index, _)| index)
        .collect();
    shown.sort_by(|&a, &b| {
        let (a, b) = (&apps[a], &apps[b]);
        let known_first = |a: bool, b: bool| b.cmp(&a);
        match sort {
            SortBy::Name => Ordering::Equal,
            SortBy::Largest => known_first(a.size.is_some(), b.size.is_some())
                .then_with(|| b.size.cmp(&a.size)),
            SortBy::Newest => known_first(a.installed.is_some(), b.installed.is_some())
                .then_with(|| b.installed.cmp(&a.installed)),
            SortBy::Publisher => known_first(a.publisher.is_some(), b.publisher.is_some())
                .then_with(|| {
                    fold(a.publisher.as_deref().unwrap_or(""))
                        .cmp(&fold(b.publisher.as_deref().unwrap_or("")))
                }),
        }
        .then_with(|| by_name(a, b))
    });
    shown
}

/// What a leftover is, said by where it sits. One app often leaves several
/// folders that all carry its name, so the name alone doesn't tell them apart.
pub fn leftover_place(kind: &str, path: &str) -> &'static str {
    match kind {
        "registry_key" => return "Settings entry",
        "registry_value" => return "Starts with Windows",
        "service" => return "Background service",
        "scheduled_task" => return "Scheduled task",
        _ => {}
    }
    let path = path.to_lowercase();
    let has = |part: &str| path.contains(part);
    if path.ends_with(".lnk") || has("\\start menu\\") {
        "Shortcut"
    } else if has("\\appdata\\roaming\\") {
        "Your saved settings"
    } else if has("\\appdata\\local") {
        "Its data and cache"
    } else if has("\\programdata\\") {
        "Data shared by everyone on this PC"
    } else if has("\\program files") {
        "Program files"
    } else if has("\\documents\\") {
        "In your Documents"
    } else if kind == "directory" {
        "Folder"
    } else {
        "File"
    }
}

/// The line under a program's name.
pub fn subtitle(app: &AppFacts) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if app.removal == Removal::ListingOnly {
        parts.push("Already gone. Only its entry in Windows' list is left");
    } else {
        // Steam lists itself as the maker of every game.
        if let Some(publisher) = app.publisher.as_deref().filter(|_| app.source != Source::Game).filter(|text| !text.is_empty()) {
            parts.push(publisher);
        }
        if app.source != Source::Program {
            parts.push(app.source.label());
        }
    }
    parts.join(" · ")
}

/* --------------------------------------------------------- outcomes */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutcomeTone {
    Good,
    Attention,
    Bad,
}

/// What to say when an uninstaller finishes. Only `completed` means Windows no
/// longer lists the program; nothing else may claim it is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub tone: OutcomeTone,
    pub title: String,
    pub body: String,
    pub removed: bool,
    /// Offer to look for the files without the uninstaller.
    pub offer_files: bool,
}

pub fn outcome(status: &str, name: &str, reason: &str) -> Outcome {
    let (tone, title, body, removed, offer_files) = match status {
        "completed" => (
            OutcomeTone::Good,
            format!("{name} is uninstalled"),
            "Windows no longer lists it.".to_string(),
            true,
            false,
        ),
        "restart_required" => (
            OutcomeTone::Attention,
            "Restart your PC to finish".to_string(),
            format!("{name} needs a restart before the last of it can go."),
            false,
            false,
        ),
        "remaining" => (
            OutcomeTone::Attention,
            format!("{name} is still installed"),
            "Its uninstaller closed, but Windows still lists it. You may have cancelled it, or it may still be working.".to_string(),
            false,
            true,
        ),
        "cancelled" => (
            OutcomeTone::Attention,
            "You cancelled it".to_string(),
            format!("{name} is still installed. Nothing was removed."),
            false,
            false,
        ),
        "permission_denied" => (
            OutcomeTone::Bad,
            "Windows didn't allow it".to_string(),
            format!("Windows refused to remove {name}. Try Settings > Apps > Installed apps."),
            false,
            false,
        ),
        _ => (
            OutcomeTone::Bad,
            format!("{name} wasn't uninstalled"),
            if reason.is_empty() {
                "Its uninstaller stopped with an error.".to_string()
            } else {
                reason.to_string()
            },
            false,
            true,
        ),
    };
    Outcome { tone, title, body, removed, offer_files }
}

/// The summary line after removing several programs.
pub fn queue_summary(done: usize, restart: usize, still: usize, cancelled: usize, failed: usize) -> (OutcomeTone, String) {
    let mut parts = Vec::new();
    if done > 0 {
        parts.push(format!("{done} uninstalled"));
    }
    if restart > 0 {
        parts.push(format!("{restart} {} a restart", if restart == 1 { "needs" } else { "need" }));
    }
    if still > 0 {
        parts.push(format!("{still} still installed"));
    }
    if cancelled > 0 {
        parts.push(format!("{cancelled} cancelled"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    let tone = if failed + still + cancelled + restart == 0 {
        OutcomeTone::Good
    } else if done + restart > 0 {
        OutcomeTone::Attention
    } else {
        OutcomeTone::Bad
    };
    let text = if parts.is_empty() { "Nothing was uninstalled".into() } else { parts.join(", ") };
    (tone, text)
}

pub fn queue_item_label(status: &str) -> (OutcomeTone, &'static str) {
    match status {
        "completed" => (OutcomeTone::Good, "Uninstalled"),
        "restart_required" => (OutcomeTone::Attention, "Restart needed"),
        "remaining" => (OutcomeTone::Attention, "Still installed"),
        "cancelled" => (OutcomeTone::Attention, "Cancelled"),
        _ => (OutcomeTone::Bad, "Failed"),
    }
}

/// `1 app`, `3 apps`.
pub fn apps_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "app" } else { "apps" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> AppFacts {
        AppFacts {
            id: id.into(),
            name: name.into(),
            publisher: None,
            version: None,
            location: None,
            size: None,
            installed: None,
            everyone: true,
            source: Source::Program,
            removal: Removal::Uninstaller,
            has_command: true,
            silent_only: false,
        }
    }

    fn names(apps: &[AppFacts], order: Vec<usize>) -> Vec<&str> {
        order.into_iter().map(|index| apps[index].name.as_str()).collect()
    }

    #[test]
    fn each_kind_of_entry_has_one_removal_route() {
        assert_eq!(removal_for(true, "win32", "standard"), Removal::Protected);
        assert_eq!(removal_for(true, "store", "store_managed"), Removal::Protected);
        assert_eq!(removal_for(false, "store", "store_managed"), Removal::Windows);
        assert_eq!(removal_for(false, "steam", "store_managed"), Removal::Steam);
        // Found by its window and not in Windows' list: still very much there.
        assert_eq!(removal_for(false, "portable", "missing"), Removal::FilesOnly);
        assert_eq!(removal_for(false, "win32", "missing"), Removal::ListingOnly);
        assert_eq!(removal_for(false, "portable", "manual_only"), Removal::FilesOnly);
        assert_eq!(removal_for(false, "win32", "standard"), Removal::Uninstaller);
        assert_eq!(removal_for(false, "win32", "silent_only"), Removal::Uninstaller);
        assert!(!Removal::Protected.allowed());
    }

    #[test]
    fn only_programs_with_an_uninstaller_can_be_queued() {
        let mut item = app("a", "A");
        assert_eq!(queue_block(&item), None);
        item.has_command = false;
        assert!(queue_block(&item).is_some());
        item.has_command = true;
        for removal in [
            Removal::Protected,
            Removal::Windows,
            Removal::Steam,
            Removal::ListingOnly,
            Removal::FilesOnly,
        ] {
            item.removal = removal;
            assert!(queue_block(&item).is_some(), "{removal:?}");
        }
    }

    #[test]
    fn search_ignores_case_and_accents_and_reads_publisher_and_folder() {
        let mut a = app("1", "Café Timer");
        a.publisher = Some("Acme".into());
        let mut b = app("2", "Notes");
        b.location = Some(r"C:\Program Files\CafeNotes".into());
        let c = app("3", "Zip");
        let apps = [a, b, c];
        assert_eq!(names(&apps, visible(&apps, "cafe", Filter::All, SortBy::Name)), ["Café Timer", "Notes"]);
        assert_eq!(names(&apps, visible(&apps, " ACME ", Filter::All, SortBy::Name)), ["Café Timer"]);
        assert!(visible(&apps, "nothing", Filter::All, SortBy::Name).is_empty());
    }

    #[test]
    fn unknown_sizes_and_dates_sort_last() {
        let mut a = app("1", "A");
        a.size = Some(5);
        let b = app("2", "B");
        let mut c = app("3", "C");
        c.size = Some(9);
        c.installed = Some(20260102);
        let apps = [b, a, c];
        assert_eq!(names(&apps, visible(&apps, "", Filter::All, SortBy::Largest)), ["C", "A", "B"]);
        assert_eq!(names(&apps, visible(&apps, "", Filter::All, SortBy::Newest)), ["C", "A", "B"]);
        assert_eq!(names(&apps, visible(&apps, "", Filter::All, SortBy::Name)), ["A", "B", "C"]);
    }

    #[test]
    fn filters_split_the_list_without_losing_anyone() {
        let mut store = app("1", "Store");
        store.source = Source::Store;
        store.removal = Removal::Windows;
        let mut game = app("2", "Game");
        game.source = Source::Game;
        game.removal = Removal::Steam;
        let mut broken = app("3", "Broken");
        broken.removal = Removal::ListingOnly;
        let mut portable = app("4", "Portable");
        portable.source = Source::Portable;
        portable.removal = Removal::FilesOnly;
        let apps = [store, game, broken, portable, app("5", "Normal")];
        let split: usize = Filter::ALL[1..]
            .iter()
            .map(|filter| visible(&apps, "", *filter, SortBy::Name).len())
            .sum();
        assert_eq!(split, apps.len());
        assert_eq!(names(&apps, visible(&apps, "", Filter::Broken, SortBy::Name)), ["Broken"]);
    }

    #[test]
    fn only_a_confirmed_removal_says_the_program_is_gone() {
        assert!(outcome("completed", "App", "").removed);
        for status in ["restart_required", "remaining", "cancelled", "permission_denied", "failed", "odd"] {
            let result = outcome(status, "App", "");
            assert!(!result.removed, "{status}");
            assert!(!result.title.contains("is uninstalled"), "{status}");
        }
        assert_eq!(outcome("failed", "App", "Exit code 5").body, "Exit code 5");
    }

    #[test]
    fn install_dates_read_both_forms() {
        assert_eq!(install_day(Some("20260314")), Some(20260314));
        assert_eq!(install_day(Some("2026-03-14")), Some(20260314));
        assert_eq!(install_day(Some("March")), None);
        assert_eq!(install_day(None), None);
    }

    #[test]
    fn queue_summary_never_hides_a_problem() {
        assert_eq!(queue_summary(2, 0, 0, 0, 0), (OutcomeTone::Good, "2 uninstalled".into()));
        let (tone, text) = queue_summary(1, 1, 0, 0, 1);
        assert_eq!(tone, OutcomeTone::Attention);
        assert_eq!(text, "1 uninstalled, 1 needs a restart, 1 failed");
        assert_eq!(queue_summary(0, 0, 0, 0, 2).0, OutcomeTone::Bad);
    }

    #[test]
    fn leftovers_with_the_same_name_are_told_apart() {
        let place = |path| leftover_place("directory", path);
        assert_eq!(place(r"C:\Users\me\AppData\Roaming\Notes"), "Your saved settings");
        assert_eq!(place(r"C:\Users\me\AppData\Local\Notes"), "Its data and cache");
        assert_eq!(place(r"C:\ProgramData\Notes"), "Data shared by everyone on this PC");
        assert_eq!(place(r"C:\Program Files\Notes"), "Program files");
        assert_eq!(place(r"D:\Notes"), "Folder");
        assert_eq!(leftover_place("file", r"C:\Users\me\Desktop\Notes.lnk"), "Shortcut");
        assert_eq!(leftover_place("registry_key", r"HKCU\Software\Notes"), "Settings entry");
        assert_eq!(leftover_place("registry_value", r"HKCU\Software\Run|Notes"), "Starts with Windows");
        assert_eq!(leftover_place("service", "NotesUpdater"), "Background service");
    }
}
