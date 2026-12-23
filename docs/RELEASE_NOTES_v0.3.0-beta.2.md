# Cyron 0.3.0 beta 2

**This is a beta for testing.** It makes the window, buttons and app list clearer, and fixes two problems from beta 1.

Get **Cyron.Uninstaller.GPUI_0.3.0-beta.2_x64-setup.exe** below. If you have beta 1, close Cyron and run the setup over it: your settings, history and removed files stay. It installs beside Cyron 0.2.10 and doesn't replace it, and 0.2.10 won't be updated to it. The files are unsigned, so Windows may warn about an unknown publisher; you can check them against `SHA256SUMS.txt`.

## New since beta 1

- **One-piece window.** The title bar and window buttons use Cyron's own colors instead of your Windows accent color.
- **Bigger buttons**, with bigger words.
- **Clearer button colors.** Blue is the next step. Red is for steps you can't undo, such as uninstalling or deleting for good.
- **App logos.** Apps, Speed and the uninstall steps show each app's own logo, or its first letter when Cyron finds none.
- **Fixed:** keyboard shortcuts stopped after you typed in a search box and switched screens.
- **Fixed:** Recently removed said files are "kept for 7 days more". Cyron never deletes them by itself, so that line is gone.

New to 0.3.0? The [beta 1 notes](https://github.com/Ry0x7/cyron-uninstaller/blob/main/docs/RELEASE_NOTES_v0.3.0-beta.1.md) list what changed from 0.2.10. If you still use 0.2.10, don't remove its broken entries: it can list installed apps, such as Chrome, among them.

## Not in this beta

- Installing updates inside the app. **Check for updates** gives you a link to the download page, so get the next beta there.
- The disk map's folder tree, file type colors and size filter.
- Choosing which drives to clean.

## Not tested yet

- Windows 10.
- Removing a Store app.
- Windows' permission prompt, opened from Cyron.
- Screen readers, high contrast, and two screens with different scaling.

Found a problem? [Open an issue](https://github.com/Ry0x7/cyron-uninstaller/issues/new/choose), and say which Windows version you use.
