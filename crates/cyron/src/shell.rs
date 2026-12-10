//! The window: source-list sidebar, the active destination, and keyboard
//! navigation (Ctrl+1…5 for destinations, Ctrl+, for Settings).

use cyron_core::explorer::StartupRoute;
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    actions, div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use crate::runtime::{AppEvent, Preferences};
use crate::theme::{metrics, PaletteExt};
use crate::views::{
    apps::AppsView, overview::OverviewView, performance::PerformanceView,
    placeholder::PlaceholderView, settings::SettingsView,
};

actions!(
    cyron,
    [GoHome, GoApplications, GoStorage, GoPerformance, GoHistory, GoSettings, ToggleSidebar]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-1", GoHome, None),
        KeyBinding::new("ctrl-2", GoApplications, None),
        KeyBinding::new("ctrl-3", GoStorage, None),
        KeyBinding::new("ctrl-4", GoPerformance, None),
        KeyBinding::new("ctrl-5", GoHistory, None),
        KeyBinding::new("ctrl-,", GoSettings, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Home,
    Applications,
    Storage,
    Performance,
    History,
    Settings,
}

impl Destination {
    const PRIMARY: [Destination; 5] = [
        Destination::Home,
        Destination::Applications,
        Destination::Storage,
        Destination::Performance,
        Destination::History,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Applications => "Applications",
            Self::Storage => "Storage & Cleanup",
            Self::Performance => "Performance",
            Self::History => "History & Recovery",
            Self::Settings => "Settings",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Home => IconName::House,
            Self::Applications => IconName::LayoutGrid,
            Self::Storage => IconName::HardDrive,
            Self::Performance => IconName::Gauge,
            Self::History => IconName::RotateCcwClock,
            Self::Settings => IconName::Settings,
        }
    }

    fn shortcut(self) -> &'static str {
        match self {
            Self::Home => "Ctrl+1",
            Self::Applications => "Ctrl+2",
            Self::Storage => "Ctrl+3",
            Self::Performance => "Ctrl+4",
            Self::History => "Ctrl+5",
            Self::Settings => "Ctrl+,",
        }
    }
}

pub struct Workspace {
    focus: FocusHandle,
    active: Destination,
    collapsed: bool,
    overview: Option<Entity<OverviewView>>,
    apps: Option<Entity<AppsView>>,
    performance: Option<Entity<PerformanceView>>,
    settings: Option<Entity<SettingsView>>,
    storage: Option<Entity<PlaceholderView>>,
    history: Option<Entity<PlaceholderView>>,
}

impl Workspace {
    pub fn new(
        events: UnboundedReceiver<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let collapsed = cx.global::<Preferences>().sidebar_collapsed;

        // Follow Windows when the user chose "Match Windows".
        cx.observe_window_appearance(window, |_, window, cx| {
            let preference = cx.global::<Preferences>().theme;
            crate::theme::apply(preference, Some(window), cx);
            cx.notify();
        })
        .detach();

        Self::drain_events(events, window, cx);

        let mut workspace = Self {
            focus,
            active: Destination::Home,
            collapsed,
            overview: None,
            apps: None,
            performance: None,
            settings: None,
            storage: None,
            history: None,
        };
        let pending = crate::runtime::core(cx)
            .state
            .startup_route
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        match pending {
            Some(route) => workspace.open_route(route, window, cx),
            None => workspace.navigate(Destination::Home, window, cx),
        }
        workspace
    }

    /// Delivers backend progress and second-launch routes on the UI thread.
    fn drain_events(
        mut events: UnboundedReceiver<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                let alive = this.update_in(cx, |workspace, window, cx| match event {
                    AppEvent::Route(route) => {
                        window.activate_window();
                        if let Some(route) = route {
                            workspace.open_route(route, window, cx);
                        }
                    }
                    AppEvent::Host(event) => {
                        if let Some(apps) = workspace.apps.clone() {
                            apps.update(cx, |apps, cx| apps.on_host_event(&event, cx));
                        }
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_route(&mut self, route: StartupRoute, window: &mut Window, cx: &mut Context<Self>) {
        match route.view.as_str() {
            "uninstaller" | "applications" => {
                self.navigate(Destination::Applications, window, cx);
                if let (Some(apps), Some(target)) = (self.apps.clone(), route.target_app_id.clone()) {
                    apps.update(cx, |apps, cx| apps.focus_app(target, cx));
                }
            }
            "performance" => self.navigate(Destination::Performance, window, cx),
            "settings" => self.navigate(Destination::Settings, window, cx),
            "analyzer" | "storage" | "cleaner" | "search" => {
                self.navigate(Destination::Storage, window, cx)
            }
            "history" | "recovery" | "activity" => self.navigate(Destination::History, window, cx),
            _ => {
                self.navigate(Destination::Home, window, cx);
                if let Some(overview) = self.overview.clone() {
                    overview.update(cx, |overview, cx| overview.show_route_notice(&route, cx));
                }
            }
        }
    }

    pub fn navigate(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        self.active = to;
        match to {
            Destination::Home => {
                if self.overview.is_none() {
                    self.overview = Some(cx.new(|cx| OverviewView::new(window, cx)));
                }
            }
            Destination::Applications => {
                if self.apps.is_none() {
                    self.apps = Some(cx.new(|cx| AppsView::new(window, cx)));
                }
            }
            Destination::Performance => {
                if self.performance.is_none() {
                    self.performance = Some(cx.new(|cx| PerformanceView::new(window, cx)));
                }
            }
            Destination::Settings => {
                if self.settings.is_none() {
                    self.settings = Some(cx.new(|cx| SettingsView::new(window, cx)));
                }
            }
            Destination::Storage => {
                if self.storage.is_none() {
                    self.storage = Some(cx.new(|_| PlaceholderView::storage()));
                }
            }
            Destination::History => {
                if self.history.is_none() {
                    self.history = Some(cx.new(PlaceholderView::history));
                }
            }
        }
        // Live counters poll only while their page is on screen.
        if let Some(performance) = self.performance.clone() {
            let visible = to == Destination::Performance;
            performance.update(cx, |view, cx| view.set_visible(visible, cx));
        }
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.collapsed = !self.collapsed;
        let core = crate::runtime::core(cx);
        let prefs = cx.global_mut::<Preferences>();
        prefs.sidebar_collapsed = self.collapsed;
        prefs.clone().save(&core);
        cx.notify();
    }

    fn nav_item(&self, dest: Destination, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let active = self.active == dest;
        let collapsed = self.collapsed;
        div()
            .id(SharedString::from(format!("nav-{}", dest.label())))
            .h(metrics::ROW_H)
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(metrics::RADIUS)
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(if active { p.text_strong } else { p.text })
            .when(active, |this| this.bg(p.sidebar_selection).font_weight(FontWeight::MEDIUM))
            .when(!active, |this| this.hover(|style| style.bg(p.fill)))
            .when(collapsed, |this| this.justify_center().px_0())
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(format!(
                    "{}  ({})",
                    dest.label(),
                    dest.shortcut()
                ))
                .build(window, cx)
            })
            .child(Icon::new(dest.icon()).text_color(if active { p.accent } else { p.text_muted }))
            .when(!collapsed, |this| this.child(crate::ui::truncate(dest.label())))
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(dest, window, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let width = if self.collapsed { px(64.) } else { metrics::SIDEBAR_W };
        let admin = cyron_core::mft::is_elevated();
        div()
            .w(width)
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.line_soft)
            .px_2()
            .pt_4()
            .pb_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pb_4()
                    .when(self.collapsed, |this| this.justify_center().px_0())
                    .child(
                        div()
                            .size(px(26.))
                            .rounded(metrics::RADIUS_SM)
                            .bg(p.accent_fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.on_accent)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(13.))
                            .child("C"),
                    )
                    .when(!self.collapsed, |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_strong)
                                        .child("Cyron"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.text_faint)
                                        .child(if admin { "Administrator" } else { "Standard user" }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(Destination::PRIMARY.map(|dest| self.nav_item(dest, cx))),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.nav_item(Destination::Settings, cx))
                    .child(
                        div()
                            .id("toggle-sidebar")
                            .h(px(30.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(metrics::RADIUS)
                            .cursor_pointer()
                            .hover(|style| style.bg(p.fill))
                            .child(Icon::new(IconName::PanelLeft).text_color(p.text_faint))
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new("Collapse sidebar  (Ctrl+B)")
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    ),
            )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let content = match self.active {
            Destination::Home => self.overview.clone().map(|v| v.into_any_element()),
            Destination::Applications => self.apps.clone().map(|v| v.into_any_element()),
            Destination::Performance => self.performance.clone().map(|v| v.into_any_element()),
            Destination::Settings => self.settings.clone().map(|v| v.into_any_element()),
            Destination::Storage => self.storage.clone().map(|v| v.into_any_element()),
            Destination::History => self.history.clone().map(|v| v.into_any_element()),
        };
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &GoHome, w, cx| this.navigate(Destination::Home, w, cx)))
            .on_action(cx.listener(|this, _: &GoApplications, w, cx| {
                this.navigate(Destination::Applications, w, cx)
            }))
            .on_action(cx.listener(|this, _: &GoStorage, w, cx| this.navigate(Destination::Storage, w, cx)))
            .on_action(cx.listener(|this, _: &GoPerformance, w, cx| {
                this.navigate(Destination::Performance, w, cx)
            }))
            .on_action(cx.listener(|this, _: &GoHistory, w, cx| this.navigate(Destination::History, w, cx)))
            .on_action(cx.listener(|this, _: &GoSettings, w, cx| this.navigate(Destination::Settings, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .size_full()
            .flex()
            .bg(p.bg)
            .text_color(p.text)
            .font_family("Segoe UI Variable Text")
            .text_size(px(13.))
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().children(content))
    }
}
