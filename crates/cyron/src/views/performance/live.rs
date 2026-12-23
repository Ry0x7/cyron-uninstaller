//! Right now: a minute of processor, memory, disk, network and graphics use.

use cyron_core::app_logo::LogoSource;
use cyron_core::perf_live::{LivePerformance, LiveProcess};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};

use super::{advanced, chart, waiting, PerformanceView, Tab};
use crate::components::app_logo;
use crate::format;
use crate::speed_model::{self, Kind, Resource};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

type Fact = (&'static str, String);

impl PerformanceView {
    fn tile(&self, resource: &Resource, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let id: SharedString = resource.id.clone().into();
        let values = self.history.get(&resource.id);
        let top = resource.max.unwrap_or_else(|| speed_model::chart_top(values));
        div()
            .id(id.clone())
            .p_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(metrics::RADIUS)
            .cursor_pointer()
            .when(selected, |this| this.bg(p.accent_soft))
            .when(!selected, |this| this.hover(|style| style.bg(p.surface_hover)))
            .child(
                div()
                    .w(px(64.))
                    .h(px(32.))
                    .flex_none()
                    .rounded(metrics::RADIUS_XS)
                    .bg(p.fill)
                    .overflow_hidden()
                    .child(chart(&[(values, p.accent)], top, px(32.), cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        ui::truncate(resource.title.clone())
                            .text_size(metrics::TEXT_BODY)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_strong),
                    )
                    .child(ui::muted(resource.reading.clone(), cx)),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.resource = id.clone();
                cx.notify();
            }))
            .into_any_element()
    }

    fn facts(&self, live: &LivePerformance, kind: Kind, expert: bool) -> (SharedString, Vec<Fact>) {
        let bytes = format::bytes;
        let mut facts: Vec<Fact> = Vec::new();
        let name = match kind {
            Kind::Processor => {
                facts.push(("In use", format::percent(live.cpu.utilization_percent)));
                if let Some(mhz) = live.cpu.speed_mhz {
                    facts.push(("Speed", format::clock(mhz)));
                }
                if let Some(celsius) = self.sensors.as_ref().and_then(|sensors| {
                    sensors.sensors.iter().find(|one| one.kind == "cpu" && one.available)?.celsius
                }) {
                    facts.push(("Temperature", format!("{celsius:.0} °C")));
                }
                facts.push(("PC on for", format::duration_secs(live.system.uptime_seconds)));
                if expert {
                    facts.push(("Windows itself", format::percent(live.cpu.kernel_percent)));
                    facts.push(("Processes", format::count(live.system.process_count.into())));
                    facts.push(("Threads", format::count(live.system.thread_count.into())));
                    facts.push(("Handles", format::count(live.system.handle_count.into())));
                }
                live.hardware.cpu_name.clone().into()
            }
            Kind::Memory => {
                let memory = &live.memory;
                facts.push(("In use", bytes(memory.used_bytes)));
                facts.push(("Free to use", bytes(memory.available_bytes)));
                if expert {
                    facts.push((
                        "Promised to apps",
                        format!("{} of {}", bytes(memory.commit_used_bytes), bytes(memory.commit_limit_bytes)),
                    ));
                    facts.push(("Cached", bytes(memory.cached_bytes)));
                    facts.push(("Paged pool", bytes(memory.paged_pool_bytes)));
                    facts.push(("Non-paged pool", bytes(memory.nonpaged_pool_bytes)));
                    if let Some(standby) = memory.standby_bytes {
                        facts.push(("Standby", bytes(standby)));
                    }
                    if let Some(modified) = memory.modified_bytes {
                        facts.push(("Modified", bytes(modified)));
                    }
                }
                format!("{} in this PC", bytes(live.hardware.installed_memory_bytes.unwrap_or(memory.total_bytes))).into()
            }
            Kind::Disk(index) => {
                let disk = &live.disks[index];
                facts.push(("Busy", format::percent(disk.active_percent)));
                facts.push(("Reading", format::rate(disk.read_bytes_per_sec)));
                facts.push(("Saving", format::rate(disk.write_bytes_per_sec)));
                if expert {
                    facts.push(("Response time", format!("{:.1} ms", disk.response_ms)));
                }
                SharedString::default()
            }
            Kind::Network(index) => {
                let network = &live.networks[index];
                facts.push(("Downloading", format::bits_rate(network.received_bytes_per_sec * 8.0)));
                facts.push(("Uploading", format::bits_rate(network.sent_bytes_per_sec * 8.0)));
                if network.link_bits_per_sec > 0.0 {
                    facts.push(("Link speed", format::bits_rate(network.link_bits_per_sec)));
                }
                network.name.clone().into()
            }
            Kind::Graphics(index) => {
                let gpu = &live.gpus[index];
                facts.push(("In use", format::percent(gpu.utilization_percent)));
                facts.push(("Graphics memory", bytes(gpu.dedicated_used_bytes)));
                if expert {
                    facts.push(("Shared memory", bytes(gpu.shared_used_bytes)));
                    // The engine names come from Windows, so they go in the value.
                    for engine in &gpu.engines {
                        facts.push(("Engine", format!("{} {}", engine.name, format::percent(engine.percent))));
                    }
                }
                gpu.name.clone().unwrap_or_default().into()
            }
        };
        (name, facts)
    }

    fn busiest(&self, live: &LivePerformance, kind: Kind, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = *cx.palette();
        let (title, value, show): (_, fn(&LiveProcess) -> f64, fn(f64) -> String) = match kind {
            Kind::Processor => ("Using it most", |one| one.cpu_percent, format::percent),
            Kind::Memory => ("Using it most", |one| one.working_set_bytes as f64, format::bytes_f),
            Kind::Disk(_) => ("Reading and saving most", |one| one.io_bytes_per_sec, format::rate),
            _ => return None,
        };
        let mut top: Vec<&LiveProcess> =
            live.processes.iter().flatten().filter(|one| value(one) > 0.0).collect();
        top.sort_by(|a, b| value(b).total_cmp(&value(a)));
        top.truncate(5);
        let peak = value(top.first()?);
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(ui::section_title(title, cx))
                .children(top.into_iter().map(|one| {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(app_logo(LogoSource::file(one.path.as_deref().unwrap_or_default()), &one.name, px(20.), cx))
                        .child(ui::truncate(one.name.clone()).w(px(180.)).text_size(px(13.)).text_color(p.text))
                        .child(div().flex_1().child(ui::meter(value(one) / peak, p.accent, cx)))
                        .child(ui::muted(show(value(one)), cx).w(px(80.)).text_right())
                }))
                .into_any_element(),
        )
    }

    fn core_grid(&self, live: &LivePerformance, cx: &Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let cells = live.cpu.per_core_percent.iter().enumerate().map(|(index, value)| {
            div()
                .w(px(96.))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .rounded(metrics::RADIUS_XS)
                        .bg(p.fill)
                        .overflow_hidden()
                        .child(chart(
                            &[(self.history.get(&format!("core.{index}")), p.accent)],
                            100.0,
                            px(48.),
                            cx,
                        )),
                )
                .child(ui::muted(format!("{} · {}", index + 1, format::percent(*value)), cx))
        });
        div().flex().flex_wrap().gap_3().children(cells).into_any_element()
    }

    pub(super) fn live_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(live) = self.live.take() else {
            return match &self.live_error {
                Some(reason) => {
                    ui::banner(Tone::Danger, "Cyron couldn't read this PC's activity", reason.clone(), cx)
                        .into_any_element()
                }
                None => waiting("Reading this PC's activity…", cx).into_any_element(),
            };
        };
        let p = *cx.palette();
        let expert = advanced(cx);
        let resources = speed_model::resources(&live);
        // A drive or adapter can go away while it's selected.
        let picked = resources.iter().position(|one| one.id == self.resource.as_ref()).unwrap_or(0);
        let resource = &resources[picked];
        let tiles: Vec<AnyElement> = resources
            .iter()
            .enumerate()
            .map(|(index, one)| self.tile(one, index == picked, cx))
            .collect();
        let (name, facts) = self.facts(&live, resource.kind, expert);
        let values = self.history.get(&resource.id);
        let top = resource.max.unwrap_or_else(|| speed_model::chart_top(values));
        let mut series = vec![(values, p.accent)];
        if expert && resource.kind == Kind::Processor {
            series.push((self.history.get("cpu.kernel"), p.caution));
        }
        let by_core = expert && resource.kind == Kind::Processor && !live.cpu.per_core_percent.is_empty();
        let picture = if by_core && self.cores {
            self.core_grid(&live, cx)
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(ui::muted(if series.len() > 1 { "Orange is Windows itself" } else { "" }, cx))
                        .child(ui::muted(
                            if resource.max.is_some() { "100%".into() } else { format::bits_rate(top) },
                            cx,
                        )),
                )
                .child(chart(&series, top, px(200.), cx))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(ui::muted("A minute ago", cx))
                        .child(ui::muted("Now", cx)),
                )
                .into_any_element()
        };
        let busiest = self.busiest(&live, resource.kind, cx);
        let view = cx.entity();
        let detail = ui::card(cx)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .child(ui::section_title(resource.title.clone(), cx))
                            .when(!name.is_empty(), |this| {
                                this.child(ui::truncate(name).text_size(px(12.)).text_color(p.text_muted))
                            }),
                    )
                    .when(by_core, |this| {
                        this.child(ui::segmented(
                            "speed-cores",
                            &["All".into(), "By core".into()],
                            usize::from(self.cores),
                            move |index, _, cx| {
                                view.update(cx, |view, cx| {
                                    view.cores = index == 1;
                                    cx.notify();
                                })
                            },
                            cx,
                        ))
                    }),
            )
            .child(picture)
            .child(div().flex().flex_wrap().gap_6().children(facts.into_iter().map(|(label, value)| {
                div()
                    .child(ui::muted(label, cx))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(value),
                    )
            })))
            .children(busiest)
            .when(matches!(resource.kind, Kind::Processor | Kind::Memory), |this| {
                this.child(
                    div().flex().child(
                        gpui_kit::component::button::Button::new("speed-to-running")
                            .label("See running apps")
                            .on_click(cx.listener(|view, _, _, cx| view.select(Tab::Running, cx))),
                    ),
                )
            });
        let content = div()
            .flex()
            .items_start()
            .gap_4()
            .child(ui::card(cx).w(px(236.)).flex_none().p_2().flex().flex_col().gap_1().children(tiles))
            .child(detail)
            .into_any_element();
        self.live = Some(live);
        content
    }
}
