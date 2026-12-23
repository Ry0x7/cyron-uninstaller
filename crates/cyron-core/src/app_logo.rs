//! The logo Windows has for a program, read from this PC. Program files are
//! opened as data only, so nothing in them runs, and nothing is downloaded.

use crate::apps::InstalledApp;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows::core::HSTRING;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows_sys::w;
use windows_sys::Win32::System::ApplicationInstallationAndServicing::MsiGetProductInfoW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
};

/// Where to look for a program's logo.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub enum LogoSource {
    Program {
        name: String,
        icon: Option<String>,
        /// The Windows Installer product code.
        product: Option<String>,
        folder: Option<String>,
    },
    /// Steam's number for the game.
    Steam(String),
    /// The Store package's family name.
    Store(String),
}

/// Square, top row first, four bytes a pixel: blue, green, red, alpha.
pub struct Logo {
    pub size: u32,
    pub bgra: Vec<u8>,
}

impl LogoSource {
    pub fn app(app: &InstalledApp) -> Self {
        match app.id.split_once('|') {
            Some(("store", family)) => Self::Store(family.into()),
            Some(("steam", number)) => Self::Steam(number.into()),
            _ => Self::Program {
                name: app.name.clone(),
                icon: app.display_icon.clone(),
                product: crate::apps::msi_product_code(
                    app.uninstall_string.as_deref().unwrap_or_default(),
                    app.registry_key_name.as_deref().unwrap_or_default(),
                ),
                folder: app.install_location.clone(),
            },
        }
    }

    pub fn file(path: &str) -> Self {
        Self::Program { name: String::new(), icon: Some(path.into()), product: None, folder: None }
    }

    /// Reads the disk, so never call it on the UI thread.
    pub fn load(&self, size: u32) -> Option<Logo> {
        match self {
            Self::Store(family) => store_logo(family, size),
            Self::Steam(number) => registered_icon(&steam_icon(number)?, size),
            Self::Program { name, icon, product, folder } => icon
                .as_deref()
                .and_then(|icon| registered_icon(icon, size))
                .or_else(|| registered_icon(&installer_icon(product.as_deref()?)?, size))
                .or_else(|| file_icon(&main_program(folder.as_deref()?, name)?, 0, size)),
        }
    }
}

/// Reads a `DisplayIcon` value: a file, often quoted, maybe with `,number`.
fn registered_icon(value: &str, size: u32) -> Option<Logo> {
    let (path, index) = split_icon(value);
    file_icon(Path::new(&crate::health::expand_env_vars(path)), index, size)
}

fn split_icon(value: &str) -> (&str, i32) {
    let value = value.trim();
    let (path, index) = match value.rsplit_once(',') {
        Some((path, index)) => match index.trim().parse() {
            Ok(index) => (path, index),
            Err(_) => (value, 0),
        },
        None => (value, 0),
    };
    (path.trim().trim_matches('"'), index)
}

/// Only files on this PC's drives: a network path could hang, or send the
/// person's sign-in to another computer.
fn is_local(path: &Path) -> bool {
    matches!(path.to_string_lossy().as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

fn file_icon(path: &Path, index: i32, size: u32) -> Option<Logo> {
    if !is_local(path) {
        return None;
    }
    let path = HSTRING::from(path);
    let mut icon: HICON = null_mut();
    let mut id = 0;
    // shortcut: Windows reads no icon past 260 characters of path, those keep their letter.
    let found = unsafe { PrivateExtractIconsW(path.as_ptr(), index, size as i32, size as i32, &mut icon, &mut id, 1, 0) };
    if found == 0 || found == u32::MAX || icon.is_null() {
        return None;
    }
    let logo = icon_logo(icon);
    unsafe { DestroyIcon(icon) };
    logo
}

/// The program in `folder` named like the app. No other guess: a wrong logo
/// is worse than none.
fn main_program(folder: &str, name: &str) -> Option<PathBuf> {
    let folder = Path::new(folder.trim().trim_matches('"'));
    let wanted = letters(name);
    if wanted.is_empty() || !is_local(folder) {
        return None;
    }
    std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).find(|path| {
        let stem = letters(&path.file_stem().unwrap_or_default().to_string_lossy());
        path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe"))
            && stem.len() > 2
            && (wanted.starts_with(&stem) || stem.starts_with(&wanted))
    })
}

fn letters(text: &str) -> String {
    text.chars().filter(|one| one.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The icon file Windows Installer keeps for a product it installed.
fn installer_icon(product: &str) -> Option<String> {
    let mut path = [0u16; 260];
    let mut length = path.len() as u32;
    let failed = unsafe {
        MsiGetProductInfoW(HSTRING::from(product).as_ptr(), w!("ProductIcon"), path.as_mut_ptr(), &mut length)
    };
    (failed == 0 && length > 0).then(|| String::from_utf16_lossy(&path[..length as usize]))
}

/// Steam registers each installed game with its own icon file.
fn steam_icon(number: &str) -> Option<String> {
    let path = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {number}");
    [winreg::enums::KEY_WOW64_64KEY, winreg::enums::KEY_WOW64_32KEY].into_iter().find_map(|view| {
        winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(&path, winreg::enums::KEY_READ | view)
            .ok()?
            .get_value("DisplayIcon")
            .ok()
    })
}

/// The logo Windows shows for a Store app on the Start menu.
fn store_logo(family: &str, size: u32) -> Option<Logo> {
    use windows::Management::Deployment::PackageManager;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};

    crate::system::keep_com_on();
    let packages = PackageManager::new()
        .ok()?
        .FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))
        .ok()?;
    let app = packages.First().ok()?.Current().ok()?.GetAppListEntries().ok()?.GetAt(0).ok()?;
    let place = HSTRING::from(format!(r"shell:AppsFolder\{}", app.AppUserModelId().ok()?.to_string_lossy()));
    let bitmap = unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&place, None).ok()?;
        item.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_ICONONLY).ok()?
    };
    let logo = bitmap_logo(bitmap.0);
    unsafe { DeleteObject(bitmap.0) };
    let mut logo = logo?;
    // The shell multiplies the colours by the alpha; the app draws them plain.
    for pixel in logo.bgra.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 {
            pixel[..3].iter_mut().for_each(|part| *part = (u32::from(*part) * 255 / alpha).min(255) as u8);
        }
    }
    seen(logo)
}

fn icon_logo(icon: HICON) -> Option<Logo> {
    let mut parts: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(icon, &mut parts) } == 0 {
        return None;
    }
    let logo = bitmap_logo(parts.hbmColor);
    let mask = bitmap_logo(parts.hbmMask);
    unsafe {
        DeleteObject(parts.hbmColor);
        DeleteObject(parts.hbmMask);
    }
    let mut logo = logo?;
    // Icons from before Windows XP have no alpha: black in the mask is the picture.
    if logo.bgra.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        for (pixel, hidden) in logo.bgra.chunks_exact_mut(4).zip(mask?.bgra.chunks_exact(4)) {
            pixel[3] = if hidden[0] == 0 { 255 } else { 0 };
        }
    }
    seen(logo)
}

/// A logo with nothing in it counts as none.
fn seen(logo: Logo) -> Option<Logo> {
    logo.bgra.chunks_exact(4).any(|pixel| pixel[3] > 0).then_some(logo)
}

fn bitmap_logo(bitmap: HBITMAP) -> Option<Logo> {
    let mut facts: BITMAP = unsafe { std::mem::zeroed() };
    let read = unsafe { GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&raw mut facts).cast()) };
    if read == 0 || facts.bmWidth != facts.bmHeight || !(1..=1024).contains(&facts.bmWidth) {
        return None;
    }
    let size = facts.bmWidth;
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size,
        // Negative puts the top row first.
        biHeight: -size,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..unsafe { std::mem::zeroed() }
    };
    let mut bgra = vec![0u8; (size * size * 4) as usize];
    let rows = unsafe {
        let screen = CreateCompatibleDC(null_mut());
        let rows = GetDIBits(screen, bitmap, 0, size as u32, bgra.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
        DeleteDC(screen);
        rows
    };
    (rows == size).then_some(Logo { size: size as u32, bgra })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_values_split_into_file_and_number() {
        assert_eq!(split_icon(r"C:\App\app.exe"), (r"C:\App\app.exe", 0));
        assert_eq!(split_icon(r#""C:\App\app.exe",-101"#), (r"C:\App\app.exe", -101));
        assert_eq!(split_icon(r"C:\One, Two\app.ico"), (r"C:\One, Two\app.ico", 0));
        assert_eq!(split_icon(r"C:\One, Two\app.dll, 3"), (r"C:\One, Two\app.dll", 3));
    }

    #[test]
    fn network_and_relative_files_are_never_opened() {
        assert!(is_local(Path::new(r"C:\Windows\explorer.exe")));
        for path in [r"\\server\share\app.exe", r"\\?\UNC\server\app.exe", "app.exe", ""] {
            assert!(!is_local(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn real_icons_load_at_the_asked_size_and_broken_ones_do_not() {
        let windows = std::env::var("WINDIR").unwrap();
        let logo = LogoSource::file(&format!(r"{windows}\explorer.exe")).load(40).expect("explorer has an icon");
        assert_eq!((logo.size, logo.bgra.len()), (40, 40 * 40 * 4));
        assert!(LogoSource::file(&format!(r"{windows}\win.ini")).load(40).is_none());
        assert!(LogoSource::file(r"C:\gone\app.exe").load(40).is_none());

        let folder = tempfile_dir();
        std::fs::copy(format!(r"{windows}\explorer.exe"), folder.join("Paint Shop.exe")).unwrap();
        std::fs::write(folder.join("broken.ico"), b"\0\0\x01\0\x05\0junk").unwrap();
        let app = |name: &str, icon: &str| LogoSource::Program {
            name: name.into(),
            icon: Some(folder.join(icon).to_string_lossy().into()),
            product: None,
            folder: Some(folder.to_string_lossy().into()),
        };
        assert!(app("Paint Shop 11", "broken.ico").load(32).is_some(), "falls back to its program");
        assert!(app("Something Else", "broken.ico").load(32).is_none(), "never another app's logo");
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn tempfile_dir() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("cyron-logo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }
}
