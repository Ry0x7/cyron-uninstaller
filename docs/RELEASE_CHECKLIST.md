# Release checklist

Setup and signing are in [build and signing](BUILD_AND_SIGNING.md).

## Gates

- [ ] `npm test`
- [ ] `npm run docs:check`
- [ ] `npm run landing:check`
- [ ] `node scripts/msvc-env.mjs cargo test -p cyron-core --test security -- --nocapture`
- [ ] `node scripts/msvc-env.mjs cargo test -p cyron-core --test cleanup_stress -- --nocapture`
- [ ] `node scripts/verify-cleanup.mjs` → `CLEANUP_FIXTURE_OK`
- [ ] `node scripts/verify-e2e.mjs` → `RC1_E2E_FIXTURE_OK`
- [ ] `node scripts/benchmark-competitive.mjs` → `BENCHMARK_OK`
- [ ] `node scripts/verify-desktop-binary.mjs` → `DESKTOP_BINARY_OK`
- [ ] `node scripts/smoke-desktop.mjs` → `DESKTOP_SMOKE_OK`
- [ ] `node scripts/verify-release-bundles.mjs` → `RELEASE_BUNDLES_OK`
- [ ] `npm run verify:legacy-feed` → `LEGACY_FEED_OK`
- [ ] `npm run verify:metadata` → `WINDOWS_METADATA_OK`
- [ ] `npm run verify:signatures` → `SIGNATURES_VERIFIED_OK` for signed releases. Unsigned builds fail here and must not be presented as trusted.
- [ ] NSIS `/S`: install, relaunch, repair, uninstall, reinstall. Check the HKCU uninstall entry, install folder and app data.
- [ ] MSI: an unelevated `/qn` run returns 1603 / 1925 as expected. Run an elevated install and uninstall before claiming MSI support.

## Publish

1. Set the version in `Cargo.toml`, `crates/cyron-core/Cargo.toml`, `Cargo.lock` and `package.json`, and write `docs/RELEASE_NOTES_v<version>.md`.
2. Run the **Release** workflow by hand on `main`. Without a tag it builds, tests and packages, and publishes nothing. Try the files it leaves on the run.
3. Push the tag `v<version>`. The workflow builds again and publishes.

A version with a `-`, such as `0.3.0-beta.1`, becomes a pre-release. It is never the newest release, so 0.2.x copies and the website don't move to it.

Attached to the GitHub release (GitHub turns spaces into dots):

1. `Cyron Uninstaller GPUI_<version>_x64-setup.exe`
2. `Cyron Uninstaller GPUI_<version>_x64_en-US.msi`
3. `cyron.exe`
4. `latest.json`, the v0.2.10 file unchanged, so 0.2.x copies keep getting "up to date"
5. `SHA256SUMS.txt`

## Upgrade check

An upgrade must not touch `%APPDATA%\dev.cyron.uninstaller\` (`history.json`, `app-history.json`, `cleanup-log.json`, `quarantine\`).

1. Put scan history and a quarantine batch there.
2. Install version N+1 over N.
3. Launch and confirm history, quarantine and settings are intact.

Evidence so far:

- NSIS repair and upgrade kept app data; a downgrade passed (G135).
- In-app update from 0.2.7 to 0.2.8 passed with history and quarantine intact.
- **Still open:** install and update on a clean VM, and an elevated MSI install and uninstall.

These are from 0.2.x. MSI UpgradeCode stays `{1B682DAD-2AD3-44B7-8461-BA5B96E6896E}`.
