//! Speed: what slows this PC down, what starts with it, and what it is doing
//! right now. Everything here reads, except switching startup apps and closing
//! an app.

mod check;
mod hardware;
mod live;
mod running;
mod startup;

use std::collections::HashSet;
use std::time::Duration;

use cyron_core::commands;
use cyron_core::hardware::{HardwareProfile, ThermalSnapshot};
use cyron_core::perf::{PerformanceBaseline, PerformanceSnapshot, TraceStatus};
use cyron_core::perf_live::LivePerformance;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    canvas, div, point, px, AnyElement, App, AppContext, Context, Entity, EventEmitter, Hsla,
    IntoElement, ParentElement, PathBuilder, Pixels, Render, SharedString, Styled, Subscription,
    Task, UniformListScrollHandle, Window,
};

use crate::runtime::{self, core, Preferences};
use crate::speed_model::{Group, History, Order, Reading, HISTORY};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const SENSORS_EVERY: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Check,
    Startup,
    Live,
    Running,
    Hardware,
}

impl Tab {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Check, "Check-up"),
        (Self::Startup, "Startup apps"),
        (Self::Live, "Right now"),
        (Self::Running, "Running apps"),
        (Self::Hardware, "This PC"),
    ];
}

/// Asks the shell to open Free up space.
pub struct OpenStorage;

type Notice = (Tone, SharedString, SharedString);

pub struct PerformanceView {
    tab: Tab,
    visible: bool,
    /// Dropping it stops the sampling.
    sampling: Option<Task<()>>,

    snapshot: Option<PerformanceSnapshot>,
    measuring: bool,
    measure_error: Option<SharedString>,
    notice: Option<Notice>,

    capture: Option<Task<()>>,
    readings: Vec<Reading>,
    baselines: Vec<PerformanceBaseline>,
    baseline_name: Entity<InputState>,
    recording_baseline: bool,
    trace: Option<TraceStatus>,
    trace_busy: bool,

    /// Position in [`crate::speed_model::SYMPTOMS`].
    symptom: usize,

    switching: bool,
    /// Ticked startup apps while several are being picked.
    picked: Option<HashSet<String>>,
    microsoft_tasks: bool,

    live: Option<LivePerformance>,
    live_error: Option<SharedString>,
    history: History,
    resource: SharedString,
    cores: bool,

    search: Entity<InputState>,
    group: Group,
    order: Order,
    scroll: UniformListScrollHandle,

    hardware: Option<HardwareProfile>,
    hardware_error: Option<SharedString>,
    sensors: Option<ThermalSnapshot>,
    sensors_error: Option<SharedString>,

    _search: Subscription,
}

impl EventEmitter<OpenStorage> for PerformanceView {}

impl PerformanceView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search running apps"));
        let baseline_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Name it, like Before closing apps"));
        let _search = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            tab: Tab::Check,
            visible: false,
            sampling: None,
            snapshot: None,
            measuring: false,
            measure_error: None,
            notice: None,
            capture: None,
            readings: Vec::new(),
            baselines: commands::list_performance_baselines(core(cx).host.clone()),
            baseline_name,
            recording_baseline: false,
            trace: None,
            trace_busy: false,
            symptom: 0,
            switching: false,
            picked: None,
            microsoft_tasks: false,
            live: None,
            live_error: None,
            history: History::default(),
            resource: "cpu".into(),
            cores: false,
            search,
            group: Group::Apps,
            order: Order::Processor,
            scroll: UniformListScrollHandle::new(),
            hardware: None,
            hardware_error: None,
            sensors: None,
            sensors_error: None,
            _search,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.follow_tab(cx);
    }

    fn select(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.notice = None;
        self.picked = None;
        self.follow_tab(cx);
        cx.notify();
    }

    /// Reads only what the open tab shows, and nothing once Speed is hidden.
    fn follow_tab(&mut self, cx: &mut Context<Self>) {
        self.sampling = None;
        if !self.visible {
            return;
        }
        match self.tab {
            Tab::Check | Tab::Startup => {
                if self.snapshot.is_none() {
                    self.measure(cx);
                }
            }
            Tab::Live | Tab::Running => self.sampling = Some(self.sample(cx)),
            Tab::Hardware => {
                if self.hardware.is_none() {
                    self.read_hardware(cx);
                }
                self.read_sensors(cx);
            }
        }
    }

    fn sample(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            for tick in 0u32.. {
                let result = cx
                    .background_executor()
                    .spawn(async { commands::sample_live_performance(Some(true)).await })
                    .await;
                let alive = this.update(cx, |view, cx| {
                    match result {
                        Ok(live) => {
                            // Rates need two samples, so the first one isn't charted.
                            if live.warm {
                                view.history.record(&live);
                            }
                            view.live = Some(live);
                            view.live_error = None;
                        }
                        Err(reason) => view.live_error = Some(reason.into()),
                    }
                    if tick % SENSORS_EVERY == 0 && view.tab == Tab::Live {
                        view.read_sensors(cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(SAMPLE_EVERY).await;
            }
        })
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        if self.measuring {
            return;
        }
        self.measuring = true;
        self.measure_error = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::capture_performance_snapshot(&core.state, Some(true)).await },
            |view, result, _| {
                view.measuring = false;
                match result {
                    Ok(mut snapshot) => {
                        crate::speed_model::sort_startup(&mut snapshot.startup.items);
                        view.trace = Some(snapshot.trace.clone());
                        view.snapshot = Some(snapshot);
                    }
                    Err(reason) => view.measure_error = Some(reason.into()),
                }
            },
        );
        cx.notify();
    }

    fn open_windows_page(&mut self, page: &str, cx: &mut Context<Self>) {
        if let Err(reason) = commands::open_performance_settings(page.to_string()) {
            self.notice = Some((Tone::Caution, "Windows couldn't open that".into(), reason.into()));
            cx.notify();
        }
    }

    /// What Check-up and Startup show until the first measurement is in.
    fn measuring_or_error(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.measure_error {
            Some(reason) => div()
                .flex()
                .flex_col()
                .gap_3()
                .items_start()
                .child(ui::banner(Tone::Danger, "Cyron couldn't check this PC", reason.clone(), cx))
                .child(
                    Button::new("speed-retry")
                        .label("Try again")
                        .on_click(cx.listener(|view, _, _, cx| view.measure(cx))),
                )
                .into_any_element(),
            None => waiting("Checking this PC. Nothing is changed.", cx).into_any_element(),
        }
    }
}

fn waiting(text: &'static str, cx: &App) -> impl IntoElement {
    ui::card(cx)
        .flex()
        .items_center()
        .gap_3()
        .child(Spinner::new().color(cx.palette().accent))
        .child(div().text_size(metrics::TEXT_BODY).text_color(cx.palette().text).child(text))
}

fn advanced(cx: &App) -> bool {
    cx.global::<Preferences>().show_advanced
}

/// A filled line over the last minute, newest at the right edge.
fn chart(series: &[(&[f64], Hsla)], top: f64, height: Pixels, cx: &App) -> impl IntoElement {
    let grid = cx.palette().chart_grid;
    let detailed = height > px(100.);
    let series: Vec<(Vec<f64>, Hsla)> =
        series.iter().map(|(values, color)| (values.to_vec(), *color)).collect();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (left, base) = (bounds.origin.x, bounds.origin.y + bounds.size.height);
            if detailed {
                for quarter in 0..=4 {
                    let y = bounds.origin.y + bounds.size.height * (quarter as f32 / 4.);
                    let mut line = PathBuilder::stroke(px(1.));
                    line.move_to(point(left, y));
                    line.line_to(point(left + bounds.size.width, y));
                    if let Ok(path) = line.build() {
                        window.paint_path(path, grid);
                    }
                }
            }
            for (values, color) in &series {
                if values.len() < 2 {
                    continue;
                }
                let step = bounds.size.width / (HISTORY - 1) as f32;
                let skipped = HISTORY - values.len().min(HISTORY);
                let at = |index: usize| {
                    let ratio = (values[index] / top).clamp(0.0, 1.0) as f32;
                    point(left + step * (skipped + index) as f32, base - bounds.size.height * ratio)
                };
                let mut line = PathBuilder::stroke(px(1.5));
                let mut area = PathBuilder::fill();
                area.move_to(point(at(0).x, base));
                line.move_to(at(0));
                for index in 0..values.len() {
                    area.line_to(at(index));
                    if index > 0 {
                        line.line_to(at(index));
                    }
                }
                area.line_to(point(at(values.len() - 1).x, base));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, color.opacity(0.14));
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, *color);
                }
            }
        },
    )
    .w_full()
    .h(height)
}

impl Render for PerformanceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let labels: Vec<SharedString> = Tab::ALL.iter().map(|(_, label)| (*label).into()).collect();
        let selected = Tab::ALL.iter().position(|(tab, _)| *tab == self.tab).unwrap_or(0);
        let view = cx.entity();
        let tabs = div().flex().child(ui::segmented(
            "speed-tabs",
            &labels,
            selected,
            move |index, _, cx| view.update(cx, |view, cx| view.select(Tab::ALL[index].0, cx)),
            cx,
        ));
        let again = matches!(self.tab, Tab::Check | Tab::Startup).then(|| {
            Button::new("speed-check")
                .label("Check again")
                .loading(self.measuring)
                .on_click(cx.listener(|view, _, _, cx| view.measure(cx)))
                .into_any_element()
        });
        let body = match self.tab {
            Tab::Check => self.check_tab(cx),
            Tab::Startup => self.startup_tab(cx),
            Tab::Live => self.live_tab(cx),
            Tab::Running => self.running_tab(cx),
            Tab::Hardware => self.hardware_tab(cx),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap_6()
            .child(ui::page_header(
                "Speed",
                "What starts with Windows and what slows this PC down.",
                again,
                cx,
            ))
            .child(tabs)
            .when_some(self.notice.clone(), |this, (tone, title, body)| {
                this.child(ui::banner(tone, title, body, cx))
            })
            .child(body);
        if self.tab == Tab::Running {
            // The list scrolls inside itself, so only what's on screen is drawn.
            return div()
                .size_full()
                .p(metrics::PAGE_PAD)
                .pt(metrics::PAGE_TOP)
                .child(content.size_full().max_w(ui::PAGE_MAX_W).mx_auto())
                .into_any_element();
        }
        ui::page("speed-scroll", content).into_any_element()
    }
}
