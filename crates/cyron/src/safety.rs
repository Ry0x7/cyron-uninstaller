//! Plain-language safety labels for the redesign.
//!
//! The backend keeps its risk words (safe, caution, protected). People see
//! three labels instead, and the label alone decides whether a row starts
//! ticked and whether it can be ticked at all. This module has no GPUI
//! dependency so its rules can be unit-tested on any host.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SafetyLevel {
    /// Rebuilds by itself. Ticked by default.
    SafeToRemove,
    /// May sign you out or need a re-download. Never ticked by default.
    CheckFirst,
    /// Models, chats, settings. Shown greyed, never selectable.
    KeptSafe,
}

impl SafetyLevel {
    /// Maps a backend risk word. Anything unknown is treated as kept safe,
    /// so a new or misspelled risk can never become selectable by accident.
    pub fn from_risk(risk: &str) -> Self {
        match risk.trim().to_ascii_lowercase().as_str() {
            "safe" => Self::SafeToRemove,
            "caution" | "review" => Self::CheckFirst,
            _ => Self::KeptSafe,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SafeToRemove => "Safe to remove",
            Self::CheckFirst => "Check first",
            Self::KeptSafe => "Kept safe",
        }
    }

    /// One line that says what the label means, for tooltips and sheets.
    pub fn hint(self) -> &'static str {
        match self {
            Self::SafeToRemove => "Rebuilds by itself the next time it's needed.",
            Self::CheckFirst => "May sign you out or need a download again.",
            Self::KeptSafe => "Your models, chats and settings. Cyron never removes these.",
        }
    }

    pub fn ticked_by_default(self) -> bool {
        self == Self::SafeToRemove
    }

    pub fn selectable(self) -> bool {
        self != Self::KeptSafe
    }
}

/// The one reassurance line every Review sheet ends with.
pub const REVIEW_REASSURANCE: &str = "Files go to Recently removed. You can put them back.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_backend_risk_words() {
        assert_eq!(SafetyLevel::from_risk("safe"), SafetyLevel::SafeToRemove);
        assert_eq!(SafetyLevel::from_risk("Caution"), SafetyLevel::CheckFirst);
        assert_eq!(SafetyLevel::from_risk("review"), SafetyLevel::CheckFirst);
        assert_eq!(SafetyLevel::from_risk("protected"), SafetyLevel::KeptSafe);
    }

    #[test]
    fn unknown_risk_is_never_selectable() {
        for word in ["", "unknown", "dangerous", "safe-ish"] {
            let level = SafetyLevel::from_risk(word);
            assert_eq!(level, SafetyLevel::KeptSafe, "{word}");
            assert!(!level.selectable());
            assert!(!level.ticked_by_default());
        }
    }

    #[test]
    fn only_safe_rows_start_ticked() {
        assert!(SafetyLevel::SafeToRemove.ticked_by_default());
        assert!(!SafetyLevel::CheckFirst.ticked_by_default());
        assert!(SafetyLevel::CheckFirst.selectable());
        assert!(!SafetyLevel::KeptSafe.selectable());
    }

    #[test]
    fn labels_use_plain_words() {
        for level in [
            SafetyLevel::SafeToRemove,
            SafetyLevel::CheckFirst,
            SafetyLevel::KeptSafe,
        ] {
            let text = format!("{} {}", level.label(), level.hint()).to_lowercase();
            for jargon in ["quarantine", "regenerable", "registry", "cache"] {
                assert!(!text.contains(jargon), "{jargon} in {text}");
            }
        }
    }
}
