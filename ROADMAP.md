# Roadmap

Cyron is a Windows tool for uninstalling apps, finding what uses disk space and cleaning caches, with a review before anything changes.

`[x]` means implemented and covered by automated tests. Live, unverified paths are listed in [implementation status](docs/IMPLEMENTATION_STATUS.md).

## Done

- [x] **1. Foundation:** desktop shell, Win32 app discovery, cancellable scanning, treemap and folder tree, first cache catalog, scan history.
- [x] **2. Disk intelligence:** elevated MFT reader with a directory-walk fallback, virtualized tree, filters, three-stage duplicate check, storage categories.
- [x] **3. Review-first cleaner:** single-use 10-minute plans, quarantine with a recovery journal, no-overwrite restore, protected paths, audit log.
- [x] **4. Uninstaller:** vendor uninstall with reboot tracking, shell rejection, guarded process ending, leftover scanning, `.reg` backups, batch queue, 20 GB quarantine cap.
- [x] **5. Packaging:** Store, Steam and portable discovery, release workflow, NSIS and MSI installers, data kept across upgrades.
- [x] **6. Feature expansion:** Explorer context menu, disk-to-cleaner review, declarative cleanup providers, benchmarks.
- [x] **7. Signing and provenance:** metadata audit, self-signed signing pipeline with negative tests, [signing policy](docs/CODE_SIGNING_POLICY.md), history privacy audit, `v0.1.0` published, `npm run docs:check` in CI.
- [x] **7.4. Hunter Mode and Explorer actions:** window targeting (now **Find by window** in Applications), reviewed force delete, lock finding and process ending.
- [x] **Performance:** live metrics, startup inventory with reversible toggles, symptom guides, baselines, optional WPR trace. No RAM boosters or registry cleaning.
- [x] **Rust and GPUI rewrite (0.3.0 beta):** the whole app in one Rust program, without WebView2, React or Tauri.
- [x] **UI rebuild:** one [design system](docs/DESIGN.md), simpler navigation, keyboard focus, reduced motion, honest partial-failure states.

## Phase 8: trusted signing and scale

- [x] Store package removal through WinRT (live removal not verified).
- [x] 0.2.0 release candidates, unsigned.
- [ ] Publicly trusted Authenticode signing, or label every release as unsigned.
- [ ] Sign updates in the release workflow, so the app can install them.
- [ ] Scan several drives at once.
