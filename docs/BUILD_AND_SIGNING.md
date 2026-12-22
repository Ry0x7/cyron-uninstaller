# Build and signing

## Prerequisites

- Windows 10 (1809+) or 11, x64
- Node.js 22.23.4+ or 24.22.1+ (older patches warn `EBADENGINE`)
- Rust stable for `x86_64-pc-windows-msvc`
- Visual Studio 2022 Build Tools with *Desktop development with C++*, plus the Windows SDK
- For installers: NSIS 3 and WiX Toolset 5.0.2 with `WixToolset.UI.wixext`

> [!IMPORTANT]
> Git for Windows ships a `link.exe` that shadows the MSVC linker. Run Cargo through `node scripts/msvc-env.mjs`; the npm scripts already do.

## Commands

```powershell
npm test
npm run docs:check

npm run dev               # build and open the app
npm run build:release     # NSIS and MSI installers, unsigned
npm run build:signed      # installers signed with the Chryypt certificate

npm run verify:signatures
npm run verify:metadata
```

## Signing

| Label | Signature | Use |
| --- | --- | --- |
| `UNSIGNED_RC` | None | Check against `SHA256SUMS.txt` |
| `CHRYYPT_SIGNED` | Self-signed `CN=Chryypt Organization` | Local or manual builds; not publicly trusted |
| `UPDATER_SIGNED` | Minisign (updater key) | In-app updates; 0.2.x releases only so far |

Published releases are not Authenticode-signed unless a maintainer signs them before upload. Release notes must say whether files are unsigned, self-signed or publicly trusted.

### Chryypt certificate

`scripts/create-signing-cert.ps1` finds or creates an RSA 3072 code-signing certificate in `Cert:\CurrentUser\My`. `scripts/sign-build.ps1` signs the exe and both installers. A self-signed certificate proves integrity and signer, not public trust, and earns no SmartScreen reputation.

Never install it into a root or publisher store on a developer or user machine, never weaken SmartScreen or Smart App Control, and never commit a private key or PFX.

`scripts/verify-signatures.ps1` checks the digest and signer. With `-RunNegativeTests` it also proves that unsigned, tampered and wrong-signer files are rejected. It fails on `UNSIGNED_RC` builds by design.

### Updater key

The public key is in `crates/cyron-core/src/updates.rs`. It is the one 0.2.x installs trust, and the private key stays out of Git.

0.2.x installs read `latest.json` from the newest full release. Each release attaches the v0.2.10 file unchanged (`scripts/verify-legacy-updater-feed.mjs` checks it), so they are never offered the new app.

The new app reads `latest-gpui.json` instead, in the same format:

```json
{ "version": "0.3.0", "platforms": { "windows-x86_64-nsis": {
  "url": "https://github.com/Ry0x7/cyron-uninstaller/releases/download/v0.3.0/<setup>.exe",
  "signature": "<base64 of the setup's whole .sig file>" } } }
```

It installs a setup only when the signature fits the key and the signed comment holds `file:Cyron Uninstaller GPUI_<version>_x64-setup.exe`.

**The release workflow doesn't sign the setup or publish this file yet.** Until it does, **Check for updates** points to the download page.

> [!IMPORTANT]
> Back up the private key. Without it, existing installs can never receive another signed update.

## Output and metadata

Bundles land in `target/release/bundle/`:

- `nsis/Cyron Uninstaller GPUI_<version>_x64-setup.exe` (per user, `%LOCALAPPDATA%\Cyron Uninstaller GPUI`)
- `msi/Cyron Uninstaller GPUI_<version>_x64_en-US.msi` (per machine, needs elevation)

The standalone exe is `target/release/cyron.exe`.

Product `Cyron Uninstaller GPUI`, publisher `Chryypt`, MSI UpgradeCode `{1B682DAD-2AD3-44B7-8461-BA5B96E6896E}`. It is a separate product from **Cyron Uninstaller** (0.2.10 and earlier), so installing or removing one never touches the other. Both use the same app data. A beta's MSI carries the version without `-beta.N`, because MSI takes numbers only. `scripts/verify-windows-metadata.ps1` checks them.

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

Cyron has no telemetry. It goes online only when you check for or install an update.
