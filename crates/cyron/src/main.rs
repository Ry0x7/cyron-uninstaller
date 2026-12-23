// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps_model;
mod speed_model;
mod storage_model;
mod assets;
mod category;
mod components;
mod format;
mod free_space_model;
mod instance;
mod leftovers_model;
mod plain_copy;
mod review_sheet;
mod runtime;
mod safety;
mod scan_summary;
mod shell;
mod theme;
mod ui;
mod views;

use gpui_kit::{
    px, size, AppContext, Bounds, SharedString, TitlebarOptions, WindowBounds, WindowOptions,
};

use runtime::{AppEvent, CoreHandle, Preferences};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // `cyron.exe --mcp` serves the local MCP interface over stdio instead of
    // opening the window.
    if args.get(1).map(String::as_str) == Some("--mcp") {
        std::process::exit(cyron_core::mcp::run_stdio());
    }

    // Windows starts Cyron this way after the person allows it to remove
    // leftovers that need an administrator. It does that one job and exits.
    if args.get(1).map(String::as_str) == Some(cyron_core::leftover_helper::HELPER_ARG) {
        std::process::exit(cyron_core::leftover_helper::main(&args[2..]));
    }

    // An administrator-mode restart waits here for the previous process to
    // exit, then opens on Settings → Safety. This runs before the
    // single-instance check so the relaunched copy becomes the primary.
    let route = match cyron_core::initial_startup_route(&args) {
        Ok(route) => route,
        Err(error) => {
            eprintln!("Could not restart Cyron: {error}");
            return;
        }
    };

    let primary = match instance::acquire(&args) {
        instance::Launch::Primary(primary) => primary,
        instance::Launch::Forwarded => return,
    };

    let (core, events_in, events_out) = runtime::start(route);
    primary.listen({
        let events_in = events_in.clone();
        move |args| {
            // Resolving an executable route reads the uninstall registry, so
            // it runs here on the listener thread, never on the UI thread.
            let route = cyron_core::explorer::parse_startup_args(&args);
            let _ = events_in.unbounded_send(AppEvent::Route(route));
        }
    });

    // Load the persisted search index in the background, as before.
    if let Ok(directory) = core.host.path().app_data_dir() {
        core.state.search_index.start_load(directory);
    }

    gpui_kit::application()
        .with_assets(assets::CyronAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            shell::bind_keys(cx);
            let preferences = Preferences::load(&core);
            let theme_preference = preferences.theme;
            cx.set_global(preferences);
            cx.set_global(CoreHandle(core));
            theme::apply(theme_preference, None, cx);

            let bounds = Bounds::centered(None, size(px(1320.), px(860.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1000.), px(680.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::from("Cyron Uninstaller")),
                    // The shell draws the bar in the app's own colours.
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                theme::apply(theme_preference, Some(window), cx);
                cx.new(|cx| shell::Workspace::new(events_out, window, cx))
            });
            // Without a window the app would keep running with nothing on
            // screen, so report why and quit instead.
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    report_startup_failure(&format!("{error:#}"));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

/// Tells the user the main window could not open. The console only exists in
/// debug builds, so release builds also show a message box.
fn report_startup_failure(reason: &str) {
    eprintln!("Cyron could not open its window: {reason}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let text = wide(&format!(
            "Cyron could not open its window.\n\n{reason}\n\nUpdating your graphics driver may help."
        ));
        let title = wide("Cyron Uninstaller");
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
}
