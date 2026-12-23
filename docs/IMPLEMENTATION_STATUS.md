# Implementation status

Last updated 2026-12-23, for the 0.3.0 beta.

## Release readiness

**Beta: for testing, not production.** The binaries are unsigned, and some paths below have not been exercised. No competitor was installed or run; [the comparison](COMPETITOR_COMPARISON.md) is from documentation only.

## Done

| Area | What works |
| --- | --- |
| Inventory | Win32, Store/MSIX, Steam and portable discovery; MSI detection; installed/removed history |
| Uninstall | Server-held plans, exit-code checks, batch queue for Win32 uninstallers, guarded process ending |
| Leftovers | Risk ratings, `.reg` backup, quarantine, broken-entry removal, items Windows blocks (after its permission prompt), scheduled tasks and services |
| Disk | Directory walk, treemap and tree, duplicates, categories, reviewed recycle and permanent delete |
| Cleanup | Cache catalog and providers, project artifacts, read-only default, journaled quarantine, no-overwrite restore |
| Windows | Explorer verbs, Hunter Mode, startup toggles, version metadata, NSIS and MSI packaging |
| Performance | Live metrics, 20-second capture, driver evidence, task list, baselines, recommendations |
| Updates | Check, signed download and restart, proven with the 0.2.10 setup on a test machine. Releases are not signed for it yet, so the button opens the download page |
| Testing | All Rust tests on real Windows; every screen clicked through in light and dark |

## Not verified

| Item | State |
| --- | --- |
| Store/MSIX removal | Built; real removal not run |
| Vendor and MSI uninstall | Tested with harmless fixtures only |
| Windows permission prompt | Test machines are always administrator, so the prompt was never seen |
| Boot impact, WPR trace | Need administrator rights; not run live |
| MSI install through the permission prompt | Not run. Install, update from beta 1 and removal pass as administrator |
| Clean-VM install and update | Not run |
| Screen readers, high contrast, two screens with different scaling | Not checked; 125% and 150% on one screen are fine |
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
- When Recently removed is on another drive, a folder that comes back has ordinary permissions. Its files keep theirs.
