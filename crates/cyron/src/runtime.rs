//! The bridge between GPUI views and the backend.
//!
//! The Tauri build crossed a JSON IPC boundary for every call. Here a view
//! calls `cyron_core::commands::*` directly on GPUI's background executor and
//! gets the typed result back on the UI thread. The safety model does not
//! move: plans, confirmations and read-only mode still live in `AppState`.

use cyron_core::commands;
use cyron_core::explorer::StartupRoute;
use cyron_core::host::{Host, HostEvent};
use cyron_core::AppState;
use futures_channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use gpui_kit::{App, AppContext, Context, Global};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use crate::theme::ThemePreference;

pub struct Core {
    pub host: Host,
    pub state: AppState,
}

#[derive(Clone)]
pub struct CoreHandle(pub Arc<Core>);

impl Global for CoreHandle {}

/// Everything that reaches the window from another thread.
pub enum AppEvent {
    /// Progress a backend command emitted through its `Host`.
    Host(HostEvent),
    /// A second launch (shell verb, shortcut) reached this window. It brings
    /// the window forward and, when its command line named a view, opens it.
    Route(Option<StartupRoute>),
}

/// Creates the shared core and the receiver the workspace drains.
pub fn start(route: Option<StartupRoute>) -> (Arc<Core>, UnboundedSender<AppEvent>, UnboundedReceiver<AppEvent>) {
    let host = Host::from_environment();
    let mut state = AppState::default();
    state.startup_route = Arc::new(std::sync::Mutex::new(
        cyron_core::StartupRouteSlot::new(route),
    ));
    let (sender, receiver) = unbounded();
    let sink = sender.clone();
    host.set_event_sink(move |event| {
        let _ = sink.unbounded_send(AppEvent::Host(event));
    });
    (Arc::new(Core { host, state }), sender, receiver)
}

pub fn core(cx: &App) -> Arc<Core> {
    cx.global::<CoreHandle>().0.clone()
}

/// Runs `work` on the background executor and hands its result to `done` on
/// the UI thread, then re-renders the view. If the view is gone by then (the
/// user navigated away and it was dropped) the result is discarded.
pub fn run<V, T, F>(
    cx: &mut Context<V>,
    work: F,
    done: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) where
    V: 'static,
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let task = cx.background_spawn(work);
    cx.spawn(async move |this, cx| {
        let value = task.await;
        let _ = this.update(cx, |view, cx| {
            done(view, value, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Lets one action the user just confirmed through, then puts cleaning back
/// the way it was. For actions that remove nothing, like putting settings
/// entries back; removals ask for "Allow cleaning" themselves.
pub struct AllowOnce(Arc<Core>, bool);

impl AllowOnce {
    pub fn new(core: &Arc<Core>) -> Self {
        let was_off = commands::get_cleanup_mode(&core.state);
        commands::set_cleanup_mode(&core.state, false);
        Self(core.clone(), was_off)
    }
}

impl Drop for AllowOnce {
    fn drop(&mut self) {
        commands::set_cleanup_mode(&self.0.state, self.1);
    }
}

/* ------------------------------------------------------------ preferences */

/// Window-only preferences. The former build kept these in WebView
/// localStorage; they now live beside Cyron's other data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub theme: ThemePreference,
    pub sidebar_collapsed: bool,
    /// Settings > Safety > Show advanced tools. Off by default: expert tools
    /// (disk map, processes, hardware, activity log) stay one level down.
    pub show_advanced: bool,
    /// Leave hidden and system files out of the disk tools.
    pub skip_hidden: bool,
    /// Folders the disk tools never look in.
    pub excluded: Vec<String>,
    /// Extra folders to look for coding projects in.
    pub project_folders: Vec<String>,
}

impl Global for Preferences {}

fn preferences_path(core: &Core) -> Option<PathBuf> {
    core.host
        .path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("ui-preferences.json"))
}

impl Preferences {
    /// A missing or unreadable file means defaults; it never blocks startup.
    pub fn load(core: &Core) -> Self {
        preferences_path(core)
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Settings back to their defaults. Project folders are a list the user
    /// built on another screen, so they stay.
    pub fn reset(&mut self) {
        *self = Self { project_folders: std::mem::take(&mut self.project_folders), ..Self::default() };
    }

    pub fn save(&self, core: &Core) {
        let Some(path) = preferences_path(core) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, raw);
        }
    }
}
