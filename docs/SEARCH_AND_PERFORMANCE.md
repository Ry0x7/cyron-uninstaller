# Search and speed

## Find a file

**Find a file** (Ctrl+K) finds files and folders on your fixed drives using Cyron's own index. You don't need Everything, and search never uses the network.

Choose **Read file lists** on first use. It stores names, paths, sizes, dates and attributes, not file contents. A large drive can take several minutes. If you press **Stop**, you can still search what was read. The index is saved to `%APPDATA%\dev.cyron.uninstaller\search-index.bin`. While Cyron runs, it follows file changes. Use **Read lists again** to pick up changes made while it was closed.

Matching ignores case by default. Filter by kind, and sort by name, size or date. Click a result to show it in File Explorer, or right-click for more. With advanced tools on, tick **Match capitals**, **Whole words**, **Look in folder names too** or **Regular expression**. **Save as a list** exports every match as CSV or TXT.

| Query | Meaning |
|---|---|
| `report` | Names containing `report`. |
| `annual report` | Both terms (space means AND). |
| `report \| invoice` | Either term. |
| `!backup` | Exclude `backup`. |
| `"annual report"` | The exact phrase. |
| `*.pdf` | `*` matches any run of characters, `?` one. |
| `ext:pdf,png` | Any of these extensions. |
| `file:` / `folder:` | Only files, or only folders. |
| `size:>1gb` | Size. Ranges like `1mb..10mb`; units b, kb, mb, gb, tb. |
| `dm:thisweek` | Modified date: `today`, `yesterday`, `lastmonth`, `thisyear`, `2026-01-31`, `>`, `<` or `..`. |
| `dc:` / `da:` | Created and accessed dates. |
| `type:video` | audio, video, image, document, executable, compressed. |
| `path:src` | Match the full path. |
| `attrib:h` | Attribute h, s, r, a or d. Prefix `-` to exclude. |
| `dupe:` | Names that appear more than once. |
| `empty:` | Empty folders and zero-byte files. |
| `regex:^log-\d+` | Regular expression. |

Only fixed drives are indexed, not removable, network or optical ones. The index stops at 3,000,000 entries. Junctions and symlinks are listed but not followed, and unreadable folders show as warnings.

## Speed

- **Check-up:** what slows this PC now. Pick what feels slow, and Cyron shows the advice that fits. **Watch now** catches a short slowdown and says whether an app, Windows or the disk led it. **Before and after** compares two measurements; it shows association, not cause.
- **Startup apps:** switch apps that open with Windows on or off, one at a time or several at once. Windows security entries are protected. Scheduled tasks are read-only.
- **Right now** (advanced): processor, memory, disk, network and graphics charts with a minute of history.
- **Running apps** (advanced): **End task** shows the program, tries a graceful close and offers force. The approval works once and expires after two minutes. Protected processes and Cyron are refused.
- **This PC** (advanced): read-only processor, mainboard, BIOS and memory details. Temperatures appear only if your PC exposes them. Cyron installs no sensor drivers.

**Windows performance recording** needs Windows Performance Recorder and administrator mode. The recording stays on your PC.

There is no RAM booster, registry cleaner or service disabling, and Cyron never installs, rolls back or removes a driver.
