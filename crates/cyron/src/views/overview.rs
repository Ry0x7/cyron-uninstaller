use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Window};

pub struct OverviewView;

impl OverviewView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for OverviewView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child("OverviewView")
    }
}

impl OverviewView {
    pub fn show_route_notice(&mut self, _route: &cyron_core::explorer::StartupRoute, _cx: &mut Context<Self>) {}
}
