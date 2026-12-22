//! Finds an app by its window: rest the pointer on it and Cyron says which
//! app it belongs to. This only looks. Removing starts from the app's details.

use std::time::Duration;

use cyron_core::commands;
use cyron_core::hunter::HunterTargetInfo;
use gpui_kit::component::button::Button;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Placement, WindowExt};
use gpui_kit::{
    div, px, App, AppContext, Context, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Styled, Window,
};

use crate::runtime::core;
use crate::theme::{metrics, PaletteExt};
use crate::ui;

const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Two seconds on the same window chooses it, so it works while the other
/// app has the keyboard.
const LOOKS_TO_CHOOSE: u32 = 8;

pub struct Found(pub HunterTargetInfo);

pub struct WindowFinder {
    target: Option<HunterTargetInfo>,
    looks: u32,
}

impl EventEmitter<Found> for WindowFinder {}

impl WindowFinder {
    /// The sheet holds the only lasting handle, so closing it stops the looking.
    pub fn open(window: &mut Window, cx: &mut App) -> Entity<Self> {
        let finder = cx.new(|cx| {
            Self::watch(cx);
            Self { target: None, looks: 0 }
        });
        let shown = finder.clone();
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(400.)).pb_4().resizable(false).child(shown.clone())
        });
        finder
    }

    fn watch(cx: &mut Context<Self>) {
        let core = core(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LOOK_EVERY).await;
            let core = core.clone();
            let target = cx
                .background_executor()
                .spawn(async move { commands::resolve_cursor_target(&core.state) })
                .await;
            let done = this.update(cx, |finder, cx| finder.look(target.ok().flatten(), cx));
            if done.unwrap_or(true) {
                break;
            }
        })
        .detach();
    }

    /// Returns true once a window is chosen.
    fn look(&mut self, target: Option<HunterTargetInfo>, cx: &mut Context<Self>) -> bool {
        let target = target.filter(|one| one.pid != std::process::id());
        let same = target.as_ref().map(|one| one.hwnd) == self.target.as_ref().map(|one| one.hwnd);
        self.looks = if same { self.looks + 1 } else { 0 };
        self.target = target;
        cx.notify();
        match &self.target {
            Some(target) if !target.is_critical && self.looks >= LOOKS_TO_CHOOSE => {
                cx.emit(Found(target.clone()));
                true
            }
            _ => false,
        }
    }
}

impl Render for WindowFinder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let (name, note): (SharedString, &str) = match &self.target {
            None => ("Looking for a window…".into(), "Move the pointer off Cyron."),
            Some(target) => (
                target
                    .matched_app_name
                    .clone()
                    .or_else(|| target.window_title.clone())
                    .unwrap_or_else(|| target.process_name.clone())
                    .into(),
                if target.is_critical {
                    "This is part of Windows. Try another window."
                } else {
                    "Keep the pointer still to choose it."
                },
            ),
        };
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
                    .child("Find an app by its window"),
            )
            .child(div().text_size(metrics::TEXT_BODY).text_color(p.text).child(
                "Rest the pointer on the app's window for two seconds. You can switch windows while Cyron looks.",
            ))
            .child(
                ui::card(cx)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Spinner::new().color(p.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                ui::truncate(name)
                                    .text_size(metrics::TEXT_BODY)
                                    .text_color(p.text_strong),
                            )
                            .child(ui::muted(note, cx)),
                    ),
            )
            .child(div().flex_1())
            .child(
                div().flex().justify_end().child(
                    Button::new("finder-cancel")
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_sheet(cx)),
                ),
            )
    }
}
