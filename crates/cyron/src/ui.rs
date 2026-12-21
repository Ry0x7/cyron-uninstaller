//! Shared building blocks: the GPUI counterpart of the former `ui.tsx`.
//!
//! Rules from docs/DESIGN.md carried over: cards not borders, one accent,
//! semantic colors only for state, monospace only for paths and figures,
//! 32px minimum control height, and names that truncate instead of overflow.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, relative, AnyElement, App, Div, ElementId, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::theme::{metrics, Palette, PaletteExt, Tone, FONT_MONO};

pub fn icon(name: IconName, color: Hsla) -> Icon {
    Icon::new(name).text_color(color).small()
}

/// The widest a page's content grows. Wider windows centre it, so every
/// destination keeps the same left edge and line length.
pub const PAGE_MAX_W: Pixels = px(960.);

/// The scrolling frame every destination sits in: one padding, one width,
/// one gap between blocks.
pub fn page(id: &'static str, content: Div) -> gpui_kit::Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .p(metrics::PAGE_PAD)
        .child(
            content
                .w_full()
                .max_w(PAGE_MAX_W)
                .mx_auto()
                .flex()
                .flex_col()
                .gap_6(),
        )
}

/// A card for a part of a screen that hasn't been rebuilt yet: says so
/// plainly and lists what is coming, instead of showing an empty page.
pub fn coming_soon(title: &'static str, tools: &[(&'static str, &'static str)], cx: &App) -> Div {
    let p = cx.palette();
    card(cx)
        .flex()
        .flex_col()
        .gap_3()
        .child(section_title(title, cx))
        .child(muted(
            "These parts haven't been rebuilt for the new window yet. Your data is untouched, and they'll pick it up when they arrive.",
            cx,
        ))
        .children(tools.iter().map(|(name, detail)| {
            div()
                .flex()
                .gap_3()
                .items_start()
                .py_1()
                .child(div().pt(px(2.)).child(icon(IconName::Clock, p.text_faint)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(metrics::TEXT_BODY)
                                .text_color(p.text_strong)
                                .font_weight(FontWeight::MEDIUM)
                                .child(*name),
                        )
                        .child(muted(*detail, cx)),
                )
        }))
}

/// The title block at the top of every destination.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Option<AnyElement>,
    cx: &App,
) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap_4()
        .pb_1()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(26.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_strong)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.text_muted)
                        .child(subtitle.into()),
                ),
        )
        .when_some(actions, |this, actions| {
            this.child(div().flex().flex_none().gap_2().child(actions))
        })
}

/// A heading inside a page, optionally with trailing content.
pub fn section_title(title: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text_strong)
        .child(title.into())
}

/// A surface card with the hairline shadow from `--shadow-card`.
pub fn card(cx: &App) -> Div {
    let p = cx.palette();
    div()
        .bg(p.surface)
        .rounded(metrics::RADIUS_LG)
        .border_1()
        .border_color(p.line_soft)
        .shadow_xs()
        .p_4()
}

pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(12.))
        .text_color(cx.palette().text_muted)
        .child(text.into())
}

pub fn mono(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .font_family(FONT_MONO)
        .text_size(px(12.))
        .text_color(cx.palette().text)
        .child(text.into())
}

/// A single-line label that truncates with an ellipsis instead of pushing
/// actions out of view.
pub fn truncate(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text.into())
}

pub fn badge(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let (fg, bg) = cx.palette().tone(tone);
    div()
        .flex_none()
        .px_2()
        .py(px(1.))
        .rounded(metrics::RADIUS_XS)
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(text.into())
}

/// A big figure with its label and an optional detail line.
pub fn stat(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    detail: Option<SharedString>,
    cx: &App,
) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w_0()
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(label.into()),
        )
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_strong)
                .child(value.into()),
        )
        .when_some(detail, |this, detail| {
            this.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text_faint)
                    .child(detail),
            )
        })
}

/// A horizontal fill bar. `ratio` is clamped to 0..=1.
pub fn meter(ratio: f64, color: Hsla, cx: &App) -> Div {
    let p = cx.palette();
    let ratio = if ratio.is_finite() { ratio.clamp(0.0, 1.0) } else { 0.0 };
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(p.fill)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(ratio as f32))
                .rounded_full()
                .bg(color),
        )
}

/// Picks the meter color for a "how full" ratio: calm until it matters.
pub fn pressure_color(ratio: f64, p: &Palette) -> Hsla {
    if ratio >= 0.92 {
        p.danger
    } else if ratio >= 0.8 {
        p.caution
    } else {
        p.accent
    }
}

pub fn banner(
    tone: Tone,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let p = cx.palette();
    let (fg, bg) = p.tone(tone);
    let glyph = match tone {
        Tone::Danger => IconName::CircleAlert,
        Tone::Caution => IconName::TriangleAlert,
        Tone::Safe => IconName::CircleCheck,
        _ => IconName::Info,
    };
    div()
        .flex()
        .gap_3()
        .items_start()
        .p_3()
        .rounded(metrics::RADIUS)
        .bg(bg)
        .child(div().pt(px(1.)).child(icon(glyph, fg)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_strong)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(body.into()),
                ),
        )
}

/// What to show when a surface has nothing yet, and how to fill it.
pub fn empty_state(
    glyph: IconName,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .py_10()
        .px_6()
        .text_center()
        .child(
            div()
                .size(px(40.))
                .rounded_full()
                .bg(p.fill)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(glyph).text_color(p.text_muted)),
        )
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_strong)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(body.into()),
        )
        .when_some(action, |this, action| this.child(div().pt_2().child(action)))
}

/// A label/value row for detail panes.
pub fn key_value(
    key: impl Into<SharedString>,
    value: impl IntoElement,
    cx: &App,
) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .gap_3()
        .py(px(5.))
        .child(
            div()
                .w(px(116.))
                .flex_none()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(key.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(p.text)
                .child(value),
        )
}

/// A segmented control. `on_select` is called with the chosen index.
pub fn segmented(
    id: impl Into<ElementId>,
    labels: &[SharedString],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> impl IntoElement {
    let p = cx.palette();
    let id: ElementId = id.into();
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .rounded(metrics::RADIUS)
        .bg(p.fill)
        .children(labels.iter().enumerate().map(|(index, label)| {
            let active = index == selected;
            let on_select = on_select.clone();
            div()
                .id(ElementId::NamedInteger(
                    SharedString::from(format!("{id}-seg")),
                    index as u64,
                ))
                .px_3()
                .h(px(26.))
                .flex()
                .items_center()
                .rounded(metrics::RADIUS_SM)
                .text_size(px(12.))
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(if active { p.text_strong } else { p.text_muted })
                .when(active, |this| this.bg(p.surface).shadow_xs())
                .when(!active, |this| this.hover(|s| s.text_color(p.text_strong)))
                .cursor_pointer()
                .whitespace_nowrap()
                .child(label.clone())
                .on_click(move |_, window, cx| on_select(index, window, cx))
        }))
}

/// A one-line inline note for an error string from the backend.
pub fn inline_error(message: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .text_color(p.danger)
        .child(icon(IconName::CircleAlert, p.danger))
        .child(message.into())
}

/// A placeholder block shaped like the content that is loading.
pub fn skeleton(width: f32, height: f32, cx: &App) -> Div {
    div()
        .w(px(width))
        .h(px(height))
        .rounded(metrics::RADIUS_SM)
        .bg(cx.palette().fill)
}
