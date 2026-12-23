//! Startup apps: one switch each, or several at once. Scheduled tasks are read-only and advanced.

use std::collections::HashSet;

use cyron_core::app_logo::LogoSource;
use cyron_core::commands;
use cyron_core::perf::{ScheduledStartupTask, StartupEvidence};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, AnyElement, AnyView, App, Context, Div, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use super::{advanced, PerformanceView};
use crate::components::{app_logo, plain_row};
use crate::format;
use crate::runtime::{self, core};
use crate::theme::{metrics, Tone};
use crate::ui;

impl PerformanceView {
    pub(super) fn switch_startup(&mut self, ids: Vec<String>, on: bool, cx: &mut Context<Self>) {
        if self.switching || ids.is_empty() {
            return;
        }
        self.switching = true;
        self.notice = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                ids.into_iter()
                    .map(|id| commands::set_startup_item_enabled(&core.state, id, on))
                    .collect::<Vec<_>>()
            },
            move |view, results, _| {
                view.switching = false;
                view.picked = None;
                let (mut changed, mut refused) = (Vec::new(), Vec::new());
                for result in results {
                    match result {
                        Ok(item) => changed.push(item),
                        Err(reason) => refused.push(reason),
                    }
                }
                if let Some(snapshot) = &mut view.snapshot {
                    for one in &changed {
                        if let Some(item) = snapshot.startup.items.iter_mut().find(|item| item.id == one.id) {
                            item.enabled = one.enabled;
                        }
                        // Its advice is dealt with.
                        let handled = format!("startup-{}", one.id);
                        snapshot.recommendations.retain(|advice| one.enabled || advice.id != handled);
                    }
                }
                let who = match changed.as_slice() {
                    [one] => one.name.clone(),
                    several => format!("{} apps", several.len()),
                };
                let did = if on { format!("{who} will open with Windows") } else { format!("{who} won't open with Windows") };
                view.notice = Some(if refused.is_empty() {
                    (Tone::Safe, did.into(), "This counts from the next time you start your PC.".into())
                } else if changed.is_empty() {
                    (Tone::Danger, "Windows didn't allow that change".into(), refused.join(" ").into())
                } else {
                    (Tone::Caution, format!("{did}, but {} didn't change", refused.len()).into(), refused.join(" ").into())
                });
            },
        );
        cx.notify();
    }

    fn pick_startup(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(picked) = &mut self.picked {
            if !picked.remove(id) {
                picked.insert(id.to_string());
            }
            cx.notify();
        }
    }

    /// Switches the ticked apps that aren't already that way.
    fn switch_picked(&mut self, on: bool, cx: &mut Context<Self>) {
        self.switch_startup(self.picked_to_switch(on), on, cx);
    }

    fn picked_to_switch(&self, on: bool) -> Vec<String> {
        let (Some(picked), Some(snapshot)) = (&self.picked, &self.snapshot) else { return Vec::new() };
        snapshot
            .startup
            .items
            .iter()
            .filter(|item| item.can_toggle && item.enabled != on && picked.contains(&item.id))
            .map(|item| item.id.clone())
            .collect()
    }

    /// "Select several", or what to do with the ticked apps.
    fn startup_buttons(&self, cx: &mut Context<Self>) -> Div {
        let bar = div().flex().flex_none().gap_2();
        if self.picked.is_none() {
            return bar.child(Button::new("startup-several").label("Select several").small().on_click(cx.listener(
                |view, _, _, cx| {
                    view.picked = Some(HashSet::new());
                    view.notice = None;
                    cx.notify();
                },
            )));
        }
        let switch = |id, on: bool, word: &str| {
            let count = self.picked_to_switch(on).len();
            Button::new(id)
                .label(if count == 0 { word.to_string() } else { format!("{word} {count}") })
                .small()
                .disabled(count == 0 || self.switching)
                .on_click(cx.listener(move |view, _, _, cx| view.switch_picked(on, cx)))
        };
        bar.child(Button::new("startup-cancel").label("Cancel").small().disabled(self.switching).on_click(
            cx.listener(|view, _, _, cx| {
                view.picked = None;
                cx.notify();
            }),
        ))
        .child(switch("startup-on", true, "Switch on"))
        .child(switch("startup-off", false, "Switch off").primary().loading(self.switching))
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
            .disabled(!item.can_toggle || self.switching)
            .accessibility_label(item.name.clone())
            .on_click(cx.listener(move |view, on: &bool, _, cx| {
                cx.stop_propagation();
                view.switch_startup(vec![id.clone()], *on, cx)
            }));
        let tick = self.picked.as_ref().map(|picked| {
            let id = item.id.clone();
            Checkbox::new(SharedString::from(format!("startup-tick-{id}")))
                .checked(picked.contains(&id))
                .disabled(!item.can_toggle || self.switching)
                .accessibility_label(item.name.clone())
                .on_click(cx.listener(move |view, _, _, cx| {
                    // The row behind it ticks too.
                    cx.stop_propagation();
                    view.pick_startup(&id, cx)
                }))
                .into_any_element()
        });
        let logo = LogoSource::file(item.launch_path.as_deref().unwrap_or_default());
        plain_row(
            SharedString::from(format!("startup-{}", item.id)),
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .children(tick)
                    .child(app_logo(logo, &item.name, metrics::TILE, cx))
                    .into_any_element(),
            ),
            item.name.clone(),
            Some(notes.join(" · ").into()),
            Some(switch.into_any_element()),
            false,
            cx,
        )
        .when(self.picked.is_some() && item.can_toggle, |this| {
            let id = item.id.clone();
            this.cursor_pointer().on_click(cx.listener(move |view, _, _, cx| view.pick_startup(&id, cx)))
        })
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(ui::muted(
                        boot.unwrap_or_else(|| {
                            format!("{on} of {} apps open with Windows. Fewer means a faster start.", startup.items.len())
                        }),
                        cx,
                    ))
                    .when(!rows.is_empty(), |this| this.child(self.startup_buttons(cx))),
            )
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
