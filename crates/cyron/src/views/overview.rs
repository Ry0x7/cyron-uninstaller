//! Overview: a ring around Scan my PC, three result cards and free space.
//!
//! Scan my PC runs the existing read-only scans side by side and only adds up
//! what they report: the cache inventory, coding projects, programs that are
//! gone with their broken entries, and what starts with Windows. Nothing here
//! changes the PC. Each card fails on its own, so one part that can't be
//! checked never hides the others, and the result stays until Cyron closes.

use cyron_core::commands;
use cyron_core::explorer::StartupRoute;
use cyron_core::system::SystemSpecs;
use cyron_core::volumes::VolumeInfo;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, Context, Entity, FontWeight,
    IntoElement, ParentElement, Render, SharedString, Styled, Window,
};

use crate::components::{self, CardState};
use crate::format;
use crate::runtime::{self, core};
use crate::scan_summary::{self, ArtifactFacts, CacheFacts, Headline, StartupFacts};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

/// The four read-only scans behind the three cards.
/// The scan ring and the round button inside it, leaving a thin gap.
const RING: f32 = 188.;
const RING_BUTTON: f32 = 160.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Caches,
    Projects,
    Gone,
    Startup,
}

impl Part {
    const ALL: [Part; 4] = [Part::Caches, Part::Projects, Part::Gone, Part::Startup];

    fn step(self) -> &'static str {
        match self {
            Part::Caches => "Looking at app and browser caches…",
            Part::Projects => "Looking at coding projects…",
            Part::Gone => "Looking for what removed programs left behind…",
            Part::Startup => "Checking what starts with Windows…",
        }
    }
}

/// Where one part stands. `Waiting` means not asked yet, or stopped.
enum Slot<T> {
    Waiting,
    Running,
    Done(T),
    Failed(String),
}

impl<T> Slot<T> {
    fn is_running(&self) -> bool {
        matches!(self, Slot::Running)
    }
    fn is_waiting(&self) -> bool {
        matches!(self, Slot::Waiting)
    }
    fn failed(&self) -> Option<&str> {
        match self {
            Slot::Failed(reason) => Some(reason),
            _ => None,
        }
    }
    fn done(&self) -> Option<&T> {
        match self {
            Slot::Done(value) => Some(value),
            _ => None,
        }
    }
    fn settled(&self) -> bool {
        matches!(self, Slot::Done(_) | Slot::Failed(_))
    }
}

struct OwnedCache {
    size: u64,
    risk: String,
    install_state: String,
}

struct GoneFacts {
    removed_programs: Option<usize>,
    broken_entries: usize,
}

pub struct OverviewView {
    /// Bumped by every start and by Stop, so late results are dropped.
    generation: u64,
    caches: Slot<Vec<OwnedCache>>,
    projects: Slot<Vec<(u64, String)>>,
    gone: Slot<GoneFacts>,
    startup: Slot<Vec<StartupFacts>>,
    /// How many parts the current run asked for, for the ring.
    run_size: usize,
    volumes: Vec<VolumeInfo>,
    details_open: bool,
    specs: Option<Result<SystemSpecs, String>>,
    notice: Option<SharedString>,
}

impl OverviewView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            generation: 0,
            caches: Slot::Waiting,
            projects: Slot::Waiting,
            gone: Slot::Waiting,
            startup: Slot::Waiting,
            run_size: 0,
            volumes: Vec::new(),
            details_open: false,
            specs: None,
            notice: None,
        };
        view.load_volumes(cx);
        view
    }

    /// A second launch asked for a view this build doesn't have.
    pub fn show_route_notice(&mut self, route: &StartupRoute, cx: &mut Context<Self>) {
        self.notice = Some(
            format!(
                "Cyron doesn't have a screen called \u{201c}{}\u{201d}, so it opened the Overview.",
                route.view
            )
            .into(),
        );
        cx.notify();
    }

    fn load_volumes(&mut self, cx: &mut Context<Self>) {
        runtime::run(
            cx,
            async { commands::list_volumes() },
            |view, volumes, _| view.volumes = volumes,
        );
    }

    fn scanning(&self) -> bool {
        self.caches.is_running()
            || self.projects.is_running()
            || self.gone.is_running()
            || self.startup.is_running()
    }

    fn has_results(&self) -> bool {
        self.caches.settled()
            || self.projects.settled()
            || self.gone.settled()
            || self.startup.settled()
    }

    fn slot_running(&self, part: Part) -> bool {
        match part {
            Part::Caches => self.caches.is_running(),
            Part::Projects => self.projects.is_running(),
            Part::Gone => self.gone.is_running(),
            Part::Startup => self.startup.is_running(),
        }
    }

    fn start(&mut self, parts: &[Part], cx: &mut Context<Self>) {
        self.generation += 1;
        self.notice = None;
        let generation = self.generation;
        let core = core(cx);
        self.run_size = parts.len();
        for part in parts {
            match part {
                Part::Caches => {
                    self.caches = Slot::Running;
                    runtime::run(cx, commands::list_caches(None), move |view, result, _| {
                        if view.generation != generation {
                            return;
                        }
                        view.caches = match result {
                            Ok(inventory) => Slot::Done(
                                inventory
                                    .targets
                                    .into_iter()
                                    .filter(|target| target.exists)
                                    .map(|target| OwnedCache {
                                        size: target.size,
                                        risk: target.risk,
                                        install_state: target.install_state,
                                    })
                                    .collect(),
                            ),
                            Err(reason) => Slot::Failed(reason),
                        };
                    });
                }
                Part::Projects => {
                    self.projects = Slot::Running;
                    let core = core.clone();
                    runtime::run(
                        cx,
                        async move { commands::scan_developer_storage(&core.state, None, None).await },
                        move |view, result, _| {
                            if view.generation != generation {
                                return;
                            }
                            view.projects = match result {
                                Ok(scan) => Slot::Done(
                                    scan.projects
                                        .into_iter()
                                        .flat_map(|project| project.artifacts)
                                        .map(|artifact| (artifact.size, artifact.risk))
                                        .collect(),
                                ),
                                Err(reason) => Slot::Failed(reason),
                            };
                        },
                    );
                }
                Part::Gone => {
                    self.gone = Slot::Running;
                    let core = core.clone();
                    runtime::run(
                        cx,
                        async move {
                            let dead = commands::scan_dead_entries().await;
                            // The removed-program list needs a complete app
                            // inventory; without one the count is left out
                            // rather than guessed.
                            let removed = commands::list_removed_apps(core.host.clone(), &core.state)
                                .await
                                .ok()
                                .map(|apps| apps.len());
                            dead.map(|report| GoneFacts {
                                removed_programs: removed,
                                broken_entries: report.startup.len() + report.registry.len(),
                            })
                        },
                        move |view, result, _| {
                            if view.generation != generation {
                                return;
                            }
                            view.gone = match result {
                                Ok(facts) => Slot::Done(facts),
                                Err(reason) => Slot::Failed(reason),
                            };
                        },
                    );
                }
                Part::Startup => {
                    self.startup = Slot::Running;
                    runtime::run(
                        cx,
                        async { commands::list_startup_items() },
                        move |view, items, _| {
                            if view.generation != generation {
                                return;
                            }
                            view.startup = Slot::Done(
                                items
                                    .into_iter()
                                    .map(|item| StartupFacts {
                                        enabled: item.enabled,
                                        is_protected: item.is_protected,
                                        can_toggle: item.can_toggle,
                                    })
                                    .collect(),
                            );
                        },
                    );
                }
            }
        }
        // Free space may have changed since the window opened.
        self.load_volumes(cx);
        cx.notify();
    }

    /// Stop drops whatever hasn't come back. The scans only read, so letting
    /// them finish in the background changes nothing on the PC.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        for part in Part::ALL {
            if self.slot_running(part) {
                match part {
                    Part::Caches => self.caches = Slot::Waiting,
                    Part::Projects => self.projects = Slot::Waiting,
                    Part::Gone => self.gone = Slot::Waiting,
                    Part::Startup => self.startup = Slot::Waiting,
                }
            }
        }
        cx.notify();
    }

    /* ------------------------------------------------------------ figures */

    fn cache_facts(&self) -> Option<Vec<CacheFacts<'_>>> {
        self.caches.done().map(|caches| {
            caches
                .iter()
                .map(|cache| CacheFacts {
                    size: cache.size,
                    risk: &cache.risk,
                    install_state: &cache.install_state,
                })
                .collect()
        })
    }

    fn free_space(&self) -> Option<u64> {
        let caches = self.cache_facts();
        let artifacts: Option<Vec<ArtifactFacts<'_>>> = self.projects.done().map(|items| {
            items
                .iter()
                .map(|(size, risk)| ArtifactFacts { size: *size, risk })
                .collect()
        });
        if caches.is_none() && artifacts.is_none() {
            return None;
        }
        Some(scan_summary::free_space_bytes(
            caches.as_deref().unwrap_or(&[]),
            artifacts.as_deref().unwrap_or(&[]),
        ))
    }

    fn free_card(&self) -> CardState {
        if self.caches.is_running() || self.projects.is_running() {
            return CardState::Scanning;
        }
        // A stopped scan leaves parts unchecked; don't count them as zero.
        if self.caches.is_waiting() || self.projects.is_waiting() {
            return CardState::Idle;
        }
        let failed: Vec<&str> = [self.caches.failed(), self.projects.failed()]
            .into_iter()
            .flatten()
            .collect();
        match self.free_space() {
            None if !failed.is_empty() => CardState::Failed(failed.join(" ").into()),
            None => CardState::Idle,
            Some(bytes) => {
                if !failed.is_empty() {
                    let missing = if self.caches.failed().is_some() {
                        "app caches"
                    } else {
                        "coding projects"
                    };
                    CardState::Ready {
                        value: format::bytes(bytes).into(),
                        detail: format!("Safe to remove. Cyron couldn't check {missing}.").into(),
                    }
                } else if bytes == 0 {
                    CardState::Nothing("Nothing to clean".into())
                } else {
                    CardState::Ready {
                        value: format::bytes(bytes).into(),
                        detail: "Safe to remove. It rebuilds by itself.".into(),
                    }
                }
            }
        }
    }

    fn leftovers_card(&self) -> CardState {
        if self.caches.is_running() || self.gone.is_running() {
            return CardState::Scanning;
        }
        if self.caches.is_waiting() || self.gone.is_waiting() {
            return CardState::Idle;
        }
        let bytes = self.cache_facts().map(|caches| scan_summary::leftover_bytes(&caches));
        let gone = self.gone.done();
        if bytes.is_none() && gone.is_none() {
            return match (self.caches.failed(), self.gone.failed()) {
                (None, None) => CardState::Idle,
                (a, b) => CardState::Failed(
                    [a, b].into_iter().flatten().collect::<Vec<_>>().join(" ").into(),
                ),
            };
        }
        let bytes = bytes.unwrap_or(0);
        let broken = gone.map(|facts| facts.broken_entries).unwrap_or(0);
        let mut detail: Vec<String> = Vec::new();
        if let Some(count) = gone.and_then(|facts| facts.removed_programs).filter(|count| *count > 0) {
            detail.push(format!(
                "{} removed {}",
                count,
                if count == 1 { "program" } else { "programs" }
            ));
        }
        if broken > 0 && bytes > 0 {
            detail.push(format!(
                "{} broken {}",
                broken,
                if broken == 1 { "entry" } else { "entries" }
            ));
        }
        let partly = self.caches.failed().is_some() || self.gone.failed().is_some();
        if partly {
            detail.push("part of this couldn't be checked".into());
        }
        let mut detail = sentence(&detail);
        if bytes > 0 && detail.is_empty() {
            detail = "From programs that are no longer installed.".into();
        }
        if bytes > 0 {
            CardState::Ready { value: format::bytes(bytes).into(), detail: detail.into() }
        } else if broken > 0 {
            CardState::Ready {
                value: format!("{} broken {}", broken, if broken == 1 { "entry" } else { "entries" })
                    .into(),
                detail: if detail.is_empty() {
                    "They point at programs that are gone.".into()
                } else {
                    detail.into()
                },
            }
        } else if partly {
            CardState::Failed(
                [self.caches.failed(), self.gone.failed()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .into(),
            )
        } else {
            CardState::Nothing("No leftovers found".into())
        }
    }

    fn speed_card(&self) -> CardState {
        match &self.startup {
            Slot::Waiting => CardState::Idle,
            Slot::Running => CardState::Scanning,
            Slot::Failed(reason) => CardState::Failed(reason.clone().into()),
            Slot::Done(items) => {
                let switchable = scan_summary::startup_switchable(items);
                let enabled = scan_summary::startup_enabled(items);
                if switchable == 0 {
                    CardState::Nothing("Nothing to switch off".into())
                } else {
                    CardState::Ready {
                        value: format!(
                            "{} {}",
                            switchable,
                            if switchable == 1 { "app" } else { "apps" }
                        )
                        .into(),
                        detail: format!(
                            "{} of the {} apps that start with Windows can be switched off.",
                            switchable, enabled
                        )
                        .into(),
                    }
                }
            }
        }
    }

    fn any_failed(&self) -> bool {
        self.caches.failed().is_some()
            || self.projects.failed().is_some()
            || self.gone.failed().is_some()
            || self.startup.failed().is_some()
    }

    fn progress(&self) -> Option<f32> {
        if !self.scanning() || self.run_size == 0 {
            return None;
        }
        let running = Part::ALL.iter().filter(|part| self.slot_running(**part)).count();
        let done = self.run_size.saturating_sub(running);
        // Start a little above zero so the ring shows it has begun.
        Some(((done as f32) + 0.15) / (self.run_size as f32 + 0.15))
    }

    fn caption(&self) -> SharedString {
        if let Some(part) = Part::ALL.iter().find(|part| self.slot_running(**part)) {
            return part.step().into();
        }
        if !self.has_results() {
            return "A scan looks for space you can free, leftovers and slow startup. It \
                    changes nothing."
                .into();
        }
        let unchecked = [
            self.caches.is_waiting(),
            self.projects.is_waiting(),
            self.gone.is_waiting(),
            self.startup.is_waiting(),
        ];
        if unchecked.contains(&true) {
            return "The scan was stopped before it finished. Scan again to check everything."
                .into();
        }
        match scan_summary::headline(self.free_space(), self.any_failed()) {
            Headline::Found(bytes) => {
                format!("We found {} you can safely remove.", format::bytes(bytes)).into()
            }
            Headline::Tidy => "Your PC looks tidy.".into(),
            Headline::Incomplete => {
                "Some parts couldn't be checked. Nothing else needs you.".into()
            }
        }
    }

    /// The parts behind one card that failed, to run again on Try again.
    fn failed_parts(&self, parts: &[Part]) -> Vec<Part> {
        parts
            .iter()
            .copied()
            .filter(|part| match part {
                Part::Caches => self.caches.failed().is_some(),
                Part::Projects => self.projects.failed().is_some(),
                Part::Gone => self.gone.failed().is_some(),
                Part::Startup => self.startup.failed().is_some(),
            })
            .collect()
    }

    /* ------------------------------------------------------------- pieces */

    fn ring(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let scanning = self.scanning();
        // The button fills the ring, so the whole circle is the thing to
        // press: blue to scan, neutral to stop while the ring fills.
        let (id, icon, label, fg) = if scanning {
            ("scan-stop", IconName::CircleStop, "Stop", p.text_strong)
        } else if self.has_results() {
            ("scan-my-pc", IconName::ScanSearch, "Scan again", p.on_accent)
        } else {
            ("scan-my-pc", IconName::ScanSearch, "Scan my PC", p.on_accent)
        };
        let button = Button::new(id)
            .rounded(px(RING_BUTTON / 2.))
            .w(px(RING_BUTTON))
            .h(px(RING_BUTTON))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(icon).size(px(if scanning { 18. } else { 28. })).text_color(fg))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(label),
                    ),
            );
        let center: AnyElement = if scanning {
            button
                .on_click(cx.listener(|view, _, _, cx| view.stop(cx)))
                .into_any_element()
        } else {
            button
                .primary()
                .on_click(cx.listener(|view, _, _, cx| view.start(&Part::ALL, cx)))
                .into_any_element()
        };
        let progress = if scanning {
            self.progress()
        } else if self.has_results() {
            Some(1.0)
        } else {
            None
        };
        components::scan_ring(progress, px(RING), center, self.caption(), cx).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        id: &'static str,
        glyph: IconName,
        colors: (gpui_kit::Hsla, gpui_kit::Hsla),
        title: &'static str,
        state: CardState,
        parts: &'static [Part],
        go: Box<dyn gpui_kit::Action>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity: Entity<Self> = cx.entity();
        let action: Box<dyn Fn(&mut Window, &mut App)> = if matches!(state, CardState::Failed(_)) {
            Box::new(move |_, cx| {
                entity.update(cx, |view, cx| {
                    let again = view.failed_parts(parts);
                    view.start(&again, cx);
                })
            })
        } else {
            Box::new(move |window, cx| window.dispatch_action(go.boxed_clone(), cx))
        };
        components::result_card(id, glyph, colors, title, &state, Some(action), cx).into_any_element()
    }

    fn disk(&self, cx: &App) -> Option<AnyElement> {
        let p = *cx.palette();
        let fixed: Vec<&VolumeInfo> = self
            .volumes
            .iter()
            .filter(|volume| volume.kind == "fixed" && volume.total > 0)
            .collect();
        if fixed.is_empty() {
            return None;
        }
        let total: u64 = fixed.iter().map(|volume| volume.total).sum();
        let free: u64 = fixed.iter().map(|volume| volume.free.min(volume.total)).sum();
        let used_ratio = 1.0 - free as f64 / total as f64;
        let low: Vec<&&VolumeInfo> = fixed
            .iter()
            .filter(|volume| scan_summary::is_low_disk(volume.total, volume.free))
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .text_size(metrics::TEXT_BODY)
                                .text_color(p.text_strong)
                                .child(format!("Your PC has {} free.", format::bytes(free))),
                        )
                        .child(ui::muted(
                            format!("{} in total", format::bytes(total)),
                            cx,
                        )),
                )
                .child(ui::meter(used_ratio, ui::pressure_color(used_ratio, &p), cx))
                .children(low.into_iter().map(|volume| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(13.))
                        .text_color(p.caution)
                        .child(ui::icon(IconName::TriangleAlert, p.caution))
                        .child(format!(
                            "Drive {} has only {} free.",
                            volume.mount.trim_end_matches('\\'),
                            format::bytes(volume.free)
                        ))
                }))
                .into_any_element(),
        )
    }

    fn hardware(&self, cx: &App) -> AnyElement {
        match &self.specs {
            None => ui::muted("Reading…", cx).into_any_element(),
            Some(Err(reason)) => ui::inline_error(reason.clone(), cx).into_any_element(),
            Some(Ok(specs)) => {
                let mut rows = div().flex().flex_col();
                rows = rows
                    .child(ui::key_value(
                        "Windows",
                        format!("{} ({})", specs.os_name, specs.os_build),
                        cx,
                    ))
                    .child(ui::key_value("Processor", specs.cpu_brand.clone(), cx))
                    .child(ui::key_value(
                        "Memory",
                        format!(
                            "{}, {}% in use",
                            format::bytes(specs.total_memory_bytes),
                            specs.memory_in_use_percent
                        ),
                        cx,
                    ));
                if let Some(gpu) = specs.gpu_brand.clone() {
                    rows = rows.child(ui::key_value("Graphics", gpu, cx));
                }
                rows = rows.child(ui::key_value(
                    "On since",
                    format!("{} ago", format::duration_secs(specs.uptime_seconds)),
                    cx,
                ));
                rows.into_any_element()
            }
        }
    }

    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.details_open = !self.details_open;
        if self.details_open && self.specs.is_none() {
            runtime::run(
                cx,
                async { Ok::<_, String>(commands::get_system_specs()) },
                |view, specs, _| view.specs = Some(specs),
            );
        }
        cx.notify();
    }
}

/// Joins short phrases into one sentence: "A, b and c."
fn sentence(parts: &[String]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let mut text = match parts.len() {
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    };
    if let Some(first) = text.get(0..1) {
        let upper = first.to_uppercase();
        text.replace_range(0..1, &upper);
    }
    text.push('.');
    text
}

impl Render for OverviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let free_card = self.card(
            "card-free",
            IconName::HardDrive,
            (p.accent, p.accent_soft),
            "Free up space",
            self.free_card(),
            &[Part::Caches, Part::Projects],
            Box::new(crate::shell::GoStorage),
            cx,
        );
        let leftovers_card = self.card(
            "card-leftovers",
            IconName::Unplug,
            (p.cat_windows, p.cat_windows_soft),
            "Leftovers",
            self.leftovers_card(),
            &[Part::Caches, Part::Gone],
            Box::new(crate::shell::GoLeftovers),
            cx,
        );
        let speed_card = self.card(
            "card-speed",
            IconName::Gauge,
            (p.cat_code, p.cat_code_soft),
            "Speed",
            self.speed_card(),
            &[Part::Startup],
            Box::new(crate::shell::GoPerformance),
            cx,
        );
        let entity = cx.entity();
        let hardware = self.hardware(cx);
        let details = components::details_disclosure(
            "overview-details",
            self.details_open,
            move |_, cx| entity.update(cx, |view, cx| view.toggle_details(cx)),
            move || hardware,
            cx,
        );

        ui::page("overview-scroll", div()
                    .child(ui::page_header("Overview", "Here's how your PC is doing.", None, cx))
                    .when_some(self.notice.clone(), |this, notice| {
                        this.child(ui::banner(Tone::Accent, "That screen isn't here", notice, cx))
                    })
                    .child(div().flex().justify_center().py_2().child(self.ring(cx)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_4()
                            .child(free_card)
                            .child(leftovers_card)
                            .child(speed_card),
                    )
                    .when_some(self.disk(cx), |this, disk| this.child(ui::card(cx).child(disk)))
                    .child(details)
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(p.text_faint)
                            .child("Scanning only reads. Nothing is removed until you review it."),
                    ),
            )
    }
}
