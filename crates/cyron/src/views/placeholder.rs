//! The Leftovers page until its own screen lands here.

use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

use crate::ui;

pub struct PlaceholderView;

impl PlaceholderView {
    pub fn leftovers() -> Self {
        Self
    }
}

impl Render for PlaceholderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ui::page(
            "placeholder-scroll",
            div()
                .child(ui::page_header("Leftovers", "What removed programs left behind.", None, cx))
                .child(ui::coming_soon(
                    "Coming to this screen",
                    &[
                        ("Removed programs", "Folders and settings that programs left behind after they were removed."),
                        ("Broken entries", "Startup and uninstall entries that point at programs that are gone."),
                    ],
                    cx,
                )),
        )
    }
}
