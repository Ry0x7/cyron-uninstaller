//! The words on the Leftovers screen: what a thing is, why it is still there
//! and what helps. No GPUI here, so the rules are unit-tested.

use cyron_core::leftover_cleanup::{CleanupOutcome, ItemState, Reason};
use cyron_core::leftover_waiting::WaitingLeftovers;

use crate::format;

pub fn things(count: usize) -> String {
    if count == 1 { "1 thing".into() } else { format!("{count} things") }
}

fn pronoun(count: usize) -> &'static str {
    if count == 1 { "it" } else { "them" }
}

/// What people would call it.
pub fn item_title(kind: &str, path: &str, label: Option<&str>) -> String {
    let last = path.rsplit(['\\', '|']).next().unwrap_or(path);
    match kind {
        "file" => format!("Shortcut: {}", last.trim_end_matches(".lnk")),
        "registry_key" if path.to_ascii_lowercase().contains(r"\currentversion\uninstall\") => {
            "Its entry in Windows' list of apps".into()
        }
        "registry_key" => "Its settings in Windows".into(),
        "registry_value" => format!("Starts with Windows: {}", label.unwrap_or(last)),
        "service" => format!("Background service: {}", label.unwrap_or(last)),
        "scheduled_task" => format!("Scheduled task: {last}"),
        _ if path.to_ascii_lowercase().contains(r"\appdata\")
            || path.to_ascii_lowercase().contains(r"\programdata\") =>
        {
            format!("Its saved data: {last}")
        }
        _ => format!("Program folder: {last}"),
    }
}

/// The apps a sentence can name, "Slack.exe and Update.exe".
fn names(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, ..] => format!("{first}, {second} and others"),
    }
}

#[derive(Debug, PartialEq)]
pub struct NextStep {
    /// Why it is still there, and what helps.
    pub why: String,
    pub button: &'static str,
    pub close_running: bool,
}

/// The one thing that gets a program's waiting leftovers moving again.
pub fn next_step(waiting: &WaitingLeftovers) -> NextStep {
    let has = |reason: Reason| waiting.items.iter().any(|item| item.reason == reason);
    let count = waiting.items.len();
    let step = |why: String, button| NextStep { why, button, close_running: false };
    if !waiting.running.is_empty() {
        return NextStep {
            why: format!("{} is still running from its folder. Save your work in it first.", names(&waiting.running)),
            button: "Close and remove",
            close_running: true,
        };
    }
    if has(Reason::NeedsPermission) {
        return step(
            format!("Windows needs your permission to remove {}.", pronoun(count)),
            "Allow and remove",
        );
    }
    if has(Reason::InUse) {
        let mut users: Vec<String> =
            waiting.items.iter().flat_map(|item| item.in_use_by.iter().cloned()).collect();
        users.sort();
        users.dedup();
        return step(
            if users.is_empty() {
                "Another app is using it. Restart your PC, then try again.".into()
            } else {
                format!("{} is using it. Close that first, then try again.", names(&users))
            },
            "Try again",
        );
    }
    let why = if has(Reason::NoRoom) {
        "There isn't enough room to keep a copy. Delete something in Recently removed for good, then try again."
    } else if has(Reason::Refused) {
        "Windows refused, even with permission. Security software may be protecting it. Restart your PC, then try again."
    } else {
        "Something went wrong the last time."
    };
    step(why.into(), "Try again")
}

#[derive(Debug, PartialEq)]
pub struct ResultCopy {
    pub done: bool,
    pub title: String,
    pub body: String,
}

/// What a removal came to. Also for the Apps screen, after an uninstall.
pub fn result_copy(outcome: &CleanupOutcome) -> ResultCopy {
    let removed = outcome.count(ItemState::Removed);
    let waiting = outcome.count(ItemState::Waiting);
    let kept = outcome.count(ItemState::Kept);
    let bytes = outcome.bytes_removed();
    let mut body = Vec::new();
    if removed > 0 || bytes > 0 {
        body.push("What Cyron removed is in Recently removed, so you can put it back.".to_string());
    }
    if waiting > 0 {
        body.push(format!(
            "{} couldn't go yet. The Leftovers screen says why and what helps.",
            things(waiting)
        ));
    }
    if kept > 0 {
        body.push(format!(
            "Cyron left {} alone because Windows or another app needs {}, or {} changed since the check.",
            things(kept),
            pronoun(kept),
            if kept == 1 { "it" } else { "they" },
        ));
    }
    ResultCopy {
        done: waiting + kept == 0,
        title: if bytes > 0 {
            format!("Removed {}", format::bytes(bytes))
        } else if removed > 0 {
            format!("Removed {}", things(removed))
        } else {
            "Nothing was removed".into()
        },
        body: body.join(" "),
    }
}

/// "120 MB", or "3 things" when there is no size to show.
pub fn summary(count: usize, bytes: u64) -> String {
    if bytes > 0 { format::bytes(bytes) } else { things(count) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cyron_core::leftover_cleanup::{ChosenItem, ItemOutcome};
    use cyron_core::leftover_waiting::WaitingItem;

    fn waiting(reasons: &[Reason]) -> WaitingLeftovers {
        WaitingLeftovers {
            program: Default::default(),
            since: 0,
            items: reasons
                .iter()
                .map(|reason| WaitingItem {
                    item: ChosenItem { id: String::new(), kind: "directory".into(), path: String::new(), seen: None },
                    reason: *reason,
                    in_use_by: Vec::new(),
                    detail: None,
                    bytes: 0,
                })
                .collect(),
            without_uninstaller: false,
            running: Vec::new(),
        }
    }

    #[test]
    fn each_block_gets_the_step_that_helps() {
        assert_eq!(next_step(&waiting(&[Reason::Refused, Reason::NeedsPermission])).button, "Allow and remove");
        let mut open = waiting(&[Reason::InUse]);
        assert!(next_step(&open).why.contains("Restart"));
        open.items[0].in_use_by = vec!["Word".into()];
        assert!(next_step(&open).why.starts_with("Word is using it"));
        assert!(!next_step(&open).close_running);
        // Only a program from the leftover folder itself may be closed.
        open.running = vec!["acme.exe".into()];
        assert!(next_step(&open).close_running);
        assert!(next_step(&waiting(&[Reason::NoRoom])).why.contains("Recently removed"));
    }

    #[test]
    fn a_result_never_claims_more_than_happened() {
        let item = ChosenItem { id: "0".into(), kind: "directory".into(), path: "x".into(), seen: None };
        let blocked = ItemOutcome::blocked(&item, Reason::InUse, "");
        let kept = ItemOutcome::blocked(&item, Reason::Protected, "");
        let mut gone = blocked.clone();
        gone.state = ItemState::Removed;
        gone.bytes_removed = 2048;
        let copy = |items: Vec<ItemOutcome>| result_copy(&CleanupOutcome { items, ..Default::default() });
        assert!(copy(vec![gone.clone()]).done);
        assert_eq!(copy(vec![blocked.clone()]).title, "Nothing was removed");
        let mixed = copy(vec![gone, blocked, kept]);
        assert!(!mixed.done && mixed.title.starts_with("Removed "));
        assert!(mixed.body.contains("1 thing couldn't go yet") && mixed.body.contains("left 1 thing alone"));
    }

    #[test]
    fn titles_are_what_people_would_call_it() {
        assert_eq!(item_title("directory", r"C:\Program Files\Acme", None), "Program folder: Acme");
        assert_eq!(item_title("directory", r"C:\Users\a\AppData\Local\Acme", None), "Its saved data: Acme");
        assert_eq!(item_title("registry_value", r"HKCU\Run|acme", None), "Starts with Windows: acme");
        assert_eq!(
            item_title("registry_key", r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Acme", None),
            "Its entry in Windows' list of apps"
        );
    }
}
