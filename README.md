# Cyron Uninstaller

A Windows app for uninstalling software, finding what fills your disk, and reviewing caches and leftovers before you remove them.

![Cyron Home page](docs/screenshots/home.png)

Screenshots show the app's interface with sample data, not a real PC.

## Download

**[Cyron 0.2.10 for Windows](https://github.com/Ry0x7/cyron-uninstaller/releases/tag/v0.2.10)** ([release notes](docs/RELEASE_NOTES_v0.2.10.md))

Get the `x64-setup.exe` file (per-user install) and check it against `SHA256SUMS.txt`. The binaries are unsigned, so Windows may warn about an unknown publisher.

Requires Windows 10 (1809 or later) or Windows 11 on x64, with the WebView2 Runtime.

## Features

- **Uninstall apps:** desktop apps, your Store packages, Steam games and portable apps. Find an app by its window, then review leftovers separately.
- **Performance:** live CPU, memory, disk, network and GPU charts, processes with a guarded End task, hardware details, startup entries and slow-PC diagnostics.
- **Search:** a local index of every fixed drive with Everything-style syntax (`report ext:pdf`, `size:>1gb`). It never reads file contents.
- **Disk space:** a nested treemap, file list, duplicate finder and usage by type.
- **Cleanup:** developer, AI and Windows caches, project build folders, and dead startup or uninstall registry entries.
- **Recovery:** cleanup moves files to quarantine, and restoring never overwrites anything.
- **Explorer menu:** open a folder in Cyron from a right-click.

Cleanup starts in read-only mode. Nothing is cleaned until you turn that off and confirm.

| | |
|---|---|
| ![CPU monitor](docs/screenshots/performance-cpu.png) | ![Processes](docs/screenshots/performance-processes.png) |
| ![Per-core charts, dark](docs/screenshots/performance-cores-dark.png) | ![Memory](docs/screenshots/performance-memory.png) |
| ![Applications](docs/screenshots/applications.png) | ![Search](docs/screenshots/search.png) |
| ![Disk treemap](docs/screenshots/disk-map.png) | ![Cleanup](docs/screenshots/cleanup.png) |
| ![Recovery](docs/screenshots/recovery.png) | ![GPU, dark](docs/screenshots/performance-gpu-dark.png) |

## Updates and privacy

There is no telemetry. **Settings → About → Software updates** checks the signed GitHub release feed only when you click. Version 0.2.1 needs one manual 0.2.2 install first, and MSI installs update from the release page.

Elevated tracing and some real-world uninstall paths are still unverified. See the [release audit](docs/RELEASE_AUDIT_2026-11-17.md).

## Documentation

- [User guide](docs/USER_GUIDE.md), [search and performance](docs/SEARCH_AND_PERFORMANCE.md)
- [Contributing](CONTRIBUTING.md), [build and signing](docs/BUILD_AND_SIGNING.md)
- [Architecture](docs/ARCHITECTURE.md), [security design](docs/SECURITY.md), [MCP interface](docs/MCP.md), [desktop design](docs/DESIGN.md)
- [Roadmap](ROADMAP.md), [release checklist](docs/RELEASE_CHECKLIST.md), [evidence](docs/evidence/README.md)

## Support

Bug reports and pull requests are welcome. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately as [SECURITY.md](SECURITY.md) describes.

[![Support Cyron on Ko-fi](https://img.shields.io/badge/Support_on-Ko--fi-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/ry0x7)

## License

Source-available under the [Cyron Source-Available License](LICENSE). You may view, audit and compile it for personal use. Reuse and redistribution need written permission.
