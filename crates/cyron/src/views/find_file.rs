//! Find a file: the file index search, opened with Ctrl+K from any screen.
//!
//! Search left the sidebar in the redesign. This dialog asks the same
//! read-only index the former Search page used. It only lists; it never
//! opens, moves or deletes anything.

use cyron_core::commands;
use cyron_core::searchindex::{SearchIndexPage, SearchIndexStatus, SearchQueryOptions};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::format;
use crate::runtime::{core, run};
use crate::theme::{metrics, PaletteExt};
use crate::ui;

/// Results shown at once. The dialog is for finding a file, not browsing.
const LIMIT: u32 = 50;

pub struct FindFile {
    input: Entity<InputState>,
    status: SearchIndexStatus,
    results: Option<Result<SearchIndexPage, String>>,
    /// Bumped on every keystroke so a slow, older query can't overwrite a
    /// newer one.
    generation: u64,
    building: bool,
    _subscription: Subscription,
}

impl FindFile {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("File or folder name"));
        let subscription = cx.subscribe_in(&input, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.search(cx);
            }
        });
        let status = commands::search_index_status(&core(cx).state);
        Self {
            input,
            status,
            results: None,
            generation: 0,
            building: false,
            _subscription: subscription,
        }
    }

    /// Opens the dialog over the current screen, focused on the field.
    pub fn open(window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| FindFile::new(window, cx));
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let input = view.read(cx).input.clone();
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            dialog
                .title("Find a file")
                .w(px(640.))
                .child(view.clone())
        });
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let query = self.input.read(cx).value().trim().to_string();
        let core = core(cx);
        self.status = commands::search_index_status(&core.state);
        if query.is_empty() || !self.status.ready {
            self.results = None;
            cx.notify();
            return;
        }
        let options = SearchQueryOptions {
            query,
            limit: LIMIT,
            ..SearchQueryOptions::default()
        };
        run(
            cx,
            async move { commands::query_search_index(&core.state, options).await },
            move |this, page, _| {
                if this.generation == generation {
                    this.results = Some(page);
                }
            },
        );
    }

    fn build_index(&mut self, cx: &mut Context<Self>) {
        let core = core(cx);
        self.building = true;
        match commands::build_search_index(core.host.clone(), &core.state) {
            Ok(status) => {
                self.status = status;
                self.watch_build(cx);
            }
            Err(error) => {
                self.building = false;
                self.status.message = error;
            }
        }
        cx.notify();
    }

    /// The index builds in the background. Check on it until it's ready,
    /// then run whatever the user already typed, so the dialog doesn't stay
    /// on "reading" until the next keystroke.
    fn watch_build(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let finished = this.update(cx, |view, cx| {
                let status = commands::search_index_status(&core(cx).state);
                let finished = !status.building && status.state != "loading";
                view.status = status;
                if finished {
                    view.building = false;
                    view.search(cx);
                }
                cx.notify();
                finished
            });
            if finished.unwrap_or(true) {
                break;
            }
        })
        .detach();
    }

    fn not_ready(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let busy = self.building || self.status.building || self.status.state == "loading";
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_3()
            .child(
                div()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text_strong)
                    .child(if busy {
                        "Cyron is reading your drives' file lists. Search works when it's done."
                    } else {
                        "Cyron needs to read your drives' file lists once before it can search."
                    }),
            )
            .when(!self.status.message.is_empty(), |this| {
                this.child(ui::muted(self.status.message.clone(), cx))
            })
            .when(!busy, |this| {
                this.child(
                    div().pt_1().flex().child(
                        Button::new("find-build-index")
                            .label("Read file lists")
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.build_index(cx))),
                    ),
                )
            })
    }

    fn results(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        match &self.results {
            None => ui::muted("Type part of a name.", cx).py_3().into_any_element(),
            Some(Err(error)) => ui::inline_error(error.clone(), cx).py_3().into_any_element(),
            Some(Ok(page)) if page.items.is_empty() => {
                ui::muted("No files or folders match.", cx).py_3().into_any_element()
            }
            Some(Ok(page)) => div()
                .id("find-results")
                .max_h(px(420.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(page.items.iter().enumerate().map(|(index, item)| {
                    div()
                        .id(("find-row", index))
                        .h(metrics::ROW_TALL)
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(metrics::RADIUS)
                        .hover(|style| style.bg(p.surface_hover))
                        .child(
                            Icon::new(if item.is_folder {
                                IconName::Folder
                            } else {
                                IconName::File
                            })
                            .text_color(p.text_muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    ui::truncate(SharedString::from(item.name.clone()))
                                        .text_color(p.text_strong)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    ui::truncate(SharedString::from(item.parent_path.clone()))
                                        .text_size(px(12.))
                                        .text_color(p.text_muted),
                                ),
                        )
                        .when(!item.is_folder, |this| {
                            this.child(
                                div()
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(p.text_muted)
                                    .child(format::bytes(item.size)),
                            )
                        })
                }))
                .when(page.has_more || page.truncated, |this| {
                    this.child(
                        ui::muted(
                            format!("Showing the first {LIMIT}. Type more of the name to narrow it down."),
                            cx,
                        )
                        .pt_2(),
                    )
                })
                .into_any_element(),
        }
    }
}

impl Render for FindFile {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.status.ready;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Input::new(&self.input)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).small()),
            )
            .map(|this| {
                if ready {
                    this.child(self.results(cx))
                } else {
                    this.child(self.not_ready(cx))
                }
            })
    }
}
