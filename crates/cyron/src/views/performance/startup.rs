//! Startup apps: one switch each. Scheduled tasks are read-only and advanced.

use cyron_core::commands;
use cyron_core::perf::{ScheduledStartupTask, StartupEvidence};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Disableable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, AnyElement, AnyView, App, Context, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use super::{advanced, PerformanceView};
use crate::components::plain_row;
use crate::format;
use crate::runtime::{self, core};
use crate::theme::Tone;
use crate::ui;

impl PerformanceView {
    pub(super) fn switch_startup(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        if self.switching.is_some() {
            return;
        }
        self.switching = Some(id.clone());
        self.notice = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::set_startup_item_enabled(&core.state, id, on) },
            |view, result, _| {
                view.switching = None;
                match result {
                    Ok(changed) => {
                        if let Some(snapshot) = &mut view.snapshot {
                            if let Some(item) =
                                snapshot.startup.items.iter_mut().find(|item| item.id == changed.id)
                            {
                                item.enabled = changed.enabled;
                            }
                            // Its advice is dealt with.
                            let handled = format!("startup-{}", changed.id);
                            snapshot.recommendations.retain(|one| changed.enabled || one.id != handled);
                        }
                        view.notice = Some((
                            Tone::Safe,
                            if changed.enabled {
                                format!("{} will open with Windows", changed.name)
                            } else {
                                format!("{} won't open with Windows", changed.name)
                            }
                            .into(),
                            "This counts from the next time you start your PC.".into(),
                        ));
                    }
                    Err(reason) => {
                        view.notice =
                            Some((Tone::Danger, "Windows didn't allow that change".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn startup_row(&self, item: &StartupEvidence, cx: &mut Context<Self>) -> AnyElement {
        let mut notes = Vec::new();
        if let Some(slowed) = item.boot_impact_ms.filter(|ms| *ms > 0) {
            notes.push(format!("Slowed the last start by {}", format::duration_ms(slowed)));
        }
        if item.is_protected {
            notes.push("Part of Windows, so it stays on".into());
        } else if !item.can_toggle {
            notes.push("Change this one in Windows' settings".into());
        }
        if item.current_working_set_bytes > 0 {
            notes.push(format!("Using {} of memory now", format::bytes(item.current_working_set_bytes)));
        }
        if notes.is_empty() {
            notes.push(if item.scope == "machine" { "For everyone on this PC" } else { "For your account" }.into());
        }
        let id = item.id.clone();
        let command: SharedString = item.command.clone().into();
        let switch = Switch::new(SharedString::from(format!("startup-switch-{id}")))
            .checked(item.enabled)
            .disabled(!item.can_toggle || self.switching.is_some())
            .accessibility_label(item.name.clone())
            .on_click(cx.listener(move |view, on: &bool, _, cx| view.switch_startup(id.clone(), *on, cx)));
        plain_row(
            SharedString::from(format!("startup-{}", item.id)),
            None,
            item.name.clone(),
            Some(notes.join(" · ").into()),
            Some(switch.into_any_element()),
            false,
            cx,
        )
        .tooltip(tooltip(command))
        .into_any_element()
    }

    fn task_row(&self, task: &ScheduledStartupTask, cx: &Context<Self>) -> AnyElement {
        let when = if task.triggers.iter().any(|one| one == "boot") {
            "When this PC starts"
        } else if task.triggers.iter().any(|one| one == "logon") {
            "When you sign in"
        } else {
            "When it's set up"
        };
        let by = if task.author.is_empty() { "maker not given" } else { &task.author };
        plain_row(
            SharedString::from(format!("task-{}", task.path)),
            None,
            task.name.clone(),
            Some(format!("{when} · {by}").into()),
            Some(ui::badge(if task.enabled { "On" } else { "Off" }, Tone::Neutral, cx).into_any_element()),
            false,
            cx,
        )
        .tooltip(tooltip(format!("{} {}", task.command, task.arguments).into()))
        .into_any_element()
    }

    pub(super) fn startup_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = &self.snapshot else {
            return self.measuring_or_error(cx);
        };
        let startup = &snapshot.startup;
        let rows: Vec<AnyElement> =
            startup.items.iter().map(|item| self.startup_row(item, cx)).collect();
        let on = startup.items.iter().filter(|item| item.enabled).count();
        let boot = startup.boot.as_ref().map(|boot| {
            format!(
                "Windows took {} to start last time. {on} of {} apps open with it.",
                format::duration_ms(boot.boot_time_ms),
                startup.items.len()
            )
        });
        let tasks: Vec<AnyElement> = startup
            .scheduled_tasks
            .iter()
            .filter(|task| self.microsoft_tasks || !task.is_microsoft)
            .map(|task| self.task_row(task, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::muted(
                boot.unwrap_or_else(|| {
                    format!("{on} of {} apps open with Windows. Fewer means a faster start.", startup.items.len())
                }),
                cx,
            ))
            .child(if rows.is_empty() {
                ui::card(cx).child(ui::empty_state(
                    IconName::CircleCheck,
                    "Nothing opens with Windows",
                    "Apps that start by themselves show up here.",
                    None,
                    cx,
                ))
            } else {
                ui::card(cx).p_2().flex().flex_col().children(rows)
            })
            .child(div().flex().child(
                Button::new("startup-windows").label("Open Windows' startup settings").on_click(
                    cx.listener(|view, _, _, cx| view.open_windows_page("startup-apps", cx)),
                ),
            ))
            .when(startup.event_log_status == "denied", |this| {
                this.child(ui::muted(
                    "Open Cyron as administrator to see how much each app slows the start.",
                    cx,
                ))
            })
            .when(advanced(cx), |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(ui::section_title("Scheduled tasks", cx))
                        .child(
                            Switch::new("startup-microsoft")
                                .label("Show Microsoft's")
                                .checked(self.microsoft_tasks)
                                .on_click(cx.listener(|view, on: &bool, _, cx| {
                                    view.microsoft_tasks = *on;
                                    cx.notify();
                                })),
                        ),
                )
                .child(ui::muted(
                    "Tasks that run when the PC starts or you sign in. Change them in Windows' Task Scheduler.",
                    cx,
                ))
                .child(if tasks.is_empty() {
                    ui::card(cx).child(ui::muted("No tasks to show.", cx))
                } else {
                    ui::card(cx).p_2().flex().flex_col().children(tasks)
                })
            })
            .into_any_element()
    }
}

fn tooltip(
    text: SharedString,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}
