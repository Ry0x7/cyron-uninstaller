//! Updating Cyron from inside the app, only ever after the user asks.
//!
//! The feed on Cyron's own GitHub releases names a setup and its signature.
//! The setup runs only when that signature was made with Cyron's update key,
//! whose public half is below, and seals the exact file name and version. The
//! key is the one the 0.2.x updater trusts; its private half is never here.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const PUBLIC_KEY: &str = "RWR6I3uvgWT2dGp9/Ds+HHB4Yt7gR9q+C1sUIG6a9laK+23t4LnPF35s";
const HOST: &str = "github.com";
/// Not `latest.json`: 0.2.x installs read that one and stay on their own app.
const FEED: &str = "/Ry0x7/cyron-uninstaller/releases/latest/download/latest-gpui.json";
const DOWNLOADS: &str = "https://github.com/Ry0x7/cyron-uninstaller/releases/download/";
const PLATFORM: &str = "windows-x86_64-nsis";
const FEED_LIMIT: usize = 256 * 1024;
const SETUP_LIMIT: usize = 200 * 1024 * 1024;

/// A newer version the feed offers. Nothing about it is trusted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    path: String,
    signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// This is the newest version.
    Current,
    Newer(Update),
    /// The newest release has no update feed.
    NoFeed,
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    platforms: std::collections::HashMap<String, FeedSetup>,
}

#[derive(Deserialize)]
struct FeedSetup {
    url: String,
    signature: String,
}

/// Whether this copy was put here by the per-user setup, the only kind that
/// setup can update. MSI and standalone copies use the download page.
pub fn installed_by_setup() -> bool {
    let folder = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Chryypt\Cyron Uninstaller GPUI")
        .and_then(|key| key.get_value::<String, _>(""));
    let (Ok(folder), Ok(program)) = (folder, std::env::current_exe()) else { return false };
    let same = |path: &Path| path.canonicalize().ok();
    program.parent().is_some_and(|here| same(here).is_some() && same(here) == same(Path::new(&folder)))
}

/// Asks GitHub for the newest version.
pub fn check(current: &str) -> Result<Answer, String> {
    match get(FEED, FEED_LIMIT, |_, _| {})? {
        Some(feed) => read_feed(&feed, current),
        None => Ok(Answer::NoFeed),
    }
}

fn read_feed(feed: &[u8], current: &str) -> Result<Answer, String> {
    let odd = || "The update list couldn't be read.".to_string();
    let mut feed: Feed = serde_json::from_slice(feed).map_err(|_| odd())?;
    // A beta is older than the full version it leads up to.
    let (current, beta) = current.split_once('-').map_or((current, false), |(version, _)| (version, true));
    let (offered, mine) = (numbers(&feed.version).ok_or_else(odd)?, numbers(current).ok_or_else(odd)?);
    if offered < mine || (offered == mine && !beta) {
        return Ok(Answer::Current);
    }
    let setup = feed.platforms.remove(PLATFORM).ok_or_else(odd)?;
    let file = setup.url.strip_prefix(DOWNLOADS).ok_or_else(odd)?;
    if file.contains("..") || !file.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/._-%".contains(&byte)) {
        return Err(odd());
    }
    let path = setup.url[format!("https://{HOST}").len()..].to_string();
    Ok(Answer::Newer(Update { version: feed.version, path, signature: setup.signature }))
}

/// `1.2.3` only: the feed never offers a preview.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts = version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()?;
    parts.try_into().ok()
}

/// A setup that passed every check. The open file keeps it as it was checked.
pub struct Ready {
    path: PathBuf,
    _held: File,
}

/// Downloads and checks the setup. `percent` rises to 100 on the way.
pub fn download(update: &Update, folder: &Path, percent: &AtomicU64) -> Result<Ready, String> {
    let setup = get(&update.path, SETUP_LIMIT, |so_far, all| {
        percent.store(so_far * 100 / all.max(so_far), Ordering::Relaxed);
    })?
    .ok_or("The new version isn't there to download.")?;
    keep_genuine(&setup, update, PUBLIC_KEY, folder)
}

/// Starts a checked setup. It waits for this copy to close and then opens the
/// new one, so the caller has to end the program right after.
pub fn start(ready: &Ready) -> Result<(), String> {
    Command::new(&ready.path)
        .args(["/P", "/R", "/UPDATE"])
        .spawn()
        .map(drop)
        .map_err(|error| format!("The new version couldn't start: {error}"))
}

/// Saves a genuine setup where nobody can change it any more.
fn keep_genuine(setup: &[u8], update: &Update, key: &str, folder: &Path) -> Result<Ready, String> {
    let failed = |error: std::io::Error| format!("The new version couldn't be saved: {error}");
    verify(setup, update, key)?;
    std::fs::create_dir_all(folder).map_err(failed)?;
    let path = folder.join("cyron-setup.exe");
    // The one from last time goes first: `create_new` below never writes
    // through a link that something else left there.
    let _ = std::fs::remove_file(&path);
    OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut file| file.write_all(setup)).map_err(failed)?;
    const SHARE_READ: u32 = 1;
    let mut held = OpenOptions::new().read(true).share_mode(SHARE_READ).open(&path).map_err(failed)?;
    let mut saved = Vec::with_capacity(setup.len());
    held.read_to_end(&mut saved).map_err(failed)?;
    if saved != setup {
        return Err("The new version changed while it was being saved, so Cyron didn't open it.".into());
    }
    Ok(Ready { path, _held: held })
}

/// The signature has to fit the bytes, and name this product and version, so
/// an older setup can't be passed off as a new one.
fn verify(setup: &[u8], update: &Update, key: &str) -> Result<(), String> {
    let genuine = || -> Option<()> {
        let text = base64::engine::general_purpose::STANDARD.decode(update.signature.trim()).ok()?;
        let signature = Signature::decode(std::str::from_utf8(&text).ok()?).ok()?;
        PublicKey::from_base64(key).ok()?.verify(setup, &signature, false).ok()?;
        let name = format!("file:Cyron Uninstaller GPUI_{}_x64-setup.exe", update.version);
        signature.trusted_comment().split('\t').any(|part| part == name).then_some(())
    };
    genuine().ok_or_else(|| "The download isn't a genuine Cyron, so nothing was installed.".into())
}

/* ------------------------------------------------------------------- https */

struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(handle: *mut core::ffi::c_void) -> Result<Self, String> {
        if handle.is_null() { Err(offline()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn offline() -> String {
    format!("GitHub couldn't be reached: {}", std::io::Error::last_os_error())
}

/// One file from GitHub over HTTPS, with Windows' own certificates and proxy
/// settings. `None` when GitHub says there is no such file.
fn get(path: &str, limit: usize, mut progress: impl FnMut(u64, u64)) -> Result<Option<Vec<u8>>, String> {
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let ok = |result: i32| if result == 0 { Err(offline()) } else { Ok(()) };
    // SAFETY: every handle is checked, and closed children first by its Drop;
    // the strings outlive the calls that read them.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            wide("Cyron").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        ok(WinHttpSetTimeouts(session.0, 20_000, 20_000, 20_000, 20_000))?;
        let site = Handle::new(WinHttpConnect(session.0, wide(HOST).as_ptr(), 443, 0))?;
        // Redirects are followed, but never from HTTPS to plain HTTP.
        let request = Handle::new(WinHttpOpenRequest(
            site.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        ok(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        ok(WinHttpReceiveResponse(request.0, null_mut()))?;
        let number = |header: u32| {
            let (mut value, mut size) = (0u32, 4u32);
            let found = WinHttpQueryHeaders(
                request.0,
                header | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                std::ptr::addr_of_mut!(value).cast(),
                &mut size,
                null_mut(),
            );
            (found != 0).then_some(value)
        };
        match number(WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            Some(404) => return Ok(None),
            other => return Err(format!("GitHub answered with an error ({}).", other.unwrap_or(0))),
        }
        let all = number(WINHTTP_QUERY_CONTENT_LENGTH);
        let mut body = Vec::new();
        let mut part = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            ok(WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&part[..read as usize]);
            if body.len() > limit {
                return Err("The download is larger than Cyron expects, so it stopped.".into());
            }
            progress(body.len() as u64, all.map_or(0, u64::from));
        }
        if all.is_some_and(|all| all as usize != body.len()) {
            return Err("The download stopped early. Try again.".into());
        }
        Ok(Some(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(version: &str, url: &str) -> Vec<u8> {
        format!(r#"{{"version":"{version}","platforms":{{"{PLATFORM}":{{"signature":"c2ln","url":"{url}"}}}}}}"#)
            .into_bytes()
    }

    #[test]
    fn only_a_newer_version_from_cyrons_own_releases_is_offered() {
        let good = format!("{DOWNLOADS}v0.10.0/Cyron.Uninstaller.GPUI_0.10.0_x64-setup.exe");
        let Ok(Answer::Newer(update)) = read_feed(&feed("0.10.0", &good), "0.9.2") else { panic!() };
        assert_eq!(update.version, "0.10.0");
        assert!(update.path.starts_with("/Ry0x7/cyron-uninstaller/releases/download/v0.10.0/"));
        for version in ["0.9.2", "0.9.1", "0.2.10"] {
            assert_eq!(read_feed(&feed(version, &good), "0.9.2"), Ok(Answer::Current));
        }
        assert!(matches!(read_feed(&feed("0.10.0", &good), "0.10.0-beta.1"), Ok(Answer::Newer(_))));
        assert_eq!(read_feed(&feed("0.9.2", &good), "0.10.0-beta.1"), Ok(Answer::Current));
        for bad in [
            feed("1.0.0", "https://example.com/setup.exe"),
            feed("1.0.0", "http://github.com/Ry0x7/cyron-uninstaller/releases/download/v1/a.exe"),
            feed("1.0.0", &format!("{DOWNLOADS}../../../../other/app/releases/download/v1/a.exe")),
            feed("1.0.0-rc.1", &good),
            feed("one", &good),
            b"<html>".to_vec(),
        ] {
            assert!(read_feed(&bad, "0.9.2").is_err());
        }
    }

    /// Minisign's published example key and signature for the text `test`.
    const EXAMPLE_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const EXAMPLE: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";

    fn signed(signature: &str) -> Update {
        let signature = base64::engine::general_purpose::STANDARD.encode(signature);
        Update { version: "1.0.0".into(), path: String::new(), signature }
    }

    #[test]
    fn only_a_sealed_name_and_unchanged_bytes_are_genuine() {
        let key = PublicKey::from_base64(EXAMPLE_KEY).unwrap();
        let signature = Signature::decode(EXAMPLE).unwrap();
        // The example really is valid, so what follows is refused for its name.
        key.verify(b"test", &signature, false).unwrap();
        assert!(verify(b"test", &signed(EXAMPLE), EXAMPLE_KEY).is_err());
        // Writing the right name in breaks the seal.
        let renamed = EXAMPLE.replace("file:test", "file:Cyron Uninstaller GPUI_1.0.0_x64-setup.exe");
        assert!(verify(b"test", &signed(&renamed), EXAMPLE_KEY).is_err());
        assert!(verify(b"tesT", &signed(EXAMPLE), EXAMPLE_KEY).is_err());
        assert!(verify(b"test", &signed(EXAMPLE), PUBLIC_KEY).is_err());
        assert!(verify(b"test", &signed("nonsense"), EXAMPLE_KEY).is_err());
        assert!(PublicKey::from_base64(PUBLIC_KEY).is_ok());
    }
}
