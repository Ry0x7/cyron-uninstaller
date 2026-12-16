# Design system

A calm utility shell modelled on macOS System Settings and Activity Monitor, while staying a native Windows app. The [earlier spec](https://github.com/Ry0x7/cyron-uninstaller/blob/cb8e919/docs/development/DESIGN.md) records the old palette and contrast measurements.

## Direction

- **One accent.** `--accent` is the only interactive color. Success, warning and danger colors show state only.
- **Cool greys** in light and dark.
- **Structure from spacing, headings and hairlines,** not card grids. Panels group real work.
- **Cards, not borders:** `--surface` with `--shadow-card`; controls use `--fill`; primary buttons use `--accent-fill`.
- **Monospace only** for paths, sizes, identifiers and tabular numbers.
- **Blur only on the sticky header,** with an opaque fallback. No gradients, neon, glow or uppercase eyebrows.
- **Native titlebar.** No fake window controls.

## Navigation

Home, Search, Applications, Storage & Cleanup, Performance, History & Recovery, with Settings in the sidebar footer. Hunter Mode is an action inside Applications.

## Tokens

Defined in `src/styles/tokens.css`. Feature CSS adds no other colors, radii or shadows.

| Role | Rule |
|---|---|
| Type | Segoe UI Variable Display for headings, Variable Text for UI, Cascadia Mono for paths and figures |
| Page title | 28px / 700 / -0.028em |
| Section title | 15px / 600 / -0.012em |
| Body | 13px / 1.5 |
| Secondary | 12px / 1.5 |
| Caption | 11.5px / 1.45 |
| Radius | 5 xs, 7 controls, 9 buttons and inputs, 14 cards, 20 dialogs |
| Spacing | 4, 8, 12, 16, 20, 24, 32, 48 |
| Shadow | `--shadow-card` panels; `--shadow-1` raised rows and segment thumbs; `--shadow-2` dialogs only |
| Fill | `--fill` controls and tracks; `--fill-strong` hover and pressed |
| Motion | 120–190ms `--ease`, no page-load animation |

## Components

Shared primitives are in `src/components/ui.tsx`: `ViewHeader`, `SectionHeader`, `PageTabs`, `Panel`, `Stat`, `Badge`, `Button`, `IconButton`, `SearchField`, `Segmented`, `Toggle`, `Select`, `Field`, `ProgressBar`, `Spinner`, `Skeleton`, `EmptyState`, `Banner`, `Drawer`, `Modal`, `KeyValue`.

- `PageTabs` for destination tabs; `Segmented` for filters and local modes.
- A destructive action names its target and consequence. Never shorten safety copy away.
- Give a panel a header only if it has a title or action. Avoid nested panels.
- Long names wrap or truncate, never overflow. Buttons never shrink to zero.

**Performance** tabs: Monitor, Processes, Hardware, Startup, Diagnose. Live tabs poll once a second while visible and not paused. **Disk space** is a nested canvas treemap with a name and size header on each folder.

## States

Cover every reachable state: loading, empty, error or stale, disabled, in progress, success, partial and recovery. Skeletons match the final layout. Errors name the problem and next step. A run that moved some files is **partial**, never complete or cleanly cancelled.

## Accessibility

- Visible `:focus-visible` ring on every control.
- Dialogs and drawers trap focus, close on Escape and return focus.
- Controls at least 32px high; sidebar rows 36px.
- Contrast 4.5:1 for body and placeholder text, 3:1 for large text.
- `prefers-reduced-motion` removes movement. Forced colors keep borders and selection visible.
- Icon-only controls have labels.

## Screenshots and website

`npm run preview:screenshots` renders the frontend with sample data into `docs/screenshots/`. Call these previews, never native captures. Website pairs: `npm run preview:screenshots -- --scale 2 --themes light,dark --out <dir>`, stored as WebP in `landing/assets/ui/`.

The site in `landing/` follows the same style. Its motion stops under reduced motion, it reads fully without JavaScript, and its live monitor is a labelled simulation that never reads the visitor's computer.

## Verification

Native screenshots at 1320×860 and 1000×680, keyboard traversal and an overflow check. A successful build is not visual evidence.
