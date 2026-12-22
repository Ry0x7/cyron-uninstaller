#!/usr/bin/env node
/**
 * Check the old app's update feed before a GPUI release republishes it.
 *
 * Tauri-era installs (0.2.x) check
 *   https://github.com/<repo>/releases/latest/download/latest.json
 * and update onto whatever setup that file names. The GPUI app is a separate
 * product that installs beside the old one, so a GPUI release must not move
 * those installs. The release job downloads latest.json from the last Tauri
 * release and attaches it to the GPUI release unchanged: the old app then
 * still sees its own last version and reports that it is up to date, instead
 * of failing to find a feed.
 *
 * This script checks that the downloaded file is exactly that frozen feed:
 * the expected version, a single windows-x86_64-nsis entry whose setup lives
 * on the legacy tag's release, and a signature. It also checks that nothing
 * in this build was signed for the old updater.
 *
 *   node scripts/verify-legacy-updater-feed.mjs --tag v0.2.10
 *   node scripts/verify-legacy-updater-feed.mjs --tag v0.2.10 --manifest path/to/latest.json
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);

function option(name) {
  const index = args.indexOf(name);
  return index >= 0 ? args[index + 1] : undefined;
}

function fail(message) {
  console.error("LEGACY_FEED_FAILED");
  console.error(` - ${message}`);
  process.exit(1);
}

const tag = option("--tag");
if (!tag || !/^v\d+\.\d+\.\d+$/.test(tag)) fail("pass --tag with the last Tauri release, for example --tag v0.2.10");
const expectedVersion = tag.slice(1);
const manifestPath = path.resolve(root, option("--manifest") ?? "target/release/bundle/latest.json");
const repo = process.env.GITHUB_REPOSITORY || "Ry0x7/cyron-uninstaller";

if (!fs.existsSync(manifestPath)) fail(`${manifestPath} not found; download it from the ${tag} release first`);

let manifest;
try {
  manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
} catch (error) {
  fail(`${manifestPath} is not valid JSON: ${error.message}`);
}

if (manifest.version !== expectedVersion) {
  fail(`latest.json says version ${manifest.version}, expected ${expectedVersion}`);
}
const platforms = Object.keys(manifest.platforms ?? {});
if (platforms.length !== 1 || platforms[0] !== "windows-x86_64-nsis") {
  fail(`latest.json should list only windows-x86_64-nsis, found: ${platforms.join(", ") || "none"}`);
}
const entry = manifest.platforms["windows-x86_64-nsis"];
const prefix = `https://github.com/${repo}/releases/download/${tag}/`;
if (typeof entry.url !== "string" || !entry.url.startsWith(prefix)) {
  fail(`the setup URL ${entry.url} is not on the ${tag} release`);
}
if (typeof entry.signature !== "string" || entry.signature.trim().length < 40) {
  fail("the windows-x86_64-nsis entry has no signature");
}

const nsisDir = path.join(root, "target", "release", "bundle", "nsis");
if (fs.existsSync(nsisDir)) {
  const signatures = fs.readdirSync(nsisDir).filter((name) => name.endsWith(".sig"));
  if (signatures.length) fail(`this build has updater signatures (${signatures.join(", ")}); the GPUI setup must not be signed for the old updater`);
}

console.log(`LEGACY_FEED_OK ${manifestPath} stays on ${tag} (${entry.url})`);
