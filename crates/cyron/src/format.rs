//! Human-readable numbers, sizes and dates. Ported from the former
//! `src/lib/format.ts` so figures read the same as in earlier releases.

const BYTE_UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// Binary units with at most three significant figures: `1.4 GB`, `512 MB`.
pub fn bytes(value: u64) -> String {
    bytes_f(value as f64)
}

pub fn bytes_f(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0 B".into();
    }
    let mut scaled = value;
    let mut unit = 0;
    while scaled >= 1024.0 && unit < BYTE_UNITS.len() - 1 {
        scaled /= 1024.0;
        unit += 1;
    }
    let digits = if unit == 0 {
        0
    } else if scaled >= 100.0 {
        0
    } else if scaled >= 10.0 {
        1
    } else {
        2
    };
    let mut fixed = format!("{scaled:.digits$}");
    if fixed.contains('.') {
        fixed = fixed.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    format!("{fixed} {}", BYTE_UNITS[unit])
}

pub fn rate(bytes_per_sec: f64) -> String {
    format!("{}/s", bytes_f(bytes_per_sec))
}

/// Network links are quoted in bits.
pub fn bits_rate(bits_per_sec: f64) -> String {
    if !bits_per_sec.is_finite() || bits_per_sec <= 0.0 {
        return "0 bps".into();
    }
    let units = ["bps", "Kbps", "Mbps", "Gbps", "Tbps"];
    let mut value = bits_per_sec;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let digits = if value >= 100.0 || unit == 0 { 0 } else { 1 };
    format!("{value:.digits$} {}", units[unit])
}

/// A processor clock: `3.4 GHz`.
pub fn clock(mhz: f64) -> String {
    if mhz >= 1_000.0 {
        format!("{:.2} GHz", mhz / 1_000.0)
    } else {
        format!("{mhz:.0} MHz")
    }
}

/// Thousands separators: `12,480`.
pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// `1 file`, `12,480 files`.
pub fn files(value: u64) -> String {
    format!("{} {}", count(value), if value == 1 { "file" } else { "files" })
}

/// A 0–100 percentage, one decimal under 10%.
pub fn percent(value: f64) -> String {
    if !value.is_finite() {
        return "0%".into();
    }
    let clamped = value.clamp(0.0, 100.0);
    if clamped >= 10.0 {
        format!("{}%", clamped.round() as u64)
    } else {
        // Round half away from zero, as the former frontend's toFixed did;
        // `{:.1}` rounds 4.25 down to 4.2.
        format!("{:.1}%", (clamped * 10.0).round() / 10.0)
    }
}

pub fn duration_secs(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// `1 day`, `29 days`, never less than a day.
pub fn days_left(seconds: u64) -> String {
    let days = seconds.div_ceil(86_400);
    format!("{days} {}", if days == 1 { "day" } else { "days" })
}

pub fn duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{ms}ms");
    }
    let seconds = ms as f64 / 1_000.0;
    if seconds < 60.0 {
        return if seconds >= 10.0 {
            format!("{seconds:.0}s")
        } else {
            format!("{seconds:.1}s")
        };
    }
    duration_secs(ms / 1_000)
}

/// Registry install dates are calendar dates (`yyyyMMdd`); show them as
/// `2026-03-14` without pretending to know a time zone.
pub fn install_date(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 8 {
        return None;
    }
    let (year, rest) = digits.split_at(4);
    let (month, day) = rest.split_at(2);
    let month_number: u32 = month.parse().ok()?;
    let day_number: u32 = day.parse().ok()?;
    if !(1..=12).contains(&month_number) || !(1..=31).contains(&day_number) {
        return None;
    }
    Some(format!("{year}-{month}-{day}"))
}

/// Unix seconds as a relative phrase for recent events, else a UTC date.
pub fn relative_time(unix_secs: u64, now_secs: u64) -> String {
    if unix_secs == 0 {
        return "—".into();
    }
    let delta = now_secs.saturating_sub(unix_secs);
    match delta {
        0..=59 => "just now".into(),
        60..=3_599 => format!("{} min ago", delta / 60),
        3_600..=86_399 => format!("{} h ago", delta / 3_600),
        86_400..=172_799 => "1 day ago".into(),
        172_800..=604_799 => format!("{} days ago", delta / 86_400),
        _ => utc_date(unix_secs),
    }
}

pub fn utc_date(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant's days-to-civil algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Names a scan, so its progress and result can be told from an older one's.
pub fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_match_the_former_frontend() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(1024), "1 KB");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(10 * 1024 * 1024 + 300 * 1024), "10.3 MB");
        assert_eq!(bytes(150 * 1024 * 1024 * 1024), "150 GB");
    }

    #[test]
    fn counts_and_percentages() {
        assert_eq!(count(0), "0");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(percent(4.25), "4.3%");
        assert_eq!(percent(55.6), "56%");
        assert_eq!(percent(140.0), "100%");
    }

    #[test]
    fn registry_dates_stay_calendar_dates() {
        assert_eq!(install_date(Some("20260314")).as_deref(), Some("2026-03-14"));
        assert_eq!(install_date(Some("2026-03-14")).as_deref(), Some("2026-03-14"));
        assert_eq!(install_date(Some("20261340")), None);
        assert_eq!(install_date(None), None);
    }

    #[test]
    fn utc_dates_and_relative_phrases() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(1_780_000_000), "2026-05-28");
        assert_eq!(relative_time(1_000, 1_030), "just now");
        assert_eq!(relative_time(1_000, 1_000 + 90_000), "1 day ago");
        assert_eq!(relative_time(1_000, 1_000 + 7_200), "2 h ago");
    }
}
