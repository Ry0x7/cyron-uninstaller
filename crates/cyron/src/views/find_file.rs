//! Find a file: the file index search, opened with Ctrl+K from any screen.
//!
//! Search left the sidebar in the redesign. This dialog asks the same
//! read-only index the former Search page used. It finds, opens and lists;
//! it never moves or deletes anything.

use cyron_core::commands;
use cyron_core::searchindex::{SearchIndexPage, SearchIndexStatus, SearchQueryOptions};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, App, AppContext, ClipboardItem, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::format;
use crate::runtime::{core, run, Preferences};
use crate::theme::{metrics, PaletteExt};
use crate::ui;

/// Results shown at once. The dialog is for finding a file, not browsing.
const LIMIT: u32 = 50;

const KINDS: [(&str, &str); 6] = [
    ("all", "Everything"),
    ("folders", "Folders"),
    ("image", "Pictures"),
    ("document", "Documents"),
    ("audio", "Music"),
    ("video", "Videos"),
];

/// Sort key, whether biggest or newest comes first, label.
const ORDERS: [(&str, bool, &str); 3] =
    [("name", false, "Name"), ("size", true, "Biggest"), ("modified", true, "Newest")];

type Exact = fn(&mut SearchQueryOptions) -> &mut bool;

/// Ways to match more exactly, shown with the advanced tools.
const EXACT: [(&str, Exact); 4] = [
    ("Match capitals", |options| &mut options.match_case),
    ("Whole words", |options| &mut options.whole_word),
    ("Look in folder names too", |options| &mut options.match_path),
    ("Regular expression", |options| &mut options.regex),
];

pub struct FindFile {
    input: Entity<InputState>,
    status: SearchIndexStatus,
    results: Option<Result<SearchIndexPage, String>>,
    /// Bumped on every keystroke so a slow, older query can't overwrite a
    /// newer one.
    generation: u64,
    building: bool,
    kind: usize,
    order: usize,
    /// Which of [`EXACT`] are ticked.
    exact: [bool; EXACT.len()],
    /// How opening or saving went, when there is something to say.
    note: Option<Result<String, String>>,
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
        let reading = status.building || status.state == "loading";
        let mut view = Self {
            input,
            status,
            results: None,
            generation: 0,
            building: false,
            kind: 0,
            order: 0,
            exact: [false; EXACT.len()],
            note: None,
            _subscription: subscription,
        };
        if reading {
            view.watch_build(cx);
        }
        view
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
                .w(px(700.))
                .child(view.clone())
        });
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.note = None;
        let options = self.options(cx);
        let core = core(cx);
        self.status = commands::search_index_status(&core.state);
        if options.query.is_empty() || !self.status.ready {
            self.results = None;
            cx.notify();
            return;
        }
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

    fn options(&self, cx: &App) -> SearchQueryOptions {
        let (sort, descending, _) = ORDERS[self.order];
        let mut options = SearchQueryOptions {
            query: self.input.read(cx).value().trim().to_string(),
            filter: KINDS[self.kind].0.into(),
            sort: sort.into(),
            descending,
            limit: LIMIT,
            ..SearchQueryOptions::default()
        };
        if cx.global::<Preferences>().show_advanced {
            for ((_, field), on) in EXACT.iter().zip(self.exact) {
                *field(&mut options) = on;
            }
        }
        options
    }

    /// Opens the file the way Explorer would, or shows it there.
    fn open_item(&mut self, path: &str, show: bool, cx: &mut Context<Self>) {
        let done = if show {
            commands::reveal_path(path.to_string())
        } else {
            cx.open_with_system(std::path::Path::new(path));
            Ok(())
        };
        self.note = done.err().map(Err);
        cx.notify();
    }

    /// Saves every match, not only the ones on screen, as a list.
    fn save_list(&mut self, cx: &mut Context<Self>) {
        let options = self.options(cx);
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some("Cyron file list.csv"));
        let core = core(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let kind = if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("txt")) { "txt" } else { "csv" };
            let to = path.to_string_lossy().into_owned();
            let saved = cx
                .background_executor()
                .spawn(async move { commands::export_search_results(&core.state, options, kind.into(), to, None).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.note = Some(saved.map(|_| format!("Saved to {}.", path.display())));
                cx.notify();
            });
        })
        .detach();
    }

    fn choices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let kinds: Vec<SharedString> = KINDS.iter().map(|(_, label)| (*label).into()).collect();
        let orders: Vec<SharedString> = ORDERS.iter().map(|(_, _, label)| (*label).into()).collect();
        let pick = |set: fn(&mut Self, usize)| {
            let view = view.clone();
            move |index: usize, _: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| {
                    set(view, index);
                    view.search(cx);
                })
            }
        };
        div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(ui::segmented("find-kind", &kinds, self.kind, pick(|view, index| view.kind = index), cx))
            .child(ui::segmented("find-order", &orders, self.order, pick(|view, index| view.order = index), cx))
    }

    fn exact_choices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_wrap().gap_4().children(EXACT.iter().enumerate().map(|(index, (label, _))| {
            Checkbox::new(("find-exact", index)).label(*label).small().checked(self.exact[index]).on_click(cx.listener(
                move |view, on: &bool, _, cx| {
                    view.exact[index] = *on;
                    view.search(cx);
                },
            ))
        }))
    }

    /// Search then covers what was read so far, or all of an older list.
    fn stop_reading(&mut self, cx: &mut Context<Self>) {
        self.status = commands::cancel_search_index_build(&core(cx).state);
        cx.notify();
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
            .when(busy && self.status.state != "loading", |this| {
                this.child(div().pt_1().flex().child(
                    Button::new("find-stop").label("Stop").small().on_click(cx.listener(|this, _, _, cx| this.stop_reading(cx))),
                ))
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
                    let (shown, path, view) = (item.full_path.clone(), item.full_path.clone(), cx.entity());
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
                        .cursor_pointer()
                        // Showing is the safe default: opening could start a program.
                        .on_click(cx.listener(move |view, _, _, cx| view.open_item(&shown, true, cx)))
                        .context_menu(move |menu, _, _| {
                            let (open, show, copy) = (path.clone(), path.clone(), path.clone());
                            let (first, second) = (view.clone(), view.clone());
                            menu.item(PopupMenuItem::new("Open").on_click(move |_, _, cx| {
                                first.update(cx, |view, cx| view.open_item(&open, false, cx))
                            }))
                            .item(PopupMenuItem::new("Show in File Explorer").on_click(move |_, _, cx| {
                                second.update(cx, |view, cx| view.open_item(&show, true, cx))
                            }))
                            .item(PopupMenuItem::new("Copy its location").on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                            }))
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
        let reading = self.status.building;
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
                    let found = matches!(&self.results, Some(Ok(page)) if !page.items.is_empty());
                    this.when(self.results.is_some(), |this| this.child(self.choices(cx)))
                    .when(cx.global::<Preferences>().show_advanced, |this| this.child(self.exact_choices(cx)))
                    .child(self.results(cx))
                    .child(
                            div().flex().items_center().justify_between().gap_3().child(
                                match &self.note {
                                    Some(Ok(text)) => ui::muted(text.clone(), cx),
                                    Some(Err(reason)) => ui::inline_error(reason.clone(), cx),
                                    None if reading => ui::muted("Reading the file lists again. You can search meanwhile.", cx),
                                    None if !self.status.complete => {
                                        ui::muted("Some files are missing, because the reading stopped early.", cx)
                                    }
                                    None if found => {
                                        ui::muted("Click to show it in File Explorer. Right-click for more.", cx)
                                    }
                                    None => ui::muted("", cx),
                                }
                                .min_w_0(),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap_2()
                                    .child(if reading {
                                        Button::new("find-stop")
                                            .label("Stop")
                                            .small()
                                            .on_click(cx.listener(|view, _, _, cx| view.stop_reading(cx)))
                                    } else {
                                        Button::new("find-again")
                                            .label("Read lists again")
                                            .ghost()
                                            .small()
                                            .tooltip("Finds files that are missing here. It can take a few minutes.")
                                            .on_click(cx.listener(|view, _, _, cx| view.build_index(cx)))
                                    })
                                    .when(found, |this| {
                                        this.child(
                                            Button::new("find-save")
                                                .label("Save as a list")
                                                .small()
                                                .on_click(cx.listener(|view, _, _, cx| view.save_list(cx))),
                                        )
                                    }),
                            ),
                        )
                } else {
                    this.child(self.not_ready(cx))
                }
            })
    }
}
