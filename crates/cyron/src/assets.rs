//! The app's asset source.
//!
//! `gpui_kit::assets::Assets` embeds only gpui-component's own 101 icons. Any
//! other Lucide icon Cyron names (House, Gauge, LayoutGrid…) rendered as an
//! empty square until it was registered here. List every icon the app uses
//! beyond the defaults; only the listed SVGs are embedded.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        AppWindow,
        Archive,
        Bot,
        ChartPie,
        CircleStop,
        Clock,
        CodeXml,
        Copy,
        File,
        Crosshair,
        Gamepad2,
        Gauge,
        HardDrive,
        HeartHandshake,
        House,
        LayoutGrid,
        Lock,
        Monitor,
        Package,
        PanelLeftClose,
        PanelLeftOpen,
        RefreshCw,
        RotateCcwClock,
        ScanSearch,
        ShieldCheck,
        Trash,
        Unplug,
        Zap,
    ]
);

/// The Cyron logo, drawn for 26 px and below. `icon.ico` uses the same file for
/// its small sizes and `logo.svg` for the rest.
pub const LOGO: &str = "logo.svg";
const LOGO_SVG: &[u8] = include_bytes!("../../../assets/icons/logo-small.svg");

pub struct CyronAssets;

impl AssetSource for CyronAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            return Ok(Some(Cow::Borrowed(LOGO_SVG)));
        }
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(ExtraIcons.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}
