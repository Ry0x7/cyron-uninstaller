# Design system

A calm utility shell modelled on macOS System Settings and Activity Monitor, while staying a native Windows app. The [earlier spec](https://github.com/Ry0x7/cyron-uninstaller/blob/cb8e919/docs/development/DESIGN.md) records the old palette and contrast measurements.

## Direction

- **One accent** is the interactive color. Success and warning colors show state only, and red also marks what can't be undone.
- **Cool greys** in light and dark.
- **Structure from spacing, headings and hairlines,** not card grids. Panels group real work.
- **Cards, not borders.** One primary button per screen.
- **Monospace only** for paths, sizes, identifiers and tabular numbers.
- **No** gradients, neon, glow, uppercase eyebrows or sparkle icons.
- **One-piece window.** The sidebar and page run to the top edge. The window buttons sit on the page's own colour, stay reachable over sheets and dialogs, and Windows handles their presses.

## Navigation

Overview, Free up space, Apps, Leftovers and Speed, with Recently removed, Settings and Support Cyron in the sidebar footer. Ctrl+K opens **Find a file** from anywhere. Expert tools, like the disk map and running apps, show when **Show advanced tools** is on.

## Tokens

Defined in `crates/cyron/src/theme.rs`: `Palette` holds the colors for light and dark, `metrics` the sizes. A screen adds no colors, radii or sizes of its own.

| Role | Rule |
|---|---|
| Type | Segoe UI Variable for the interface, Cascadia Mono for figures and paths |
| Body | 14px; secondary 12 to 13px |
| Radius | 5 tiles, 7 small controls, 9 buttons and rows, 14 cards |
| Rows | 36px, 52px with a second line |
| Controls | 32px high, 24px inside rows, 14px words. `font_size` in the theme sizes the ones from `gpui-kit` |
| Page | 32px padding, 8px under the title bar, 232px sidebar |

## Components

Shared pieces are in `crates/cyron/src/ui.rs` and `components.rs`:

- `page`, `page_header`, `section_title` and `card` lay out a screen.
- `plain_row`, `check_row` and `icon_tile` build lists.
- `app_logo` shows a program's own logo wherever Cyron names one, or its first letter on a tile.
- `segmented` makes the tabs and filters. Buttons, switches and inputs come from `gpui-kit`.
- `banner`, `empty_state`, `skeleton`, `meter` and `scan_ring` show state.
- `review_sheet` is the last look before anything is removed.

Buttons have one role each, and every state keeps 4.5:1:

| Button | Looks like | For |
|---|---|---|
| Main | Blue, white words | The next step. One per screen, sheet or dialog |
| Normal | Grey | Everything else, Cancel included |
| Quiet | No fill until pointed at | Small extras beside a row |
| Danger, quiet | Red words (`ui::danger_quiet`) | Leads to something nobody can undo, and still asks first |
| Danger | Red, white words (`danger()`) | The step that does it: delete for good, uninstall, close without saving |

Anything Cyron or the Recycle Bin can put back is blue or grey, never red, and so is Uninstall in a list. Red is never the only sign: the words say what can't be undone.

A destructive action names its target and consequence. Never shorten safety copy away. Long names truncate, never overflow. **Select several** turns a list's rows into checkboxes, and only what is ticked on screen is acted on.

## States

Cover every reachable state: loading, empty, error or stale, disabled, in progress, success, partial and recovery. Skeletons match the final layout. Errors name the problem and next step. A run that moved some files is **partial**, never complete or cleanly cancelled.

## Accessibility

- Visible focus on every control; dialogs trap focus, close on Escape and return it.
- Contrast 4.5:1 for body and placeholder text, 3:1 for large text.
- Icon-only controls have labels. Checkboxes name the thing they pick.

## Screenshots and website

Screenshots come from the running app with sample data. The website's pairs are stored as WebP in `landing/assets/ui/`. The site in `landing/` follows the same style. Its motion stops under reduced motion, it reads fully without JavaScript, and its live monitor is a labelled simulation that never reads the visitor's computer.

## Verification

Native screenshots at 1320×860 and 1000×680, keyboard traversal and an overflow check. A successful build is not visual evidence.
