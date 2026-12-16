# Roadmap

Cyron is a Windows tool for uninstalling apps, finding what uses disk space and cleaning caches, with a review before anything changes.

`[x]` means implemented and covered by automated tests. Live, unverified paths are listed in [implementation status](docs/IMPLEMENTATION_STATUS.md); early history is in [the phase archive](docs/archive/PHASE_HISTORY.md).

## Done

- [x] **1. Foundation:** Tauri desktop shell, Win32 app discovery, cancellable scanning, treemap and folder tree, first cache catalog, scan history.
- [x] **2. Disk intelligence:** elevated MFT reader with a directory-walk fallback, virtualized tree, filters, three-stage duplicate check, storage categories.
- [x] **3. Review-first cleaner:** single-use 10-minute plans, quarantine with a recovery journal, no-overwrite restore, protected paths, audit log.
- [x] **4. Uninstaller:** vendor uninstall with reboot tracking, shell rejection, guarded process ending, leftover scanning, `.reg` backups, batch queue, 20 GB quarantine cap.
- [x] **5. Packaging:** Store, Steam and portable discovery, release workflow, NSIS and MSI installers, data kept across upgrades.
- [x] **6. Feature expansion:** Explorer context menu, disk-to-cleaner review, declarative cleanup providers, benchmarks.
- [x] **7. Signing and provenance:** metadata audit, self-signed signing pipeline with negative tests, [signing policy](docs/CODE_SIGNING_POLICY.md), history privacy audit, `v0.1.0` published, `npm run docs:check` in CI.
- [x] **7.4. Hunter Mode and Explorer actions:** window targeting (now **Find by window** in Applications), reviewed force delete, lock finding and process ending.
- [x] **Performance:** live metrics, startup inventory with reversible toggles, symptom guides, baselines, optional WPR trace. No RAM boosters or registry cleaning.
- [x] **UI rebuild:** one [design system](docs/DESIGN.md), simpler navigation, keyboard focus, reduced motion, honest partial-failure states.
- [x] **Desktop end-to-end tests:** `npm run test:desktop` drives the real window at two sizes in both themes ([receipt](docs/evidence/2026-11-17-desktop-e2e.md)).

## Phase 8: trusted signing and scale

- [x] Store package removal through WinRT (live removal not verified).
- [x] 0.2.0 release candidates, unsigned ([rc.1](docs/evidence/2026-11-18-release-0.2.0.md), [rc.2](docs/evidence/2026-11-18-release-0.2.0-rc2.md)).
- [ ] Publicly trusted Authenticode signing, or label every release as unsigned.
- [ ] Scan several drives at once.
