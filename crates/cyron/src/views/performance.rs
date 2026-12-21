use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

use crate::ui;

pub struct PerformanceView;

impl PerformanceView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for PerformanceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ui::page(
            "performanceview-scroll",
            div()
                .child(ui::page_header("Speed", "What starts with Windows and what slows this PC down.", None, cx))
                .child(ui::coming_soon(
                    "Coming to this screen",
                    &[
                    ("Startup apps", "Choose which programs start with Windows."),
                    ("Live performance", "CPU, memory, disk, network and graphics use as it happens."),
                    ("Slow-PC check", "Plain answers about what is slowing this PC down."),
                    ],
                    cx,
                )),
        )
    }
}

impl PerformanceView {
    pub fn set_visible(&mut self, _visible: bool, _cx: &mut Context<Self>) {}
}
