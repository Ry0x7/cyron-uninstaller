//! Cyron's design tokens (docs/DESIGN.md) as a GPUI global.
//!
//! One blue accent, one cool grey family, semantic colors only for state. The
//! same values are pushed into gpui-component's theme so its buttons, switches
//! and inputs look like the rest of the app.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{px, rgb, rgba, App, Global, Hsla, Pixels, Window, WindowAppearance};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Match Windows",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn resolve(self, appearance: WindowAppearance) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub fill: Hsla,
    pub fill_strong: Hsla,
    pub fill_pressed: Hsla,
    pub sidebar: Hsla,
    pub sidebar_selection: Hsla,
    pub line: Hsla,
    pub line_soft: Hsla,
    pub text_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_fill: Hsla,
    pub accent_fill_hover: Hsla,
    pub accent_fill_pressed: Hsla,
    pub on_accent: Hsla,
    pub safe: Hsla,
    pub safe_soft: Hsla,
    pub caution: Hsla,
    pub caution_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub chart_grid: Hsla,
    pub scrim: Hsla,
    /// Category tiles (rounded squares, like Settings icons). Each pair is the
    /// glyph colour and its soft tile; both pass 4.5:1 against surface, tile
    /// and background.
    pub cat_ai: Hsla,
    pub cat_ai_soft: Hsla,
    pub cat_code: Hsla,
    pub cat_code_soft: Hsla,
    pub cat_browser: Hsla,
    pub cat_browser_soft: Hsla,
    pub cat_windows: Hsla,
    pub cat_windows_soft: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn ca(hex_with_alpha: u32) -> Hsla {
    rgba(hex_with_alpha).into()
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: c(0xf5f5f7),
            surface: c(0xffffff),
            surface_hover: c(0xf0f0f3),
            fill: ca(0x7676801a),
            fill_strong: ca(0x76768029),
            fill_pressed: ca(0x7676803d),
            sidebar: c(0xededf0),
            sidebar_selection: ca(0x00000011),
            line: c(0xe3e3e8),
            line_soft: ca(0x0000000f),
            text_strong: c(0x1d1d1f),
            text: c(0x3a3a3c),
            text_muted: c(0x5f5f64),
            text_faint: c(0x66666c),
            accent: c(0x0866d6),
            accent_soft: c(0xe9f2fd),
            accent_fill: c(0x0866d6),
            accent_fill_hover: c(0x0558b8),
            accent_fill_pressed: c(0x044a9c),
            on_accent: c(0xffffff),
            safe: c(0x1a7f37),
            safe_soft: c(0xe9f6ec),
            caution: c(0xa65a00),
            caution_soft: c(0xfdf3e3),
            danger: c(0xc4271c),
            danger_soft: c(0xfdeceb),
            chart_grid: ca(0x0000000d),
            scrim: ca(0x00000059),
            cat_ai: c(0x6e36c4),
            cat_ai_soft: c(0xf2ecfc),
            cat_code: c(0xa04600),
            cat_code_soft: c(0xfdf0e4),
            cat_browser: c(0x0861c9),
            cat_browser_soft: c(0xe9f2fd),
            cat_windows: c(0x55555b),
            cat_windows_soft: c(0xededf1),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: c(0x121214),
            surface: c(0x1c1c1e),
            surface_hover: c(0x2a2a2d),
            fill: ca(0x76768033),
            fill_strong: ca(0x76768047),
            fill_pressed: ca(0x7676805c),
            sidebar: c(0x19191b),
            sidebar_selection: ca(0xffffff14),
            line: c(0x2c2c30),
            line_soft: ca(0xffffff0f),
            text_strong: c(0xf5f5f7),
            text: c(0xd6d6db),
            text_muted: c(0xa1a1a7),
            text_faint: c(0x8d8d93),
            accent: c(0x2f8bff),
            accent_soft: c(0x102843),
            accent_fill: c(0x1d6fd8),
            accent_fill_hover: c(0x1a63c4),
            accent_fill_pressed: c(0x1656ab),
            on_accent: c(0xffffff),
            safe: c(0x5fd57d),
            safe_soft: c(0x12261a),
            caution: c(0xffb340),
            caution_soft: c(0x2d2210),
            danger: c(0xff6961),
            danger_soft: c(0x2f1716),
            chart_grid: ca(0xffffff12),
            scrim: ca(0x0000008c),
            cat_ai: c(0xc7a2ff),
            cat_ai_soft: c(0x2a1f3d),
            cat_code: c(0xffb36b),
            cat_code_soft: c(0x33230f),
            cat_browser: c(0x73b2ff),
            cat_browser_soft: c(0x13283f),
            cat_windows: c(0xc9c9cf),
            cat_windows_soft: c(0x2b2b2f),
        }
    }

    /// The tone for a state word the backend uses: risk, confidence, status.
    pub fn tone(&self, tone: Tone) -> (Hsla, Hsla) {
        match tone {
            Tone::Neutral => (self.text_muted, self.fill),
            Tone::Accent => (self.accent, self.accent_soft),
            Tone::Safe => (self.safe, self.safe_soft),
            Tone::Caution => (self.caution, self.caution_soft),
            Tone::Danger => (self.danger, self.danger_soft),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Safe,
    Caution,
    Danger,
}

impl Global for Palette {}

/// A red button at rest, under the pointer and pressed.
const DANGER_FILLS: [u32; 3] = [0xc4271c, 0xa51f16, 0x8a1911];

/// Radii and sizes from the token table in docs/DESIGN.md.
pub mod metrics {
    use super::*;
    pub const RADIUS_XS: Pixels = px(5.);
    pub const RADIUS_SM: Pixels = px(7.);
    pub const RADIUS: Pixels = px(9.);
    pub const RADIUS_LG: Pixels = px(14.);
    pub const SIDEBAR_W: Pixels = px(232.);
    pub const ROW_H: Pixels = px(36.);
    // The redesign's roomier rhythm, used by the new plain-language screens
    // only. Existing pages keep the sizes above, so nothing already built
    // changes look.
    pub const ROW_TALL: Pixels = px(52.);
    pub const PAGE_PAD: Pixels = px(32.);
    /// The title bar above a page already leaves room.
    pub const PAGE_TOP: Pixels = px(8.);
    pub const TEXT_BODY: Pixels = px(14.);
    pub const TILE: Pixels = px(32.);
}

pub const FONT_MONO: &str = "Cascadia Mono";

pub trait PaletteExt {
    fn palette(&self) -> &Palette;
}

impl PaletteExt for App {
    fn palette(&self) -> &Palette {
        self.global::<Palette>()
    }
}

/// Applies `preference` to the app: Cyron's palette global plus the matching
/// gpui-component theme. Call again when Windows switches light/dark.
pub fn apply(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    let appearance = window
        .as_ref()
        .map(|window| window.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    let dark = preference.resolve(appearance);
    let palette = if dark { Palette::dark() } else { Palette::light() };
    cx.set_global(palette);

    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, window, cx);
    // Theme::update keeps gpui-component's render tokens in step with these
    // colors. Writing through global_mut left buttons and switches on the
    // stock tokens: white text on a white primary button in dark mode.
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI Variable Text".into();
        theme.mono_font_family = FONT_MONO.into();
        // The kit sizes its controls from this: at 16, buttons are 32px high (24px
        // in rows) with 14px words, like Windows' own. Cyron's text sets its size.
        theme.font_size = px(std::env::var("CYRON_TEXT").ok().and_then(|v| v.parse().ok()).unwrap_or(16.));
        theme.radius = metrics::RADIUS;
        theme.radius_lg = metrics::RADIUS_LG;
        theme.background = palette.bg;
        theme.foreground = palette.text;
        theme.border = palette.line;
        theme.input = palette.line;
        theme.ring = palette.accent;
        theme.muted = palette.fill;
        theme.muted_foreground = palette.text_muted;
        theme.primary = palette.accent_fill;
        theme.primary_hover = palette.accent_fill_hover;
        theme.primary_active = palette.accent_fill_pressed;
        theme.primary_foreground = palette.on_accent;
        theme.button_primary = palette.accent_fill;
        theme.button_primary_hover = palette.accent_fill_hover;
        theme.button_primary_active = palette.accent_fill_pressed;
        theme.button_primary_foreground = palette.on_accent;
        theme.secondary = palette.fill;
        theme.secondary_hover = palette.fill_strong;
        theme.secondary_active = palette.fill_pressed;
        theme.secondary_foreground = palette.text_strong;
        theme.button = palette.fill;
        theme.button_hover = palette.fill_strong;
        theme.button_active = palette.fill_pressed;
        theme.button_foreground = palette.text_strong;
        // The kit writes red on red otherwise. The same deep red in both modes,
        // because white on the light red of dark mode is too faint to read. The
        // window's close button takes the plain names, the app's buttons the rest.
        theme.danger = c(DANGER_FILLS[0]);
        theme.danger_active = c(DANGER_FILLS[2]);
        theme.danger_foreground = palette.on_accent;
        theme.button_danger = theme.danger;
        theme.button_danger_hover = c(DANGER_FILLS[1]);
        theme.button_danger_active = theme.danger_active;
        theme.button_danger_foreground = palette.on_accent;
        // The off track needs more weight in light mode so the white knob
        // still stands out on it.
        theme.switch = if palette.dark { palette.fill_strong } else { rgba(0x78788052).into() };
        // A white knob reads on both the grey off track and the blue on track.
        theme.switch_thumb = palette.on_accent;
        theme.popover = palette.surface;
        theme.popover_foreground = palette.text;
        theme.list_hover = palette.surface_hover;
        theme.list_active = palette.accent_soft;
        theme.list_active_border = palette.accent;
        theme.selection = palette.accent_soft;
        theme.progress_bar = palette.accent;
        theme.scrollbar_thumb = palette.fill_strong;
        theme.scrollbar_thumb_hover = palette.text_faint;
        theme.link = palette.accent;
        theme.overlay = palette.scrim;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast, with `back` painted over `under` first.
    fn contrast(text: Hsla, back: Hsla, under: Hsla) -> f32 {
        let (back, under) = (back.to_rgb(), under.to_rgb());
        let mix = |back_part: f32, under_part: f32| back_part * back.a + under_part * (1. - back.a);
        let light = |parts: [f32; 3]| {
            let [r, g, b] = parts.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let text = text.to_rgb();
        let text = light([text.r, text.g, text.b]);
        let fill = light([mix(back.r, under.r), mix(back.g, under.g), mix(back.b, under.b)]);
        text.max(fill) / text.min(fill)
    }

    #[test]
    fn button_words_stay_readable_in_every_state() {
        for p in [Palette::light(), Palette::dark()] {
            for under in [p.bg, p.surface] {
                let main = [p.accent_fill, p.accent_fill_hover, p.accent_fill_pressed].map(|fill| (p.on_accent, fill));
                let normal = [p.fill, p.fill_strong, p.fill_pressed].map(|fill| (p.text_strong, fill));
                let danger = DANGER_FILLS.map(|fill| (p.on_accent, c(fill)));
                let danger_quiet = [under, p.danger_soft, p.danger.opacity(0.08)].map(|fill| (p.danger, fill));
                for (text, fill) in [main, normal, danger, danger_quiet].concat() {
                    let ratio = contrast(text, fill, under);
                    assert!(ratio >= 4.5, "{ratio} with dark = {}: {text:?} on {fill:?}", p.dark);
                }
            }
        }
    }
}
