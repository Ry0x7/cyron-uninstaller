# Cyron Design System

Phase 5 replaced the old ink-and-teal dashboard language with a calm utility shell. The 2026-11-27 overhaul moves that shell toward an Apple-style system tool (macOS System Settings / Activity Monitor feel) while staying a native Windows app. Product truth, safety copy and backend behaviour are unchanged.

The [earlier design spec at cb8e919](https://github.com/Ry0x7/cyron-uninstaller/blob/cb8e919/docs/development/DESIGN.md) records the former palette, layout and contrast measurements.

## Direction

Cyron should feel like a well-made Apple system tool running on Windows: soft neutral background, borderless content cards with hairline shadows, translucent fills for controls, a source-list sidebar, a translucent sticky header, one blue accent and native system type (Segoe UI Variable on Windows, SF Pro where present). The interface disappears into the task.

- **One accent:** `--accent` is the only interactive accent. Semantic success, warning and danger colors are used only for state.
- **One neutral family:** cool greys in light and dark. No warm/cool mix.
- **No card grids as page structure.** Use spacing, headings and hairlines first; panels group real work.
- **No mono labels.** Monospace is reserved for paths, sizes, identifiers and tabular numbers.
- **Cards, not borders.** Panels are `--surface` cards using `--shadow-card`; controls use `--fill` / `--fill-strong` instead of outlines. Primary buttons use `--accent-fill`.
- **Translucency only where Apple uses it:** the sticky view header blurs content beneath it, with an opaque fallback. No decorative glass, gradients, neon or glow; no uppercase eyebrows.
- **Native titlebar.** The OS window frame remains; the app does not fake traffic lights or window controls.

## Navigation

Five primary destinations, always in this order:

1. Overview
2. Free up space
3. Apps
4. Leftovers
5. Speed

Recently removed, Settings and Support Cyron sit at the bottom of the sidebar. Ctrl+K opens Find a file from anywhere. Related tools live inside their destination:

- **Apps:** installed apps, details, uninstalling one or several, finding an app by its window.
- **Free up space:** four groups of files that apps can make again. With advanced tools on: disk map, duplicate files and project build files.
- **Speed:** a check-up, startup apps, live readings, running apps and this PC's hardware.
- **Recently removed:** put things back or delete them for good, and the activity list.

## Tokens

Defined in `crates/cyron/src/theme.rs`: `Palette` holds the colors for light and dark, `metrics` the sizes.

| Role | Rule |
|---|---|
| Type | Segoe UI Variable Display for headings, Segoe UI Variable Text for UI, Cascadia Mono for paths and figures |
| Page title | 28px / 700 / -0.028em |
| Section title | 15px / 600 / -0.012em |
| Body | 13px / 1.5 |
| Secondary | 12px / 1.5 |
| Caption | 11.5px / 1.45 |
| Radius | 5 xs, 7 controls, 9 buttons/inputs, 14 cards/panels, 20 dialogs |
| Spacing | 4, 8, 12, 16, 20, 24, 32, 48 |
| Shadow | `--shadow-card` for cards and panels; `--shadow-1` for raised rows and segmented thumbs; `--shadow-2` only for dialogs |
| Fill | `--fill` for controls, search and segmented tracks; `--fill-strong` for hover/pressed |
| Motion | 120–190ms `--ease`; no page-load choreography |

Every color, size and radius comes from there. A screen must not introduce its own.

## Components

Shared pieces live in `crates/cyron/src/ui.rs` and `crates/cyron/src/components.rs`:

- `page`, `page_header`, `section_title`, `card` lay out a screen.
- `plain_row`, `check_row`, `icon_tile`, `category_tile`, `safety_label` build lists.
- `segmented`, `text_link`, `details_disclosure` are the small controls. Buttons, switches and inputs come from `gpui-kit`.
- `banner`, `result_card`, `empty_state`, `skeleton`, `meter`, `stat`, `scan_ring` show state.
- `review_sheet` is the last look before anything is removed.

Rules:

- Use `segmented` for the tabs and filters inside a screen.
- A destructive action names its exact target and consequence. Existing confirmation plans and safety copy are not shortened away.
- A panel gets a header only when it has a real title or action. Avoid nested panels.
- Long names wrap or truncate intentionally, never overflow. Interactive actions never shrink to zero.

## Screenshots and the website

- Screenshots come from the running app with sample data, in light and dark. The landing page stores its pairs as WebP in `landing/assets/ui/` and shows the one that matches the page.
- The website in `landing/` follows the same direction as the app: neutral surfaces, one blue accent, cards without heavy borders. Motion is progressive: scroll-linked effects (hero tilt, word-by-word manifesto, pinned horizontal tour, scrubbed showcase) and the simulated live monitor stop or flatten under reduced motion, and the page reads fully without JavaScript. The live monitor demo is simulated in the browser and says so; it never reads the visitor's computer.

## States

Every surface must cover the states it can actually reach: loading, empty, error/stale, disabled, in-progress, success, partial and recovery. Loading skeletons should match the final layout. Errors name the problem and the next action. Empty states explain how to fill the surface. A run that moved some files is **partial**; it is never described as completed or as a clean cancellation.

## Accessibility

- Visible `:focus-visible` ring on every control.
- Dialog and drawer focus trap, Escape to close, focus returned to the trigger.
- Minimum 32px control height; sidebar rows 36px.
- Body and placeholder text meet 4.5:1; large text 3:1.
- `prefers-reduced-motion` removes spatial movement.
- Icon-only controls have an accessible label.

## Verification

Native screenshots at 1320×860 and 1000×680, plus keyboard traversal and a layout probe for horizontal overflow. A build is not visual evidence.
