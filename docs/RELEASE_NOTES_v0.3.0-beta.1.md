# Cyron 0.3.0 beta 1

**This is a beta for testing.** Cyron is now one Rust program with a new design. It no longer needs the WebView2 Runtime.

Get **Cyron.Uninstaller.GPUI_0.3.0-beta.1_x64-setup.exe** below. It installs beside Cyron 0.2.10 and doesn't replace it, and 0.2.10 won't be updated to it. Both share the same history and removed files. The files are unsigned, so Windows may warn about an unknown publisher; you can check them against `SHA256SUMS.txt`.

## What's new

- **One scan** on the Overview shows space to free, leftovers and what slows your PC.
- **Leftovers** has its own screen, and can remove items Windows blocks, after asking for permission.
- **Speed** asks what feels slow and shows the advice that fits. Switch several startup apps at once.
- **Disk map** can be saved as a list, and removes several files at once.
- **Recently removed** puts back or deletes several things at once.
- **Fixed:** 0.2.10 could list installed apps, such as Chrome, as broken entries that are safe to remove. If you still use 0.2.10, don't remove its broken entries.

## Not tested yet

- Removing a Store app.
- Windows' permission prompt, opened from Cyron.
- Installing with the MSI file. Use the setup file unless you need the MSI.
- Screen readers, and display scaling of 125% and 150%.

**Check for updates** opens the download page for now. Get the next beta there.

Found a problem? [Open an issue](https://github.com/Ry0x7/cyron-uninstaller/issues/new/choose), and say which Windows version you use.
