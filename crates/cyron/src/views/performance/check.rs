//! Check-up: plain advice first, then catching a slowdown as it happens and
//! comparing before and after. The raw evidence is for advanced users.

use std::time::Duration;

use cyron_core::commands;
use cyron_core::perf::Recommendation;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::Disableable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, Context, Div, IntoElement, ParentElement, SharedString, Styled,
};

use super::{advanced, chart, OpenStorage, PerformanceView, Tab};
use crate::format;
use crate::runtime::{self, core};
use crate::speed_model::{self, Reading, HISTORY};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

const CAPTURE_READINGS: usize = 20;
/// Each reading itself takes most of a second.
const CAPTURE_GAP: Duration = Duration::from_millis(250);

impl PerformanceView {
    fn start_capture(&mut self, cx: &mut Context<Self>) {
        self.readings.clear();
        let core = core(cx);
        self.capture = Some(cx.spawn(async move |this, cx| {
            for _ in 0..CAPTURE_READINGS {
                let core = core.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { commands::capture_performance_snapshot(&core.state, Some(false)).await })
                    .await;
                let go_on = this.update(cx, |view, cx| {
                    cx.notify();
                    match result {
                        Ok(one) => {
                            let top = one
                                .processes
                                .iter()
                                .filter(|process| !process.is_cyron)
                                .max_by(|a, b| a.cpu_percent.total_cmp(&b.cpu_percent))
                                .map(|process| (process.name.clone(), process.cpu_percent));
                            view.readings.push(Reading {
                                cpu: one.cpu.utilization_percent,
                                kernel: one.cpu.kernel_percent,
                                disk: one.disk_io.busy_percent,
                                top,
                            });
                            true
                        }
                        Err(reason) => {
                            view.notice =
                                Some((Tone::Danger, "Cyron had to stop watching".into(), reason.into()));
                            false
                        }
                    }
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(CAPTURE_GAP).await;
            }
            let _ = this.update(cx, |view, cx| {
                view.capture = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn follow_advice(&mut self, one: &Recommendation, cx: &mut Context<Self>) {
        let action = &one.action;
        match (action.kind.as_str(), &action.target_id, &action.page) {
            ("startup", Some(id), _) => self.switch_startup(vec![id.clone()], false, cx),
            ("view", ..) => cx.emit(OpenStorage),
            ("page", _, Some(page)) if page != "task-manager" => {
                let page = page.clone();
                self.open_windows_page(&page, cx)
            }
            // Cyron has its own list, so nobody needs Task Manager.
            _ => self.select(Tab::Running, cx),
        }
    }

    fn advice_card(&self, one: &Recommendation, cx: &mut Context<Self>) -> Div {
        let p = *cx.palette();
        let (title, body) = speed_model::advice(one);
        let label = match (one.action.kind.as_str(), one.action.page.as_deref()) {
            ("startup", _) => "Switch it off",
            ("view", _) => "Free up space",
            ("page", Some("reliability-monitor")) => "See what changed",
            _ => "See running apps",
        };
        let pressed = one.clone();
        let evidence = advanced(cx).then(|| {
            div()
                .pt_2()
                .children(one.evidence.iter().map(|fact| {
                    ui::key_value(fact.label.clone(), SharedString::from(fact.value.clone()), cx)
                }))
        });
        ui::card(cx)
            .flex()
            .items_start()
            .gap_3()
            .child(ui::icon(
                if one.severity == "attention" { IconName::TriangleAlert } else { IconName::Info },
                if one.severity == "attention" { p.caution } else { p.accent },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(ui::section_title(title, cx))
                    .child(div().pt_1().text_size(px(13.)).text_color(p.text).child(body))
                    .children(evidence),
            )
            .child(
                Button::new(SharedString::from(format!("advice-{}", one.id)))
                    .label(label)
                    .disabled(self.switching)
                    .on_click(cx.listener(move |view, _, _, cx| view.follow_advice(&pressed, cx))),
            )
    }

    fn capture_card(&self, cx: &mut Context<Self>) -> Div {
        let p = *cx.palette();
        let watching = self.capture.is_some();
        let result = (!watching).then(|| speed_model::capture_result(&self.readings)).flatten();
        let cpu: Vec<f64> = self.readings.iter().map(|one| one.cpu).collect();
        ui::card(cx)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .child(ui::section_title("Does it come and go?", cx))
                            .child(ui::muted(
                                if watching {
                                    format!(
                                        "Watching. Do what makes it slow. {} of {CAPTURE_READINGS} readings.",
                                        self.readings.len()
                                    )
                                } else {
                                    "Cyron watches for about 20 seconds while it's slow and says what caused it.".into()
                                },
                                cx,
                            )),
                    )
                    .child(if watching {
                        Button::new("capture-stop").label("Stop").on_click(cx.listener(|view, _, _, cx| {
                            view.capture = None;
                            cx.notify();
                        }))
                    } else {
                        Button::new("capture-start")
                            .label(if self.readings.is_empty() { "Watch now" } else { "Watch again" })
                            .on_click(cx.listener(|view, _, _, cx| view.start_capture(cx)))
                    }),
            )
            .when(cpu.len() > 1, |this| {
                // The chart keeps a minute, so stretch this shorter run over it.
                let wide: Vec<f64> =
                    (0..HISTORY).map(|slot| cpu[slot * cpu.len() / HISTORY]).collect();
                this.child(chart(&[(&wide, p.accent)], 100.0, px(80.), cx))
            })
            .when_some(result, |this, (title, body)| {
                this.child(ui::banner(Tone::Accent, title, body, cx))
            })
    }

    fn record_baseline(&mut self, cx: &mut Context<Self>) {
        self.recording_baseline = true;
        let core = core(cx);
        let name = self.baseline_name.read(cx).value().trim().to_string();
        let name = if name.is_empty() { "Measurement".to_string() } else { name };
        runtime::run(
            cx,
            async move { commands::record_performance_baseline(&core.state, core.host.clone(), name).await },
            |view, result, cx| {
                view.recording_baseline = false;
                match result {
                    Ok(_) => view.baselines = commands::list_performance_baselines(core_host(cx)),
                    Err(reason) => {
                        view.notice = Some((Tone::Danger, "Cyron couldn't save that".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn compare_card(&self, cx: &mut Context<Self>) -> Div {
        let p = *cx.palette();
        let cell = |text: String, strong: bool| {
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .text_color(if strong { p.text_strong } else { p.text })
                .child(text)
        };
        let row = |label: &str, before: String, after: String| {
            div()
                .flex()
                .gap_3()
                .py_1()
                .child(cell(label.to_string(), false))
                .child(cell(before, false))
                .child(cell(after, true))
        };
        let table = match self.baselines.as_slice() {
            [after, before, ..] => {
                let start = |ms: Option<u64>| ms.map(format::duration_ms).unwrap_or_else(|| "Not known".into());
                let disk = |busy: Option<f64>| busy.map(format::percent).unwrap_or_else(|| "Not known".into());
                Some(
                    div()
                        .child(row("", before.label.clone(), after.label.clone()))
                        .child(row("Processor", format::percent(before.cpu_percent), format::percent(after.cpu_percent)))
                        .child(row(
                            "Free memory",
                            format::bytes(before.available_memory_bytes),
                            format::bytes(after.available_memory_bytes),
                        ))
                        .child(row("Disk", disk(before.disk_busy_percent), disk(after.disk_busy_percent)))
                        .child(row(
                            "Startup apps",
                            before.enabled_startup_count.to_string(),
                            after.enabled_startup_count.to_string(),
                        ))
                        .child(row("Time to start", start(before.boot_time_ms), start(after.boot_time_ms))),
                )
            }
            _ => None,
        };
        ui::card(cx)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().child(ui::section_title("Before and after", cx)).child(ui::muted(
                    if self.baselines.len() == 1 {
                        "One measurement saved. Make your change, then measure again to compare."
                    } else {
                        "Measure, change something, then measure again to see if it helped."
                    },
                    cx,
                )),
            )
            .children(table)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(div().flex_1().child(Input::new(&self.baseline_name)))
                    .child(
                        Button::new("baseline-record")
                            .label("Measure")
                            .loading(self.recording_baseline)
                            .on_click(cx.listener(|view, _, _, cx| view.record_baseline(cx))),
                    ),
            )
    }

    fn switch_trace(&mut self, start: bool, cx: &mut Context<Self>) {
        self.trace_busy = true;
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                if start {
                    commands::start_performance_trace(core.host.clone(), &core.state).await
                } else {
                    commands::stop_performance_trace(&core.state).await
                }
            },
            |view, result, _| {
                view.trace_busy = false;
                match result {
                    Ok(status) => view.trace = Some(status),
                    Err(reason) => {
                        view.notice = Some((Tone::Danger, "Windows couldn't record".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn trace_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let trace = self.trace.as_ref()?;
        let active = trace.active;
        Some(
            ui::card(cx)
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(ui::section_title("Windows performance recording", cx))
                        .child(ui::muted(trace.message.clone(), cx))
                        .child(ui::muted(
                            "It uses some memory and saves app names and file locations on this PC. Keep it short.",
                            cx,
                        )),
                )
                .when_some(trace.output_path.clone().filter(|_| !active), |this, path| {
                    this.child(Button::new("trace-open").label("Open its folder").on_click(move |_, _, _| {
                        let _ = commands::reveal_path(path.clone());
                    }))
                })
                .child(
                    Button::new("trace-switch")
                        .label(if active { "Stop recording" } else { "Record" })
                        .when(active, |this| this.primary())
                        .disabled(!active && !trace.available)
                        .loading(self.trace_busy)
                        .on_click(cx.listener(move |view, _, _, cx| view.switch_trace(!active, cx))),
                ),
        )
    }

    pub(super) fn check_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = &self.snapshot else {
            return self.measuring_or_error(cx);
        };
        let expert = advanced(cx);
        let p = *cx.palette();
        let symptom = &speed_model::SYMPTOMS[self.symptom];
        let advice: Vec<Div> = snapshot
            .recommendations
            .iter()
            .filter(|one| symptom.answers(one))
            .map(|one| self.advice_card(one, cx))
            .collect();
        let labels: Vec<SharedString> = speed_model::SYMPTOMS.iter().map(|one| one.label.into()).collect();
        let view = cx.entity();
        let question = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(ui::section_title("What feels slow?", cx))
            .child(ui::segmented(
                "speed-symptom",
                &labels,
                self.symptom,
                move |index, _, cx| {
                    view.update(cx, |view, cx| {
                        view.symptom = index;
                        cx.notify();
                    })
                },
                cx,
            ));
        let summary = ui::card(cx)
            .flex()
            .gap_6()
            .child(ui::stat("Processor in use", format::percent(snapshot.cpu.utilization_percent), None, cx).flex_1())
            .child(ui::stat("Free memory", format::bytes(snapshot.memory.available_bytes), None, cx).flex_1())
            .when_some(snapshot.disk_io.busy_percent, |this, busy| {
                this.child(ui::stat("Disk in use", format::percent(busy), None, cx).flex_1())
            })
            .child(
                ui::stat(
                    "Apps that open with Windows",
                    snapshot.startup.items.iter().filter(|item| item.enabled).count().to_string(),
                    None,
                    cx,
                )
                .flex_1(),
            );
        let list = |title: &'static str, note: String, rows: Vec<AnyElement>| {
            ui::card(cx)
                .child(ui::section_title(title, cx))
                .child(ui::muted(note, cx).pb_2())
                .children(rows)
        };
        let line = |main: String, detail: String| {
            div()
                .py_1()
                .child(div().text_size(px(13.)).text_color(p.text_strong).child(main))
                .child(ui::muted(detail, cx))
                .into_any_element()
        };
        let evidence = expert.then(|| {
            let findings =
                snapshot.findings.iter().map(|one| line(one.title.clone(), one.detail.clone())).collect();
            let drivers = snapshot
                .drivers
                .items
                .iter()
                .map(|one| {
                    let mut parts = vec![one.class.clone()];
                    parts.extend(one.version.as_ref().map(|version| format!("version {version}")));
                    parts.extend(one.date.clone());
                    line(one.name.clone(), parts.join(" · "))
                })
                .collect();
            let events = snapshot
                .system_events
                .items
                .iter()
                .take(8)
                .map(|one| {
                    line(one.summary.clone(), format!("{} · event {} · {}", one.source, one.event_id, one.observed_at))
                })
                .collect();
            [
                list("What Cyron measured", format!("A {} ms sample.", snapshot.sample_ms), findings),
                list(
                    "Drivers",
                    "A recent date next to a new slowdown is a lead, not proof.".into(),
                    drivers,
                ),
                list("Windows errors in the last 7 days", snapshot.system_events.note.clone(), events),
            ]
        });
        let calm = advice.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(question)
            .when(calm, |this| {
                this.child(ui::banner(
                    Tone::Safe,
                    if self.symptom == 0 {
                        "Nothing is slowing this PC down right now"
                    } else {
                        "Nothing Cyron measured explains this right now"
                    },
                    symptom.tip,
                    cx,
                ))
            })
            .when(!calm && self.symptom > 0, |this| this.child(ui::muted(symptom.tip, cx)))
            .children(advice)
            .child(summary)
            .child(self.capture_card(cx))
            .child(self.compare_card(cx))
            .when(expert, |this| this.children(self.trace_card(cx)))
            .children(evidence.into_iter().flatten())
            .text_size(metrics::TEXT_BODY)
            .into_any_element()
    }
}

fn core_host(cx: &gpui_kit::App) -> cyron_core::host::Host {
    core(cx).host.clone()
}
