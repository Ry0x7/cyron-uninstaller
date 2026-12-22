//! Recently removed: put files back, delete them for good, and see what
//! Cyron did. Files stay here until they expire or someone deletes them.

use cyron_core::cleanup::{CleanupLogEntry, QuarantineBatch};
use cyron_core::commands;
use cyron_core::history::HistoryEntry;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, AnyElement, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window,
};

use crate::components::plain_row;
use crate::format;
use crate::leftovers_model::things;
use crate::runtime::{core, run, AllowOnce, Preferences};
use crate::theme::{PaletteExt, Tone};
use crate::ui;

/// How much of the activity shows at once.
const SHOWN: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Activity,
}

pub struct RemovedView {
    tab: Tab,
    batches: Option<Vec<QuarantineBatch>>,
    history: Vec<HistoryEntry>,
    log: Vec<CleanupLogEntry>,
    busy: Option<String>,
    result: Option<(Tone, SharedString, SharedString)>,
}

impl RemovedView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            tab: Tab::Files,
            batches: None,
            history: Vec::new(),
            log: Vec::new(),
            busy: None,
            result: None,
        };
        view.reload(cx);
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let core = core(cx);
        run(
            cx,
            async move {
                let host = || core.host.clone();
                (commands::list_quarantine(host()), commands::get_history(host()), commands::get_cleanup_log(host()))
            },
            |view, (batches, history, log), _| {
                view.batches = Some(batches);
                view.history = history;
                view.log = log;
            },
        );
    }

    /// Settings entries go back only after the files did, and never over a
    /// newer entry unless `overwrite` was confirmed.
    fn put_back(&mut self, batch: QuarantineBatch, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(batch.run_id.clone());
        self.result = None;
        let core = core(cx);
        let work = cx.background_executor().spawn({
            let batch = batch.clone();
            async move {
                let id = batch.run_id;
                // Leftovers from an uninstall put their settings entries back
                // in the same step. Older batches keep them in a file.
                let apart = std::path::Path::new(&batch.dir).join("registry_backup.reg").exists();
                let files = if !overwrite && (batch.file_count > 0 || !apart) {
                    Some(commands::restore_quarantine(&core.state, core.host.clone(), id.clone()).await?)
                } else {
                    None
                };
                let settings = if apart {
                    let _allowed = AllowOnce::new(&core);
                    Some(
                        commands::restore_registry_backup(core.host.clone(), &core.state, id, Some(overwrite))
                            .await,
                    )
                } else {
                    None
                };
                Ok::<_, String>((files, settings))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = None;
                view.result = Some(match result {
                    Err(reason) => (Tone::Danger, "Nothing was put back".into(), reason.into()),
                    // The backend refuses to merge over a key that exists again.
                    Ok((_, Some(Err(reason)))) if !overwrite && reason.contains("already exist") => {
                        view.ask_overwrite(batch, window, cx);
                        (Tone::Caution, "The settings entries aren't back yet".into(), "Newer ones are in their place.".into())
                    }
                    Ok((_, Some(Err(reason)))) => {
                        (Tone::Caution, "The settings entries aren't back".into(), reason.into())
                    }
                    Ok((files, settings)) => {
                        let left = files.as_ref().map_or(0, |report| report.skipped + report.failed);
                        let mut parts = Vec::new();
                        if let Some(report) = &files {
                            parts.push(format!("{} put back.", things(report.restored as usize)));
                        }
                        if let Some(Ok(report)) = settings {
                            parts.push(format!("{} settings entries put back.", report.keys_restored));
                        }
                        if left > 0 {
                            parts.push(format!(
                                "{} stayed here, because something with that name is already in the old place.",
                                things(left as usize)
                            ));
                        }
                        (
                            if left > 0 { Tone::Caution } else { Tone::Safe },
                            if left > 0 { "Partly put back" } else { "Put back" }.into(),
                            parts.join(" ").into(),
                        )
                    }
                });
                view.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_overwrite(&mut self, batch: QuarantineBatch, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, batch) = (view.clone(), batch.clone());
            dialog
                .confirm()
                .title("Replace the newer settings entries?")
                .description("The app has saved new settings since. Putting the old ones back changes them.")
                .ok_text("Replace")
                .on_ok(move |_, window, cx| {
                    let batch = batch.clone();
                    view.update(cx, |view, cx| view.put_back(batch, true, window, cx));
                    true
                })
        });
    }

    fn ask_delete(&mut self, batch: QuarantineBatch, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, id) = (view.clone(), batch.run_id.clone());
            dialog
                .confirm()
                .title(format!("Delete {} for good?", format::files(batch.file_count)))
                .description(format!(
                    "This frees {}. You can't get this back afterwards.",
                    format::bytes(batch.bytes)
                ))
                .ok_text("Delete for good")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let id = id.clone();
                    view.update(cx, |view, cx| view.delete(id, cx));
                    true
                })
        });
    }

    fn delete(&mut self, run_id: String, cx: &mut Context<Self>) {
        self.busy = Some(run_id.clone());
        self.result = None;
        let core = core(cx);
        run(
            cx,
            async move { commands::purge_quarantine(&core.state, core.host.clone(), run_id).await },
            |view, result, cx| {
                view.busy = None;
                view.result = Some(match result {
                    Ok(report) => (
                        Tone::Safe,
                        format!("Freed {}", format::bytes(report.freed_bytes)).into(),
                        format!("{} deleted for good.", format::files(report.removed_files)).into(),
                    ),
                    Err(reason) => (Tone::Danger, "Nothing was deleted".into(), reason.into()),
                });
                view.reload(cx);
            },
        );
        cx.notify();
    }

    fn ask_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .title("Clear the activity list?")
                .description("Your removed files stay here. Only the list of what Cyron did is cleared.")
                .ok_text("Clear")
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| {
                        let core = core(cx);
                        let _allowed = AllowOnce::new(&core);
                        if let Err(reason) = commands::clear_history(&core.state, core.host.clone()) {
                            view.result = Some((Tone::Danger, "The list wasn't cleared".into(), reason.into()));
                        }
                        view.reload(cx);
                    });
                    true
                })
        });
    }

    fn batch_row(&self, batch: &QuarantineBatch, now: u64, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let busy = self.busy.as_deref() == Some(batch.run_id.as_str());
        let (back, gone) = (batch.clone(), batch.clone());
        let title = if let Some(app) = &batch.app_name {
            format!("Leftovers of {app}")
        } else if batch.came_from.is_empty() && batch.file_count > 1 {
            format::files(batch.file_count)
        } else if batch.came_from.is_empty() {
            "Settings entries".to_string()
        } else {
            super::storage::name_of(&batch.came_from).to_string()
        };
        let mut note =
            format!("{} · removed {}", format::bytes(batch.bytes), format::relative_time(batch.created_at, now));
        if (batch.has_registry_backup || batch.system_entries > 0) && !batch.came_from.is_empty() {
            note.push_str(" · with its settings entries");
        }
        if batch.expires_at > now {
            note.push_str(&format!(" · kept for {} more", format::days_left(batch.expires_at - now)));
        }
        if batch.needs_admin {
            note.push_str(" · Windows asks before putting it back");
        }
        if !batch.came_from.is_empty() {
            note.push_str(&format!("\n{}", batch.came_from));
        }
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new(SharedString::from(format!("delete-{}", batch.run_id)))
                    .label("Delete for good")
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |view, _, window, cx| view.ask_delete(gone.clone(), window, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("restore-{}", batch.run_id)))
                    .label("Put back")
                    .small()
                    .loading(busy)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.put_back(back.clone(), false, window, cx)
                    })),
            );
        plain_row(
            SharedString::from(format!("batch-{}", batch.run_id)),
            Some(ui::icon(IconName::Archive, p.text_muted).into_any_element()),
            title,
            Some(note.into()),
            Some(buttons.into_any_element()),
            false,
            cx,
        )
        .into_any_element()
    }

    fn files(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = format::now_secs();
        match &self.batches {
            None => ui::card(cx)
                .flex()
                .flex_col()
                .gap_2()
                .children((0..3).map(|_| ui::skeleton(520., 44., cx)))
                .into_any_element(),
            Some(batches) if batches.is_empty() => ui::card(cx)
                .child(ui::empty_state(
                    IconName::Archive,
                    "Nothing removed yet",
                    "When Cyron removes files they wait here first, so you can put them back.",
                    None,
                    cx,
                ))
                .into_any_element(),
            Some(batches) => {
                let rows: Vec<_> = batches.iter().map(|batch| self.batch_row(batch, now, cx)).collect();
                ui::card(cx).p_2().flex().flex_col().children(rows).into_any_element()
            }
        }
    }

    fn activity(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let now = format::now_secs();
        let expert = cx.global::<Preferences>().show_advanced;
        let mark = |status: &str| match status {
            "completed" => ui::icon(IconName::CircleCheck, p.safe),
            "failed" => ui::icon(IconName::CircleAlert, p.danger),
            _ => ui::icon(IconName::Info, p.text_muted),
        };
        let when = |at| ui::muted(format::relative_time(at, now), cx).into_any_element();
        let row = |id: String, status: &str, title: &str, detail: &str, at: u64| {
            plain_row(
                SharedString::from(id),
                Some(mark(status).into_any_element()),
                crate::storage_model::plain(title).to_string(),
                Some(detail.to_string().into()),
                Some(when(at)),
                false,
                cx,
            )
        };
        let history: Vec<_> = self
            .history
            .iter()
            .take(SHOWN)
            .map(|one| row(format!("did-{}", one.id), &one.status, &one.title, &one.detail, one.at))
            .collect();
        let log: Vec<_> = self
            .log
            .iter()
            .take(SHOWN)
            .map(|one| row(format!("log-{}", one.id), &one.status, &one.title, &one.detail, one.at))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(if history.is_empty() {
                ui::card(cx).child(ui::empty_state(
                    IconName::Clock,
                    "Nothing yet",
                    "Scans, cleanups and uninstalls show up here.",
                    None,
                    cx,
                ))
            } else {
                ui::card(cx).p_2().flex().flex_col().children(history)
            })
            .when(!self.history.is_empty(), |this| {
                this.child(div().flex().child(
                    Button::new("activity-clear")
                        .label("Clear the list")
                        .on_click(cx.listener(|view, _, window, cx| view.ask_clear(window, cx))),
                ))
            })
            .when(expert && !log.is_empty(), |this| {
                this.child(ui::section_title("Cleanup log", cx))
                    .child(ui::card(cx).p_2().flex().flex_col().children(log))
            })
            .into_any_element()
    }
}

impl Render for RemovedView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let body = match self.tab {
            Tab::Files => self.files(cx),
            Tab::Activity => self.activity(cx),
        };
        ui::page(
            "removed-scroll",
            div()
                .child(ui::page_header(
                    "Recently removed",
                    "Everything Cyron removes waits here, so you can put it back.",
                    None,
                    cx,
                ))
                .child(div().flex().child(ui::segmented(
                    "removed-tabs",
                    &["Removed".into(), "Activity".into()],
                    usize::from(self.tab == Tab::Activity),
                    move |index, _, cx| {
                        view.update(cx, |view, cx| {
                            view.tab = if index == 0 { Tab::Files } else { Tab::Activity };
                            view.result = None;
                            cx.notify();
                        })
                    },
                    cx,
                )))
                .when_some(self.result.clone(), |this, (tone, title, body)| {
                    this.child(ui::banner(tone, title, body, cx))
                })
                .child(body),
        )
    }
}
