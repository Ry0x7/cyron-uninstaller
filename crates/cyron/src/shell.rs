//! The window: source-list sidebar, the active destination, and keyboard
//! navigation (Ctrl+1…6 for destinations, Ctrl+, for Settings, Ctrl+K to
//! find a file).
//!
//! The sidebar follows the redesign: five places named for what people want
//! (Overview, Free up space, Apps, Leftovers, Speed), then Recently removed,
//! Settings and Support Cyron at the bottom.

use cyron_core::explorer::StartupRoute;
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, TitleBar, WindowExt, TITLE_BAR_HEIGHT};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    actions, deferred, div, img, px, transparent_black, App, AppContext, Context, Entity,
    FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, MouseButton,
    MouseUpEvent, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, WindowControlArea,
};

use crate::runtime::{AppEvent, Preferences};
use crate::theme::{metrics, PaletteExt};
use crate::views::{
    apps::AppsView, overview::OverviewView, performance::{OpenStorage, PerformanceView},
    find_file::FindFile, free_space::FreeSpaceView, leftovers::LeftoversView, removed::RemovedView, settings::SettingsView,
    storage::{disk_map::DiskMapView, duplicates::DuplicatesView, projects::ProjectsView}, target_dialog::{self, Job},
};

/// A deeper storage tool, shown in place of Free up space until it's closed.
/// Each opens fresh: what it found last time may no longer be true.
#[derive(Clone)]
enum StorageTool {
    DiskMap(Entity<DiskMapView>),
    Duplicates(Entity<DuplicatesView>),
    Projects(Entity<ProjectsView>),
}

actions!(
    cyron,
    [
        GoHome,
        GoApplications,
        GoStorage,
        GoLeftovers,
        GoPerformance,
        GoHistory,
        GoSettings,
        OpenFindFile,
        OpenDiskMap,
        OpenDuplicates,
        OpenProjects,
        CloseStorageTool,
        ToggleSidebar
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-1", GoHome, None),
        KeyBinding::new("ctrl-2", GoStorage, None),
        KeyBinding::new("ctrl-3", GoApplications, None),
        KeyBinding::new("ctrl-4", GoLeftovers, None),
        KeyBinding::new("ctrl-5", GoPerformance, None),
        KeyBinding::new("ctrl-6", GoHistory, None),
        KeyBinding::new("ctrl-,", GoSettings, None),
        KeyBinding::new("ctrl-k", OpenFindFile, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Home,
    Applications,
    Storage,
    Leftovers,
    Performance,
    History,
    Settings,
}

impl Destination {
    const PRIMARY: [Destination; 5] = [
        Destination::Home,
        Destination::Storage,
        Destination::Applications,
        Destination::Leftovers,
        Destination::Performance,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Overview",
            Self::Applications => "Apps",
            Self::Storage => "Free up space",
            Self::Leftovers => "Leftovers",
            Self::Performance => "Speed",
            Self::History => "Recently removed",
            Self::Settings => "Settings",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Home => IconName::House,
            Self::Applications => IconName::LayoutGrid,
            Self::Storage => IconName::HardDrive,
            Self::Leftovers => IconName::Unplug,
            Self::Performance => IconName::Gauge,
            Self::History => IconName::RotateCcwClock,
            Self::Settings => IconName::Settings,
        }
    }

    fn shortcut(self) -> &'static str {
        match self {
            Self::Home => "Ctrl+1",
            Self::Storage => "Ctrl+2",
            Self::Applications => "Ctrl+3",
            Self::Leftovers => "Ctrl+4",
            Self::Performance => "Ctrl+5",
            Self::History => "Ctrl+6",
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
    storage: Option<Entity<FreeSpaceView>>,
    storage_tool: Option<StorageTool>,
    leftovers: Option<Entity<LeftoversView>>,
    history: Option<Entity<RemovedView>>,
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
            storage_tool: None,
            leftovers: None,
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
                        if let Some(storage) = workspace.storage.clone() {
                            storage.update(cx, |storage, cx| storage.on_host_event(&event, cx));
                        }
                        match &workspace.storage_tool {
                            Some(StorageTool::DiskMap(map)) => {
                                map.update(cx, |map, cx| map.on_host_event(&event, cx))
                            }
                            Some(StorageTool::Duplicates(view)) => {
                                view.update(cx, |view, cx| view.on_host_event(&event, cx))
                            }
                            _ => {}
                        }
                        if let Some(leftovers) = workspace.leftovers.clone() {
                            leftovers.update(cx, |view, cx| view.on_host_event(&event, cx));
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

    /// Opens what a shortcut or Explorer's right-click menu asked for.
    fn open_route(&mut self, route: StartupRoute, window: &mut Window, cx: &mut Context<Self>) {
        // A question left open belongs to the screen being left. The first frame
        // has to exist before a dialog can sit on it, so these wait for it.
        window.defer(cx, |window, cx| window.close_all_dialogs(cx));
        if let (Some(action), Some(path)) = (route.action.as_deref(), route.path.clone()) {
            let job = match action {
                "force-delete" => Some(Job::Delete),
                "find-locks" => Some(Job::WhoUses),
                "kill-process" => Some(Job::CloseProgram),
                _ => None,
            };
            if let Some(job) = job {
                self.navigate(Destination::Home, window, cx);
                window.defer(cx, move |window, cx| target_dialog::open(job, path, window, cx));
                return;
            }
        }
        match route.view.as_str() {
            "uninstaller" | "applications" => {
                self.navigate(Destination::Applications, window, cx);
                match (self.apps.clone(), route.target_app_id, route.path) {
                    (Some(apps), Some(target), _) => apps.update(cx, |apps, cx| apps.focus_app(target, cx)),
                    // Right-clicked a program that Windows has no entry for.
                    (_, None, Some(path)) => window.defer(cx, move |window, cx| {
                        window.close_sheet(cx);
                        window.open_alert_dialog(cx, move |dialog, _, _| {
                            let file = path.clone();
                            dialog
                                .confirm()
                                .title("This isn't an installed app")
                                .description("Windows has no uninstaller for it. You can remove the file itself.")
                                .ok_text("Remove the file")
                                .on_ok(move |_, window, cx| {
                                    let file = file.clone();
                                    window.defer(cx, move |window, cx| {
                                        target_dialog::open(Job::Delete, file, window, cx)
                                    });
                                    true
                                })
                        });
                    }),
                    _ => {}
                }
            }
            "performance" => self.navigate(Destination::Performance, window, cx),
            "settings" => self.navigate(Destination::Settings, window, cx),
            "analyzer" if route.subview.as_deref() == Some("duplicates") => {
                self.open_duplicates(route.path, window, cx)
            }
            "analyzer" if route.subview.as_deref() == Some("storage") => {
                self.open_projects(route.path, window, cx)
            }
            "analyzer" => self.open_disk_map(route.path, window, cx),
            "duplicates" => self.open_duplicates(route.path, window, cx),
            "storage" | "cleaner" => self.navigate(Destination::Storage, window, cx),
            "search" => FindFile::open(window, cx),
            "leftovers" | "health" => self.navigate(Destination::Leftovers, window, cx),
            "history" | "recovery" | "activity" => self.navigate(Destination::History, window, cx),
            _ => {
                self.navigate(Destination::Home, window, cx);
                if let Some(overview) = self.overview.clone() {
                    overview.update(cx, |overview, cx| overview.show_route_notice(&route, cx));
                }
            }
        }
    }

    fn open_disk_map(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Destination::Storage, window, cx);
        self.storage_tool = Some(StorageTool::DiskMap(cx.new(|cx| {
            let mut view = DiskMapView::new(cx);
            if let Some(path) = path {
                view.scan(path, cx);
            }
            view
        })));
    }

    fn open_duplicates(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Destination::Storage, window, cx);
        self.storage_tool = Some(StorageTool::Duplicates(cx.new(|cx| {
            let mut view = DuplicatesView::new(window, cx);
            if let Some(path) = path {
                view.scan(path, cx);
            }
            view
        })));
    }

    fn open_projects(&mut self, only: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Destination::Storage, window, cx);
        self.storage_tool = Some(StorageTool::Projects(cx.new(|cx| ProjectsView::new(only, cx))));
    }

    pub fn navigate(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        // The box being typed in may leave with the old screen, and the keyboard
        // shortcuts only work while something on screen has the focus.
        self.focus.focus(window, cx);
        self.active = to;
        self.storage_tool = None;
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
                    let performance = cx.new(|cx| PerformanceView::new(window, cx));
                    cx.subscribe_in(&performance, window, |this, _, _: &OpenStorage, window, cx| {
                        this.navigate(Destination::Storage, window, cx)
                    })
                    .detach();
                    self.performance = Some(performance);
                }
            }
            Destination::Settings => {
                if self.settings.is_none() {
                    self.settings = Some(cx.new(|cx| SettingsView::new(window, cx)));
                }
            }
            Destination::Storage => {
                if self.storage.is_none() {
                    self.storage = Some(cx.new(|cx| FreeSpaceView::new(window, cx)));
                }
            }
            Destination::Leftovers => {
                // An uninstall may have left something since the last visit.
                match self.leftovers.clone() {
                    Some(leftovers) => leftovers.update(cx, |view, cx| view.check(cx)),
                    None => self.leftovers = Some(cx.new(|cx| LeftoversView::new(window, cx))),
                }
            }
            Destination::History => {
                // A clean may have added a batch since the last visit.
                match self.history.clone() {
                    Some(history) => history.update(cx, |view, cx| view.reload(cx)),
                    None => self.history = Some(cx.new(|cx| RemovedView::new(window, cx))),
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

    /// A sidebar row that does something instead of switching pages.
    fn action_item(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        tooltip: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let p = *cx.palette();
        let collapsed = self.collapsed;
        div()
            .id(id)
            .h(metrics::ROW_H)
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(metrics::RADIUS)
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(p.text)
            .hover(|style| style.bg(p.fill))
            .when(collapsed, |this| this.justify_center().px_0())
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
            })
            .child(Icon::new(icon).text_color(p.text_muted))
            .when(!collapsed, |this| this.child(crate::ui::truncate(label)))
    }

    /// Find a file sits above the places: it searches the whole PC, so it
    /// belongs to none of them.
    fn find_item(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let collapsed = self.collapsed;
        div().pb_3().child(
            self.action_item(
                "find-file",
                IconName::Search,
                "Find a file",
                "Find a file by name  (Ctrl+K)",
                cx,
            )
            .bg(p.surface)
            .border_1()
            .border_color(p.line)
            .when(!collapsed, |this| {
                this.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.text_faint)
                        .child("Ctrl+K"),
                )
            })
            .on_click(|_, window, cx| FindFile::open(window, cx)),
        )
    }

    fn support_item(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.action_item(
            "support-cyron",
            IconName::HeartHandshake,
            "Support Cyron",
            "Opens Cyron's Ko-fi page in your browser",
            cx,
        )
        .on_click(|_, _, _| {
            let _ = cyron_core::commands::open_performance_settings("support".into());
        })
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
            .pb_3()
            .child(
                // The top of the window, so it moves the window like a title bar.
                div()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_up(MouseButton::Right, show_window_menu)
                    .pt_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pb_4()
                    .when(self.collapsed, |this| this.justify_center().px_0())
                    .child(img(crate::assets::LOGO).size(px(26.)).flex_none())
                    .when(!self.collapsed, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .min_w_0()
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
                        .child(self.toggle_button(cx))
                    }),
            )
            .when(self.collapsed, |this| {
                this.child(div().flex().justify_center().pb_3().child(self.toggle_button(cx)))
            })
            .child(self.find_item(cx))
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
                    .pt_2()
                    .border_t_1()
                    .border_color(p.line_soft)
                    .child(self.nav_item(Destination::History, cx))
                    .child(self.nav_item(Destination::Settings, cx))
                    .child(self.support_item(cx)),
            )
    }

    /// Collapse or expand, at the top of the sidebar beside the app name,
    /// where it stays in the same place in both states.
    fn toggle_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let collapsed = self.collapsed;
        div()
            .id("toggle-sidebar")
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(metrics::RADIUS_SM)
            .cursor_pointer()
            // Keeps a press on it from moving the window.
            .occlude()
            .hover(|style| style.bg(p.fill))
            .child(
                Icon::new(if collapsed { IconName::PanelLeftOpen } else { IconName::PanelLeftClose })
                    .text_color(p.text_muted),
            )
            .tooltip(move |window, cx| {
                let label = if collapsed {
                    "Expand sidebar  (Ctrl+B)"
                } else {
                    "Collapse sidebar  (Ctrl+B)"
                };
                gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let content = match self.active {
            Destination::Home => self.overview.clone().map(|v| v.into_any_element()),
            Destination::Applications => self.apps.clone().map(|v| v.into_any_element()),
            Destination::Performance => self.performance.clone().map(|v| v.into_any_element()),
            Destination::Settings => self.settings.clone().map(|v| v.into_any_element()),
            Destination::Storage => match self.storage_tool.clone() {
                Some(StorageTool::DiskMap(view)) => Some(view.into_any_element()),
                Some(StorageTool::Duplicates(view)) => Some(view.into_any_element()),
                Some(StorageTool::Projects(view)) => Some(view.into_any_element()),
                None => self.storage.clone().map(|v| v.into_any_element()),
            },
            Destination::Leftovers => self.leftovers.clone().map(|v| v.into_any_element()),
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
            .on_action(cx.listener(|this, _: &GoLeftovers, w, cx| {
                this.navigate(Destination::Leftovers, w, cx)
            }))
            .on_action(cx.listener(|_, _: &OpenFindFile, w, cx| FindFile::open(w, cx)))
            .on_action(cx.listener(|this, _: &OpenDiskMap, w, cx| this.open_disk_map(None, w, cx)))
            .on_action(cx.listener(|this, _: &OpenDuplicates, w, cx| this.open_duplicates(None, w, cx)))
            .on_action(cx.listener(|this, _: &OpenProjects, w, cx| this.open_projects(None, w, cx)))
            .on_action(cx.listener(|this, _: &CloseStorageTool, w, cx| {
                this.navigate(Destination::Storage, w, cx)
            }))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(TITLE_BAR_HEIGHT)
                            .flex_none()
                            .window_control_area(WindowControlArea::Drag)
                            .on_mouse_up(MouseButton::Right, show_window_menu),
                    )
                    .child(div().flex_1().min_h_0().children(content)),
            )
            .child(window_buttons(window, cx))
    }
}

/// Minimize, maximize and close. Windows itself handles the presses, so snap
/// layouts work. Painted above sheets and dialogs, which cover the whole window.
fn window_buttons(window: &Window, cx: &App) -> impl IntoElement {
    let p = cx.palette();
    let bar = TitleBar::new()
        .pl_0()
        .bg(transparent_black())
        .border_color(transparent_black())
        .text_color(if window.is_window_active() { p.text } else { p.text_faint });
    // Without `occlude` the title bar under them takes their presses.
    deferred(div().absolute().top_0().right_0().occlude().child(bar)).with_priority(gpui_kit::base::TOP_PRIORITY)
}

/// Windows opens the window menu (Move, Size, Close) by itself only on a title
/// bar it draws.
fn show_window_menu(_: &MouseUpEvent, _: &mut Window, _: &mut App) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, PostMessageW};
    /// What the taskbar sends a window for the same menu.
    const WM_POPUPSYSTEMMENU: u32 = 0x0313;
    let mut at = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut at);
        // The press has just brought this window to the front.
        PostMessageW(GetForegroundWindow(), WM_POPUPSYSTEMMENU, 0, ((at.y << 16) | (at.x & 0xffff)) as isize);
    }
}
