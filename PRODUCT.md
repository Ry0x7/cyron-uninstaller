# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Cyron ships only as a native Windows desktop application (Tauri v2 + WebView2). There is no website product or mobile build; "web" records the rendering surface this design work targets.

## Users

Primary: non-technical Windows users who open Cyron occasionally because a drive is full, a program will not go away, or the PC feels slow. They may not know what a cache, registry entry, quarantine or process image is, and they are cautious about deleting the wrong thing. They must be able to finish a task without reading documentation or asking for help.

Secondary: developers and power users who value the measured detail, reversible quarantine and exact file evidence. They must not lose access to that depth; it moves one level below the default path rather than disappearing.

## Product Purpose

Cyron brings three jobs into one local Windows tool: see what is installed, see what is using disk space, and remove software or caches safely. Success means a first-time user can free space, uninstall a program completely, find what is large, and understand what is slowing the PC down without help and without fear of losing personal data.

## Positioning

Cyron is a review-first cleanup tool, not a one-click booster. Every number comes from a real local measurement, every destructive action is previewed with the exact targets, and moved files go to a restorable quarantine instead of permanent deletion. Deep uninstall, disk exploration and cache cleaning share one evidence model, one safety boundary and zero telemetry. A neighboring product could copy a feature list, but it could not truthfully copy the combination of measured evidence, single-use approvals and no-overwrite recovery.

## Operating Context

- Windows 10 (1809 or later) and Windows 11, x64. Microsoft Edge WebView2 Runtime is required.
- Per-user NSIS install by default; an MSI package exists but does not use in-app updates.
- Normal scanning, analysis and cleanup run without administrator rights. Elevation is optional and explicit: raw-volume MFT reads, administrator mode, and advanced WPR tracing.
- Users run the app occasionally, often under mild stress about disk space or a stubborn program. Third-party uninstallers may open their own windows and ask their own questions.
- Application data and quarantine live in `%APPDATA%\dev.cyron.uninstaller`; the WebView2 runtime cache lives under `%LOCALAPPDATA%`.
- Cyron is local-only: no account, no telemetry, no background update polling. The only network request is the user-initiated update check.
- Updates are user-initiated from Settings → About. The installer closes and restarts the app.
- The app can be driven by keyboard and is expected to remain usable at common Windows display scales and in both light and dark appearance.

## Capabilities and Constraints

Confirmed capabilities:

- Installed application inventory across Win32, current-user Store packages, Steam libraries and portable apps.
- Standard vendor uninstall and Store removal behind reviewed, single-use plans, with separate leftover review.
- Disk space map, folder tree, duplicate detection and storage categories.
- Cache cleanup over measured developer, AI and Windows locations, with read-only mode on by default.
- Recoverable quarantine, activity history and a cleanup log.
- System health scan for dead startup entries and uninstall registrations.
- Performance monitor, process list, startup inventory, hardware and sensor inventory, spike capture and baselines.
- Read-only search index over fixed drives.
- Explorer context-menu integration and an in-app updater.

Durable constraints:

- No arbitrary command execution from the frontend. No shell interpreters for uninstall commands.
- No automatic cleaning, no registry cleaning, no "RAM booster", no service or Defender tweaks.
- Destructive operations require a server-held, single-use, expiring confirmation; the UI must describe exactly what will move.
- Quarantine is the default for moved files. Permanent deletion is a separate, explicit action.
- Protected locations and critical processes are refused in the backend, not only hidden in the UI.
- Every figure is measured or reported as unavailable; no invented scores, estimates or placebo recommendations.
- Windows-only; Win32 APIs are used unconditionally.
- Published binaries are unsigned, so Windows may show an unknown-publisher warning. The copy must not imply SmartScreen trust.
- Terminology: primary screens should say "files", "space", "program" and "restore" before technical terms. When a technical term is necessary, explain it in the same view.

## Brand Commitments

- Name: Cyron. Publisher: Chryypt.
- Voice: calm, direct, honest. State what happened and what the next safe step is. Never alarmist, never salesy, never vague about risk.
- Existing identity: a quiet Windows-native system tool with an Apple-system-settings restraint. This pass refines the incumbent interface; it is not a rebrand and must not replace the visual world.
- No fake urgency, no dark patterns, no nagging, no account prompts.

## Evidence on Hand

- The working application and its design system: `src/`, `docs/DESIGN.md`, `src/styles/tokens.css`, `src/components/ui.tsx`.
- Product and safety invariants: `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/SECURITY.md`.
- User-facing behavior: `docs/USER_GUIDE.md`, `docs/IMPLEMENTATION_STATUS.md`.
- Browser-preview screenshots with illustrative sample data: `docs/screenshots/`.
- Release and verification receipts: `docs/evidence/`.
- No customer testimonials, case studies, usage benchmarks or third-party audit claims exist. Future work must not invent them.

## Product Principles

1. A first-time user should never need to know a file format, registry term or cache name to finish the main job.
2. Nothing destructive happens without a plain-language review of exactly what will move; reversibility beats speed.
3. Show measured truth, including "unavailable", and never fill a gap with an invented score.
4. Depth stays available but never required; expert detail lives one level below the default path.
5. Stay local and quiet: no account, no telemetry, no background network, no pressure.

## Accessibility & Inclusion

Plain-language, keyboard-operable and screen-reader-compatible are product requirements, not optional polish. The current build has visible focus, dialog focus trapping, Escape return and reduced-motion handling; Narrator/NVDA traversal, forced-colors rendering and 200% text scaling remain manual verification gates. The default experience must also work for users who cannot read small print or interpret dense tables.
