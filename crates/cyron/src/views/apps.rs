use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

use crate::ui;

pub struct AppsView;

impl AppsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for AppsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ui::page(
            "appsview-scroll",
            div()
                .child(ui::page_header("Apps", "Programs, Store apps and games on this PC.", None, cx))
                .child(ui::coming_soon(
                    "Coming to this screen",
                    &[
                    ("Uninstall programs", "Desktop apps, Store apps, Steam games and portable apps, with leftovers checked afterwards."),
                    ("Find an app by its window", "Point at a window to see which program it belongs to."),
                    ],
                    cx,
                )),
        )
    }
}

impl AppsView {
    pub fn on_host_event(&mut self, _event: &cyron_core::host::HostEvent, _cx: &mut Context<Self>) {}
    pub fn focus_app(&mut self, _app_id: String, _cx: &mut Context<Self>) {}
}
