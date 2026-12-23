//! What Explorer's right-click menu opens for one file, folder or program:
//! remove it, see what is using it, or close it.

use cyron_core::app_logo::LogoSource;
use cyron_core::commands;
use cyron_core::explorer::{FileTargetInspection, ForceDeleteResult, LockingProcessInfo};
use cyron_core::process::ProcessTerminateResult;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::components::app_logo;
use crate::format;
use crate::runtime::{self, core};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Delete,
    WhoUses,
    CloseProgram,
}

impl Job {
    fn title(self) -> &'static str {
        match self {
            Self::Delete => "Remove this?",
            Self::WhoUses => "What's using this",
            Self::CloseProgram => "Close this program",
        }
    }
}

/// What the backend found. The delete plan works once and expires, so it is
/// made again after every try.
struct Found {
    plan_id: String,
    target: Option<FileTargetInspection>,
    using: Vec<LockingProcessInfo>,
}

struct TargetDialog {
    job: Job,
    path: String,
    found: Option<Result<Found, String>>,
    busy: bool,
    /// A program that ignored a polite close may be closed the hard way.
    stubborn: Vec<u32>,
    notice: Option<(Tone, SharedString, SharedString)>,
    done: bool,
}

pub fn open(job: Job, path: String, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let mut view = TargetDialog {
            job,
            path,
            found: None,
            busy: false,
            stubborn: Vec::new(),
            notice: None,
            done: false,
        };
        view.look(cx);
        view
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title(job.title()).w(px(560.)).child(view.clone()));
}

/// Lists what is running or holding the file, with a fresh plan where the
/// job needs one.
async fn find(core: &runtime::Core, job: Job, path: String) -> Result<Found, String> {
    Ok(match job {
        Job::Delete => {
            let plan = commands::prepare_force_delete_plan(&core.state, path).await?;
            Found { plan_id: plan.plan_id, target: Some(plan.inspection), using: plan.locking_processes }
        }
        Job::WhoUses => {
            Found { plan_id: String::new(), target: None, using: commands::find_locking_processes(path).await? }
        }
        Job::CloseProgram => {
            let plan = commands::prepare_kill_process_plan(&core.state, path).await?;
            Found { plan_id: plan.plan_id, target: None, using: plan.matching_processes }
        }
    })
}

/// Closes one program from a plan made just now, and only if it is still the
/// one that was on screen: Windows reuses process numbers.
async fn close(
    core: &runtime::Core,
    job: Job,
    path: String,
    program: LockingProcessInfo,
    force: bool,
) -> Result<ProcessTerminateResult, String> {
    let from = if job == Job::CloseProgram { job } else { Job::Delete };
    let plan = find(core, from, path).await?;
    let same = |one: &LockingProcessInfo| one.pid == program.pid && one.creation_time == program.creation_time;
    if !plan.using.iter().any(same) {
        return Ok(ProcessTerminateResult {
            pid: program.pid,
            name: program.name,
            success: true,
            graceful: true,
            error: None,
        });
    }
    if from == Job::CloseProgram {
        commands::execute_kill_process_plan(core.host.clone(), &core.state, plan.plan_id, vec![program.pid], force)
            .await?
            .pop()
            .ok_or_else(|| "Windows didn't answer. Try again.".to_string())
    } else {
        commands::terminate_force_delete_locking_process(&core.state, plan.plan_id, program.pid, force).await
    }
}

impl TargetDialog {
    fn look(&mut self, cx: &mut Context<Self>) {
        let (core, job, path) = (core(cx), self.job, self.path.clone());
        runtime::run(cx, async move { find(&core, job, path).await }, |view: &mut Self, found, _| {
            view.busy = false;
            view.found = Some(found);
        });
        cx.notify();
    }

    fn close_program(&mut self, program: LockingProcessInfo, force: bool, cx: &mut Context<Self>) {
        self.busy = true;
        self.notice = None;
        let (core, job, path) = (core(cx), self.job, self.path.clone());
        let pid = program.pid;
        runtime::run(
            cx,
            async move { close(&core, job, path, program, force).await },
            move |view, result, cx| {
                view.notice = Some(match result {
                    Ok(report) if report.success => {
                        (Tone::Safe, format!("{} is closed", report.name).into(), "You can open it again any time.".into())
                    }
                    Ok(report) => {
                        if !force {
                            view.stubborn.push(pid);
                        }
                        let body = if force {
                            "Restart your PC to let go of it."
                        } else {
                            "It may be asking you to save. Check its window, or close it anyway."
                        };
                        (Tone::Caution, format!("{} didn't close", report.name).into(), body.into())
                    }
                    Err(reason) => (Tone::Danger, "Cyron couldn't close it".into(), reason.into()),
                });
                view.look(cx);
            },
        );
        cx.notify();
    }

    fn remove(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        let Some(Ok(found)) = &self.found else { return };
        self.busy = true;
        self.notice = None;
        let (core, plan_id) = (core(cx), found.plan_id.clone());
        runtime::run(
            cx,
            async move {
                commands::execute_force_delete_plan(core.host.clone(), &core.state, plan_id, mode.into()).await
            },
            |view, result: Result<ForceDeleteResult, String>, cx| {
                view.busy = false;
                match result {
                    Ok(report) => {
                        view.done = report.success;
                        let kept = report.mode == "quarantine";
                        let title = match (report.success, kept) {
                            (true, true) => "Moved to Recently removed",
                            (true, false) => "Deleted for good",
                            (false, _) => "Some of it is still there",
                        };
                        let body = match report.warnings.first() {
                            Some(warning) => warning.clone(),
                            None if kept => "You can put it back from there.".into(),
                            None => format!("{} is free again.", format::bytes(report.freed_bytes)),
                        };
                        let tone = if report.success { Tone::Safe } else { Tone::Caution };
                        view.notice = Some((tone, title.into(), body.into()));
                    }
                    Err(reason) => view.notice = Some((Tone::Danger, "Nothing was removed".into(), reason.into())),
                }
                // The plan is used up either way.
                if !view.done {
                    view.look(cx);
                }
            },
        );
        cx.notify();
    }

    fn ask_for_good(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let name = self.name().to_string();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .title(format!("Delete \u{201c}{name}\u{201d} for good?"))
                .description("You can't get it back after this.")
                .ok_text("Delete for good")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| view.remove("permanent", cx));
                    true
                })
        });
    }

    fn name(&self) -> &str {
        super::storage::name_of(self.path.trim_matches('"'))
    }

    fn programs(&self, using: &[LockingProcessInfo], cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let rows = using.iter().map(|program| {
            let force = self.stubborn.contains(&program.pid);
            let detail = match (&program.window_title, &program.path) {
                (Some(window), _) if !window.is_empty() => window.clone(),
                (_, Some(path)) => path.clone(),
                _ => "No window".into(),
            };
            let target = program.clone();
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_2()
                .child(app_logo(
                    LogoSource::file(program.path.as_deref().unwrap_or_default()),
                    &program.name,
                    metrics::TILE,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(ui::truncate(program.name.clone()).text_size(metrics::TEXT_BODY).text_color(p.text_strong))
                        .child(ui::truncate(detail).text_size(px(12.)).text_color(p.text_muted)),
                )
                .child(if program.is_critical {
                    ui::muted("Windows needs this", cx).into_any_element()
                } else {
                    Button::new(("target-close", program.pid as usize))
                        .label(if force { "Close anyway" } else { "Close" })
                        .small()
                        .when(force, |this| this.danger())
                        .disabled(self.busy)
                        .on_click(cx.listener(move |view, _, _, cx| view.close_program(target.clone(), force, cx)))
                        .into_any_element()
                })
        });
        let rows: Vec<_> = rows.collect();
        div().id("target-programs").max_h(px(260.)).overflow_y_scroll().children(rows).into_any_element()
    }

    fn body(&self, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let using = &found.using;
        let heading = match (self.job, using.len()) {
            (Job::CloseProgram, 0) => "It isn't running.".to_string(),
            (Job::CloseProgram, _) => "Running now. Save your work before you close it.".into(),
            (Job::WhoUses, 0) => "Nothing is using it right now.".into(),
            (Job::Delete, 0) => String::new(),
            (_, 1) => "One program is using it. Save your work, then close it.".into(),
            (_, n) => format!("{n} programs are using it. Save your work, then close them."),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when_some(found.target.as_ref(), |this, target| {
                let size = if target.is_directory {
                    format!("{} in {}", format::bytes(target.size_bytes), format::files(target.file_count))
                } else {
                    format::bytes(target.size_bytes)
                };
                this.child(ui::muted(size, cx)).children(
                    target.reasons_for_failure.iter().map(|reason| ui::muted(reason.clone(), cx)),
                )
            })
            .when(!heading.is_empty(), |this| {
                this.child(div().text_size(metrics::TEXT_BODY).text_color(p.text_strong).child(heading))
            })
            .when(!using.is_empty(), |this| this.child(self.programs(using, cx)))
            .into_any_element()
    }

    fn buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = div().flex().justify_end().gap_2();
        if self.job == Job::Delete && !self.done && matches!(self.found, Some(Ok(_))) {
            return row
                .child(
                    Button::new("target-for-good")
                        .label("Delete for good")
                        .with_variant(ui::danger_quiet(cx))
                        .disabled(self.busy)
                        .on_click(cx.listener(|view, _, window, cx| view.ask_for_good(window, cx))),
                )
                .child(
                    Button::new("target-keep-copy")
                        .label("Move to Recently removed")
                        .primary()
                        .disabled(self.busy)
                        .on_click(cx.listener(|view, _, _, cx| view.remove("quarantine", cx))),
                )
                .into_any_element();
        }
        row.when(!self.done, |this| {
            this.child(
                Button::new("target-again")
                    .label("Check again")
                    .disabled(self.busy)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.busy = true;
                        view.notice = None;
                        view.look(cx)
                    })),
            )
        })
        .child(
            Button::new("target-done")
                .label("Done")
                .primary()
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .into_any_element()
    }
}

impl Render for TargetDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let body = match &self.found {
            _ if self.done => None,
            None => Some(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(metrics::TEXT_BODY)
                    .child(Spinner::new().color(p.accent))
                    .child("Checking…")
                    .into_any_element(),
            ),
            Some(Err(reason)) => {
                Some(ui::banner(Tone::Danger, "Cyron leaves this alone", reason.clone(), cx).into_any_element())
            }
            Some(Ok(found)) => Some(self.body(found, cx)),
        };
        let buttons = self.buttons(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .child(ui::truncate(self.name().to_string()).text_size(px(15.)).text_color(p.text_strong))
                    .child(ui::mono(self.path.clone(), cx)),
            )
            .when_some(self.notice.clone(), |this, (tone, title, body)| {
                this.child(ui::banner(tone, title, body, cx))
            })
            .children(body)
            .child(buttons)
    }
}
