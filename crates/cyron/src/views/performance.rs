use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

pub struct PerformanceView;

impl PerformanceView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for PerformanceView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child("PerformanceView")
    }
}

impl PerformanceView {
    pub fn set_visible(&mut self, _visible: bool, _cx: &mut Context<Self>) {}
}
