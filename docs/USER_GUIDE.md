# User guide

Cyron lists your installed apps, shows what fills your disk, and cleans caches after you review them. Those tools are covered here. [Search and performance](SEARCH_AND_PERFORMANCE.md) has its own page.

## Home

Home shows Windows and hardware details, free space per drive, installed app counts, reclaimable cache space by risk, and the latest scan or cleanup. Every figure is measured on this PC. A placeholder means it is still measuring.

## Applications

The list covers Win32 apps, your Store packages, Steam games and portable apps under `%LOCALAPPDATA%\Programs`. Filter by source, publisher, name or scope. Installers often record wrong sizes, so use **Check folder size** for the real one.

**Find by window** (Hunter Mode) identifies the app behind a window. Confirm the prompt, then drag the crosshair onto it, or press `Space` or `Enter`. `Esc` exits. You can then end its process or uninstall it. For an unregistered program, you can review its leftovers and remove them without an uninstaller.

### Uninstall

Cyron validates the registered uninstaller and refuses shell interpreters and script wrappers. Processes running from the app folder get a graceful close first, and forcing them needs confirmation. Critical Windows processes are protected. Exit code `3010` means a restart is required. Store packages are removed for your account only; if policy refuses, use Windows Settings or winget.

**Batch uninstall** runs registered Win32 uninstallers one at a time. Store, Steam, portable and broken entries can't be queued, and a batch containing one is refused. One failure does not stop the rest. **Stop after current app** skips the remainder.

### Leftovers

Review leftover folders and registry keys after uninstalling. Only the recorded install folder and registration entry count as certain. Name-only matches are marked caution and not selected. Registry keys are backed up to `.reg` and files go to quarantine. For apps removed before you installed Cyron, use **Known removed applications** and search by name, publisher or path.

The **Broken** filter lists entries whose files are missing. Removing one re-checks it, saves a `.reg` backup and offers an immediate restore.

## Disk space

**Storage & Cleanup → Disk space** maps a drive or folder as a nested treemap, up to four levels deep, beside a folder tree. Click to drill in. Reparse points are never followed. With administrator rights, NTFS drives can be read from the MFT, which is much faster.

**Duplicates** compares size, then the first and last 4 KiB, then a full SHA-256. Hard links don't count as wasted space.

To delete from here, check up to 64 paths and choose **Move to Recycle Bin** or **Delete permanently**. Each shows paths and estimated sizes first. Permanent delete skips quarantine.

![Disk space treemap (sample data)](screenshots/disk-map-dark.png)

## Cleanup

Read-only mode is on by default. It blocks cache cleanup and leftover removal until you turn it off.

**Cleanup** measures developer, package manager, AI tool and Windows caches. Preview, then confirm. Files that changed since the preview are kept. Model weights, chat histories, tokens and Docker/WSL disks are protected; use the tool's own prune command, such as `hf cache prune`.

**Projects** finds `node_modules`, build output and tool caches in the folders you choose. Nothing is preselected, and source, `.git`, `.env`, keys and databases are protected.

**System health** finds startup values and uninstall entries that point at nothing. Removal needs cleaning enabled and a confirmation, and saves a `.reg` backup.

## History & Recovery

**Activity** lists past scans and cleanups. **Partial** means a run stopped midway, and the moved files are still in quarantine. **Recovery** restores batches without overwriting files. Quarantined files use disk space until you **Purge** them.

Batches cleaned by an AI agent through [MCP](MCP.md) appear under Recovery, not Activity.

## Settings

- **Administrator mode** restarts Cyron after a Windows prompt, for that session only. Finish any cleanup or trace before switching.
- **Explorer integration** adds right-click entries for your account: analyze, duplicates, storage breakdown, uninstall, related files, force delete, locking processes and end process. Each opens a review dialog, and force delete quarantines by default. An open Cyron window is reused.
- **Software updates** checks only when you click. 0.2.1 needs one manual 0.2.2 install, and MSI installs update from the release page.

Lists remember their sort and filter. Right-click a row for **Show in Explorer** and **Copy path**.
