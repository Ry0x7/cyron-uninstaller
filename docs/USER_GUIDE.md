# User guide

Cyron lists your installed apps, shows what fills your disk, and cleans caches after you review them. [Search and speed](SEARCH_AND_PERFORMANCE.md) has its own page. This guide is for the 0.3.0 beta.

## Overview

Press **Scan my PC** to see how much space you can free, which leftovers old apps left behind, and what slows this PC down. A scan only reads. Each card opens the screen where you can act on it.

## Free up space

Cyron groups files that apps and Windows can make again. **Review** shows exactly what goes. Files move to **Recently removed** first, and files that changed since the review are kept. Model weights, chat histories, tokens and Docker/WSL disks are protected.

Cleaning is off when Cyron opens. It asks once before the first cleanup, or switch on **Allow cleaning** in Settings.

With **Show advanced tools** on in Settings, this screen has three more tools:

- **Disk map** shows what fills a drive or folder. Click a folder to go in. **Largest files** can be narrowed by age and kind, **Select several** acts on more than one, and **Save as a list** writes a CSV file, or JSON if you end the name in `.json`.
- **Duplicate files** compares size, then the start and end, then the whole contents. One copy always stays. Hard links don't count as wasted space.
- **Project build files** finds `node_modules`, build output and tool caches in your coding projects. Nothing is picked for you, and source, `.git`, `.env`, keys and databases are protected.

The disk map and duplicate finder move files to the Recycle Bin. **Delete for good** has no way back and asks first.

## Apps

The list covers Windows apps, your Store apps, Steam games and portable apps under `%LOCALAPPDATA%\Programs`. Search, filter or sort it, and open an app for its details. **Find an app by its window** names the app behind a window you point at.

**Uninstall** runs the app's own uninstaller and refuses script wrappers. Processes from the app's folder are asked to close first, and forcing them needs your OK. Critical Windows processes are protected. Store apps are removed for your account only.

**Select several** uninstalls apps one after another. One failure doesn't stop the rest.

Afterwards Cyron looks for what the app left behind. Only its recorded folder and registration count as certain, and matches by name alone are not picked for you.

## Leftovers

Leftovers of apps you removed earlier, and entries that point at nothing. Settings entries are backed up before they go. Some leftovers belong to Windows or another account: Cyron says so and asks Windows for permission, for that job only.

## Recently removed

**Put back** returns files without ever overwriting newer ones. **Delete for good** frees the space. **Select several** does either for more than one. **Activity** lists what Cyron did, and you can search it.

Batches cleaned by an AI agent through [MCP](MCP.md) also appear here.

## Settings

- **Theme:** light, dark, or the same as Windows.
- **Administrator mode** restarts Cyron after a Windows prompt, for that session only.
- **Right-click menu** adds Cyron to File Explorer for your account. Each action opens a review, and an open Cyron window is reused.
- **Where Cyron looks:** hidden files, and folders the disk map and duplicate finder skip.
- **Updates:** Cyron goes online only when you press **Check for updates**. For now this leads to the download page.
- **Reset settings** puts these back to how they started. Your files and history stay.

Right-click a row in most lists to show it in File Explorer or copy its location.
