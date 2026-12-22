//! What Scan my PC adds up, kept free of GPUI and cyron-core so the sums can
//! be unit-tested on any machine with `rustc --test`.
//!
//! The Overview turns backend results into these small facts, then asks this
//! module for the three card figures. The rules match the screens the cards
//! open, so a card and its screen never disagree:
//! - Free up space: caches marked safe whose tool is still installed, plus
//!   project folders marked safe (they rebuild on the next build).
//! - Leftovers: caches whose tool Cyron can no longer find, unless protected,
//!   plus startup and uninstall entries that point at nothing.
//! - Speed: programs that start with Windows and that Cyron may switch off.

/// One cache folder from the cache inventory.
#[derive(Clone, Copy, Debug)]
pub struct CacheFacts<'a> {
    pub size: u64,
    /// safe, caution or protected.
    pub risk: &'a str,
    /// detected, not-detected or unknown.
    pub install_state: &'a str,
}

impl CacheFacts<'_> {
    /// Only `not-detected` counts as left behind; `unknown` stays with its
    /// tool, and protected data is never counted as a leftover.
    pub fn is_left_behind(&self) -> bool {
        self.install_state == "not-detected" && self.risk != "protected"
    }
}

/// One rebuildable folder inside a coding project.
#[derive(Clone, Copy, Debug)]
pub struct ArtifactFacts<'a> {
    pub size: u64,
    pub risk: &'a str,
}

/// One program set to start with Windows.
#[derive(Clone, Copy, Debug)]
pub struct StartupFacts {
    pub enabled: bool,
    pub is_protected: bool,
    pub can_toggle: bool,
}

/// Bytes that Free up space would tick by default.
pub fn free_space_bytes(caches: &[CacheFacts], artifacts: &[ArtifactFacts]) -> u64 {
    let caches: u64 = caches
        .iter()
        .filter(|cache| cache.risk == "safe" && !cache.is_left_behind())
        .map(|cache| cache.size)
        .sum();
    let artifacts: u64 = artifacts
        .iter()
        .filter(|artifact| artifact.risk == "safe")
        .map(|artifact| artifact.size)
        .sum();
    caches.saturating_add(artifacts)
}

/// Bytes in caches whose program is gone.
pub fn leftover_bytes(caches: &[CacheFacts]) -> u64 {
    caches
        .iter()
        .filter(|cache| cache.is_left_behind())
        .map(|cache| cache.size)
        .sum()
}

/// Programs that start with Windows and could be switched off.
pub fn startup_switchable(items: &[StartupFacts]) -> usize {
    items
        .iter()
        .filter(|item| item.enabled && !item.is_protected && item.can_toggle)
        .count()
}

/// Programs that start with Windows at all.
pub fn startup_enabled(items: &[StartupFacts]) -> usize {
    items.iter().filter(|item| item.enabled).count()
}

/// A drive is low when less than a tenth of it is free.
pub fn is_low_disk(total: u64, free: u64) -> bool {
    total > 0 && (free as f64) < (total as f64) * 0.10
}

/// What the line under the ring says once a scan has finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Headline {
    /// "We found X you can safely remove."
    Found(u64),
    /// "Your PC looks tidy."
    Tidy,
    /// Some parts failed and the rest found nothing.
    Incomplete,
}

/// Only the Free up space figure goes in the headline: it is the one number
/// that is safe to remove without reading anything first.
pub fn headline(free_space: Option<u64>, any_failed: bool) -> Headline {
    match free_space {
        Some(bytes) if bytes > 0 => Headline::Found(bytes),
        _ if any_failed => Headline::Incomplete,
        _ => Headline::Tidy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(size: u64, risk: &'static str, install_state: &'static str) -> CacheFacts<'static> {
        CacheFacts { size, risk, install_state }
    }

    #[test]
    fn free_space_counts_safe_installed_caches_and_safe_artifacts() {
        let caches = [
            cache(100, "safe", "detected"),
            cache(50, "safe", "unknown"),
            cache(70, "caution", "detected"),
            cache(900, "protected", "detected"),
            cache(30, "safe", "not-detected"),
        ];
        let artifacts = [
            ArtifactFacts { size: 10, risk: "safe" },
            ArtifactFacts { size: 999, risk: "caution" },
        ];
        assert_eq!(free_space_bytes(&caches, &artifacts), 160);
    }

    #[test]
    fn leftovers_never_count_protected_or_unknown() {
        let caches = [
            cache(30, "safe", "not-detected"),
            cache(40, "caution", "not-detected"),
            cache(500, "protected", "not-detected"),
            cache(60, "safe", "unknown"),
        ];
        assert_eq!(leftover_bytes(&caches), 70);
    }

    #[test]
    fn a_cache_is_counted_on_one_card_only() {
        let caches = [
            cache(30, "safe", "not-detected"),
            cache(100, "safe", "detected"),
        ];
        let total = free_space_bytes(&caches, &[]) + leftover_bytes(&caches);
        assert_eq!(total, 130);
    }

    #[test]
    fn startup_counts() {
        let items = [
            StartupFacts { enabled: true, is_protected: false, can_toggle: true },
            StartupFacts { enabled: true, is_protected: true, can_toggle: true },
            StartupFacts { enabled: true, is_protected: false, can_toggle: false },
            StartupFacts { enabled: false, is_protected: false, can_toggle: true },
        ];
        assert_eq!(startup_switchable(&items), 1);
        assert_eq!(startup_enabled(&items), 3);
    }

    #[test]
    fn low_disk_is_under_ten_percent() {
        assert!(is_low_disk(1000, 99));
        assert!(!is_low_disk(1000, 100));
        assert!(!is_low_disk(0, 0));
    }

    #[test]
    fn headline_states() {
        assert_eq!(headline(Some(5), false), Headline::Found(5));
        assert_eq!(headline(Some(5), true), Headline::Found(5));
        assert_eq!(headline(Some(0), false), Headline::Tidy);
        assert_eq!(headline(None, false), Headline::Tidy);
        assert_eq!(headline(Some(0), true), Headline::Incomplete);
        assert_eq!(headline(None, true), Headline::Incomplete);
    }
}
