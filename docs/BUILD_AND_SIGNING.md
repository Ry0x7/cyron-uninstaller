# Cyron — Build, Packaging & Code Signing Guide

This document describes how to compile, package, sign, and verify Cyron Uninstaller on Windows 10/11.

---

## 1. Prerequisites & Toolchain Setup

Cyron is written in **Rust** with a **GPUI** window. It runs exclusively on 64-bit Windows and invokes native Win32 APIs directly.

### Required Software:
- **Windows 10 (1809+) or Windows 11** (x64)
- **Node.js 22** or newer for the helper scripts. There are no npm packages to install.
- **Rust stable (1.77+)** targeting `x86_64-pc-windows-msvc`
- **Visual Studio 2022 Build Tools** with the *Desktop development with C++* workload
- **Windows 10/11 SDK** (provides `signtool.exe` and Win32 headers)

> [!IMPORTANT]
> Git for Windows bundles a coreutils `link.exe` that shadows the Microsoft Visual C++ linker.
> To prevent linker collisions, the build commands use `node scripts/msvc-env.mjs`, which locates Visual Studio via `vswhere` and configures the environment automatically.

---

## 2. Build & Signing Commands

Run these commands from the repository root in PowerShell:

```powershell
# 1. Run the tests
npm test
npm run docs:check

# 2. Open the app (debug build)
npm run dev

# 3. Debug executable only
npm run build

# 4. Build unsigned production release bundles (NSIS setup & WiX MSI)
npm run build:unsigned

# 4a. Same bundles, as the release workflow builds them. GPUI releases make no
#     updater signature; see "Updater Signing" below.
npm run build:release

# 5. Build and sign release bundles with Chryypt Organization certificate
npm run build:signed

# 6. Verify Authenticode cryptographic integrity & run negative checks
npm run verify:signatures

# 7. Verify Windows PE VERSIONINFO, MSI properties, and NSIS headers
npm run verify:metadata
```

### Build Types Explained:
- **`npm run build`**: Runs `cargo build` and leaves `target/debug/cyron.exe`. The debug profile is not an optimized release build.
- **`npm run build:unsigned`**: Runs `cargo build -p cyron --release --locked`, then `scripts/package-windows.mjs`, which builds the per-user NSIS setup from `packaging/windows/cyron.nsi` (NSIS 3) and the per-machine MSI from `packaging/windows/cyron.wxs` (WiX Toolset v5 with `WixToolset.UI.wixext`) under `target/release/bundle/`. Artifacts are Authenticode-unsigned (`UNSIGNED_RC`).
- **`npm run build:release`**: The same command; the release workflow runs it as `node scripts/package-windows.mjs` after its own cargo build.

The GPUI app is a separate product, **Cyron Uninstaller GPUI**, that installs beside the Tauri-era **Cyron Uninstaller** (0.2.10 and earlier). It has its own name, install folder (`%LOCALAPPDATA%\Cyron Uninstaller GPUI`, or `Program Files\Cyron Uninstaller GPUI` for the MSI), uninstall entry, shortcuts, `HKCU\Software\Chryypt\Cyron Uninstaller GPUI` key and MSI UpgradeCode, so installing, updating or removing one never touches the other. Both read and write the same app data in `%APPDATA%\dev.cyron.uninstaller`. The next GPUI release needs a version above 0.2.10.
- **`npm run build:signed`**: Builds release bundles and invokes `scripts/sign-build.ps1` to sign `cyron.exe`, NSIS setup, and WiX MSI packages with the Chryypt Organization Authenticode certificate (`CHRYYPT_SIGNED`).

---

## 3. Release Classification Architecture

Cyron classifies build and release artifacts into:

| Build Classification | Signature Status | Intended Audience | Distribution Scope |
|---|---|---|---|
| `UNSIGNED_RC` | None | Maintainers & core developers | Private testing; verify SHA-256 against `SHA256SUMS.txt`. |
| `CHRYYPT_SIGNED` | Self-signed certificate (`CN=Chryypt Organization`) | Local or manually signed builds | Authenticode-signed binaries and installers; cryptographically intact but not publicly trusted. |

---

## 4. Chryypt Organization Signing (`CHRYYPT_SIGNED`)

Cyron provides automated signing with a Chryypt Organization **self-signed** certificate. This proves artifact integrity and signer identity, not public trust. The GitHub release workflow does not Authenticode-sign the published binaries. Published release assets remain unsigned unless a maintainer signs them locally before upload.

The updater uses a separate minisign key pair. Its public key is in `crates/cyron-core/src/updates.rs`; its private key is never committed. Losing the private key prevents future in-app updates for installations that trust the current public key.

### Certificate Specification:
- **Subject**: `CN=Chryypt Organization`
- **Store Location**: `Cert:\CurrentUser\My`
- **Key Algorithm**: RSA 3072-bit, SHA-256
- **EKU**: Code Signing (`1.3.6.1.5.5.7.3.3`)
- **Key Protection**: Non-exportable private key where supported

### Lifecycle Automation:
- **`scripts/create-signing-cert.ps1`**: Idempotently finds an existing valid certificate matching the Chryypt Organization subject or generates a fresh one in `Cert:\CurrentUser\My`. It never touches machine root stores.
- **`scripts/sign-build.ps1`**: Uses the official Windows SDK `signtool.exe` to sign `cyron.exe`, the NSIS setup `.exe`, and the WiX `.msi` package with SHA-256 digests under `CN=Chryypt Organization`.

### Trust Boundary:
- A self-signed signature reports an untrusted root on machines that do not import the public certificate. It does not earn SmartScreen reputation.
- The isolated-VM procedure in section 7 is for testing the publisher name and UAC presentation only; it must never be applied to a user machine.
- Release notes must state whether an artifact is unsigned, self-signed, or publicly trusted.

### Security Standards:
1. **No Root Store Tampering**: Never automatically install development or signing certificates into `Trusted Root Certification Authorities` or `Trusted Publishers` on developer or end-user machines.
2. **No Policy Circumvention**: Never modify Defender SmartScreen or Windows 11 Smart App Control policies to simulate signing success.
3. **No Private Key Distribution**: No private key or PFX file is ever committed to Git or uploaded to public CI runners.

### Updater Signing (`TAURI_SIGNING_PRIVATE_KEY`)

Tauri-era installs check `releases/latest/download/latest.json`; each GPUI release attaches
the v0.2.10 `latest.json` unchanged (`scripts/verify-legacy-updater-feed.mjs` checks it first), so
those installs keep reporting that 0.2.10 is current and are never offered the GPUI setup. Older
0.2.x installs can still update to 0.2.10.

The GPUI app has its own feed, `releases/latest/download/latest-gpui.json`, in the same format:

```json
{ "version": "0.3.0", "platforms": { "windows-x86_64-nsis": {
  "url": "https://github.com/Ry0x7/cyron-uninstaller/releases/download/v0.3.0/<setup>.exe",
  "signature": "<base64 of the setup's whole .sig file>" } } }
```

It installs a setup only when the signature was made with the updater key and its signed comment
holds `file:Cyron Uninstaller GPUI_<version>_x64-setup.exe`, the name
`scripts/package-windows.mjs` gives the setup.

**The release workflow does not sign the setup or publish this feed yet**, and it no longer reads
the signing secrets. Until a release does both, **Check for updates** finds no feed and points to
the download page.

A 0.2.x fix release would have to be built and signed from the `v0.2.10` tag, which still holds the
Tauri app, its signing scripts and their instructions. It needs the same private key, because the
matching public key is built into every installed 0.2.x copy.

> [!IMPORTANT]
> Back up the updater private key. Existing installations trust the public key embedded in the app;
> losing the private key means those installations cannot receive another immutable signed update.

---

## 5. Windows Metadata Standards & Audit

Windows metadata is enforced consistently across all artifacts and audited automatically by `scripts/verify-windows-metadata.ps1` (`WINDOWS_METADATA_OK`):

- **Product Name**: `Cyron Uninstaller GPUI` (Tauri-era releases up to 0.2.10: `Cyron Uninstaller`)
- **File Description**: `Windows Application Uninstaller, Disk Analyzer & Cleaner`
- **Version**: `package.json` and the Cargo workspace, which must agree
- **Original Filename**: `cyron.exe`
- **Publisher**: `Chryypt`
- **Copyright**: `Copyright © 2026 Chryypt`
- **Application Identifier**: `dev.cyron.uninstaller`
- **MSI UpgradeCode**: `{1B682DAD-2AD3-44B7-8461-BA5B96E6896E}` (Tauri-era: `{C2BCD648-205F-5904-9E5C-85726E376EC2}`)

### Generated Release Bundles:
- **NSIS Setup (current user)**: `target/release/bundle/nsis/Cyron Uninstaller GPUI_<version>_x64-setup.exe`
- **WiX MSI Package (per machine)**: `target/release/bundle/msi/Cyron Uninstaller GPUI_<version>_x64_en-US.msi`
- **Standalone Binary**: `target/release/cyron.exe`

The WiX package is per-machine and its install requires administrator elevation. The NSIS package
installs per user under `%LOCALAPPDATA%\Cyron Uninstaller GPUI` and is the verified per-user path.

### Historical Verified Audit Build (2026-11-17, version 0.2.0)

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| NSIS setup | 2,271,846 | `16a378226f6162baa93373830817bb20df65c59e3f9ae589f34b15dbbdec479f` |
| WiX MSI | 3,330,048 | `3f1e64a7594fba9df4fbecfb7537bde36175dd11166ac6fc346ebe88b6612630` |
| `cyron.exe` | 6,918,144 | `95c3f7effec7ce3ff9a922997f8bc3ccb275ead8df88167d07f7dd0268ca20d4` |

`RELEASE_BUNDLES_OK` and `WINDOWS_METADATA_OK` passed. The NSIS package was installed, repaired,
relaunched, uninstalled and reinstalled with app data preserved. All three artifacts were
`NotSigned`, so `verify:signatures` exited 1 by design. See
[the installer receipt](evidence/2026-11-17-installer-release.md).

---

## 6. Cryptographic Verification & Automated Negative Tests

`scripts/verify-signatures.ps1` separates **cryptographic digest integrity** from **root certificate trust**:

1. **Digest Verification**: Confirms that the embedded Authenticode signature matches the binary's actual SHA-256 hash. If any byte is altered, verification fails immediately.
2. **Signer Identity Check**: Asserts that the signing certificate subject matches `CN=Chryypt Organization`.
3. **Automated Negative Test Suite** (`-RunNegativeTests`):
   - Proves unsigned files are rejected.
   - Proves tampered signed files fail cryptographic hash validation.
   - Proves binaries signed with mismatched certificate subjects are rejected.

An unsigned `UNSIGNED_RC` build is expected to fail artifact verification (all three release files
report `NotSigned`). The 2026-11-17 audit also confirmed that the local `CN=Chryypt Organization`
certificate chain reports `UntrustedRoot`, and that the published `v0.1.0` NSIS asset is `NotSigned`.
Passing negative tests do not establish public trust.

---

## 7. Controlled Testing in an Isolated VM

To test installer UAC dialogs, elevation prompts, and Windows SmartScreen presentation without affecting developer host workstations:

1. **Export Public Certificate** (public key only, no private key):
   ```powershell
   $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq "CN=Chryypt Organization" } | Select-Object -First 1
   Export-Certificate -Cert $cert -FilePath "$env:TEMP\chryypt-public.cer"
   ```
2. **Import into Disposable VM Root Store** (ONLY inside an isolated VM):
   ```powershell
   Import-Certificate -FilePath "chryypt-public.cer" -CertStoreLocation "Cert:\LocalMachine\Root"
   ```
3. **Verify Installer**: In the test VM, `Get-AuthenticodeSignature` will report `Status: Valid`, and UAC prompts will display `Chryypt Organization` as a verified publisher.
4. **Revert VM Snapshot**: Always revert or discard the test VM after testing.

---

## 8. Runtime Data & Storage Locations

Cyron strictly separates its application state from browser rendering caches:

- **Application Data Directory (`app.path().app_data_dir()`)**:
  - Located at `%APPDATA%\dev.cyron.uninstaller\` (`FOLDERID_RoamingAppData`).
  - Contains:
    - `history.json`: Local disk scan history (capped at 100 entries).
    - `cleanup-log.json`: Audit log of cleanup and quarantine operations.
    - `quarantine\`: Active quarantine batches, manifests, and write-ahead recovery journals (`recovery_journal.jsonl`).
  - This directory is preserved across application upgrades.
- **No Telemetry**: Cyron contains no analytics, diagnostics uploads or background telemetry. The only network path is the user-initiated updater check described in section 4.
