# Implementation status

Last updated 2026-12-10, for v0.2.10.

## Release readiness

The [2026-11-17 release audit](RELEASE_AUDIT_2026-11-17.md) says **not production ready, release blocked**. The blockers are unsigned binaries and native paths that have not been exercised, not a data-loss defect found by the tests. No competitor was installed or run; [the comparison](COMPETITOR_COMPARISON.md) is from documentation only.

## Done

| Area | What works |
| --- | --- |
| Inventory | Win32, Store/MSIX, Steam and portable discovery; MSI detection; installed/removed history |
| Uninstall | Server-held plans, exit-code checks, batch queue for Win32 uninstallers, guarded process ending |
| Leftovers | Risk ratings, `.reg` backup, quarantine, broken-entry removal |
| Disk | Directory walk, treemap and tree, duplicates, categories, reviewed recycle and permanent delete |
| Cleanup | Cache catalog and providers, project artifacts, read-only default, journaled quarantine, no-overwrite restore |
| Windows | Explorer verbs, Hunter Mode, startup toggles, version metadata, NSIS and MSI packaging |
| Performance | Live metrics, 20-second capture, driver evidence, task list, baselines, recommendations |
| Updates | In-app NSIS update, run live from 0.2.7 to 0.2.8 with history and quarantine intact ([receipt](evidence/2026-12-10-in-app-update-0.2.7-to-0.2.8.md)) |
| Testing | WebDriver journeys against the real window ([receipt](evidence/2026-11-17-desktop-e2e.md)) |

## Not verified

| Item | State |
| --- | --- |
| Store/MSIX removal | Built; real removal not run |
| Vendor and MSI uninstall | Tested with harmless fixtures only |
| MFT scan, boot impact, WPR trace | Need administrator rights; not run live |
| Full-drive search index | Unit tested; no full build or UI click-through |
| System health tab | No desktop click-through |
| End Task and Hardware tabs | Not verified natively |
| MSI install | Needs elevation; not run |
| Clean-VM install and update | Not run |
| 125% and 150% scaling, screen readers | Not checked |
| Explorer verbs | Not covered by desktop tests |
| Public code signing | Not available; local self-signed only |

## Known limits

- Portable apps have no uninstaller, so Cyron offers leftover scanning only.
- MFT and directory-walk totals differ by design; see [benchmarks](BENCHMARKS.md).
- Project discovery stops at 60,000 directories, 400 projects and 24 roots. Add other folders yourself.
- Project "old" labels come from timestamps. They are not permission to delete.
- Rebuild commands are shown, never run.
- Only `.next/cache` is offered. A self-hosted Next.js server may keep ISR data there that depends on an upstream source.
- Moved cache locations (`UV_CACHE_DIR`, `PIP_CACHE_DIR`, `HF_HOME`, `OLLAMA_MODELS`, per-drive pnpm stores) are not found.
- Quarantine is capped at 20 GB, and cleanup stops below 512 MB free.
- Performance figures are short samples. Per-process I/O includes network traffic, and DPC/ISR time isn't tied to a driver. Before/after baselines show association only.
- Desktop tests don't cover cache cleanup, project cleanup, duplicates, treemap drill-down or Store removal.
- Three scan-index IPC commands are registered but unused.

Early history is in [the phase archive](archive/PHASE_HISTORY.md).
