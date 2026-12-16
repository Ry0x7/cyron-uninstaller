# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Cyron ships only as a native Windows desktop app (Tauri v2 and WebView2). "web" names the rendering surface for design work.

## Users

Mainly non-technical Windows users who open Cyron when a drive is full, a program will not go away or the PC feels slow. They may not know what a cache or registry entry is, and they worry about deleting the wrong thing. They should finish a task without reading docs.

Also developers and power users who want measured detail, quarantine and exact file evidence. That depth stays one level below the default path.

## Product Purpose

See what is installed, see what is using space, and remove software or caches safely, in one local tool. Success means a first-time user can do this without help or fear of losing personal data.

## Positioning

A review-first cleanup tool, not a one-click booster. Numbers come from local measurement, destructive actions list their exact targets, and moved files go to a restorable quarantine. Zero telemetry.

## Operating Context

- Windows 10 (1809+) and 11, x64, with WebView2.
- Per-user NSIS install by default. The MSI does not use in-app updates.
- Runs without administrator rights. Elevation is optional, for MFT reads, administrator mode and WPR tracing.
- Used occasionally, often under mild stress. Vendor uninstallers may open their own windows.
- No account, telemetry or background polling. The only network request is an update check you start, in Settings → About.
- Keyboard use, common display scales, light and dark.

## Capabilities and Constraints

Capabilities: inventory of Win32, Store, Steam and portable apps; vendor and Store uninstall with separate leftover review; disk map, tree, duplicates and categories; cache cleanup (read-only by default); quarantine and activity history; system health checks; performance, process, startup and hardware views; a search index over fixed drives; Explorer context menu; in-app updates.

Constraints:

- No arbitrary commands from the frontend, and no shell interpreters for uninstall commands.
- No automatic cleaning, registry cleaning, "RAM booster", or service or Defender tweaks.
- Destructive operations need a server-held, single-use, expiring confirmation that says exactly what will move.
- Quarantine is the default. Permanent deletion is a separate, explicit action.
- The backend refuses protected locations and critical processes.
- Every figure is measured or shown as unavailable. No invented scores.
- Releases are unsigned, so copy must not imply SmartScreen trust.
- Say "files", "space", "program" and "restore" first. Explain technical terms where they appear.

## Brand Commitments

- Name: Cyron. Publisher: Chryypt.
- Voice: calm, direct and honest. Say what happened and the next safe step. Never alarmist, salesy or vague about risk.
- A quiet Windows system tool with Apple-settings restraint. Refine the interface; do not rebrand it.
- No fake urgency, dark patterns, nagging or account prompts.

## Evidence on Hand

- App and design system: `src/`, `docs/DESIGN.md`, `src/styles/tokens.css`, `src/components/ui.tsx`.
- Safety rules: `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/SECURITY.md`.
- Behavior: `docs/USER_GUIDE.md`, `docs/IMPLEMENTATION_STATUS.md`.
- Sample-data screenshots: `docs/screenshots/`. Receipts: `docs/evidence/`.
- There are no testimonials, case studies or third-party audits. Do not invent them.

## Product Principles

1. No file format, registry term or cache name is needed for the main job.
2. Nothing destructive happens without a plain review. Reversibility beats speed.
3. Show measured truth, including "unavailable".
4. Depth is available, never required.
5. Stay local and quiet.

## Accessibility & Inclusion

Plain language, keyboard operation and screen-reader support are requirements. Focus rings, dialog focus trapping, Escape return and reduced motion work today. Narrator/NVDA, forced colors and 200% text scaling still need manual checks.
