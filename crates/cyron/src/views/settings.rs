//! Settings: Appearance, Safety and About, in the redesign's three groups.
//!
//! Cyron looks for an update only when asked, and installs only a setup that
//! carries its own signature.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cyron_core::commands;
use cyron_core::explorer::ExplorerIntegrationStatus;
use cyron_core::updates::{self, Answer, Update};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, Context, FontWeight, IntoElement, ParentElement, PathPromptOptions,
    Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::components;
use crate::runtime::{self, core, Preferences};
use crate::theme::{self, metrics, PaletteExt, ThemePreference, Tone};
use crate::ui;

pub struct SettingsView {
    explorer: Option<ExplorerIntegrationStatus>,
    error: Option<(SharedString, SharedString)>,
    updating: Updating,
}

/// How far the Updates row has got.
enum Updating {
    NotAsked,
    Checking,
    Current,
    /// This release can't update itself, or this copy didn't come from the
    /// setup: the download page has the newest version.
    OnThePage(Option<String>),
    Ready(Update),
    Downloading(Arc<AtomicU64>),
}

impl SettingsView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self { explorer: None, error: None, updating: Updating::NotAsked };
        view.read_explorer(cx);
        view
    }

    fn read_explorer(&mut self, cx: &mut Context<Self>) {
        runtime::run(cx, async { commands::get_explorer_integration_status() }, |view, result, _| {
            view.explorer = result.ok();
        });
    }

    /// Also repairs: Windows' entries are written again for this copy of Cyron.
    fn set_explorer(&mut self, standard: bool, advanced: bool, cx: &mut Context<Self>) {
        self.error = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::set_explorer_integration(&core.state, standard, advanced) },
            |view, result, cx| {
                if let Err(reason) = result {
                    view.error = Some(("The right-click menu didn't change".into(), reason.into()));
                }
                view.read_explorer(cx);
            },
        );
    }

    fn ask_restart(&mut self, admin: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .title(if admin { "Restart as administrator?" } else { "Restart without administrator?" })
                .description(if admin {
                    "Cyron closes and opens again. Windows asks for your permission."
                } else {
                    "Cyron closes and opens again."
                })
                .ok_text("Restart")
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| view.restart(admin, cx));
                    true
                })
        });
    }

    fn restart(&mut self, admin: bool, cx: &mut Context<Self>) {
        // Windows shows its permission prompt over the window in front: this one.
        let owner =
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } as isize;
        // On success this never returns, because the new copy takes over.
        if let Err(reason) = commands::restart_with_administrator_mode(owner, &core(cx).state, admin) {
            self.error = Some(("Cyron didn't restart".into(), reason.into()));
        }
        cx.notify();
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.updating = Updating::Checking;
        runtime::run(
            cx,
            async { commands::check_for_updates().map(|answer| (answer, updates::installed_by_setup())) },
            |view, result, _| {
                view.updating = match result {
                    Ok((Answer::Current, _)) => Updating::Current,
                    Ok((Answer::Newer(update), true)) => Updating::Ready(update),
                    Ok((Answer::Newer(update), false)) => Updating::OnThePage(Some(update.version)),
                    Ok((Answer::NoFeed, _)) => Updating::OnThePage(None),
                    Err(reason) => {
                        view.error = Some(("Cyron couldn't look for updates".into(), reason.into()));
                        Updating::NotAsked
                    }
                }
            },
        );
        cx.notify();
    }

    fn ask_update(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, update) = (view.clone(), update.clone());
            dialog
                .confirm()
                .title(SharedString::from(format!("Update to version {}?", update.version)))
                .description(
                    "Cyron downloads it, checks that it's genuine, then closes and opens again. Your \
                     settings and history stay.",
                )
                .ok_text("Update")
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| view.update_now(update.clone(), cx));
                    true
                })
        });
    }

    fn update_now(&mut self, update: Update, cx: &mut Context<Self>) {
        self.error = None;
        let percent = Arc::new(AtomicU64::new(0));
        self.updating = Updating::Downloading(percent.clone());
        cx.notify();
        let (core, again) = (core(cx), update.clone());
        runtime::run(
            cx,
            async move { commands::download_update(&core.host, &update, &percent) },
            move |view, result, cx| {
                // On success this never returns, because the new version takes over.
                let result = result.and_then(|ready| commands::install_update(&runtime::core(cx).state, &ready));
                if let Err(reason) = result {
                    view.error = Some(("Cyron didn't update".into(), reason.into()));
                    view.updating = Updating::Ready(again);
                }
            },
        );
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let downloading = this.update(cx, |view, cx| {
                cx.notify();
                matches!(view.updating, Updating::Downloading(_))
            });
            if !downloading.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    fn update_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = |label: String| Button::new("settings-update").label(label).small().disabled(true).into_any_element();
        let (detail, control): (SharedString, AnyElement) = match &self.updating {
            Updating::NotAsked | Updating::Current => (
                if matches!(self.updating, Updating::Current) {
                    "You have the newest version.".into()
                } else {
                    "Cyron goes online only when you ask it to look.".into()
                },
                Button::new("settings-update")
                    .label("Check for updates")
                    .small()
                    .on_click(cx.listener(|view, _, _, cx| view.check_for_updates(cx)))
                    .into_any_element(),
            ),
            Updating::Checking => ("Asking GitHub for the newest version.".into(), busy("Checking".into())),
            Updating::OnThePage(version) => (
                match version {
                    Some(version) => format!("Version {version} is on the download page.").into(),
                    None => "The newest version is on the download page.".into(),
                },
                components::text_link("settings-updates", "Open the download page", None, cx)
                    .on_click(|_, _, _| {
                        let _ = commands::open_performance_settings("releases".into());
                    })
                    .into_any_element(),
            ),
            Updating::Ready(update) => {
                let picked = update.clone();
                (
                    format!("Version {} is ready to install.", update.version).into(),
                    Button::new("settings-update")
                        .label("Update")
                        .primary()
                        .small()
                        .on_click(cx.listener(move |view, _, window, cx| view.ask_update(picked.clone(), window, cx)))
                        .into_any_element(),
                )
            }
            Updating::Downloading(percent) => (
                "Downloading. Cyron closes and opens again when it's done.".into(),
                busy(format!("{}%", percent.load(Ordering::Relaxed))),
            ),
        };
        setting_row("Updates", detail, control, cx)
    }

    fn ask_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.open_alert_dialog(cx, |dialog, _, _| {
            dialog
                .confirm()
                .title("Reset settings?")
                .description(
                    "The theme follows Windows again, no folders are left out, and cleaning and advanced \
                     tools turn off. Your files, history and the right-click menu stay as they are.",
                )
                .ok_text("Reset")
                .on_ok(|_, window, cx| {
                    commands::set_cleanup_mode(&core(cx).state, true);
                    update_preferences(window, cx, Preferences::reset);
                    theme::apply(ThemePreference::System, Some(window), cx);
                    true
                })
        });
    }

    fn add_excluded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Leave out".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let _ = cx.update(|window, cx| {
                update_preferences(window, cx, |prefs| {
                    for path in paths {
                        let path = path.to_string_lossy().into_owned();
                        if !prefs.excluded.iter().any(|one| one.eq_ignore_ascii_case(&path)) {
                            prefs.excluded.push(path);
                        }
                    }
                })
            });
        })
        .detach();
    }
}

const THEMES: [ThemePreference; 3] = [
    ThemePreference::System,
    ThemePreference::Light,
    ThemePreference::Dark,
];

fn update_preferences(window: &mut Window, cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    let core = core(cx);
    let prefs = cx.global_mut::<Preferences>();
    change(prefs);
    prefs.clone().save(&core);
    // The sidebar and other screens read these too.
    window.refresh();
}

/// A setting: its name and one line on the left, its control on the right.
fn setting_row(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    div()
        .min_h(metrics::ROW_TALL)
        .py_2()
        .flex()
        .items_center()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(metrics::TEXT_BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_strong)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(detail.into()),
                ),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn group(title: &'static str, rows: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(ui::section_title(title, cx))
        .child(ui::card(cx).py_1().flex().flex_col().children(rows))
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = cx.global::<Preferences>().clone();
        let core = core(cx);
        let read_only = commands::get_cleanup_mode(&core.state);
        let admin = commands::get_administrator_mode();
        let selected = THEMES.iter().position(|t| *t == prefs.theme).unwrap_or(0);
        let labels: Vec<SharedString> = THEMES.iter().map(|t| t.label().into()).collect();

        let appearance = vec![setting_row(
            "Theme",
            "Light, dark, or the same as Windows.",
            ui::segmented(
                "theme",
                &labels,
                selected,
                |index, window, cx| {
                    let choice = THEMES[index];
                    update_preferences(window, cx, |prefs| prefs.theme = choice);
                    theme::apply(choice, Some(window), cx);
                },
                cx,
            )
            .into_any_element(),
            cx,
        )];

        let safety = vec![
            setting_row(
                "Allow cleaning",
                if read_only {
                    "Off. Cyron asks once before the first cleanup each time it opens."
                } else {
                    "On until Cyron closes. Every cleanup still shows a Review first."
                },
                Switch::new("allow-cleaning")
                    .checked(!read_only)
                    .accessibility_label("Allow cleaning")
                    .on_click(move |on, window, _| {
                        commands::set_cleanup_mode(&core.state, !*on);
                        window.refresh();
                    })
                    .into_any_element(),
                cx,
            ),
            setting_row(
                "Show advanced tools",
                "Shows expert tools, like the disk map and the process list, on the screens \
                 that have them.",
                Switch::new("show-advanced")
                    .checked(prefs.show_advanced)
                    .accessibility_label("Show advanced tools")
                    .on_click(|on, window, cx| {
                        let on = *on;
                        update_preferences(window, cx, |prefs| prefs.show_advanced = on);
                    })
                    .into_any_element(),
                cx,
            ),
            setting_row(
                "Administrator mode",
                if admin {
                    "On. Cyron is running as administrator."
                } else {
                    "Off. Some parts of Windows can only be checked as administrator."
                },
                Button::new("restart-admin")
                    .label(if admin { "Turn off" } else { "Turn on" })
                    .small()
                    .on_click(cx.listener(move |view, _, window, cx| view.ask_restart(!admin, window, cx)))
                    .into_any_element(),
                cx,
            ),
        ];

        let (standard, expert, repair) = self.explorer.as_ref().map_or((false, false, false), |now| {
            (now.standard_actions_registered, now.advanced_actions_registered, now.needs_repair)
        });
        let mut explorer = vec![setting_row(
            "Right-click menu",
            "Adds Cyron to the menu when you right-click a folder, drive or app.",
            Switch::new("explorer-standard")
                .checked(standard)
                .accessibility_label("Right-click menu")
                .on_click(cx.listener(move |view, on: &bool, _, cx| view.set_explorer(*on, expert, cx)))
                .into_any_element(),
            cx,
        )];
        if prefs.show_advanced || expert {
            explorer.push(setting_row(
                "Advanced right-click actions",
                "Remove a file, see what is using it, or close an app. Each one asks first.",
                Switch::new("explorer-advanced")
                    .checked(expert)
                    .accessibility_label("Advanced right-click actions")
                    .on_click(cx.listener(move |view, on: &bool, _, cx| view.set_explorer(standard, *on, cx)))
                    .into_any_element(),
                cx,
            ));
        }
        if repair {
            explorer.push(setting_row(
                "The menu opens an older Cyron",
                "Fix it so it opens this one.",
                Button::new("explorer-repair")
                    .label("Fix")
                    .small()
                    .on_click(cx.listener(move |view, _, _, cx| view.set_explorer(standard, expert, cx)))
                    .into_any_element(),
                cx,
            ));
        }

        let mut looking = vec![
            setting_row(
                "Include hidden files",
                "Hidden folders often hold the most. Used by the disk map and the duplicate finder.",
                Switch::new("include-hidden")
                    .checked(!prefs.skip_hidden)
                    .accessibility_label("Include hidden files")
                    .on_click(|on, window, cx| {
                        let on = *on;
                        update_preferences(window, cx, |prefs| prefs.skip_hidden = !on);
                    })
                    .into_any_element(),
                cx,
            ),
            setting_row(
                "Folders to leave out",
                if prefs.excluded.is_empty() {
                    "Cyron looks everywhere you point it."
                } else {
                    "The disk map and the duplicate finder skip these."
                },
                Button::new("excluded-add")
                    .label("Add a folder")
                    .small()
                    .on_click(cx.listener(|view, _, window, cx| view.add_excluded(window, cx)))
                    .into_any_element(),
                cx,
            ),
        ];
        looking.extend(prefs.excluded.iter().map(|path| {
            let gone = path.clone();
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_1()
                .child(ui::truncate(path.clone()).flex_1().text_size(px(13.)).text_color(cx.palette().text))
                .child(
                    Button::new(SharedString::from(format!("excluded-{path}")))
                        .label("Remove")
                        .ghost()
                        .small()
                        .on_click(move |_, window, cx| {
                            let gone = gone.clone();
                            update_preferences(window, cx, |prefs| prefs.excluded.retain(|one| *one != gone));
                        }),
                )
                .into_any_element()
        }));

        let about = vec![
            setting_row(
                "Cyron",
                format!("Version {}", env!("CARGO_PKG_VERSION")),
                div().into_any_element(),
                cx,
            ),
            self.update_row(cx),
            setting_row(
                "Source code",
                "Cyron's project page on GitHub.",
                components::text_link("settings-repository", "GitHub", None, cx)
                    .on_click(|_, _, _| {
                        let _ = commands::open_performance_settings("repository".into());
                    })
                    .into_any_element(),
                cx,
            ),
            setting_row(
                "Support Cyron",
                "Opens Cyron's Ko-fi page in your browser.",
                components::text_link("settings-support", "Ko-fi", None, cx)
                    .on_click(|_, _, _| {
                        let _ = commands::open_performance_settings("support".into());
                    })
                    .into_any_element(),
                cx,
            ),
            setting_row(
                "Reset settings",
                "Puts the theme, cleaning, advanced tools and left-out folders back to how they started.",
                Button::new("settings-reset")
                    .label("Reset")
                    .small()
                    .on_click(cx.listener(|view, _, window, cx| view.ask_reset(window, cx)))
                    .into_any_element(),
                cx,
            ),
        ];

        ui::page("settings-scroll", div()
                    .child(ui::page_header(
                        "Settings",
                        "How Cyron looks and how careful it is.",
                        None,
                        cx,
                    ))
                    .when_some(self.error.clone(), |this, (title, body)| {
                        this.child(ui::banner(Tone::Danger, title, body, cx))
                    })
                    .child(group("Appearance", appearance, cx))
                    .child(group("Safety", safety, cx))
                    .child(group("File Explorer", explorer, cx))
                    .when(prefs.show_advanced, |this| this.child(group("Where Cyron looks", looking, cx)))
                    .child(group("About", about, cx)),
            )
    }
}
