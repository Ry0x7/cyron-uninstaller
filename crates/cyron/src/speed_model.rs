//! The rules behind the Speed screen: what each live reading is called, what
//! a short capture shows, and plain words for the backend's evidence.

use std::collections::HashMap;

use cyron_core::perf::{Recommendation, StartupEvidence};
use cyron_core::perf_live::{LivePerformance, LiveProcess};

use crate::format;

/// One sample a second, so a minute on screen.
pub const HISTORY: usize = 60;

#[derive(Default)]
pub struct History(HashMap<String, Vec<f64>>);

impl History {
    fn push(&mut self, key: String, value: f64) {
        let series = self.0.entry(key).or_default();
        series.push(if value.is_finite() { value } else { 0.0 });
        if series.len() > HISTORY {
            series.remove(0);
        }
    }

    pub fn get(&self, key: &str) -> &[f64] {
        self.0.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn record(&mut self, live: &LivePerformance) {
        self.push("cpu.kernel".into(), live.cpu.kernel_percent);
        for (index, value) in live.cpu.per_core_percent.iter().enumerate() {
            self.push(format!("core.{index}"), *value);
        }
        for resource in resources(live) {
            self.push(resource.id, resource.value);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Processor,
    Memory,
    Disk(usize),
    Network(usize),
    Graphics(usize),
}

/// One thing the live page can chart. The number indexes the sample's list.
pub struct Resource {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub reading: String,
    pub value: f64,
    /// 100 for percentages. `None` scales to the highest value on screen.
    pub max: Option<f64>,
}

pub fn resources(live: &LivePerformance) -> Vec<Resource> {
    let percent = |id: String, kind, title: String, value: f64| Resource {
        id,
        kind,
        title,
        reading: format::percent(value),
        value,
        max: Some(100.0),
    };
    let mut all = vec![
        percent("cpu".into(), Kind::Processor, "Processor".into(), live.cpu.utilization_percent),
        percent("memory".into(), Kind::Memory, "Memory".into(), live.memory.used_percent),
    ];
    for (index, disk) in live.disks.iter().enumerate() {
        let title = if disk.volumes.is_empty() {
            format!("Disk {}", disk.index)
        } else {
            format!("Disk {}", disk.volumes.join(" "))
        };
        all.push(percent(format!("disk.{}", disk.index), Kind::Disk(index), title, disk.active_percent));
    }
    for (index, network) in live.networks.iter().enumerate() {
        let bits = (network.received_bytes_per_sec + network.sent_bytes_per_sec) * 8.0;
        all.push(Resource {
            id: format!("net.{}", network.name),
            kind: Kind::Network(index),
            title: match network.kind.as_str() {
                "wifi" => "Wi-Fi",
                "ethernet" => "Ethernet",
                _ => "Network",
            }
            .into(),
            reading: format::bits_rate(bits),
            value: bits,
            max: None,
        });
    }
    for (index, gpu) in live.gpus.iter().enumerate() {
        let title = if live.gpus.len() > 1 { format!("Graphics {}", index + 1) } else { "Graphics".into() };
        all.push(percent(format!("gpu.{}", gpu.luid), Kind::Graphics(index), title, gpu.utilization_percent));
    }
    all
}

/// Rounds up to 1, 2 or 5 × 10ⁿ, so the top of an unscaled chart holds still.
pub fn chart_top(values: &[f64]) -> f64 {
    let peak = values.iter().copied().fold(1.0, f64::max);
    let magnitude = 10f64.powf(peak.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|top| *top >= peak)
        .unwrap_or(peak)
}

/* ---------------------------------------------------------------- running */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Apps,
    Background,
    Windows,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Apps, Self::Background, Self::Windows];

    pub fn label(self) -> &'static str {
        match self {
            Self::Apps => "Apps",
            Self::Background => "In the background",
            Self::Windows => "Windows",
        }
    }

    pub fn of(process: &LiveProcess) -> Self {
        if process.is_critical {
            Self::Windows
        } else if process.has_window {
            Self::Apps
        } else {
            Self::Background
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Processor,
    Memory,
    Disk,
    Name,
}

impl Order {
    pub const ALL: [Self; 4] = [Self::Processor, Self::Memory, Self::Disk, Self::Name];

    pub fn label(self) -> &'static str {
        match self {
            Self::Processor => "Processor",
            Self::Memory => "Memory",
            Self::Disk => "Disk",
            Self::Name => "Name",
        }
    }
}

pub fn running(all: &[LiveProcess], group: Group, order: Order, query: &str) -> Vec<LiveProcess> {
    let query = query.trim().to_lowercase();
    let mut shown: Vec<LiveProcess> = all
        .iter()
        .filter(|one| Group::of(one) == group)
        .filter(|one| {
            query.is_empty()
                || one.name.to_lowercase().contains(&query)
                || one.pid.to_string() == query
                || one.path.as_deref().is_some_and(|path| path.to_lowercase().contains(&query))
        })
        .cloned()
        .collect();
    shown.sort_by(|a, b| {
        match order {
            Order::Processor => b.cpu_percent.total_cmp(&a.cpu_percent),
            Order::Memory => b.working_set_bytes.cmp(&a.working_set_bytes),
            Order::Disk => b.io_bytes_per_sec.total_cmp(&a.io_bytes_per_sec),
            Order::Name => std::cmp::Ordering::Equal,
        }
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.pid.cmp(&b.pid))
    });
    shown
}

/* ---------------------------------------------------------------- startup */

/// On first, slowest first: the ones worth switching off are at the top.
pub fn sort_startup(items: &mut [StartupEvidence]) {
    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| b.boot_impact_ms.cmp(&a.boot_impact_ms))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/* ----------------------------------------------------------------- advice */

/// Plain words for a finding. The measured evidence stays under Show details.
pub fn advice(one: &Recommendation) -> (String, String) {
    let id = one.id.as_str();
    let fixed = |title: &str, body: &str| (title.to_string(), body.to_string());
    if let Some(name) = one.title.strip_suffix(" is using most of the measured CPU") {
        (
            format!("{name} is using most of your processor"),
            "Close it if you don't need it. Save your work in it first.".into(),
        )
    } else if id == "kernel-driver-activity" {
        fixed(
            "Windows or a driver is keeping this PC busy",
            "This often starts after an update. Windows' reliability history shows what changed and when.",
        )
    } else if id == "cpu-many-processes" {
        fixed(
            "Several apps are keeping your processor busy",
            "No single app stands out. Closing the ones you aren't using helps.",
        )
    } else if id == "memory-pressure" {
        fixed("Memory is nearly full", "Closing apps you aren't using helps the most.")
    } else if id == "disk-io-pressure" {
        fixed(
            "Your disk is very busy",
            "Something is reading or saving a lot. It often passes when a download or update finishes.",
        )
    } else if id.starts_with("disk-space-") {
        (one.title.clone(), "Windows needs free space to work well. Free up space shows what is safe to remove.".into())
    } else if id.starts_with("startup-") {
        (
            one.title.replace(" added ", " slowed the last start by ").replace(" to the last boot measurement", ""),
            "Switch it off and it no longer opens with Windows. You can still open it yourself.".into(),
        )
    } else {
        (one.title.clone(), one.summary.clone())
    }
}

/* --------------------------------------------------------------- symptoms */

/// What someone notices, where to look, and which advice answers it.
pub struct Symptom {
    pub label: &'static str,
    pub tip: &'static str,
    /// Empty means every kind of advice.
    categories: &'static [&'static str],
}

pub const SYMPTOMS: [Symptom; 6] = [
    Symptom {
        label: "Everything",
        tip: "If it slows down later, come back while it's happening.",
        categories: &[],
    },
    Symptom {
        label: "Starting up",
        tip: "Fewer apps opening with Windows means a faster start. Startup apps lets you switch them off.",
        categories: &["startup"],
    },
    Symptom {
        label: "One app",
        tip: "Use the app until it lags, then open Running apps to see what is busy.",
        categories: &["cpu", "disk"],
    },
    Symptom {
        label: "Short freezes",
        tip: "Press Watch now while it happens. Cyron says if an app, or Windows and its drivers, caused it.",
        categories: &["system", "cpu", "memory"],
    },
    Symptom {
        label: "A full disk",
        tip: "Windows needs free space for updates and temporary files.",
        categories: &["storage", "disk"],
    },
    Symptom {
        label: "A loud fan",
        tip: "A fan speeds up when the processor stays busy. Right now shows how busy it is.",
        categories: &["cpu"],
    },
];

impl Symptom {
    pub fn answers(&self, one: &Recommendation) -> bool {
        self.categories.is_empty() || self.categories.contains(&one.category.as_str())
    }
}

/* ---------------------------------------------------------------- capture */

#[derive(Clone, Debug)]
pub struct Reading {
    pub cpu: f64,
    pub kernel: f64,
    pub disk: Option<f64>,
    /// The busiest app at that moment and its share.
    pub top: Option<(String, f64)>,
}

/// What a short capture shows. It never names a driver: these counters can't
/// say which one was busy.
pub fn capture_result(readings: &[Reading]) -> Option<(String, String)> {
    let peak = readings.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu))?;
    let kernel = readings.iter().max_by(|a, b| a.kernel.total_cmp(&b.kernel))?;
    let disk = readings.iter().filter_map(|one| one.disk).fold(0.0, f64::max);
    let at_peak = format!("The processor reached {}.", format::percent(peak.cpu));
    let words = |title: &str, body: String| Some((title.to_string(), body));
    if peak.cpu < 20.0 && disk < 30.0 {
        words(
            "Nothing slowed down while Cyron watched",
            "The processor and disk stayed quiet. Try again while the slowdown is happening.".into(),
        )
    } else if kernel.kernel >= 20.0 && kernel.kernel >= kernel.cpu * 0.6 {
        words(
            "Windows or a driver caused it",
            format!("{at_peak} Most of that was Windows or a driver, not an app. Check for a recent update."),
        )
    } else if let Some((name, share)) = peak.top.as_ref().filter(|(_, share)| *share >= 15.0) {
        Some((
            format!("{name} caused most of it"),
            format!("{at_peak} {name} used {} of it.", format::percent(*share)),
        ))
    } else if disk >= 70.0 {
        words(
            "Your disk was the busiest part",
            format!("The disk reached {}. An app was probably reading or saving a lot.", format::percent(disk)),
        )
    } else {
        words(
            "No single cause stood out",
            format!("{at_peak} It was spread over several apps. Try again if it keeps happening."),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_advice_answers_a_symptom() {
        for category in ["startup", "cpu", "disk", "memory", "storage", "system"] {
            let answers = |one: &&Symptom| one.categories.is_empty() || one.categories.contains(&category);
            // The first shows everything; one of the others has to fit too.
            assert!(SYMPTOMS.iter().filter(answers).count() > 1, "{category}");
        }
    }

    fn process(name: &str, pid: u32, cpu: f64, window: bool, critical: bool) -> LiveProcess {
        LiveProcess {
            pid,
            name: name.into(),
            path: Some(format!(r"C:\Apps\{name}")),
            cpu_percent: cpu,
            working_set_bytes: u64::from(pid),
            private_bytes: 0,
            io_bytes_per_sec: 0.0,
            has_window: window,
            is_critical: critical,
            is_cyron: false,
        }
    }

    fn reading(cpu: f64, kernel: f64, disk: f64, top: f64) -> Reading {
        Reading { cpu, kernel, disk: Some(disk), top: Some(("Notes".into(), top)) }
    }

    #[test]
    fn running_groups_filters_and_sorts() {
        let all = [
            process("b.exe", 10, 1.0, true, false),
            process("a.exe", 30, 5.0, true, false),
            process("csrss.exe", 4, 9.0, true, true),
            process("sync.exe", 20, 3.0, false, false),
        ];
        let names = |group, order, query: &str| {
            running(&all, group, order, query).into_iter().map(|one| one.name).collect::<Vec<_>>()
        };
        assert_eq!(names(Group::Apps, Order::Processor, ""), ["a.exe", "b.exe"]);
        assert_eq!(names(Group::Windows, Order::Name, ""), ["csrss.exe"]);
        assert_eq!(names(Group::Background, Order::Memory, "SYNC"), ["sync.exe"]);
        assert_eq!(names(Group::Apps, Order::Name, "10"), ["b.exe"]);
    }

    #[test]
    fn history_keeps_one_minute() {
        let mut history = History::default();
        for value in 0..70 {
            history.push("cpu".into(), f64::from(value));
        }
        history.push("cpu".into(), f64::NAN);
        assert_eq!(history.get("cpu").len(), HISTORY);
        assert_eq!(history.get("cpu").last(), Some(&0.0));
        assert!(history.get("missing").is_empty());
    }

    #[test]
    fn chart_top_rounds_up() {
        assert_eq!(chart_top(&[]), 1.0);
        assert_eq!(chart_top(&[130.0, 180.0]), 200.0);
        assert_eq!(chart_top(&[1000.0]), 1000.0);
        assert_eq!(chart_top(&[6100.0]), 10000.0);
    }

    #[test]
    fn a_capture_names_only_what_it_measured() {
        let title = |readings: &[Reading]| capture_result(readings).unwrap().0;
        assert!(capture_result(&[]).is_none());
        assert_eq!(title(&[reading(5.0, 2.0, 3.0, 1.0)]), "Nothing slowed down while Cyron watched");
        assert_eq!(title(&[reading(60.0, 45.0, 3.0, 5.0)]), "Windows or a driver caused it");
        assert_eq!(title(&[reading(60.0, 5.0, 3.0, 40.0)]), "Notes caused most of it");
        assert_eq!(title(&[reading(25.0, 5.0, 95.0, 2.0)]), "Your disk was the busiest part");
        assert_eq!(title(&[reading(40.0, 5.0, 10.0, 2.0)]), "No single cause stood out");
    }
}
