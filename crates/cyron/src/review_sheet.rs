//! The shared Review sheet: every removal in the redesign ends here.
//!
//! It slides up from the bottom over any screen. The title names the action
//! and the size ("Remove 7.39 GB"), then comes the exact list, then one line
//! of reassurance. Cancel has the first focus and Escape closes the sheet.
//!
//! Cleaning starts switched off (read-only mode) on every launch. Instead of
//! a banner on every screen, the first Review sheet of a session shows a
//! one-time "Allow Cyron to clean" step. Allowing it lasts until Cyron
//! closes, so the safe default comes back on the next launch.
//!
//! The sheet only chooses. The caller still builds a server-held,
//! single-use plan from the chosen ids, so the backend's safety rules are
//! unchanged.

use std::collections::HashSet;
use std::rc::Rc;

use cyron_core::commands;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Placement, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, App, AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::format;
use crate::runtime::core;
use crate::safety::{SafetyLevel, REVIEW_REASSURANCE};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::{components, ui};

#[derive(Clone, Debug)]
pub struct ReviewItem {
    pub id: String,
    pub title: SharedString,
    pub detail: Option<SharedString>,
    pub size: u64,
    pub level: SafetyLevel,
}

type OnConfirm = Rc<dyn Fn(Vec<String>, &mut Window, &mut App)>;

pub struct ReviewSheet {
    /// The action word in the title and button: "Remove", "Clean up".
    verb: SharedString,
    items: Vec<ReviewItem>,
    /// Shown above the list, for example that Windows will ask for permission.
    note: Option<SharedString>,
    ticked: HashSet<String>,
    needs_allow: bool,
    allow_error: Option<String>,
    cancel_focus: FocusHandle,
    focused_once: bool,
    on_confirm: OnConfirm,
}

impl ReviewSheet {
    pub fn new(
        verb: impl Into<SharedString>,
        items: Vec<ReviewItem>,
        on_confirm: impl Fn(Vec<String>, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_ticked(verb, items, None, on_confirm, cx)
    }

    /// Like `new`, but starts with the caller's ticks instead of the
    /// defaults: a screen that already chose (Free up space) shows exactly
    /// that choice. Ids that aren't selectable are dropped, so a kept-safe
    /// item can never arrive ticked.
    pub fn with_ticked(
        verb: impl Into<SharedString>,
        items: Vec<ReviewItem>,
        ticked: Option<HashSet<String>>,
        on_confirm: impl Fn(Vec<String>, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let ticked = items
            .iter()
            .filter(|item| match &ticked {
                Some(chosen) => item.level.selectable() && chosen.contains(&item.id),
                None => item.level.ticked_by_default(),
            })
            .map(|item| item.id.clone())
            .collect();
        let needs_allow = commands::get_cleanup_mode(&core(cx).state);
        Self {
            verb: verb.into(),
            items,
            note: None,
            ticked,
            needs_allow,
            allow_error: None,
            cancel_focus: cx.focus_handle(),
            focused_once: false,
            on_confirm: Rc::new(on_confirm),
        }
    }

    pub fn note(mut self, note: Option<String>) -> Self {
        self.note = note.map(Into::into);
        self
    }

    /// Opens `sheet` from the right, like the group sheets it follows.
    pub fn open(sheet: Entity<Self>, window: &mut Window, cx: &mut App) {
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(560.)).pb_4().resizable(false).child(sheet.clone())
        });
    }

    fn selected_bytes(&self) -> u64 {
        self.items
            .iter()
            .filter(|item| self.ticked.contains(&item.id))
            .map(|item| item.size)
            .sum()
    }

    fn toggle(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let selectable = self
            .items
            .iter()
            .any(|item| item.id == id && item.level.selectable());
        if !selectable {
            return;
        }
        if on {
            self.ticked.insert(id.to_string());
        } else {
            self.ticked.remove(id);
        }
        cx.notify();
    }

    fn allow(&mut self, cx: &mut Context<Self>) {
        let core = core(cx);
        let read_only = commands::set_cleanup_mode(&core.state, false);
        self.needs_allow = read_only;
        self.allow_error = read_only.then(|| "Cyron couldn't switch cleaning on. Try again.".into());
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_allow || self.ticked.is_empty() {
            return;
        }
        // Keep the list's order, and never pass an id that isn't selectable.
        let ids: Vec<String> = self
            .items
            .iter()
            .filter(|item| item.level.selectable() && self.ticked.contains(&item.id))
            .map(|item| item.id.clone())
            .collect();
        let on_confirm = self.on_confirm.clone();
        window.close_sheet(cx);
        on_confirm(ids, window, cx);
    }
}

impl Render for ReviewSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused_once {
            self.focused_once = true;
            self.cancel_focus.focus(window, cx);
        }
        let p = *cx.palette();
        let bytes = self.selected_bytes();
        let title = if bytes > 0 {
            format!("{} {}", self.verb, format::bytes(bytes))
        } else {
            match self.ticked.len() {
                0 => format!("{} nothing yet", self.verb),
                1 => format!("{} 1 item", self.verb),
                count => format!("{} {count} items", self.verb),
            }
        };
        let (removable, kept): (Vec<_>, Vec<_>) = self
            .items
            .iter()
            .cloned()
            .partition(|item| item.level.selectable());
        let entity = cx.entity();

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
                    .child(title),
            )
            .when_some(self.note.clone(), |this, note| {
                this.child(div().text_size(px(13.)).text_color(p.text).child(note))
            })
            .when(self.needs_allow, |this| {
                this.child(
                    ui::card(cx)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .bg(p.accent_soft)
                        .child(
                            div()
                                .text_size(metrics::TEXT_BODY)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_strong)
                                .child("Allow Cyron to clean"),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(p.text)
                                .child(
                                    "Cyron starts with cleaning switched off, so nothing is \
                                     removed by accident. Allow it for this session to continue. \
                                     It switches off again when Cyron closes.",
                                ),
                        )
                        .when_some(self.allow_error.clone(), |this, error| {
                            this.child(ui::inline_error(error, cx))
                        })
                        .child(
                            div().pt_1().flex().child(
                                Button::new("review-allow")
                                    .label("Allow cleaning")
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| this.allow(cx))),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .id("review-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(removable.into_iter().map(|item| {
                        let id = item.id.clone();
                        let entity = entity.clone();
                        components::check_row(
                            SharedString::from(format!("review-{}", item.id)),
                            item.level,
                            self.ticked.contains(&item.id),
                            item.title,
                            item.detail,
                            size_text(item.size),
                            move |on, _, cx| entity.update(cx, |this, cx| this.toggle(&id, on, cx)),
                            cx,
                        )
                    }))
                    .when(!kept.is_empty(), |this| {
                        this.child(
                            div()
                                .pt_3()
                                .pb_1()
                                .px_3()
                                .text_size(px(12.))
                                .text_color(p.text_muted)
                                .child(SafetyLevel::KeptSafe.hint()),
                        )
                        .children(kept.into_iter().map(|item| {
                            components::check_row(
                                SharedString::from(format!("review-{}", item.id)),
                                item.level,
                                false,
                                item.title,
                                item.detail,
                                size_text(item.size),
                                |_, _, _| {},
                                cx,
                            )
                        }))
                    }),
            )
            .child(ui::banner(Tone::Safe, "You can undo this", REVIEW_REASSURANCE, cx))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("review-cancel")
                            .label("Cancel")
                            .track_focus(&self.cancel_focus)
                            .on_click(|_, window, cx| window.close_sheet(cx)),
                    )
                    .child(
                        Button::new("review-confirm")
                            .label(if bytes > 0 {
                                SharedString::from(format!("{} {}", self.verb, format::bytes(bytes)))
                            } else {
                                self.verb.clone()
                            })
                            .primary()
                            .disabled(self.needs_allow || self.ticked.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    ),
            )
    }
}

/// Settings and entries have no size worth showing.
fn size_text(size: u64) -> String {
    if size == 0 { String::new() } else { format::bytes(size) }
}

/// Builds the sheet entity and opens it. Convenience for screens.
pub fn review(
    verb: impl Into<SharedString>,
    items: Vec<ReviewItem>,
    on_confirm: impl Fn(Vec<String>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let verb = verb.into();
    let sheet = cx.new(|cx| ReviewSheet::new(verb, items, on_confirm, cx));
    ReviewSheet::open(sheet, window, cx);
}

/// Opens the sheet with every listed item ticked: the caller has already
/// chosen, and the sheet is the last look before anything moves.
pub fn review_chosen(
    verb: impl Into<SharedString>,
    items: Vec<ReviewItem>,
    on_confirm: impl Fn(Vec<String>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let verb = verb.into();
    let chosen: HashSet<String> = items.iter().map(|item| item.id.clone()).collect();
    let sheet = cx.new(|cx| ReviewSheet::with_ticked(verb, items, Some(chosen), on_confirm, cx));
    ReviewSheet::open(sheet, window, cx);
}
