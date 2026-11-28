# Cyron Uninstaller 0.2.6

Cyron 0.2.6 fixes a papercut in the Explorer integration: launching Cyron again reuses the window that is already open instead of piling up another one, and the folder you clicked opens in that window. Existing 0.2.x installations can update from **Settings → About → Software updates**.

## One window for repeat launches

- Choosing **Analyze with Cyron**, **Find Duplicates with Cyron**, **View Storage Breakdown with Cyron**, or an executable or file action from Explorer now hands the command line to the running Cyron instance. The extra process exits before creating a window, so no second window remains.
- If the running window is minimized, it is restored and focused before the requested view opens.
- The clicked folder replaces the previous analysis or view in that one window. The window is not reloaded just because an action opens a modal over the current scan.
- Launch order is preserved. If two folders are clicked in quick succession, the folder from the last launch wins even when an earlier lookup, such as an executable's uninstall registration, takes longer to resolve.

## Compatibility and trust

- Version 0.2.6 updates the application, installers, Windows PE metadata and About panel together.
- Upgrading preserves `%APPDATA%\dev.cyron.uninstaller` (history, cleanup log and quarantine).
- The Windows binaries are still Authenticode-unsigned. Windows may show an unknown-publisher or SmartScreen warning. The Tauri updater signature proves that an update came from this project's update key; it is separate from Authenticode public trust.
- Verify downloads against the release's `SHA256SUMS.txt`.
