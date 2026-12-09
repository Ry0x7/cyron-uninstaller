# In-app update 0.2.7 → 0.2.8 preserves history, cleanup log and quarantine

Date: 2026-12-10 (local, UTC+8; 2026-12-09 UTC)
Machine: Windows 11 Pro 25H2, build 26200.9974, x64
Installed form: per-user NSIS at `%LOCALAPPDATA%\Cyron Uninstaller`
Starting version: published `v0.2.7` (setup SHA-256 `e08c0bd1d446bd20b8575d870a658cea9960919f80ec2fed09b3b02c9a2b7216`, identical to the asset in the v0.2.7 `SHA256SUMS.txt`)
Target version: published `v0.2.8` (`latest.json` from GitHub Releases, Tauri updater signature verified by the app)
Tree under test: `main` after `10d4371` (v0.2.8 release tag `cc638c7`)

## Stores

| Store | Path | Content | Before | After |
| --- | --- | --- | --- | --- |
| Application lifecycle history | `%APPDATA%\dev.cyron.uninstaller\app-history.json` | Installed/removed app identity records | 194 records, 78,618 bytes | 194 records, 78,618 bytes |
| Operation history | `%APPDATA%\dev.cyron.uninstaller\history.json` | Scans, cleanups and outcomes shown in Activity | 81 records, 23,213 bytes | 81 records, 23,213 bytes |
| Cleanup log | `%APPDATA%\dev.cyron.uninstaller\cleanup-log.json` | One summary per cleanup run | 39 records, 16,014 bytes | 39 records, 16,014 bytes |
| Quarantine | `%APPDATA%\dev.cyron.uninstaller\quarantine\<batch>\` | Manifests, recovery journals and moved files | 3 batch folders, 30 files | 3 batch folders, 30 files |

`search-index.bin` is a regenerable metadata cache and was deliberately left out of the seeded copy; it was restored with the real data afterwards.

Persistence is independent of the install directory. The app resolves data through Tauri `app_data_dir()` (Roaming), while the NSIS setup installs under Local AppData. `src-tauri/nsis/installer-hooks.nsh` only adds `CompanyName`, `InternalName` and `OriginalFilename` to the setup's version resource. Between `v0.2.7` and `v0.2.8`, `app_history.rs`, `history.rs` and the cleanup-log serialization in `commands.rs` are unchanged; the `cleanup.rs` diff adds measurement helpers and widens visibility, not a format change.

## Safety arrangement

The real store was backed up before the test and restored afterwards:

- Backup: `%APPDATA%\dev.cyron.uninstaller.backup-20261210-010202` (586 MB, including `search-index.bin`). It is retained after the test and can be removed once the restored state is accepted.
- The live path was seeded with the real JSON stores and a copy of the real quarantine tree, plus two known marker files: `update-test-root-marker.txt` and `quarantine\uninstall-1796217782-27540\UPDATE-TEST-SURVIVOR.txt`.
- The seeded state and the updated app's changes are archived locally only under `tmp/update-test/` (gitignored); no personal data is committed.

## Steps and pass conditions

1. **0.2.7 asset.** Download the published setup and compare its SHA-256 with the release's `SHA256SUMS.txt`. Pass: exact match.
2. **Install 0.2.7.** Run the setup silently over the existing 0.2.8. Pass: `cyron.exe` reports 0.2.7 and the three JSON hashes plus every quarantine file hash are unchanged by the installer alone.
3. **Launch 0.2.7.** Start the installed executable and attach to its WebView2 through the local DevTools endpoint for inspection only. Pass: version 0.2.7 renders; note any startup refresh of `app-history.json` separately from updater effects.
4. **In-app check.** Drive **Settings → About → Software updates → Check for updates** in the real window. Pass: the signed feed offers version 0.2.8.
5. **In-app install.** Choose **Download & install** and accept the native confirmation. Pass: the app closes, the updater-verified NSIS package installs 0.2.8, and Cyron relaunches without a manual installer step.
6. **History.** Pass: `history.json` is byte-identical (81 records) and the named Activity record below is present.
7. **Cleanup log.** Pass: `cleanup-log.json` is byte-identical (39 records) and the named log record below is present.
8. **Quarantine.** Pass: every batch folder and file hash is identical, the app lists the same recoverable file counts, and the seeded survivor marker is byte-identical.
9. **Restore.** Close the app, move the seeded tree aside, copy the backup back. Pass: the restored stores match the pre-test hashes exactly and the marker files are absent.

## Observed result

| Check | Observed | Result |
| --- | --- | --- |
| 0.2.7 setup checksum | `e08c0bd1d446bd20b8575d870a658cea9960919f80ec2fed09b3b02c9a2b7216` vs published `SHA256SUMS.txt` | PASS |
| Installed after setup | `FileVersion 0.2.7`, `ProductVersion 0.2.7` | PASS |
| Installer-only effect on stores | `app-history.json` `194a50dd…`, `history.json` `e1ece9ef…`, `cleanup-log.json` `dfd1fdc8…` unchanged; all 30 quarantine file hashes unchanged | PASS |
| 0.2.7 launch | window rendered `v0.2.7`; startup inventory refresh changed only `lastSeenAt` in `app-history.json` | expected |
| Update offered | `Version 0.2.8`, published 2026-12-09T03:30:36.32Z | PASS |
| Update installed | new Cyron process at 01:08:44, `cyron.exe` `FileVersion 0.2.8`, UI sidebar `v0.2.8` | PASS |
| `history.json` | 81 records; SHA-256 `e1ece9efae3d5a5a8fbb5effd40c93cfe3daff34f2419b0537cb116a190d4ac3` before and after | PASS |
| `cleanup-log.json` | 39 records; SHA-256 `dfd1fdc87820444c8d861027ea7e42b011db6321985e20c7ac5cb053b084f480` before and after | PASS |
| `app-history.json` | 194 records, 194 IDs before and after; 0 missing, 0 added; only `lastSeenAt` changed (176 records) and 18 records are byte-identical | PASS (identity preserved) |
| Quarantine | 3 batch folders, 30 files before and after; every per-file SHA-256 equal | PASS |
| Seeded markers | root marker `b0f548ec…` and quarantine marker `72138849…` unchanged | PASS |
| App's Recovery view | "2 batches recoverable", "2 shown", 1.01 MB; the named batch shows 21 files | PASS |
| App's Activity view | "Operations recorded 81", "81 shown" | PASS |
| App's cleanup log | "39 shown" | PASS |
| Real-data restore | all three JSONs and every quarantine hash match the original; both markers absent | PASS |

Named records checked after the update:

- `app-history.json`: **Visual Studio Build Tools 2022** (`machine-32|79e1d614`) is present; **WinDirStat 2.7.0**, **Cyron Uninstaller** and **Brave** are present. `lastSeenAt` advanced to the new launch time; `installLocation`, `installDate`, `firstSeenAt` and removal fields did not.
- `history.json`: **Cleanup · 3 locations** from 2 Dec 18:29 (38,062 files, 3.09 GB, partial) and **Force Delete: Chryypt-OS-Tauri-0.1.32-x64-portable.zip** from 3 Dec 22:25 remain.
- `cleanup-log.json`: the **Cleanup · 3 locations** entry (38,062 moved) and the **38062 files permanently removed** summary remain.
- Quarantine batch `uninstall-1796217782-27540` contains 21 app-level files; `5-user_prefs.json` and `6-Visited Links` kept their hashes, and the seeded `UPDATE-TEST-SURVIVOR.txt` stayed byte-identical.

## Limitations

- One machine and the per-user NSIS package only. MSI installations are intentionally not offered in-app updates, so that path was not exercised.
- The app's own Recovery view counts 2 batches, not the 3 directories on disk: `run-1795628818-443283400-19412-3-81641f845634` has no `manifest.json`, so the app does not surface it. It still survived at the filesystem level, which is what the quarantine check measured.
- Before-update UI counts were not captured on 0.2.7; the exact JSON and filesystem counts were captured, and the 0.2.8 UI independently reports the same records (81, 39, 2 batches / 22 files).
- `app-history.json` is refreshed on app launch. The installer alone changed no store; the two launches (0.2.7 and the relaunched 0.2.8) advanced `lastSeenAt` only, without changing any ID, name, install metadata or removal state.
- The update was initiated through the real Settings UI and the native confirmation, not by running the 0.2.8 setup directly. The DevTools endpoint was used to click the same DOM controls a person uses and to read the rendered text.
