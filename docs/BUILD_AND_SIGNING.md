# Build and signing

## Prerequisites

- Windows 10 (1809+) or 11, x64
- Node.js 22.23.4+ or 24.22.1+ (older patches warn `EBADENGINE`)
- Rust stable for `x86_64-pc-windows-msvc`
- Visual Studio 2022 Build Tools with *Desktop development with C++*, plus the Windows SDK
- WebView2 Runtime

> [!IMPORTANT]
> Git for Windows ships a `link.exe` that shadows the MSVC linker. Run Cargo through `node scripts/msvc-env.mjs`; the npm build scripts already do.

## Commands

```powershell
npm install
npm run typecheck
npm test
npm run docs:check

npm run dev:desktop       # debug window with the Vite dev server
npm run build:desktop     # standalone debug exe, used by desktop tests
npm run build:unsigned    # NSIS and MSI installers, unsigned
npm run build:release     # installers plus updater signature (needs the updater key)
npm run build:signed      # installers signed with the Chryypt certificate

npm run verify:signatures
npm run verify:metadata
```

## Signing

| Label | Signature | Use |
| --- | --- | --- |
| `UNSIGNED_RC` | None | Check against `SHA256SUMS.txt` |
| `CHRYYPT_SIGNED` | Self-signed `CN=Chryypt Organization` | Local or manual builds; not publicly trusted |
| `UPDATER_SIGNED` | Minisign (Tauri updater key) | In-app updates |

Published releases are not Authenticode-signed unless a maintainer signs them before upload. Release notes must say whether files are unsigned, self-signed or publicly trusted.

### Chryypt certificate

`scripts/create-signing-cert.ps1` finds or creates an RSA 3072 code-signing certificate in `Cert:\CurrentUser\My`. `scripts/sign-build.ps1` signs the exe and both installers. A self-signed certificate proves integrity and signer, not public trust, and earns no SmartScreen reputation.

Never install it into a root or publisher store on a developer or user machine, never weaken SmartScreen or Smart App Control, and never commit a private key or PFX.

`scripts/verify-signatures.ps1` checks the digest and signer. With `-RunNegativeTests` it also proves that unsigned, tampered and wrong-signer files are rejected. It fails on `UNSIGNED_RC` builds by design.

### Updater key

```powershell
# once; keep the private key out of Git
npm run tauri -- signer generate -w .tauri/cyron-updater.key

$env:TAURI_SIGNING_PRIVATE_KEY = (Resolve-Path ".tauri/cyron-updater.key").Path
npm run build:release
node scripts/generate-updater-manifest.mjs --tag v<version>
npm run verify:updater
```

The public key is committed in `tauri.conf.json`. The release workflow reads `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (empty if none) from repository secrets:

```powershell
gh secret set TAURI_SIGNING_PRIVATE_KEY < .tauri/cyron-updater.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD   # only if the key has one
```

> [!IMPORTANT]
> Back up the private key. Without it, existing installs can never receive another signed update.

`latest.json` lists only `windows-x86_64-nsis`, so an MSI install is never replaced by the per-user package.

## Output and metadata

Bundles land in `src-tauri/target/release/bundle/`:

- `nsis/Cyron Uninstaller_<version>_x64-setup.exe` (per user, `%LOCALAPPDATA%\Cyron Uninstaller`) and its `.sig`
- `msi/Cyron Uninstaller_<version>_x64_en-US.msi` (per machine, needs elevation)
- `latest.json`

The standalone exe is `src-tauri/target/release/cyron.exe`.

Product `Cyron Uninstaller`, publisher `Chryypt`, identifier `dev.cyron.uninstaller`, MSI UpgradeCode `{C2BCD648-205F-5904-9E5C-85726E376EC2}`. `scripts/verify-windows-metadata.ps1` checks them.

Past hashes and installer runs are in [the 2026-11-17 receipt](evidence/2026-11-17-installer-release.md).

## Testing trust in a VM

Only in a disposable VM, then revert the snapshot:

```powershell
# on the build machine: public certificate only
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq "CN=Chryypt Organization" } | Select-Object -First 1
Export-Certificate -Cert $cert -FilePath "$env:TEMP\chryypt-public.cer"

# inside the VM
Import-Certificate -FilePath "chryypt-public.cer" -CertStoreLocation "Cert:\LocalMachine\Root"
```

## Data locations

- `%APPDATA%\dev.cyron.uninstaller\`: scan history, app history, cleanup log, quarantine. Kept across upgrades.
- `%LOCALAPPDATA%\dev.cyron.uninstaller\EBWebView\`: WebView2 cache.

Cyron has no telemetry. Its only network request is the update check you start.
