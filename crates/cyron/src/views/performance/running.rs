//! Running apps, and closing one. Cyron asks the app to close first; forcing
//! it is a second question. Each close uses a fresh single-use approval that
//! the backend checks against the exact program that was shown.

use std::ops::Range;

use cyron_core::app_logo::LogoSource;
use cyron_core::commands;
use cyron_core::perf_live::LiveProcess;
use cyron_core::process::{EndTaskOutcome, EndTaskPlanPreview};
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, uniform_list, AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, Styled, Window,
};

use super::{waiting, PerformanceView};
use crate::components::app_logo;
use crate::format;
use crate::runtime::core;
use crate::speed_model::{self, Group, Order};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

impl PerformanceView {
    fn close_app(&mut self, pid: u32, name: String, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let core = core(cx);
        cx.spawn_in(window, async move |this, cx| {
            let plan = cx
                .background_executor()
                .spawn(async move { commands::prepare_end_task(&core.state, pid).await })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match plan {
                Ok(plan) if plan.name == name => view.confirm_close(plan, force, window, cx),
                Ok(_) => view.closed(name, EndTaskOutcome::IdentityChanged, None, cx),
                Err(reason) => view.closed(name, EndTaskOutcome::Failed, Some(reason), cx),
            });
        })
        .detach();
    }

    fn confirm_close(&mut self, plan: EndTaskPlanPreview, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let plan = plan.clone();
            let warning = if force {
                "You lose anything in it that isn't saved."
            } else if plan.has_window {
                "Save your work in it first."
            } else {
                "It has no window. An app that needs it may stop working until you open that app again."
            };
            dialog
                .confirm()
                .title(if force {
                    format!("{} didn't close. Close it anyway?", plan.name)
                } else {
                    format!("Close {}?", plan.name)
                })
                .description(match &plan.path {
                    Some(path) => format!("{warning}\n{path}"),
                    None => warning.to_string(),
                })
                .ok_text(if force { "Close anyway" } else { "Close" })
                .ok_variant(if force { ButtonVariant::Danger } else { ButtonVariant::Primary })
                .on_ok(move |_, window, cx| {
                    let plan = plan.clone();
                    view.update(cx, |view, cx| view.run_close(plan, force, window, cx));
                    true
                })
        });
    }

    fn run_close(&mut self, plan: EndTaskPlanPreview, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let core = core(cx);
        let EndTaskPlanPreview { plan_id, pid, name, .. } = plan;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    commands::execute_end_task(core.host.clone(), &core.state, plan_id, force).await
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match result {
                Ok(report) if report.outcome == EndTaskOutcome::StillRunning && !force => {
                    view.close_app(pid, name, true, window, cx)
                }
                Ok(report) => view.closed(name, report.outcome, report.error, cx),
                Err(reason) => view.closed(name, EndTaskOutcome::Failed, Some(reason), cx),
            });
        })
        .detach();
    }

    fn closed(&mut self, name: String, outcome: EndTaskOutcome, reason: Option<String>, cx: &mut Context<Self>) {
        let (tone, title, body) = match outcome {
            EndTaskOutcome::Closed | EndTaskOutcome::Forced | EndTaskOutcome::ProcessGone => {
                (Tone::Safe, format!("{name} is closed"), "You can open it again any time.".into())
            }
            EndTaskOutcome::StillRunning => {
                (Tone::Caution, format!("{name} is still running"), reason.unwrap_or_default())
            }
            EndTaskOutcome::Refused => {
                (Tone::Neutral, format!("Windows needs {name}"), "So Cyron leaves it running.".into())
            }
            EndTaskOutcome::Expired => {
                (Tone::Caution, format!("{name} wasn't closed"), "Too much time went by. Try again.".into())
            }
            EndTaskOutcome::IdentityChanged => (
                Tone::Caution,
                format!("{name} had already closed"),
                "Another program took its place, so Cyron left that one alone.".into(),
            ),
            EndTaskOutcome::Failed => {
                (Tone::Danger, format!("{name} wasn't closed"), reason.unwrap_or_default())
            }
        };
        self.notice = Some((tone, title.into(), body.into()));
        cx.notify();
    }

    fn process_row(&self, one: &LiveProcess, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let (pid, name, path) = (one.pid, one.name.clone(), one.path.clone());
        let closable = !one.is_critical && !one.is_cyron;
        let view = cx.entity();
        let figure = |text: String| ui::muted(text, cx).w(px(84.)).flex_none().text_right();
        let action = if closable {
            let name = name.clone();
            Button::new(("close-app", pid as usize))
                .label("Close")
                .small()
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.close_app(pid, name.clone(), false, window, cx)
                }))
                .into_any_element()
        } else if one.is_cyron {
            ui::muted("This app", cx).into_any_element()
        } else {
            Icon::new(IconName::Lock).small().text_color(p.text_faint).into_any_element()
        };
        div()
            .id(("process", pid as usize))
            .w_full()
            .h(metrics::ROW_TALL)
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(p.line_soft)
            .hover(|style| style.bg(p.surface_hover))
            .child(app_logo(LogoSource::file(one.path.as_deref().unwrap_or_default()), &one.name, metrics::TILE, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        ui::truncate(name.clone())
                            .text_size(metrics::TEXT_BODY)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_strong),
                    )
                    // Many programs share a name like setup.exe, so say which one.
                    .children(path.clone().map(|path| {
                        ui::truncate(path).text_size(px(12.)).text_color(p.text_muted)
                    })),
            )
            .child(figure(format::percent(one.cpu_percent)))
            .child(figure(format::bytes(one.working_set_bytes)))
            .child(figure(format::rate(one.io_bytes_per_sec)))
            .child(div().w(px(68.)).flex_none().flex().justify_end().child(action))
            .context_menu(move |menu, _, _| {
                let (view, name, copied) = (view.clone(), name.clone(), name.clone());
                menu.when_some(path.clone(), |menu, path| {
                    let copied = path.clone();
                    menu.item(PopupMenuItem::new("Open its folder").on_click(move |_, _, _| {
                        let _ = commands::reveal_path(path.clone());
                    }))
                    .item(PopupMenuItem::new("Copy its location").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                    }))
                })
                .item(PopupMenuItem::new("Copy name").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                }))
                .item(PopupMenuItem::new(format!("Copy process number {pid}")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(pid.to_string()))
                }))
                .when(closable, |menu| {
                    menu.separator().item(PopupMenuItem::new("Close").on_click(move |_, window, cx| {
                        view.update(cx, |view, cx| view.close_app(pid, name.clone(), false, window, cx))
                    }))
                })
            })
            .into_any_element()
    }

    pub(super) fn running_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let Some(all) = self.live.as_ref().and_then(|live| live.processes.as_deref()) else {
            return match &self.live_error {
                Some(reason) => ui::banner(Tone::Danger, "Cyron couldn't see what's running", reason.clone(), cx)
                    .into_any_element(),
                None => waiting("Looking at what's running…", cx).into_any_element(),
            };
        };
        let shown = speed_model::running(all, self.group, self.order, &self.search.read(cx).value());
        let count = shown.len();
        let labels: Vec<SharedString> = Group::ALL.iter().map(|group| group.label().into()).collect();
        let picked = Group::ALL.iter().position(|group| *group == self.group).unwrap_or(0);
        let (group_view, order_view, order) = (cx.entity(), cx.entity(), self.order);
        let toolbar = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div().flex_1().min_w(px(160.)).child(
                    Input::new(&self.search)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small()),
                ),
            )
            .child(ui::segmented(
                "running-group",
                &labels,
                picked,
                move |index, _, cx| {
                    group_view.update(cx, |view, cx| {
                        view.group = Group::ALL[index];
                        cx.notify();
                    })
                },
                cx,
            ))
            .child(
                Button::new("running-order")
                    .label(format!("Sort: {}", order.label()))
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        Order::ALL.iter().fold(menu, |menu, option| {
                            let (view, option) = (order_view.clone(), *option);
                            menu.item(
                                PopupMenuItem::new(option.label())
                                    .checked(option == order)
                                    .on_click(move |_, _, cx| {
                                        view.update(cx, |view, cx| {
                                            view.order = option;
                                            cx.notify();
                                        })
                                    }),
                            )
                        })
                    }),
            );
        let heading = |text: &'static str| ui::muted(text, cx).w(px(84.)).flex_none().text_right();
        let head = div()
            .px_4()
            .py_2()
            .flex()
            .gap_3()
            .border_b_1()
            .border_color(p.line_soft)
            .child(ui::muted(format!("{count} running"), cx).flex_1())
            .child(heading("Processor"))
            .child(heading("Memory"))
            .child(heading("Disk"))
            .child(div().w(px(68.)).flex_none());
        let list = if count == 0 {
            ui::empty_state(IconName::Search, "Nothing matches", "Try another name or group.", None, cx)
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        "running-list",
                        count,
                        cx.processor(move |view, range: Range<usize>, _, cx| {
                            range.filter_map(|row| shown.get(row)).map(|one| view.process_row(one, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .vertical_scrollbar(&self.scroll)
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(toolbar)
            .child(
                ui::card(cx)
                    .p_0()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(head)
                    .child(list),
            )
            .into_any_element()
    }
}
