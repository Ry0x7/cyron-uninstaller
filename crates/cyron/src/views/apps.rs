use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

pub struct AppsView;

impl AppsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for AppsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child("AppsView")
    }
}

impl AppsView {
    pub fn on_host_event(&mut self, _event: &cyron_core::host::HostEvent, _cx: &mut Context<Self>) {}
    pub fn focus_app(&mut self, _app_id: String, _cx: &mut Context<Self>) {}
}
