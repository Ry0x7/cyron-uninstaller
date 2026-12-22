//! The rules behind Free up space, kept free of GPUI and cyron-core so they
//! can be unit-tested on any machine.
//!
//! The screen turns each cache location the backend reports into a
//! `CleanItem`, and this module decides what is listed, what starts ticked,
//! what can never be ticked, the totals, and the words for a finished run.
//! The selection only chooses: cleaning still goes through a server-held,
//! single-use plan built from the chosen ids.

use std::collections::HashSet;

use crate::category::Category;
use crate::safety::SafetyLevel;

/// One place Free up space can list.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanItem {
    pub id: String,
    pub category: Category,
    pub level: SafetyLevel,
    pub size: u64,
    /// The program that made these files is gone. Those belong on
    /// Leftovers, so the Overview card and this screen count the same bytes.
    pub left_behind: bool,
}

impl CleanItem {
    /// Builds an item from the backend's words: risk is safe, caution or
    /// protected; install state is detected, not-detected or unknown.
    pub fn from_backend(
        id: impl Into<String>,
        category: &str,
        tool: &str,
        risk: &str,
        install_state: &str,
        size: u64,
    ) -> Self {
        let level = SafetyLevel::from_risk(risk);
        Self {
            id: id.into(),
            category: Category::for_cache(category, tool),
            level,
            size,
            // Protected data never counts as left behind; it stays visible,
            // greyed, wherever it is listed.
            left_behind: install_state == "not-detected" && level != SafetyLevel::KeptSafe,
        }
    }

    /// Ticked when the screen first lists it. Empty folders start unticked,
    /// so a run never names a location with nothing in it.
    pub fn starts_ticked(&self) -> bool {
        self.level.ticked_by_default() && self.size > 0
    }
}

/// Only items whose program is still here are listed on Free up space.
pub fn listed(items: Vec<CleanItem>) -> Vec<CleanItem> {
    items.into_iter().filter(|item| !item.left_behind).collect()
}

/// What the user has ticked. It remembers which ids it has seen, so a fresh
/// scan keeps their choices and only new locations take the default.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    ticked: HashSet<String>,
    seen: HashSet<String>,
}

impl Selection {
    /// The default ticks for a first scan.
    pub fn defaults(items: &[CleanItem]) -> Self {
        let mut selection = Self::default();
        selection.merge(items);
        selection
    }

    /// Takes in a new scan: known ids keep their tick, new ids take the
    /// default, and anything gone or no longer selectable is dropped.
    pub fn merge(&mut self, items: &[CleanItem]) {
        let mut ticked = HashSet::new();
        for item in items {
            if !item.level.selectable() {
                continue;
            }
            let on = if self.seen.contains(&item.id) {
                self.ticked.contains(&item.id)
            } else {
                item.starts_ticked()
            };
            if on {
                ticked.insert(item.id.clone());
            }
        }
        self.ticked = ticked;
        self.seen = items.iter().map(|item| item.id.clone()).collect();
    }

    /// Starts over from the defaults, as after a finished clean.
    pub fn reset(&mut self, items: &[CleanItem]) {
        *self = Self::defaults(items);
    }

    pub fn is_ticked(&self, id: &str) -> bool {
        self.ticked.contains(id)
    }

    /// Ticks or unticks `id`. Returns false, and changes nothing, for an id
    /// that isn't listed or can't be selected: kept safe stays unticked.
    pub fn set(&mut self, items: &[CleanItem], id: &str, on: bool) -> bool {
        let Some(item) = items.iter().find(|item| item.id == id) else {
            return false;
        };
        if !item.level.selectable() {
            return false;
        }
        // An empty folder has nothing to clean: ticking it would show
        // "1 ticked · 0 B" here while the main screen says nothing is ticked.
        if on && item.size == 0 {
            return false;
        }
        if on {
            self.ticked.insert(item.id.clone())
        } else {
            self.ticked.remove(id)
        }
    }

    /// Ticks every selectable item in a group, or clears the group.
    pub fn set_group(&mut self, items: &[CleanItem], category: Category, on: bool) {
        for item in items.iter().filter(|item| item.category == category) {
            if !item.level.selectable() || (on && item.size == 0) {
                continue;
            }
            if on {
                self.ticked.insert(item.id.clone());
            } else {
                self.ticked.remove(&item.id);
            }
        }
    }

    /// The ticked, selectable ids in list order: what the Review sheet shows
    /// and what the plan is built from.
    pub fn ids<'a>(&self, items: &'a [CleanItem]) -> Vec<&'a str> {
        items
            .iter()
            .filter(|item| item.level.selectable() && self.ticked.contains(&item.id))
            .map(|item| item.id.as_str())
            .collect()
    }

    pub fn bytes(&self, items: &[CleanItem]) -> u64 {
        self.bytes_where(items, |_| true)
    }

    pub fn group_bytes(&self, items: &[CleanItem], category: Category) -> u64 {
        self.bytes_where(items, |item| item.category == category)
    }

    /// How many "check first" items are ticked, so the headline can say the
    /// selection goes beyond what rebuilds by itself.
    pub fn check_first_count(&self, items: &[CleanItem]) -> usize {
        items
            .iter()
            .filter(|item| item.level == SafetyLevel::CheckFirst && self.ticked.contains(&item.id))
            .count()
    }

    fn bytes_where(&self, items: &[CleanItem], keep: impl Fn(&CleanItem) -> bool) -> u64 {
        items
            .iter()
            .filter(|item| keep(item))
            .filter(|item| item.level.selectable() && self.ticked.contains(&item.id))
            .map(|item| item.size)
            .fold(0u64, u64::saturating_add)
    }
}

/// What one group row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupSummary {
    pub category: Category,
    /// Locations that exist in this group, kept safe included.
    pub listed: usize,
    /// Locations that could be ticked and hold something.
    pub removable: usize,
    pub ticked: usize,
    pub ticked_bytes: u64,
    pub kept_bytes: u64,
}

pub fn group_summary(
    items: &[CleanItem],
    selection: &Selection,
    category: Category,
) -> GroupSummary {
    let in_group: Vec<&CleanItem> = items
        .iter()
        .filter(|item| item.category == category)
        .collect();
    GroupSummary {
        category,
        listed: in_group.len(),
        removable: in_group
            .iter()
            .filter(|item| item.level.selectable() && item.size > 0)
            .count(),
        ticked: in_group
            .iter()
            .filter(|item| item.level.selectable() && selection.is_ticked(&item.id))
            .count(),
        ticked_bytes: selection.group_bytes(items, category),
        kept_bytes: in_group
            .iter()
            .filter(|item| !item.level.selectable())
            .map(|item| item.size)
            .fold(0u64, u64::saturating_add),
    }
}

/// Bytes the screen would tick on a first visit: the same rule as the
/// Overview's Free up space card for caches.
pub fn safe_bytes(items: &[CleanItem]) -> u64 {
    items
        .iter()
        .filter(|item| item.starts_ticked())
        .map(|item| item.size)
        .fold(0u64, u64::saturating_add)
}

/// How a cleaning run ended, from the backend's report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunFacts {
    pub moved_bytes: u64,
    pub moved_files: u64,
    pub skipped_files: u64,
    pub failed_files: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunTone {
    Done,
    Partial,
    Failed,
}

/// The words for a finished run: a tone, a title and one line.
///
/// Moved files wait in Recently removed. They still take room on the drive
/// until that list is emptied, so the copy says "moved", never "freed".
pub fn run_copy(facts: RunFacts) -> (RunTone, String, String) {
    let left_alone = facts.skipped_files.saturating_add(facts.failed_files);
    if facts.moved_files == 0 {
        let body = if left_alone > 0 {
            format!(
                "{} {} in use or had changed, so Cyron left {} alone.",
                left_alone,
                if left_alone == 1 {
                    "file was"
                } else {
                    "files were"
                },
                if left_alone == 1 { "it" } else { "them" },
            )
        } else {
            "There was nothing left to move. Try checking again.".to_string()
        };
        return (RunTone::Failed, "Nothing was moved".into(), body);
    }
    let title = format!(
        "Moved {} to Recently removed",
        bytes_text(facts.moved_bytes)
    );
    if left_alone == 0 {
        (
            RunTone::Done,
            title,
            "You can put any of it back from there. The drive gets the space back once \
             Recently removed is emptied."
                .into(),
        )
    } else {
        (
            RunTone::Partial,
            title,
            format!(
                "{} {} in use or had changed, so Cyron left {} alone. You can put back \
                 anything that moved from Recently removed.",
                left_alone,
                if left_alone == 1 {
                    "file was"
                } else {
                    "files were"
                },
                if left_alone == 1 { "it" } else { "them" },
            ),
        )
    }
}

/// Sizes in run copy. Kept here so this module has no dependency on the UI
/// crate's formatter; both use binary units and three significant figures.
fn bytes_text(value: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if value == 0 {
        return "0 B".into();
    }
    let mut scaled = value as f64;
    let mut unit = 0;
    while scaled >= 1024.0 && unit < UNITS.len() - 1 {
        scaled /= 1024.0;
        unit += 1;
    }
    let digits = if unit == 0 || scaled >= 100.0 {
        0
    } else if scaled >= 10.0 {
        1
    } else {
        2
    };
    let mut fixed = format!("{scaled:.digits$}");
    if fixed.contains('.') {
        fixed = fixed
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string();
    }
    format!("{fixed} {}", UNITS[unit])
}

/// Picks the item a progress path belongs to, so the progress line can name
/// it in plain words. Paths compare without regard to case or slash style,
/// and the longest matching folder wins.
pub fn item_for_path<'a>(paths: &'a [(String, String)], current: &str) -> Option<&'a str> {
    let current = normalize(current);
    paths
        .iter()
        .filter_map(|(id, root)| {
            let root = normalize(root);
            if root.is_empty() {
                return None;
            }
            let inside = current == root
                || (current.starts_with(&root) && current[root.len()..].starts_with('\\'));
            inside.then_some((id.as_str(), root.len()))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(id, _)| id)
}

fn normalize(path: &str) -> String {
    path.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, category: &str, tool: &str, risk: &str, size: u64) -> CleanItem {
        CleanItem::from_backend(id, category, tool, risk, "detected", size)
    }

    fn sample() -> Vec<CleanItem> {
        vec![
            item("ollama-logs", "ai", "Ollama", "safe", 100),
            item("ollama-models", "ai", "Ollama", "protected", 9_000),
            item("cursor-cache", "ide", "Cursor", "caution", 400),
            item("npm-cache", "packages", "npm", "safe", 2_000),
            item("chrome-cache", "windows", "Google Chrome", "safe", 300),
            item("user-temp", "windows", "Windows", "safe", 0),
        ]
    }

    #[test]
    fn only_safe_items_with_something_in_them_start_ticked() {
        let items = sample();
        let selection = Selection::defaults(&items);
        assert_eq!(
            selection.ids(&items),
            vec!["ollama-logs", "npm-cache", "chrome-cache"]
        );
        assert_eq!(selection.bytes(&items), 2_400);
        assert_eq!(safe_bytes(&items), 2_400);
    }

    #[test]
    fn kept_safe_can_never_be_ticked() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        assert!(!selection.set(&items, "ollama-models", true));
        assert!(!selection.is_ticked("ollama-models"));
        selection.set_group(&items, Category::AiTools, true);
        assert!(!selection.is_ticked("ollama-models"));
        assert!(!selection.ids(&items).contains(&"ollama-models"));
        // The group's "check first" item is ticked too; kept safe is not.
        assert_eq!(selection.group_bytes(&items, Category::AiTools), 500);
    }

    #[test]
    fn empty_items_cannot_be_ticked() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        assert!(!selection.set(&items, "user-temp", true));
        assert!(!selection.is_ticked("user-temp"));
        selection.set_group(&items, Category::Windows, true);
        assert!(!selection.is_ticked("user-temp"));
        assert!(selection.is_ticked("chrome-cache"));
    }

    #[test]
    fn unknown_ids_change_nothing() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        assert!(!selection.set(&items, "not-listed", true));
        assert_eq!(selection.bytes(&items), 2_400);
    }

    #[test]
    fn check_first_can_be_ticked_and_is_counted() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        assert!(selection.set(&items, "cursor-cache", true));
        assert_eq!(selection.check_first_count(&items), 1);
        assert_eq!(selection.group_bytes(&items, Category::AiTools), 500);
        assert!(selection.set(&items, "cursor-cache", false));
        assert_eq!(selection.check_first_count(&items), 0);
    }

    #[test]
    fn review_ids_keep_list_order() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        selection.set(&items, "cursor-cache", true);
        assert_eq!(
            selection.ids(&items),
            vec!["ollama-logs", "cursor-cache", "npm-cache", "chrome-cache"]
        );
    }

    #[test]
    fn a_new_scan_keeps_choices_and_defaults_new_items() {
        let items = sample();
        let mut selection = Selection::defaults(&items);
        selection.set(&items, "npm-cache", false);
        selection.set(&items, "cursor-cache", true);
        let mut next = sample();
        next.push(item("pip-cache", "packages", "pip", "safe", 50));
        next.retain(|item| item.id != "chrome-cache");
        selection.merge(&next);
        assert!(!selection.is_ticked("npm-cache"));
        assert!(selection.is_ticked("cursor-cache"));
        assert!(selection.is_ticked("pip-cache"));
        assert!(!selection.is_ticked("chrome-cache"));
        selection.reset(&next);
        assert!(selection.is_ticked("npm-cache"));
        assert!(!selection.is_ticked("cursor-cache"));
    }

    #[test]
    fn left_behind_items_belong_on_leftovers() {
        let gone =
            CleanItem::from_backend("codex-log", "ai", "Codex CLI", "safe", "not-detected", 10);
        let kept = CleanItem::from_backend(
            "codex-sessions",
            "ai",
            "Codex CLI",
            "protected",
            "not-detected",
            10,
        );
        let unsure = CleanItem::from_backend("pip-cache", "packages", "pip", "safe", "unknown", 10);
        assert!(gone.left_behind);
        assert!(!kept.left_behind);
        assert!(!unsure.left_behind);
        let ids: Vec<String> = listed(vec![gone, kept, unsure])
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, vec!["codex-sessions", "pip-cache"]);
    }

    #[test]
    fn group_rows_add_up() {
        let items = sample();
        let selection = Selection::defaults(&items);
        let ai = group_summary(&items, &selection, Category::AiTools);
        assert_eq!((ai.listed, ai.removable, ai.ticked), (3, 2, 1));
        assert_eq!((ai.ticked_bytes, ai.kept_bytes), (100, 9_000));
        let windows = group_summary(&items, &selection, Category::Windows);
        assert_eq!(
            (windows.listed, windows.removable, windows.ticked),
            (1, 0, 0)
        );
        let browsers = group_summary(&items, &selection, Category::Browsers);
        assert_eq!((browsers.ticked, browsers.ticked_bytes), (1, 300));
    }

    #[test]
    fn run_copy_never_says_freed() {
        let done = run_copy(RunFacts {
            moved_bytes: 7_935_000_000,
            moved_files: 10,
            skipped_files: 0,
            failed_files: 0,
        });
        assert_eq!(done.0, RunTone::Done);
        assert_eq!(done.1, "Moved 7.39 GB to Recently removed");
        let partial = run_copy(RunFacts {
            moved_bytes: 1024,
            moved_files: 1,
            skipped_files: 2,
            failed_files: 1,
        });
        assert_eq!(partial.0, RunTone::Partial);
        assert!(partial.2.starts_with("3 files were in use"));
        let one = run_copy(RunFacts {
            moved_bytes: 1024,
            moved_files: 1,
            skipped_files: 1,
            failed_files: 0,
        });
        assert!(one
            .2
            .starts_with("1 file was in use or had changed, so Cyron left it alone."));
        let none = run_copy(RunFacts {
            moved_bytes: 0,
            moved_files: 0,
            skipped_files: 4,
            failed_files: 0,
        });
        assert_eq!(none.0, RunTone::Failed);
        for (_, title, body) in [done, partial, one, none] {
            assert!(!format!("{title} {body}").to_lowercase().contains("freed"));
        }
    }

    #[test]
    fn progress_paths_name_the_right_item() {
        let paths = vec![
            (
                "user-temp".to_string(),
                r"C:\Users\Ry\AppData\Local\Temp".to_string(),
            ),
            (
                "npm-cache".to_string(),
                r"C:\Users\Ry\AppData\Local\npm-cache".to_string(),
            ),
            (
                "inner".to_string(),
                r"C:\Users\Ry\AppData\Local\Temp\inner".to_string(),
            ),
        ];
        assert_eq!(
            item_for_path(&paths, r"c:\users\ry\appdata\local\temp\a.tmp"),
            Some("user-temp")
        );
        assert_eq!(
            item_for_path(&paths, r"C:/Users/Ry/AppData/Local/Temp/inner/b"),
            Some("inner")
        );
        assert_eq!(
            item_for_path(&paths, r"C:\Users\Ry\AppData\Local\Temporary\x"),
            None
        );
        assert_eq!(item_for_path(&paths, ""), None);
    }
}
