//! The redesign's shared building blocks, on top of `ui.rs`.
//!
//! These keep the existing look (same palette, radii, card surface and type
//! family) and add the plain-language pieces every new screen is built from:
//! a safety label, a category tile, a plain row, a result card, a "Show
//! details" disclosure and the scan ring. The Review sheet lives in
//! `review_sheet.rs`.

use std::future::Future;
use std::sync::Arc;

use cyron_core::app_logo::LogoSource;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    canvas, div, img, point, px, AnyElement, App, Asset, Div, ElementId, FontWeight, Hsla, Img,
    InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, RenderImage, SharedString,
    Stateful, StatefulInteractiveElement, Styled, StyledImage, Window,
};

use crate::category::Category;
use crate::safety::SafetyLevel;
use crate::theme::{metrics, Palette, PaletteExt, Tone};
use crate::ui;

/* ------------------------------------------------------------ safety label */

fn safety_tone(level: SafetyLevel) -> Tone {
    match level {
        SafetyLevel::SafeToRemove => Tone::Safe,
        SafetyLevel::CheckFirst => Tone::Caution,
        SafetyLevel::KeptSafe => Tone::Neutral,
    }
}

/// "Safe to remove", "Check first" or "Kept safe": a dot (or a lock for kept
/// safe) and the words, so the meaning never rests on colour alone.
pub fn safety_label(level: SafetyLevel, cx: &App) -> Div {
    let p = cx.palette();
    let (fg, _) = p.tone(safety_tone(level));
    let mark = if level == SafetyLevel::KeptSafe {
        Icon::new(IconName::Lock)
            .text_color(fg)
            .xsmall()
            .into_any_element()
    } else {
        div()
            .size(px(7.))
            .rounded_full()
            .bg(fg)
            .into_any_element()
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap()
        .child(mark)
        .child(level.label())
}

/* ----------------------------------------------------------- category tile */

pub fn category_colors(category: Category, p: &Palette) -> (Hsla, Hsla) {
    match category {
        Category::AiTools => (p.cat_ai, p.cat_ai_soft),
        Category::CodingProjects => (p.cat_code, p.cat_code_soft),
        Category::Browsers => (p.cat_browser, p.cat_browser_soft),
        Category::Windows => (p.cat_windows, p.cat_windows_soft),
    }
}

pub fn category_icon(category: Category) -> IconName {
    match category {
        Category::AiTools => IconName::Bot,
        Category::CodingProjects => IconName::CodeXml,
        Category::Browsers => IconName::Globe,
        Category::Windows => IconName::Monitor,
    }
}

/// A rounded-square tile like a Settings icon.
pub fn category_tile(category: Category, cx: &App) -> Div {
    let (fg, bg) = category_colors(category, cx.palette());
    icon_tile(category_icon(category), fg, bg)
}

pub fn icon_tile(glyph: IconName, fg: Hsla, bg: Hsla) -> Div {
    div()
        .size(metrics::TILE)
        .flex_none()
        .rounded(metrics::RADIUS)
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(glyph).text_color(fg))
}

/* ---------------------------------------------------------------- app logo */

/// Loads each logo once, off the UI thread, and redraws the views waiting on it.
struct Logos;

impl Asset for Logos {
    /// The size is in real pixels, so a logo is sharp at any scaling.
    type Source = (LogoSource, u32);
    type Output = Option<Arc<RenderImage>>;

    fn load((source, size): Self::Source, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let logo = source.load(size)?;
            let pixels = image::RgbaImage::from_raw(logo.size, logo.size, logo.bgra)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
        }
    }
}

/// An app's own logo. Its first letter stands in while there is none.
pub fn app_logo(source: LogoSource, name: &str, size: Pixels, cx: &App) -> Img {
    let p = *cx.palette();
    let letter: SharedString =
        name.chars().find(|one| one.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string().into();
    let tones = [
        (p.cat_ai, p.cat_ai_soft),
        (p.cat_code, p.cat_code_soft),
        (p.cat_browser, p.cat_browser_soft),
        (p.cat_windows, p.cat_windows_soft),
    ];
    let (ink, tile) = tones[name.bytes().map(usize::from).sum::<usize>() % tones.len()];
    let stand_in = move || {
        div()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .rounded(size * 0.28)
            .bg(tile)
            .text_color(ink)
            .text_size(size * 0.5)
            .font_weight(FontWeight::SEMIBOLD)
            .child(letter.clone())
            .into_any_element()
    };
    img(move |window: &mut Window, cx: &mut App| {
        let pixels = (f32::from(size) * window.scale_factor()).round() as u32;
        let logo = window.use_asset::<Logos>(&(source.clone(), pixels), cx)?;
        Some(logo.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into()))
    })
    .size(size)
    .flex_none()
    .with_loading(stand_in.clone())
    .with_fallback(stand_in)
}

/* --------------------------------------------------------------- plain row */

/// A 52px row: optional leading tile, a title with one line under it, and
/// trailing content (usually a size). Rows that open a sheet get a chevron
/// and a hover state; the caller attaches `on_click`.
pub fn plain_row(
    id: impl Into<ElementId>,
    leading: Option<AnyElement>,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    trailing: Option<AnyElement>,
    opens: bool,
    cx: &App,
) -> Stateful<Div> {
    let p = cx.palette();
    div()
        .id(id)
        .min_h(metrics::ROW_TALL)
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded(metrics::RADIUS)
        .when(opens, |this| {
            this.cursor_pointer()
                .hover(|style| style.bg(p.surface_hover))
        })
        .when_some(leading, |this, leading| this.child(leading))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    ui::truncate(title)
                        .text_size(metrics::TEXT_BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_strong),
                )
                .when_some(subtitle, |this, subtitle| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_muted)
                            .child(subtitle),
                    )
                }),
        )
        .when_some(trailing, |this, trailing| {
            this.child(
                div()
                    .flex_none()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text)
                    .child(trailing),
            )
        })
        .when(opens, |this| {
            this.child(Icon::new(IconName::ChevronRight).text_color(p.text_faint).small())
        })
}

/// A row in a removal list: a checkbox, the item, its safety label and size.
/// Kept-safe rows show a disabled, unticked checkbox and are never selectable.
pub fn check_row(
    id: impl Into<ElementId>,
    level: SafetyLevel,
    checked: bool,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    size: impl Into<SharedString>,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let p = cx.palette();
    let id: ElementId = id.into();
    let selectable = level.selectable();
    let title: SharedString = title.into();
    div()
        .id(id.clone())
        .min_h(metrics::ROW_TALL)
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded(metrics::RADIUS)
        .when(!selectable, |this| this.opacity(0.72))
        .child(
            Checkbox::new(ElementId::Name(SharedString::from(format!("{id}-check"))))
                .accessibility_label(title.clone())
                .checked(selectable && checked)
                .disabled(!selectable)
                .when(!selectable, |this| this.tooltip(level.hint()))
                .on_click(move |value, window, cx| on_toggle(*value, window, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    ui::truncate(title)
                        .text_size(metrics::TEXT_BODY)
                        .text_color(p.text_strong),
                )
                .when_some(detail, |this, detail| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_muted)
                            .child(detail),
                    )
                }),
        )
        .child(safety_label(level, cx))
        .child(
            div()
                .w(px(76.))
                .flex_none()
                .text_right()
                .text_size(metrics::TEXT_BODY)
                .text_color(p.text)
                .child(size.into()),
        )
}

/* ------------------------------------------------------------- result card */

/// Where one part of a scan stands. Each card fails on its own.
#[derive(Clone, Debug, PartialEq)]
pub enum CardState {
    /// Not scanned yet.
    Idle,
    Scanning,
    Ready { value: SharedString, detail: SharedString },
    /// Scanned and found nothing to do.
    Nothing(SharedString),
    /// This part couldn't be checked. Holds the reason for the tooltip.
    Failed(SharedString),
}

/// One of the Overview's three cards: an icon tile, a name, one big figure
/// and a single link ("Review" or "Try again").
pub fn result_card(
    id: impl Into<ElementId>,
    glyph: IconName,
    colors: (Hsla, Hsla),
    title: impl Into<SharedString>,
    state: &CardState,
    on_action: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    cx: &App,
) -> Div {
    let p = cx.palette();
    let id: ElementId = id.into();
    let (value, detail, link): (AnyElement, Option<SharedString>, Option<&'static str>) =
        match state {
            CardState::Idle => (
                big_figure("—", p.text_faint),
                Some("Not checked yet".into()),
                None,
            ),
            CardState::Scanning => (
                ui::skeleton(96., 28., cx).into_any_element(),
                Some("Checking…".into()),
                None,
            ),
            CardState::Ready { value, detail } => (
                big_figure(value.clone(), p.text_strong),
                Some(detail.clone()),
                Some("Review"),
            ),
            CardState::Nothing(text) => (
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(34.))
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.safe)
                    .child(Icon::new(IconName::CircleCheck).text_color(p.safe).small())
                    .child(text.clone())
                    .into_any_element(),
                None,
                None,
            ),
            CardState::Failed(_) => (
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text)
                    .child("Couldn't check this part")
                    .into_any_element(),
                None,
                Some("Try again"),
            ),
        };
    let reason = match state {
        CardState::Failed(reason) => Some(reason.clone()),
        _ => None,
    };
    // One height in every state, so the page doesn't jump while a scan
    // runs, and the links sit on one line across the row of cards.
    ui::card(cx)
        .flex_1()
        .min_w(px(200.))
        .min_h(px(172.))
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_tile(glyph, colors.0, colors.1))
                .child(
                    div()
                        .text_size(metrics::TEXT_BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_strong)
                        .child(title.into()),
                ),
        )
        .child(value)
        .when_some(detail, |this, detail| {
            this.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(detail),
            )
        })
        .when_some(link.zip(on_action), |this, (label, on_action)| {
            this.child(div().flex_1()).child(
                text_link(
                    ElementId::Name(SharedString::from(format!("{id}-action"))),
                    label,
                    reason,
                    cx,
                )
                .on_click(move |_, window, cx| on_action(window, cx)),
            )
        })
}

fn big_figure(text: impl Into<SharedString>, color: Hsla) -> AnyElement {
    div()
        .text_size(px(28.))
        .line_height(px(34.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

/// A quiet blue text action: the "everything else" of the one-primary-button
/// rule.
pub fn text_link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tooltip: Option<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let p = cx.palette();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.accent)
        .cursor_pointer()
        .hover(|style| style.underline())
        .child(label.into())
        .child(Icon::new(IconName::ChevronRight).text_color(p.accent).xsmall())
        .when_some(tooltip, |this, tooltip| {
            this.tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
        })
}

/* ------------------------------------------------------ details disclosure */

/// "Show details" / "Hide details". The owner keeps the open flag, so the
/// choice survives re-renders, and passes the details only when open.
pub fn details_disclosure(
    id: impl Into<ElementId>,
    open: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    details: impl FnOnce() -> AnyElement,
    cx: &App,
) -> Div {
    let p = cx.palette();
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(13.))
                .text_color(p.text_muted)
                .cursor_pointer()
                .hover(|style| style.text_color(p.text_strong))
                .child(
                    Icon::new(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .text_color(p.text_faint)
                    .xsmall(),
                )
                .child(if open { "Hide details" } else { "Show details" })
                .on_click(move |_, window, cx| on_toggle(window, cx)),
        )
        .when(open, |this| this.child(details()))
}

/* --------------------------------------------------------------- scan ring */

/// A calm ring that fills as the scan moves through its steps, drawn around
/// whatever `center` holds (the Scan my PC button). `progress` is 0..=1.
///
/// When Windows asks for less motion the ring becomes a plain bar under the
/// centre, so progress is still shown without anything sweeping.
pub fn scan_ring(
    progress: Option<f32>,
    diameter: Pixels,
    center: AnyElement,
    label: SharedString,
    cx: &App,
) -> Div {
    let p = *cx.palette();
    let ratio = progress.map(|value| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 });

    if cx.reduce_motion() {
        return div()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(center)
            .when_some(ratio, |this, ratio| {
                this.child(
                    div()
                        .w(diameter)
                        .child(ui::meter(ratio as f64, p.accent, cx)),
                )
            })
            .child(progress_caption(label, &p));
    }

    let stroke = px(6.);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .child(
            div()
                .relative()
                .size(diameter)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let center = bounds.center();
                            let radius = (bounds.size.width.min(bounds.size.height) - stroke) / 2.;
                            if let Some(path) = circle_path(center, radius, stroke, 1.0) {
                                window.paint_path(path, p.fill);
                            }
                            if let Some(ratio) = ratio.filter(|ratio| *ratio > 0.0) {
                                if let Some(path) = circle_path(center, radius, stroke, ratio) {
                                    window.paint_path(path, p.accent);
                                }
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(center),
        )
        .child(progress_caption(label, &p))
}

fn progress_caption(label: SharedString, p: &Palette) -> Div {
    div()
        .h(px(18.))
        .text_size(px(13.))
        .text_color(p.text_muted)
        .child(label)
}

/// A stroked arc from 12 o'clock, clockwise, covering `ratio` of the circle.
fn circle_path(
    center: gpui_kit::Point<Pixels>,
    radius: Pixels,
    stroke: Pixels,
    ratio: f32,
) -> Option<gpui_kit::Path> {
    let mut builder = PathBuilder::stroke(stroke);
    let start = point(center.x, center.y - radius);
    builder.move_to(start);
    let radii = point(radius, radius);
    if ratio >= 0.999 {
        // A full circle is two half arcs; one arc to the same point draws nothing.
        let bottom = point(center.x, center.y + radius);
        builder.arc_to(radii, px(0.), false, true, bottom);
        builder.arc_to(radii, px(0.), false, true, start);
    } else {
        let angle = ratio * std::f32::consts::TAU;
        let end = point(
            center.x + radius * angle.sin(),
            center.y - radius * angle.cos(),
        );
        builder.arc_to(radii, px(0.), ratio > 0.5, true, end);
    }
    builder.build().ok()
}
