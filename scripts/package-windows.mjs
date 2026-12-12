#!/usr/bin/env node
/**
 * Package the GPUI build of Cyron for Windows.
 *
 * Replaces `tauri build`. Produces, under target/release/bundle:
 *   nsis/Cyron Uninstaller GPUI_<version>_x64-setup.exe   per-user NSIS setup
 *   msi/Cyron Uninstaller GPUI_<version>_x64_en-US.msi    per-machine WiX MSI
 * from target/release/cyron.exe, which `cargo build -p cyron --release --locked`
 * writes (pass --build to run that first).
 *
 * The GPUI app is a separate product from the Tauri-era "Cyron Uninstaller"
 * and installs beside it (see packaging/windows). Its setup is not signed for
 * the old app's in-app updater, so 0.2.x installs are never updated onto it.
 *
 *   node scripts/package-windows.mjs --build
 *   node scripts/package-windows.mjs --no-msi                # NSIS only (makensis also runs on Linux)
 *
 * Tools: makensis (NSIS 3) on PATH or in Program Files; wix (WiX Toolset v5
 * dotnet tool) with the WixToolset.UI.wixext extension for the MSI.
 */
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = new Set(process.argv.slice(2));
const isWindows = process.platform === "win32";

function fail(message) {
  console.error("PACKAGE_WINDOWS_FAILED");
  console.error(` - ${message}`);
  process.exit(1);
}

function run(command, commandArgs, options = {}) {
  console.log(`> ${command} ${commandArgs.map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" ")}`);
  const result = spawnSync(command, commandArgs, {
    cwd: root,
    stdio: "inherit",
    shell: false,
    ...options,
  });
  if (result.error) fail(`${command} could not start: ${result.error.message}`);
  if (result.status !== 0) fail(`${command} exited with ${result.status}`);
}

// The workspace version is the release version; package.json must agree
// because the checksum and bundle scripts read it.
function workspaceVersion() {
  const cargo = readFileSync(path.join(root, "Cargo.toml"), "utf8");
  const section = cargo.split(/^\[workspace\.package\]\s*$/m)[1];
  const match = section?.match(/^version\s*=\s*"([^"]+)"/m);
  if (!match) fail("Cargo.toml has no [workspace.package] version");
  return match[1];
}

const version = workspaceVersion();
const pkgVersion = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version;
if (pkgVersion !== version) {
  fail(`package.json version ${pkgVersion} differs from the Cargo workspace version ${version}`);
}
const numeric = version.match(/^(\d+)\.(\d+)\.(\d+)/);
if (!numeric) fail(`version "${version}" is not semver`);
const msiVersion = `${numeric[1]}.${numeric[2]}.${numeric[3]}`;
const versionWithBuild = `${msiVersion}.0`;

if (args.has("--build")) {
  run("cargo", ["build", "-p", "cyron", "--release", "--locked"]);
}

const releaseDir = path.join(root, "target", "release");
const mainExe = path.join(releaseDir, "cyron.exe");
if (!existsSync(mainExe)) {
  fail(`${mainExe} not found. Run cargo build -p cyron --release --locked, or pass --build.`);
}
if (statSync(mainExe).size < 1024 * 1024) {
  fail(`${mainExe} is unexpectedly small; it may be a stub, not a release build`);
}

const bundleDir = path.join(releaseDir, "bundle");
const nsisDir = path.join(bundleDir, "nsis");
const msiDir = path.join(bundleDir, "msi");
// Must match PRODUCTNAME in cyron.nsi and the Package Name in cyron.wxs.
const productName = "Cyron Uninstaller GPUI";
const setupPath = path.join(nsisDir, `${productName}_${version}_x64-setup.exe`);
const msiPath = path.join(msiDir, `${productName}_${version}_x64_en-US.msi`);

// Stale bundles from another version would make the release scripts see two
// candidates, so each run starts with empty bundle folders.
for (const dir of [nsisDir, msiDir]) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
}

function findMakensis() {
  if (process.env.MAKENSIS) return process.env.MAKENSIS;
  const probe = spawnSync(isWindows ? "where" : "which", ["makensis"], { encoding: "utf8" });
  if (probe.status === 0 && probe.stdout.trim()) return probe.stdout.trim().split(/\r?\n/)[0];
  for (const base of [process.env["ProgramFiles(x86)"], process.env.ProgramFiles]) {
    if (!base) continue;
    const candidate = path.join(base, "NSIS", "makensis.exe");
    if (existsSync(candidate)) return candidate;
  }
  fail("makensis not found. Install NSIS 3 (choco install nsis) or set MAKENSIS.");
}

if (!args.has("--no-nsis")) {
  const makensis = findMakensis();
  run(makensis, [
    "-V3",
    "-INPUTCHARSET",
    "UTF8",
    `-DVERSION=${version}`,
    `-DVERSIONWITHBUILD=${versionWithBuild}`,
    `-DMAINBINARYSRCPATH=${mainExe}`,
    `-DOUTFILE=${setupPath}`,
    path.join(root, "packaging", "windows", "cyron.nsi"),
  ]);
  if (!existsSync(setupPath)) fail(`makensis did not write ${setupPath}`);
  console.log(`NSIS_OK ${setupPath}`);
}

if (!args.has("--no-msi")) {
  if (!isWindows) fail("the MSI needs WiX on Windows; pass --no-msi elsewhere");
  run("wix", [
    "build",
    "-arch",
    "x64",
    "-ext",
    "WixToolset.UI.wixext",
    "-d",
    `Version=${msiVersion}`,
    "-d",
    `MainBinary=${mainExe}`,
    "-d",
    `IconPath=${path.join(root, "assets", "icons", "icon.ico")}`,
    path.join(root, "packaging", "windows", "cyron.wxs"),
    "-o",
    msiPath,
  ]);
  if (!existsSync(msiPath)) fail(`wix did not write ${msiPath}`);
  // wix also writes a .wixpdb next to the MSI; it is not a release asset.
  for (const name of readdirSync(msiDir)) {
    if (!name.endsWith(".msi")) rmSync(path.join(msiDir, name), { force: true });
  }
  console.log(`MSI_OK ${msiPath}`);
}

console.log("PACKAGE_WINDOWS_OK");
