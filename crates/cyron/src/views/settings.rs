//! Settings: Appearance, Safety and About, in the redesign's three groups.
//!
//! Only what the native window can do today is here. Restarting as
//! administrator, the Explorer menu and updates return with their own ports.

use cyron_core::commands;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    div, px, AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::components;
use crate::runtime::{core, Preferences};
use crate::theme::{self, metrics, PaletteExt, ThemePreference};
use crate::ui;

pub struct SettingsView;

impl SettingsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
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
            "Appearance",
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
                ui::muted(if admin { "On" } else { "Off" }, cx).into_any_element(),
                cx,
            ),
        ];

        let about = vec![
            setting_row(
                "Cyron",
                format!("Version {}", env!("CARGO_PKG_VERSION")),
                div().into_any_element(),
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
        ];

        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(metrics::PAGE_PAD)
            .child(
                div()
                    .max_w(px(760.))
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(ui::page_header(
                        "Settings",
                        "How Cyron looks and how careful it is.",
                        None,
                        cx,
                    ))
                    .child(group("Appearance", appearance, cx))
                    .child(group("Safety", safety, cx))
                    .child(group("About", about, cx)),
            )
    }
}
