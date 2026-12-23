# Cyron 0.3.0 beta 1

**This is a beta for testing.** Cyron is now one Rust program with a new design. It no longer needs the WebView2 Runtime.

Get **Cyron.Uninstaller.GPUI_0.3.0-beta.1_x64-setup.exe** below. It installs beside Cyron 0.2.10 and doesn't replace it, and 0.2.10 won't be updated to it. Both share the same history and removed files. The files are unsigned, so Windows may warn about an unknown publisher; you can check them against `SHA256SUMS.txt`.

## What's new

- **A simpler look**, with one screen each for Free up space, Apps, Leftovers and Speed.
- **One scan** on the Overview shows space to free, leftovers and what slows your PC.
- **Leftovers** can remove items Windows blocks, after asking for permission, and the services and scheduled tasks an app left behind.
- **Duplicate files** can move the extra copies to the Recycle Bin. 0.2.10 only listed them.
- **Find a file** opens from any screen with Ctrl+K.
- **Fixed:** 0.2.10 could list installed apps, such as Chrome, as broken entries that are safe to remove. If you still use 0.2.10, don't remove its broken entries.

Almost everything else from 0.2.10 is still here. The disk map, duplicate files and project build files appear once **Show advanced tools** is on in Settings.

## Not in this beta

- Installing updates inside the app. **Check for updates** opens the download page, so get the next beta there.
- The disk map's folder tree, file type colors and size filter.
- Choosing which drives to clean.

## Known problems

- After typing in a search box and switching screens with the keyboard, shortcuts stop until you click.
- Recently removed says files are "kept for 7 days more". Cyron never deletes them by itself.

## Not tested yet

- Removing a Store app.
- Windows' permission prompt, opened from Cyron.
- Screen readers, and display scaling of 125% and 150%.

Found a problem? [Open an issue](https://github.com/Ry0x7/cyron-uninstaller/issues/new/choose), and say which Windows version you use.
