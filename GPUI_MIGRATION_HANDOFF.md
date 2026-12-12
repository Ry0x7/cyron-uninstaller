# Handoff: Tauri/WebView → GPUI migration (in progress, uncommitted)

Status on 2026-12-11. Everything below is **uncommitted on `main`**. The tree does not build yet.

## What the user asked for and decided

- Request: "Improve UI UX and move into GPUI instead of Tauri and Webview."
- Decisions (asked and answered):
  1. **Hard cutover now.** Remove Tauri and React in this change. Views that are not ported yet are missing until they are.
  2. **Component layer: gpui-component**, used through the umbrella crate `gpui-kit 0.13` (see the dependency note below).
  3. **Views to port first:** Home (Overview), Applications, Performance, Settings.
- The user's global rule: no AI co-author or attribution lines in commits or PRs. Project rule: never rebase and never force-push. Merge commits only (AGENTS.md).

## Layout so far

```
Cargo.toml                 workspace root (members: crates/cyron-core, crates/cyron; default member: cyron)
Cargo.lock                 moved from src-tauri/
assets/icons/              moved from src-tauri/icons
crates/cyron-core/         former src-tauri: backend lib `cyron_core`, plus its tests/, examples/ and nsis/
crates/cyron/              new GPUI binary `cyron.exe`
target/                    moved from src-tauri/target (ignored)
```

Removed with `git rm`: `src-tauri/{gen,capabilities,tauri*.conf.json,build.rs,src/main.rs}`.
**Still present but now dead:** `src/` (React), `package.json`, `vite.config.ts`, `tests/desktop/*` (WebDriver E2E), `scripts/preview/mock-tauri.js`, and every npm script that references `src-tauri`. CI (`.github/workflows/*.yml`), docs (AGENTS.md, ARCHITECTURE.md, BUILD_AND_SIGNING.md and others) and the NSIS/MSI packaging still describe Tauri.

## Backend (crates/cyron-core): done, compiles

`node scripts/msvc-env.mjs cargo check -p cyron-core --all-targets` passed, after `tests/mcp_stdio.rs` moved to `crates/cyron/tests/` because it needs the binary.

- `Cargo.toml`: package `cyron-core`, lib `cyron_core`. All `tauri*` dependencies and `tauri-build` removed; `futures-channel` added. The release profile moved to the workspace root.
- New `src/host.rs` replaces `tauri::AppHandle`:
  - `Host::from_environment()` uses `%APPDATA%\dev.cyron.uninstaller` (same folder as before, so data carries over).
  - `host.path().app_data_dir()` keeps the old call shape.
  - `host.emit(name, payload)` sends `HostEvent { name, payload: Box<dyn Any + Send> }` to a sink set with `set_event_sink`. Receivers downcast the payload.
  - `host::spawn_blocking` (a thread plus a oneshot) replaces `tauri::async_runtime::spawn_blocking`.
- A mechanical rewrite across `src/*.rs`: `#[tauri::command]` removed, `tauri::AppHandle` → `crate::host::Host`, `State<'_, AppState>` → `&AppState`, `use tauri::...` removed.
- `commands::restart_with_administrator_mode(owner_hwnd: isize, state, elevated)` now calls `std::process::exit(0)` on success. It previously took a `WebviewWindow`.
- `lib.rs`: Tauri `run()` removed. New `pub fn initial_startup_route(args) -> Result<Option<StartupRoute>, String>` (the admin-restart handshake, then CLI parsing). `StartupRouteSlot::{new, begin, store_latest, take}` are now `pub`. Added `pub mod host`.
- Tests and examples: `cyron_lib` → `cyron_core` via sed.
- Commands are still `async fn(..., state: &AppState)`. Call them from GPUI as `async move { commands::x(&core.state, ...).await }` with `core: Arc<Core>` moved into the block, which makes the future `'static`.

## GPUI app (crates/cyron): written, does not compile yet

Dependencies: `cyron-core`, `gpui-kit = "0.13"`, `futures-channel`, `futures-util` (no default features), `serde`, `serde_json`, `windows-sys 0.101` (Foundation, Security, Storage_FileSystem, System_IO, System_Pipes, System_Threading). The build dependency `winresource` provides the icon and VERSIONINFO, with the same strings as the old `tauri-winres` metadata.

Files:
- `main.rs`: `--mcp` → `cyron_core::mcp::run_stdio()`. Then `initial_startup_route`, then `instance::acquire`, then `runtime::start`, then search index `start_load`, then `gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(...)`. Window 1320×860, minimum 1000×680, title "Cyron Uninstaller". Uses `gpui_kit::open_window(...)`, which returns a Task, so it calls `.detach()`.
- `instance.rs`: single instance through the named pipe `\\.\pipe\dev.cyron.uninstaller.<session>.<user>`, created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so creating the pipe is the lock. A second launch writes its args as JSON and exits. If forwarding fails, it opens its own window.
- `runtime.rs`: `Core { host, state }`, global `CoreHandle(Arc<Core>)`, `AppEvent::{Host(HostEvent), Route(Option<StartupRoute>)}`. `run(cx, future, done)` runs the future on the background executor, applies the result to the view, and calls `cx.notify()`. `Preferences { theme, sidebar_collapsed }` is saved to `%APPDATA%\dev.cyron.uninstaller\ui-preferences.json`; it was localStorage before.
- `theme.rs`: palette from `src/styles/tokens.css` (light and dark), `ThemePreference {System, Light, Dark}`, and `apply()`, which sets the `Palette` global and the gpui-component `Theme` colors. It sets `theme.radius_lg`; whether that field exists is unverified.
- `format.rs`: port of `format.ts` with unit tests.
- `ui.rs`: page_header, section_title, card, muted, mono, truncate, badge, stat, meter, pressure_color, banner, empty_state, key_value, segmented, inline_error, skeleton.
- `shell.rs`: `Workspace` with a source-list sidebar (Home, Applications, Storage & Cleanup, Performance, History & Recovery; Settings in the footer; collapsible), key bindings Ctrl+1…5, Ctrl+, and Ctrl+B, lazy view entities, and an event drain. Startup routes map as follows: `uninstaller` → Applications (`focus_app`), `analyzer` → Storage, `overview` + force-delete/find-locks/kill → Home (`show_route_notice`). It calls `performance.set_visible()` so live polling runs only while that page is on screen.
- `views/placeholder.rs`: the Storage page states that its tools are not ported yet. The History page is a **working Recovery list** (`list_quarantine` / `restore_quarantine`); keep it so quarantined files stay restorable.
- `views/{overview,apps,performance,settings}.rs`: **stubs only**. Required hooks: `AppsView::on_host_event`, `AppsView::focus_app`, `OverviewView::show_route_notice`, `PerformanceView::set_visible`.

## Known build problems to fix first

1. **Windows os error 206 ("filename or extension is too long")** with the default `target/`. Cargo 1.100 uses the new build-dir layout and passes about 334 `-L dependency=...\build\<crate>\<hash>\out` paths. Building with `CARGO_TARGET_DIR='E:\ct'` works around it (`E:\ct` can be deleted). Needs a durable fix: a short `build-dir` / `target-dir` in `.cargo/config.toml`, or another solution. CI paths are longer, so check there too.
2. Compile errors from the last `E:\ct` build:
   - `ProcessIdToSessionId` is not in `Win32::System::Threading` in windows-sys 0.101. Find the right module, or add the `Win32_System_RemoteDesktop` feature.
   - Missing trait imports: `.child` needs `ParentElement` (the stubs import only `div`), and `.id(...)` needs `InteractiveElement`. Import `gpui_kit::prelude::*` or the specific traits.
   - Unused `ButtonVariants` import in placeholder.rs.

## Verified API facts (gpui-kit 0.13 / gpui-pre 0.3.16)

- Do **not** depend on `gpui 0.3.0` directly. gpui-component 0.13 uses `gpui-pre =0.3.16`, which needs a platform supplied; `gpui-kit` bundles it. A probe window built with gpui-kit 0.13 opened and ran on this machine.
- `gpui_kit::*` re-exports gpui. Components are under `gpui_kit::component::*` and icons under `gpui_kit::assets::IconName` (full Lucide set; variant = kebab file name → PascalCase, e.g. `RotateCcwClock`, `Trash`). There is no `History` or `Trash2` icon.
- `gpui_kit::init(cx)`. `gpui_kit::open_window(opts, cx, |w, cx| cx.new(...)) -> Task<Result<..>>` wraps the view in `Root`, which renders the dialog and notification layers.
- `Context::spawn(async move |weak, cx| ..)`, `cx.background_spawn(fut)` (the `AppContext` trait), `cx.spawn_in(window, ..)`, `this.update_in(cx, |v, window, cx| ..)`, `cx.background_executor().timer(dur)`, `window.activate_window()`, `cx.observe_window_appearance(window, ..)`.
- `Button::new(id).label().primary()/danger()/ghost` via `ButtonVariants`, plus `.small()` (`Sizable`), `.loading()`, `.tooltip()`, `.on_click()`. Also `Switch::new(id).checked().label()`. `WindowExt`: `open_dialog`, `open_alert_dialog` (the builder is `Fn` and re-runs, so keep state in entities), `push_notification`. `Theme::change(ThemeMode, window, cx)`, `Theme::global_mut(cx)` (derefs to `ThemeColor`). Also available: `uniform_list(id, count, |range, w, cx| ..)`, `canvas(prepaint, paint)` with `PathBuilder::stroke/fill`, and `window.paint_path`.
- Source to grep: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/{gpui-kit,gpui-component,gpui-base,gpui-pre}-*`.

## Backend calls each remaining view needs

- **Home:** `list_volumes()`, `get_system_specs()`, `get_history(host)`.
- **Applications:** `list_installed_apps(host, &state)`, `prepare_uninstall` / `execute_uninstall`, `discover_app_processes` / `terminate_app_processes`, `scan_app_leftovers` / `clean_app_leftovers` (leftover cleaning is gated by read-only mode), batch `prepare` / `execute` / `cancel_batch_uninstall` (progress event `"cyron-batch-uninstall-progress"` with a `serde_json::Value` payload), and `prepare` / `execute_store_uninstall`. The React reference is `src/features/uninstaller/{Uninstaller,AppDrawer,UninstallWizard}.tsx` plus `uninstallCopy.ts` for the safety wording.
- **Performance:** `sample_live_performance(Some(true))` once per second while visible; `prepare_end_task` / `execute_end_task(force)`; `reveal_path`.
- **Settings:** theme; `get` / `set_cleanup_mode` (read-only defaults to on); `get_administrator_mode` and `restart_with_administrator_mode(hwnd, ..)` (needs the raw HWND from the GPUI window); `get` / `set` / `repair_explorer_integration`; `list_startup_items` / `set_startup_item_enabled`; About and links through `perf::open_supported_tool("support" | "repository")`.

## Regressions to resolve or document before merge

- In-app **signed updater** (`tauri-plugin-updater`) is gone. Plan: add a "releases" URL to `open_supported_tool` as a stopgap, or build a minisign-verified updater. AGENTS.md invariant 10 must be updated either way.
- **Installer packaging** (NSIS/MSI via the Tauri bundler) is gone. Ported: `packaging/windows/cyron.nsi` and `cyron.wxs`, built by `scripts/package-windows.mjs`. The GPUI app ships as a separate product, "Cyron Uninstaller GPUI", that installs beside the Tauri-era app; GPUI releases attach the v0.2.10 `latest.json` unchanged so 0.2.x installs are never updated onto it.
- **Desktop E2E** (WebDriver/UIA, `tests/desktop`) no longer applies. GPUI's UI Automation and screen-reader support is limited, which is an accessibility regression compared with WebView2.
- Not yet ported: Storage & Cleanup (Cleaner, Analyzer, Duplicates, Search), Activity, Hunter Mode, the Explorer modals (force delete, find locks, kill process), the Startup tab and Diagnose.
- Docs to rewrite: AGENTS.md (stack, IPC invariant 1, commands, gotchas such as the WebView2 cache), ARCHITECTURE, BUILD_AND_SIGNING, DESIGN (components), README, and CI workflows. Also remove `package.json` and React once nothing depends on them.

## Suggested next steps

1. Fix the two build problems, then `cargo run -p cyron` and confirm the shell opens and navigates.
2. Port Settings, then Home, then Performance, then Applications (largest; keep the review-first wizard and the exact safety copy).
3. Delete the React/Vite frontend and npm Tauri scripts. Update CI to `cargo test --workspace` plus `cargo build -p cyron --release`.
4. Update AGENTS.md and the docs, then commit on a branch. Open a draft PR, with no AI attribution.
