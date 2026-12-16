# Release checklist

Setup and signing are in [build and signing](BUILD_AND_SIGNING.md).

## Gates

- [ ] `npm run typecheck`
- [ ] `npm test`
- [ ] `npm run docs:check`
- [ ] `node scripts/verify-dist.mjs` → `DIST_OK`
- [ ] `node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml`
- [ ] `node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml --test security -- --nocapture`
- [ ] `node scripts/msvc-env.mjs cargo test --manifest-path src-tauri/Cargo.toml --test cleanup_stress -- --nocapture`
- [ ] `node scripts/verify-cleanup.mjs` → `CLEANUP_FIXTURE_OK`
- [ ] `node scripts/verify-e2e.mjs` → `RC1_E2E_FIXTURE_OK`
- [ ] `node scripts/benchmark-competitive.mjs` → `BENCHMARK_OK`
- [ ] `node scripts/verify-desktop-binary.mjs` → `DESKTOP_BINARY_OK`
- [ ] `node scripts/smoke-desktop.mjs` → `DESKTOP_SMOKE_OK`
- [ ] `node scripts/verify-release-bundles.mjs` → `RELEASE_BUNDLES_OK`
- [ ] `npm run verify:updater` → `UPDATER_ARTIFACTS_OK` (after the steps below)
- [ ] `npm run verify:metadata` → `WINDOWS_METADATA_OK`
- [ ] `npm run verify:signatures` → `SIGNATURES_VERIFIED_OK` for signed releases. Unsigned builds fail here and must not be presented as trusted.
- [ ] NSIS `/S`: install, relaunch, repair, uninstall, reinstall. Check the HKCU uninstall entry, install folder and app data ([2026-11-17 run](evidence/2026-11-17-installer-release.md)).
- [ ] MSI: an unelevated `/qn` run returns 1603 / 1925 as expected. Run an elevated install and uninstall before claiming MSI support.

## Updater files and assets

With `TAURI_SIGNING_PRIVATE_KEY` set:

```powershell
npm run build:release
node scripts/generate-updater-manifest.mjs --tag v<version>
npm run verify:updater
node scripts/generate-checksums.mjs --output src-tauri/target/release/bundle/SHA256SUMS.txt --require-updater
```

Attach to the GitHub release:

1. `Cyron Uninstaller_<version>_x64-setup.exe`
2. `Cyron Uninstaller_<version>_x64_en-US.msi`
3. `cyron.exe`
4. `latest.json`
5. `SHA256SUMS.txt`

Never publish `latest.json` without the matching setup and `.sig`. It must list only `windows-x86_64-nsis`, or MSI installs would be replaced by the per-user package.

## Upgrade check

An upgrade must not touch `%APPDATA%\dev.cyron.uninstaller\` (`history.json`, `app-history.json`, `cleanup-log.json`, `quarantine\`).

1. Put scan history and a quarantine batch there.
2. Install version N+1 over N.
3. Launch and confirm history, quarantine and settings are intact.

Evidence so far:

- NSIS repair and upgrade kept app data; a downgrade passed (G135).
- In-app update from 0.2.7 to 0.2.8 passed with history and quarantine intact ([receipt](evidence/2026-12-10-in-app-update-0.2.7-to-0.2.8.md)).
- **Still open:** install and update on a clean VM, and an elevated MSI install and uninstall.
- 0.2.1 installs need one manual 0.2.2 install before in-app updates work.

MSI UpgradeCode stays `{C2BCD648-205F-5904-9E5C-85726E376EC2}`.
