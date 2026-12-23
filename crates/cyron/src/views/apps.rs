//! Apps: every program on this PC, and one button to uninstall each.
//!
//! The list comes from Windows, the Microsoft Store, Steam and the folders
//! portable apps live in. Searching, filtering and ordering happen in
//! `apps_model.rs`; removing happens in `uninstall_flow.rs` (one program) and
//! `uninstall_queue.rs` (several). This page owns whichever is under way, so
//! closing its sheet never loses it.

use std::collections::HashSet;
use std::ops::Range;

use cyron_core::apps::{AppInventory, InstalledApp};
use cyron_core::commands;
use cyron_core::host::HostEvent;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, uniform_list, AnyElement, AppContext, ClipboardItem, Context, Entity,
    FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window,
};

use crate::apps_model::{self as model, AppFacts, Filter, Removal, SortBy, Source};
use crate::format;
use crate::runtime::{self, core};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;
use crate::views::app_details::AppDetails;
use crate::views::uninstall_flow::{FlowEvent, UninstallFlow};
use crate::views::uninstall_queue::{QueuedApp, UninstallQueue};
use crate::views::window_finder::{Found, WindowFinder};

/// Every row has this height, so a long list only draws what is on screen.
const ROW: gpui_kit::Pixels = px(60.);

pub fn facts(app: &InstalledApp) -> AppFacts {
    AppFacts {
        id: app.id.clone(),
        name: app.name.clone(),
        publisher: app.publisher.clone(),
        version: app.version.clone(),
        location: app.install_location.clone(),
        size: app.estimated_size.filter(|size| *size > 0),
        installed: model::install_day(app.install_date.as_deref()),
        everyone: app.scope == "machine",
        source: Source::from_backend(&app.source),
        removal: model::removal_for(app.is_protected, &app.source, &app.uninstall_support),
        has_command: [&app.uninstall_string, &app.quiet_uninstall_string]
            .into_iter()
            .flatten()
            .any(|command| !command.trim().is_empty()),
        silent_only: app.uninstall_support == "silent_only",
    }
}

enum Load {
    Loading,
    Ready,
    Failed(String),
}

pub struct AppsView {
    search: Entity<InputState>,
    load: Load,
    /// Bumped by every reload, so a late list never replaces a newer one.
    generation: u64,
    apps: Vec<InstalledApp>,
    facts: Vec<AppFacts>,
    /// Positions in `apps` that the search and filter leave, in order.
    shown: Vec<usize>,
    unreadable: usize,
    filter: Filter,
    sort: SortBy,
    /// Ticking several programs is its own mode, so the everyday list stays
    /// free of checkboxes.
    choosing: bool,
    ticked: HashSet<String>,
    flow: Option<Entity<UninstallFlow>>,
    queue: Option<Entity<UninstallQueue>>,
    /// A program to open once the list is in: a right-click in Explorer, or
    /// Find an app by its window.
    pending_focus: Option<String>,
    scroll: UniformListScrollHandle,
    _search_changed: Subscription,
    watching: Vec<Subscription>,
    finding: Option<Subscription>,
}

impl AppsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search apps"));
        let changed = cx.subscribe_in(&search, window, |view, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.arrange(cx);
            }
        });
        let mut view = Self {
            search,
            load: Load::Loading,
            generation: 0,
            apps: Vec::new(),
            facts: Vec::new(),
            shown: Vec::new(),
            unreadable: 0,
            filter: Filter::All,
            sort: SortBy::Name,
            choosing: false,
            ticked: HashSet::new(),
            flow: None,
            queue: None,
            pending_focus: None,
            scroll: UniformListScrollHandle::new(),
            _search_changed: changed,
            watching: Vec::new(),
            finding: None,
        };
        view.reload(cx);
        view
    }

    /* -------------------------------------------------------------- list */

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.load = Load::Loading;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::list_installed_apps(core.host.clone(), &core.state).await },
            move |view, result, cx| {
                if view.generation != generation {
                    return;
                }
                match result {
                    Ok(inventory) => view.take(inventory, cx),
                    Err(reason) => view.load = Load::Failed(reason),
                }
            },
        );
        cx.notify();
    }

    fn take(&mut self, inventory: AppInventory, cx: &mut Context<Self>) {
        self.unreadable = inventory.warnings.len();
        self.facts = inventory.apps.iter().map(facts).collect();
        self.apps = inventory.apps;
        // A program that is gone, or can't be queued any more, must not stay
        // ticked where nobody can see it.
        let facts = &self.facts;
        self.ticked.retain(|id| {
            facts.iter().any(|app| &app.id == id && model::queue_block(app).is_none())
        });
        self.load = Load::Ready;
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        self.shown = model::visible(&self.facts, &query, self.filter, self.sort);
        cx.notify();
    }

    fn set_choosing(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choosing = on;
        self.ticked.clear();
        cx.notify();
    }

    fn toggle(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.ticked.remove(&id) && self.ticked.len() < model::QUEUE_LIMIT {
            self.ticked.insert(id);
        }
        cx.notify();
    }

    /// Opens a program's details as soon as the list has it.
    pub fn focus_app(&mut self, app_id: String, cx: &mut Context<Self>) {
        self.pending_focus = Some(app_id);
        cx.notify();
    }

    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if let Some(queue) = self.queue.clone() {
            queue.update(cx, |queue, cx| queue.on_host_event(event, cx));
        }
    }

    /* ---------------------------------------------------------- removing */

    fn busy(&self, cx: &Context<Self>) -> bool {
        self.flow.as_ref().is_some_and(|flow| flow.read(cx).busy())
            || self.queue.as_ref().is_some_and(|queue| queue.read(cx).busy())
    }

    /// Starts (or returns to) uninstalling one program.
    pub fn uninstall(
        &mut self,
        app: InstalledApp,
        removal: Removal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !removal.allowed() {
            return;
        }
        // One at a time: Windows itself refuses two installers at once.
        if self.busy(cx) {
            self.show_current(window, cx);
            return;
        }
        let flow = cx.new(|cx| UninstallFlow::new(app, removal, cx));
        self.watching = vec![
            cx.subscribe(&flow, |view, _, event, cx| match event {
                FlowEvent::InventoryChanged => view.reload(cx),
            }),
            cx.observe(&flow, |_, _, cx| cx.notify()),
        ];
        self.queue = None;
        self.flow = Some(flow.clone());
        UninstallFlow::open(flow, window, cx);
    }

    fn uninstall_ticked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            self.show_current(window, cx);
            return;
        }
        let chosen: Vec<QueuedApp> = self
            .facts
            .iter()
            .filter(|app| self.ticked.contains(&app.id) && model::queue_block(app).is_none())
            .map(|app| QueuedApp {
                id: app.id.clone(),
                name: app.name.clone().into(),
                silent_only: app.silent_only,
            })
            .collect();
        if chosen.is_empty() {
            return;
        }
        let queue = cx.new(|cx| UninstallQueue::new(chosen, cx));
        self.watching = vec![
            cx.subscribe(&queue, |view, _, event, cx| match event {
                FlowEvent::InventoryChanged => {
                    view.set_choosing(false, cx);
                    view.reload(cx);
                }
            }),
            cx.observe(&queue, |_, _, cx| cx.notify()),
        ];
        self.flow = None;
        self.queue = Some(queue.clone());
        UninstallQueue::open(queue, window, cx);
    }

    fn show_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(flow) = self.flow.clone() {
            UninstallFlow::open(flow, window, cx);
        } else if let Some(queue) = self.queue.clone() {
            UninstallQueue::open(queue, window, cx);
        }
    }

    fn show_details(&mut self, app: InstalledApp, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        AppDetails::open(app, view, window, cx);
    }

    fn find_by_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let finder = WindowFinder::open(window, cx);
        self.finding = Some(cx.subscribe_in(&finder, window, |view, _, Found(target), window, cx| {
            let listed = view.apps.iter().find(|app| Some(&app.id) == target.matched_app_id.as_ref());
            let app = listed.cloned().or_else(|| {
                let core = core(cx);
                let app = core.state.hunter_app_snapshots.lock().ok()?.get(&target.hunter_target_id)?.clone();
                // The leftover search only knows apps from the list or from here.
                core.state.app_snapshots.lock().ok()?.insert(app.id.clone(), app.clone());
                Some(app)
            });
            if let Some(app) = app {
                window.activate_window();
                view.show_details(app, window, cx);
            }
        }));
    }

    /* ------------------------------------------------------------ pieces */

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let labels: Vec<SharedString> =
            Filter::ALL.iter().map(|filter| filter.label().into()).collect();
        let selected = Filter::ALL.iter().position(|one| *one == self.filter).unwrap_or(0);
        let view = cx.entity();
        let sort_view = cx.entity();
        let sort = self.sort;
        div()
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
                "apps-filter",
                &labels,
                selected,
                move |index, _, cx| {
                    view.update(cx, |view, cx| {
                        view.filter = Filter::ALL[index];
                        view.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                        view.arrange(cx);
                    })
                },
                cx,
            ))
            .child(
                Button::new("apps-sort")
                    .label(format!("Sort: {}", sort.label()))
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        SortBy::ALL.iter().fold(menu, |menu, option| {
                            let option = *option;
                            let view = sort_view.clone();
                            menu.item(
                                PopupMenuItem::new(option.label())
                                    .checked(option == sort)
                                    .on_click(move |_, _, cx| {
                                        view.update(cx, |view, cx| {
                                            view.sort = option;
                                            view.arrange(cx);
                                        })
                                    }),
                            )
                        })
                    }),
            )
    }

    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        range.filter_map(|row| self.row(row, cx)).collect()
    }

    fn row(&self, row: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = *cx.palette();
        let index = *self.shown.get(row)?;
        let app = self.facts.get(index)?;
        let full = self.apps.get(index)?.clone();
        let blocked = model::queue_block(app);
        let ticked = self.ticked.contains(&app.id);
        let subtitle = model::subtitle(app);
        let removal = app.removal;
        let choosing = self.choosing;
        let name: SharedString = app.name.clone().into();
        let id = app.id.clone();
        let menu_view = cx.entity();
        let menu_app = full.clone();
        let click_app = full.clone();
        let click_id = app.id.clone();

        let mark = if app.source == Source::Store {
            IconName::Package
        } else if app.source == Source::Game {
            IconName::Gamepad2
        } else {
            IconName::AppWindow
        };
        let content = div()
            .id(SharedString::from(format!("app-{}", app.id)))
            .w_full()
            .h(ROW)
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(p.line_soft)
            .cursor_pointer()
            .hover(|style| style.bg(p.surface_hover))
            .when(choosing && blocked.is_some(), |this| this.opacity(0.55))
            .when(choosing, |this| {
                let id = id.clone();
                this.child(
                    Checkbox::new(SharedString::from(format!("tick-{id}")))
                        .checked(ticked)
                        .disabled(blocked.is_some())
                        .accessibility_label(name.clone())
                        .when_some(blocked, |this, reason| this.tooltip(reason))
                        .on_click(cx.listener(move |view, _, _, cx| view.toggle(id.clone(), cx))),
                )
            })
            .child(crate::components::icon_tile(mark, p.text_muted, p.fill))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        ui::truncate(name)
                            .text_size(metrics::TEXT_BODY)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_strong),
                    )
                    .when(!subtitle.is_empty(), |this| {
                        this.child(
                            ui::truncate(subtitle).text_size(px(12.)).text_color(p.text_muted),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(84.))
                    .flex_none()
                    .text_right()
                    .text_size(px(13.))
                    .text_color(p.text_muted)
                    .child(app.size.map(format::bytes).unwrap_or_default()),
            )
            .when(!choosing, |this| {
                this.child(div().w(px(116.)).flex_none().flex().justify_end().child(
                    if removal.allowed() {
                        let app = full.clone();
                        Button::new(SharedString::from(format!("remove-{id}")))
                            .label(removal.button())
                            .small()
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                view.uninstall(app.clone(), removal, window, cx);
                            }))
                            .into_any_element()
                    } else {
                        ui::muted(removal.button(), cx).into_any_element()
                    },
                ))
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                if view.choosing {
                    if blocked.is_none() {
                        view.toggle(click_id.clone(), cx);
                    }
                } else {
                    view.show_details(click_app.clone(), window, cx);
                }
            }))
            .context_menu(move |menu, _, _| {
                let details = (menu_view.clone(), menu_app.clone());
                let remove = (menu_view.clone(), menu_app.clone());
                let files = (menu_view.clone(), menu_app.clone());
                let folder = menu_app.install_location.clone();
                let copied = menu_app.name.clone();
                menu.item(PopupMenuItem::new("Details").on_click(move |_, window, cx| {
                    let (view, app) = details.clone();
                    view.update(cx, |view, cx| view.show_details(app, window, cx))
                }))
                .when(removal.allowed(), |menu| {
                    menu.item(PopupMenuItem::new(removal.button()).on_click(
                        move |_, window, cx| {
                            let (view, app) = remove.clone();
                            view.update(cx, |view, cx| view.uninstall(app, removal, window, cx))
                        },
                    ))
                })
                .when(removal == Removal::Uninstaller, |menu| {
                    menu.item(PopupMenuItem::new("Remove without its uninstaller").on_click(
                        move |_, window, cx| {
                            let (view, app) = files.clone();
                            view.update(cx, |view, cx| {
                                view.uninstall(app, Removal::FilesOnly, window, cx)
                            })
                        },
                    ))
                })
                .separator()
                .when_some(folder, |menu, folder| {
                    menu.item(PopupMenuItem::new("Open its folder").on_click(move |_, _, _| {
                        let _ = commands::reveal_path(folder.clone());
                    }))
                })
                .item(PopupMenuItem::new("Copy name").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }))
            });
        Some(content.into_any_element())
    }

    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let frame = ui::card(cx).p_0().flex_1().min_h_0().overflow_hidden().flex().flex_col();
        if self.apps.is_empty() {
            return match &self.load {
                Load::Loading => frame
                    .children((0..7).map(|_| {
                        div()
                            .h(ROW)
                            .px_4()
                            .flex()
                            .items_center()
                            .gap_3()
                            .border_b_1()
                            .border_color(p.line_soft)
                            .child(ui::skeleton(32., 32., cx))
                            .child(ui::skeleton(220., 14., cx))
                    }))
                    .into_any_element(),
                Load::Failed(reason) => frame
                    .child(ui::empty_state(
                        IconName::CircleAlert,
                        "Cyron couldn't read your apps",
                        reason.clone(),
                        Some(self.reload_button("Try again", cx)),
                        cx,
                    ))
                    .into_any_element(),
                Load::Ready => frame
                    .child(ui::empty_state(
                        IconName::LayoutGrid,
                        "No apps found",
                        "Windows didn't list any programs for Cyron to show.",
                        Some(self.reload_button("Look again", cx)),
                        cx,
                    ))
                    .into_any_element(),
            };
        }
        if self.shown.is_empty() {
            let clear = Button::new("apps-clear")
                .label("Show all apps")
                .on_click(cx.listener(|view, _, window, cx| {
                    view.filter = Filter::All;
                    view.search.update(cx, |input, cx| input.set_value("", window, cx));
                    view.arrange(cx);
                }))
                .into_any_element();
            let (title, body) = if self.filter == Filter::Broken
                && self.search.read(cx).value().trim().is_empty()
            {
                ("Nothing is broken", "Every entry in Windows' list still has its app.")
            } else {
                ("No apps match", "Try part of the name, or look in all apps.")
            };
            return frame
                .child(ui::empty_state(IconName::Search, title, body, Some(clear), cx))
                .into_any_element();
        }
        let scroll = self.scroll.clone();
        frame
            .relative()
            .child(
                uniform_list(
                    "apps-list",
                    self.shown.len(),
                    cx.processor(|view, range, _, cx| view.rows(range, cx)),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .id("apps-frame")
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    fn reload_button(&self, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        Button::new("apps-reload-empty")
            .label(label)
            .on_click(cx.listener(|view, _, _, cx| view.reload(cx)))
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let loading = matches!(self.load, Load::Loading);
        let subtitle = if self.apps.is_empty() {
            "Programs, Store apps and games on this PC.".to_string()
        } else if self.shown.len() == self.apps.len() {
            format!("{} on this PC.", model::apps_count(self.apps.len()))
        } else {
            format!("Showing {} of {}.", self.shown.len(), model::apps_count(self.apps.len()))
        };
        let actions = div()
            .flex()
            .gap_2()
            .child(
                Button::new("apps-choose")
                    .label(if self.choosing { "Cancel" } else { "Select several" })
                    .disabled(self.apps.is_empty())
                    .on_click(cx.listener(|view, _, _, cx| {
                        let on = !view.choosing;
                        view.set_choosing(on, cx)
                    })),
            )
            .child(
                Button::new("apps-find-window")
                    .icon(IconName::Crosshair)
                    .tooltip("Find an app by its window")
                    .accessibility_label("Find an app by its window")
                    .on_click(cx.listener(|view, _, window, cx| view.find_by_window(window, cx))),
            )
            .child(
                Button::new("apps-reload")
                    .icon(IconName::RefreshCw)
                    .tooltip("Refresh the list")
                    .accessibility_label("Refresh the list")
                    .loading(loading)
                    .on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
            );
        ui::page_header("Apps", subtitle, Some(actions.into_any_element()), cx)
    }

    /// Where an uninstall stands while its sheet is closed.
    fn progress(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self
            .flow
            .as_ref()
            .and_then(|flow| flow.read(cx).status_line())
            .or_else(|| self.queue.as_ref().and_then(|queue| queue.read(cx).status_line()))?;
        let p = *cx.palette();
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .rounded(metrics::RADIUS)
                .bg(p.accent_soft)
                .child(ui::truncate(line).flex_1().text_size(px(13.)).text_color(p.text_strong))
                .child(
                    Button::new("apps-show-current")
                        .label("Show")
                        .small()
                        .on_click(cx.listener(|view, _, window, cx| view.show_current(window, cx))),
                )
                .into_any_element(),
        )
    }

    fn choosing_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let count = self.ticked.len();
        let text = if count == 0 {
            "Tick the apps to uninstall.".to_string()
        } else if count == model::QUEUE_LIMIT {
            format!("{} selected, the most at once.", model::apps_count(count))
        } else {
            format!("{} selected.", model::apps_count(count))
        };
        ui::card(cx)
            .py_3()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1().text_size(px(13.)).text_color(p.text).child(text))
            .child(
                Button::new("apps-uninstall-ticked")
                    .label(if count == 0 {
                        "Uninstall".to_string()
                    } else {
                        format!("Uninstall {}", model::apps_count(count))
                    })
                    .primary()
                    .disabled(count == 0)
                    .on_click(cx.listener(|view, _, window, cx| view.uninstall_ticked(window, cx))),
            )
            .into_any_element()
    }
}

impl Render for AppsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.load, Load::Ready) {
            if let Some(id) = self.pending_focus.take() {
                if let Some(app) = self.apps.iter().find(|app| app.id == id).cloned() {
                    cx.defer_in(window, move |view, window, cx| view.show_details(app, window, cx));
                }
            }
        }
        let progress = self.progress(cx);
        let list = self.list(cx);
        div().size_full().p(metrics::PAGE_PAD).pt(metrics::PAGE_TOP).child(
            div()
                .size_full()
                .max_w(ui::PAGE_MAX_W)
                .mx_auto()
                .flex()
                .flex_col()
                .gap_4()
                .child(self.header(cx))
                .children(progress)
                .when(self.unreadable > 0 && matches!(self.load, Load::Ready), |this| {
                    this.child(ui::banner(
                        Tone::Caution,
                        "Some apps may be missing",
                        "Windows wouldn't let Cyron read part of its list.",
                        cx,
                    ))
                })
                .child(self.toolbar(cx))
                .child(list)
                .when(self.choosing, |this| this.child(self.choosing_bar(cx))),
        )
    }
}
