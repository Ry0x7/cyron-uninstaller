//! Uninstalling several programs, one after another.
//!
//! The list is checked by the backend before anything runs, one failure never
//! stops the rest, and Stop waits for the uninstaller that is open instead of
//! killing it. Leftovers stay a separate, reviewed step on Leftovers.

use std::collections::HashMap;

use cyron_core::commands::{self, BatchUninstallReport};
use cyron_core::host::HostEvent;
use cyron_core::uninstall::BatchUninstallPlan;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Placement, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, Context, Entity, EventEmitter, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::apps_model::{self as model, OutcomeTone};
use crate::runtime::{self, core};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;
use crate::views::uninstall_flow::FlowEvent;

const PROGRESS_EVENT: &str = "cyron-batch-uninstall-progress";

pub struct QueuedApp {
    pub id: String,
    pub name: SharedString,
    pub silent_only: bool,
}

enum Phase {
    Preparing,
    Ready(BatchUninstallPlan),
    Refused(String),
    Running { plan_id: String, stopping: bool },
    Finished(BatchUninstallReport),
    Failed(String),
}

pub struct UninstallQueue {
    apps: Vec<QueuedApp>,
    quiet: bool,
    phase: Phase,
    generation: u64,
    /// The position of the program whose uninstaller is open.
    current: usize,
}

impl EventEmitter<FlowEvent> for UninstallQueue {}

impl UninstallQueue {
    pub fn new(apps: Vec<QueuedApp>, cx: &mut Context<Self>) -> Self {
        let mut queue = Self {
            apps,
            quiet: true,
            phase: Phase::Preparing,
            generation: 0,
            current: 0,
        };
        queue.prepare(cx);
        queue
    }

    pub fn open(queue: Entity<Self>, window: &mut Window, cx: &mut App) {
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(560.)).pb_4().resizable(false).child(queue.clone())
        });
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Running { .. })
    }

    pub fn status_line(&self) -> Option<SharedString> {
        match &self.phase {
            Phase::Running { .. } => Some(
                format!("Uninstalling {} of {}…", self.current + 1, self.apps.len()).into(),
            ),
            _ => None,
        }
    }

    fn prepare(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.phase = Phase::Preparing;
        let ids: Vec<String> = self.apps.iter().map(|app| app.id.clone()).collect();
        let quiet = self.quiet;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::prepare_batch_uninstall(&core.state, ids, quiet).await },
            move |queue, result, _| {
                if queue.generation != generation {
                    return;
                }
                queue.phase = match result {
                    Ok(plan) => match plan.items.iter().find(|item| !item.is_valid) {
                        Some(item) => Phase::Refused(format!(
                            "{} can't be uninstalled this way: {}",
                            item.app_name,
                            item.rejection_reason.as_deref().unwrap_or("its uninstaller isn't usable")
                        )),
                        None => Phase::Ready(plan),
                    },
                    Err(reason) => Phase::Refused(reason),
                };
            },
        );
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(plan) = &self.phase else {
            return;
        };
        let plan_id = plan.plan_id.clone();
        self.current = 0;
        self.phase = Phase::Running { plan_id: plan_id.clone(), stopping: false };
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                commands::execute_batch_uninstall(core.host.clone(), &core.state, plan_id).await
            },
            |queue, result, cx| {
                queue.phase = match result {
                    Ok(report) => Phase::Finished(report),
                    Err(reason) => Phase::Failed(reason),
                };
                cx.emit(FlowEvent::InventoryChanged);
            },
        );
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Phase::Running { plan_id, stopping } = &mut self.phase {
            *stopping = commands::cancel_batch_uninstall(&core(cx).state, plan_id.clone()).is_ok();
            cx.notify();
        }
    }

    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if event.name != PROGRESS_EVENT {
            return;
        }
        let Some(progress) = event.payload.downcast_ref::<serde_json::Value>() else {
            return;
        };
        let Phase::Running { plan_id, .. } = &self.phase else {
            return;
        };
        if progress["planId"].as_str() == Some(plan_id) {
            self.current = progress["completed"].as_u64().unwrap_or(0) as usize;
            cx.notify();
        }
    }

    fn title(&self) -> String {
        let count = model::apps_count(self.apps.len());
        match &self.phase {
            Phase::Running { .. } => format!("Uninstalling {count}"),
            Phase::Finished(_) => "Finished".into(),
            Phase::Failed(_) => "Nothing was uninstalled".into(),
            _ => format!("Uninstall {count}?"),
        }
    }

    fn row(
        &self,
        index: usize,
        app: &QueuedApp,
        results: &HashMap<&str, (&str, &str)>,
        cx: &App,
    ) -> AnyElement {
        let p = *cx.palette();
        let result = results.get(app.id.as_str()).copied();
        let running = self.busy();
        let mark: AnyElement = match result {
            Some((status, _)) => {
                let (tone, label) = model::queue_item_label(status);
                ui::badge(label, tone_of(tone), cx).into_any_element()
            }
            None if running && index == self.current => {
                Spinner::new().small().color(p.accent).into_any_element()
            }
            None if running && index < self.current => {
                Icon::new(IconName::Check).small().text_color(p.text_muted).into_any_element()
            }
            None => div().into_any_element(),
        };
        let note = result.and_then(|(status, message)| {
            (!matches!(status, "completed")).then(|| SharedString::from(message.to_string()))
        });
        div()
            .min_h(px(44.))
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        ui::truncate(app.name.clone())
                            .text_size(metrics::TEXT_BODY)
                            .text_color(p.text_strong),
                    )
                    .when_some(note, |this, note| this.child(ui::muted(note, cx))),
            )
            .child(div().flex_none().child(mark))
            .into_any_element()
    }
}

pub(super) fn tone_of(tone: OutcomeTone) -> Tone {
    match tone {
        OutcomeTone::Good => Tone::Safe,
        OutcomeTone::Attention => Tone::Caution,
        OutcomeTone::Bad => Tone::Danger,
    }
}

impl Render for UninstallQueue {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let must_be_quiet = self.apps.iter().any(|app| app.silent_only);
        let results: HashMap<&str, (&str, &str)> = match &self.phase {
            Phase::Finished(report) => report
                .results
                .iter()
                .map(|one| (one.app_id.as_str(), (one.status.as_str(), one.message.as_str())))
                .collect(),
            _ => HashMap::new(),
        };
        let rows: Vec<AnyElement> = self
            .apps
            .iter()
            .enumerate()
            .map(|(index, app)| self.row(index, app, &results, cx))
            .collect();
        let choosing = matches!(self.phase, Phase::Preparing | Phase::Ready(_) | Phase::Refused(_));
        let notice = match &self.phase {
            Phase::Refused(reason) => {
                Some(ui::banner(Tone::Caution, "Cyron can't start yet", reason.clone(), cx))
            }
            Phase::Failed(reason) => {
                Some(ui::banner(Tone::Danger, "Nothing was uninstalled", reason.clone(), cx))
            }
            Phase::Finished(report) => {
                let (tone, text) = model::queue_summary(
                    report.completed,
                    report.restart_required,
                    report.remaining,
                    report.cancelled,
                    report.failed,
                );
                let body = if report.completed > 0 {
                    "Open Leftovers to check what they left behind."
                } else {
                    "Try them one at a time from the list."
                };
                Some(ui::banner(tone_of(tone), text, body, cx))
            }
            _ => None,
        };
        let close = |label: &'static str| {
            Button::new("queue-close")
                .label(label)
                .on_click(|_, window, cx| window.close_sheet(cx))
        };
        let footer = div().flex().justify_end().gap_2().map(|this| match &self.phase {
            Phase::Running { stopping, .. } => this
                .child(
                    Button::new("queue-stop")
                        .label(if *stopping { "Stopping after this one" } else { "Stop after this one" })
                        .disabled(*stopping)
                        .on_click(cx.listener(|queue, _, _, cx| queue.stop(cx))),
                )
                .child(close("Hide")),
            Phase::Finished(_) | Phase::Failed(_) => this.child(close("Done").primary()),
            _ => this.child(close("Cancel")).child(
                Button::new("queue-start")
                    .label(format!("Uninstall {}", model::apps_count(self.apps.len())))
                    .primary()
                    .loading(matches!(self.phase, Phase::Preparing))
                    .disabled(!matches!(self.phase, Phase::Ready(_)))
                    .on_click(cx.listener(|queue, _, _, cx| queue.start(cx))),
            ),
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_strong)
                    .child(self.title()),
            )
            .children(notice)
            .when(choosing, |this| {
                this.child(
                    div()
                        .text_size(metrics::TEXT_BODY)
                        .text_color(p.text)
                        .child(
                            "Cyron runs their uninstallers one after another. If one fails, the rest still go on.",
                        ),
                )
            })
            .child(
                div()
                    .id("queue-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .when(choosing, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(metrics::TEXT_BODY)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_strong)
                                        .child("Skip their questions"),
                                )
                                .child(ui::muted(
                                    if must_be_quiet {
                                        "Has to stay on: one of these apps can only be uninstalled this way."
                                    } else {
                                        "Apps that can uninstall on their own won't ask anything."
                                    },
                                    cx,
                                )),
                        )
                        .child(
                            Switch::new("queue-quiet")
                                .checked(self.quiet)
                                .disabled(must_be_quiet)
                                .accessibility_label("Skip their questions")
                                .on_click(cx.listener(|queue, on: &bool, _, cx| {
                                    queue.quiet = *on;
                                    queue.prepare(cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(footer)
    }
}
