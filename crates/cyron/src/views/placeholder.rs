//! Destinations whose full tools have not been ported to the native shell.
//!
//! Each page says plainly what is missing. History & Recovery keeps the one
//! thing that must never be unreachable: restoring quarantined files.

use cyron_core::cleanup::{QuarantineBatch, RestoreReport};
use cyron_core::commands;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, Window,
};

use crate::format;
use crate::runtime::{core, run};
use crate::theme::{PaletteExt, Tone};
use crate::ui;

enum Kind {
    Leftovers,
    History,
}

pub struct PlaceholderView {
    kind: Kind,
    batches: Option<Vec<QuarantineBatch>>,
    restoring: Option<String>,
    last_restore: Option<Result<RestoreReport, String>>,
}

impl PlaceholderView {
    pub fn leftovers() -> Self {
        Self {
            kind: Kind::Leftovers,
            batches: None,
            restoring: None,
            last_restore: None,
        }
    }

    pub fn history(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            kind: Kind::History,
            batches: None,
            restoring: None,
            last_restore: None,
        };
        view.reload(cx);
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let core = core(cx);
        run(
            cx,
            async move { commands::list_quarantine(core.host.clone()) },
            |this, batches, _| this.batches = Some(batches),
        );
    }

    fn restore(&mut self, run_id: String, cx: &mut Context<Self>) {
        if self.restoring.is_some() {
            return;
        }
        self.restoring = Some(run_id.clone());
        self.last_restore = None;
        let core = core(cx);
        run(
            cx,
            async move { commands::restore_quarantine(&core.state, core.host.clone(), run_id).await },
            |this, result, cx| {
                this.restoring = None;
                this.last_restore = Some(result);
                this.reload(cx);
            },
        );
    }

    fn missing_tools(&self, cx: &Context<Self>) -> impl IntoElement {
        match self.kind {
            Kind::Leftovers => ui::coming_soon(
                "Coming to this screen",
                &[
                    ("Removed programs", "Folders and settings that programs left behind after they were removed."),
                    ("Broken entries", "Startup and uninstall entries that point at programs that are gone."),
                ],
                cx,
            ),
            Kind::History => ui::coming_soon(
                "Coming later",
                &[
                    ("Activity", "A timeline of scans, cleanups and removals."),
                    ("Cleanup log", "Every file Cyron moved or deleted, with its checksum."),
                ],
                cx,
            ),
        }
    }

    fn recovery(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::section_title("Put back", cx))
                    .child(ui::muted(
                        "Put back returns every file to where it was. It never replaces a file that's there now.",
                        cx,
                    )),
            )
            .child(
                Button::new("reload-quarantine")
                    .label("Refresh")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            );

        let body = match &self.batches {
            None => div().flex().flex_col().gap_2().children(
                (0..3).map(|_| ui::skeleton(520., 44., cx)),
            ),
            Some(batches) if batches.is_empty() => ui::empty_state(
                IconName::Archive,
                "Nothing removed yet",
                "When Cyron removes files they wait here first, so you can put them back.",
                None,
                cx,
            ),
            Some(batches) => {
                let now = format::now_secs();
                div().flex().flex_col().children(batches.iter().map(|batch| {
                    let run_id = batch.run_id.clone();
                    let busy = self.restoring.as_deref() == Some(batch.run_id.as_str());
                    div()
                        .id(SharedString::from(format!("q-{}", batch.run_id)))
                        .flex()
                        .items_center()
                        .gap_3()
                        .py_2()
                        .border_t_1()
                        .border_color(p.line_soft)
                        .child(ui::icon(IconName::Archive, p.text_muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_color(p.text_strong)
                                        .child(format!(
                                            "{} files · {}",
                                            format::count(batch.file_count),
                                            format::bytes(batch.bytes)
                                        )),
                                )
                                .child(ui::muted(
                                    format!(
                                        "Moved {}{}",
                                        format::relative_time(batch.created_at, now),
                                        if batch.has_registry_backup { " · includes saved settings entries" } else { "" }
                                    ),
                                    cx,
                                )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("restore-{}", batch.run_id)))
                                .label("Put back")
                                .small()
                                .loading(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.restore(run_id.clone(), cx)
                                })),
                        )
                }))
            }
        };

        let report = self.last_restore.as_ref().map(|result| match result {
            Ok(report) if report.failed == 0 && report.skipped == 0 => ui::banner(
                Tone::Safe,
                "Put back",
                format!("{} files are back in their original folders.", format::count(report.restored)),
                cx,
            ),
            Ok(report) => ui::banner(
                Tone::Caution,
                "Partly put back",
                format!(
                    "{} put back, {} skipped because a file is already there, {} failed. Skipped files stay in Recently removed.",
                    report.restored, report.skipped, report.failed
                ),
                cx,
            ),
            Err(error) => ui::banner(Tone::Danger, "Nothing was put back", error.clone(), cx),
        });

        ui::card(cx)
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .children(report)
            .child(body)
    }
}

impl Render for PlaceholderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle) = match self.kind {
            Kind::Leftovers => ("Leftovers", "What removed programs left behind."),
            Kind::History => (
                "Recently removed",
                "Everything Cyron removes waits here, so you can put it back.",
            ),
        };
        let is_history = matches!(self.kind, Kind::History);
        ui::page("placeholder-scroll", div()
                    .child(ui::page_header(title, subtitle, None, cx))
                    .when(is_history, |this| this.child(self.recovery(cx)))
                    .child(self.missing_tools(cx)),
            )
    }
}
