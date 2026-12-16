# Search and performance

## Search

**Search** finds files and folders on your fixed drives using Cyron's own index. You don't need Everything, and search never uses the network.

Choose **Build index** on first use. It stores names, paths, sizes, dates and attributes, not file contents. A large drive can take several minutes, and you can cancel. The index is saved to `%APPDATA%\dev.cyron.uninstaller\search-index.bin`. While Cyron runs, it follows file changes. Use **Rebuild index** to pick up changes made while it was closed.

Matching ignores case by default. Click a column to sort, or press Enter to show a file in Explorer. Chips filter by kind, and toggles set match case, whole word, match path and regex. Check rows (Space, Shift+Arrow, Ctrl+A) to copy their paths or export them as CSV or TXT. The footer buttons export every result.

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

## Performance

![Performance monitor (sample data)](screenshots/performance-cpu.png)

The page has five tabs. Monitor and Processes update every second while visible. **Pause** stops updates and **Refresh** takes a sample now.

- **Monitor:** CPU, memory, disk, network and GPU charts with 60 seconds of history. CPU can show one chart per logical processor.
- **Processes:** apps, background and Windows processes. Sort, search, or open the file location. **End task** shows the program and PID, tries a graceful close and offers force. The approval works once and expires after two minutes. Protected processes and Cyron are refused.
- **Hardware:** read-only CPU, mainboard, BIOS and memory module details. Temperatures appear only if your PC exposes them. Cyron installs no sensor drivers.
- **Startup:** turn startup entries on or off (reversible, with confirmation). Machine-wide entries and boot impact need administrator rights. Windows security entries are protected. Scheduled tasks are read-only.
- **Diagnose:** slow-PC checks, described below.

### Diagnose

- **Why is my PC slow?** Pick a symptom. Cyron only recommends what the sample supports.
- **Record 20 seconds** catches a short spike and says whether a process, the kernel or the disk led it.
- **Kernel and drivers:** when kernel time dominates, Cyron shows driver versions and dates and related System log errors from the last seven days. A recent driver is a lead, not proof.
- **Before and after** compares two measurements. It shows association, not cause.
- **Advanced trace** needs Windows Performance Recorder and administrator mode. The trace stays on your PC.

There is no RAM booster, registry cleaner or service disabling, and Cyron never installs, rolls back or removes a driver.

![Processes tab (sample data)](screenshots/performance-processes.png)
