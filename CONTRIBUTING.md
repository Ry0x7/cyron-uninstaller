# Contributing

Cyron is a Windows 10 and 11 app written in Rust with GPUI, calling Win32 directly. The code up to 0.2.10 used Tauri and React; it is at the `v0.2.10` tag. Contributions of all sizes are welcome. Follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to help

- Report a bug or request a feature with the [issue forms](https://github.com/Ry0x7/cyron-uninstaller/issues/new/choose). Include your Cyron and Windows versions.
- Improve `docs/` or the website in `landing/` (`npm run landing:check`).
- Open an issue before a large change. Keep designs review-first and recoverable.
- Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.

## Pull requests

1. Fork and branch from `main`, for example `fix/search-export-path`.
2. Run the checks below and note the results in the PR template.
3. Open the PR against `main`.

`main` is protected. The **Frontend (typecheck, tests, build)** (docs and website now, under its old name) and **Rust core (tests)** checks must pass and a maintainer reviews. PRs land as a merge or squash.

**Never rebase or force-push.** Published releases record commit hashes. Update with `git merge main`, run `npm run setup:hooks` once per clone, and set `git config pull.rebase false`.

## Setup

You need Windows x64, Visual Studio 2022 with *Desktop development with C++*, Node.js 22.23.4+ or 24.22.1+, and Rust `stable-x86_64-pc-windows-msvc`. Git's `link.exe` shadows the MSVC linker, so run Cargo through `scripts/msvc-env.mjs`, as the npm scripts do. There is nothing to `npm install`.

```powershell
npm run dev    # build and open the app
npm test       # every Rust test
```

## Safety rules

- Scanning, duplicate detection and inventory are read-only.
- Files are quarantined, not deleted. The only exceptions are reviewed permanent delete in Disk space and Explorer Force Delete ([details](docs/SECURITY.md)).
- Destructive actions need server-held, single-use, expiring plans.
- Cleaner and uninstall commands take ids, never paths or command lines. Reviewed path-based deletes are the only exception.
- Registry deletes need a verified `.reg` backup. Shared vendor keys and roots are protected.
- Processes are matched by image path, never by name. Critical processes are never ended.
- No shells, interpreters or unregistered executables, and no string interpolation into commands.
- No telemetry. The only network requests are the update check and download the user starts, in `updates.rs`.

## Checks

```powershell
npm test
npm run docs:check
npm run landing:check
node scripts/verify-cleanup.mjs
node scripts/verify-e2e.mjs
```

Run the [release checklist](docs/RELEASE_CHECKLIST.md) for release, installer or cleanup changes.

## Docs

Only claim verification, signing or benchmarks that actually ran. Record platform limits in [architecture](docs/ARCHITECTURE.md).

Agent files (`AGENTS.md`, `HANDOFF.md`, `.agents/` and the like) stay on your machine. The Docs check rejects them, along with private paths in docs.

Keep docs short and plain: README up to 400 words, other pages up to 800, not counting code and tables. Edit or cut instead of appending. Release notes and legal text are exempt.

## License and credits

The source is available, not open source. You may view, study, audit and compile it for personal evaluation. Copying, adapting or reusing its code, design or architecture needs written permission from Ry0x7. Submitting a pull request grants the owner the right to use and distribute your contribution under these terms. See [LICENSE](LICENSE).

Built by Ry0x7 (creator and maintainer) with Gemini, Claude Code and Codex.

Support the project on [Ko-fi](https://ko-fi.com/ry0x7) or by starring the repo.
