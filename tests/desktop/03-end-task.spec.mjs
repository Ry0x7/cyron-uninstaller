import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { browser } from "@wdio/globals";
import {
  nav,
  clickButton,
  noHorizontalOverflow,
  repoRoot,
  screenshot,
  setInput,
  sleep,
  waitText,
} from "./helpers.mjs";

const fixtureBinary = path.join(
  repoRoot,
  "src-tauri",
  "target",
  "debug",
  "examples",
  "desktop_e2e_fixture.exe",
);
const processName = "desktop_e2e_fixture.exe";

function windowTitle(pid) {
  try {
    return execFileSync(
      "powershell",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `(Get-Process -Id ${pid} -ErrorAction SilentlyContinue).MainWindowTitle`,
      ],
      { encoding: "utf8" },
    ).trim();
  } catch {
    return "";
  }
}

async function waitForWindow(pid, timeout = 15_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (windowTitle(pid).length > 0) return;
    if (processExists(pid) === false) throw new Error(`fixture PID ${pid} exited before showing a window`);
    await sleep(100);
  }
  throw new Error(`fixture PID ${pid} never showed a window`);
}

function processExists(pid) {
  try {
    const output = execFileSync(
      "powershell",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `@(Get-Process -Id ${pid} -ErrorAction SilentlyContinue).Count`,
      ],
      { encoding: "utf8" },
    ).trim();
    return Number(output) > 0;
  } catch {
    return false;
  }
}

async function waitForExit(child, timeout = 15_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (child.exitCode !== null || child.signalCode !== null) return child.exitCode;
    await sleep(100);
  }
  return null;
}

async function searchProcess(name) {
  await setInput('input[aria-label="Search processes"]', name);
  await browser.waitUntil(
    () =>
      browser.execute((label) => {
        const row = [...document.querySelectorAll("tr")].find((candidate) =>
          candidate.textContent?.includes(label),
        );
        return Boolean(
          row &&
            [...row.querySelectorAll("button")].some(
              (button) => button.textContent?.trim() === "End task",
            ),
        );
      }, name),
    { timeout: 30_000, timeoutMsg: `process row did not appear: ${name}` },
  );
}

async function openEndTaskDialog(name) {
  await browser.execute((label) => {
    const row = [...document.querySelectorAll("tr")].find((candidate) =>
      candidate.textContent?.includes(label),
    );
    const button = [...(row?.querySelectorAll("button") ?? [])].find(
      (candidate) => candidate.textContent?.trim() === "End task",
    );
    button?.click();
  }, name);
  await browser.waitUntil(
    async () => (await browser.$('[role="dialog"]')).isExisting(),
    { timeout: 15_000, timeoutMsg: "End task confirmation did not open" },
  );
  await waitText(`End ${name}?`);
}

async function confirmEndTask() {
  const clicked = await browser.execute(() => {
    const dialog = document.querySelector('[role="dialog"]');
    const button = [...(dialog?.querySelectorAll("button") ?? [])].find(
      (candidate) => candidate.textContent?.trim() === "End task",
    );
    button?.click();
    return Boolean(button);
  });
  assert.equal(clicked, true, "the confirmation did not offer End task");
}

async function dismissResult() {
  await browser.execute(() => {
    const button = [...document.querySelectorAll("button")].find(
      (candidate) => candidate.textContent?.trim() === "Dismiss",
    );
    button?.click();
  });
}

describe("Cyron desktop End task journey", () => {
  let child = null;

  afterEach(async () => {
    await browser.keys("Escape").catch(() => {});
    if (child && child.exitCode === null) {
      try {
        execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], {
          stdio: "ignore",
        });
      } catch {
        // The journey may already have ended it.
      }
    }
    child = null;
  });

  it("closes a disposable process through the real confirmation and the OS confirms it", async function () {
    this.timeout(120_000);
    assert.ok(fs.existsSync(fixtureBinary), `fixture binary missing: ${fixtureBinary}`);
    child = spawn(fixtureBinary, ["process-window"], { stdio: "ignore" });
    const pid = child.pid;
    await waitForWindow(pid);

    await nav("Performance");
    await clickButton("Processes");
    await searchProcess(processName);
    await openEndTaskDialog(processName);

    const dialogText = await browser.execute(
      () => document.querySelector('[role="dialog"]')?.innerText ?? "",
    );
    assert.match(dialogText, /Visible — a normal close will be attempted/);
    assert.match(dialogText, /Single use, expires at/);
    await noHorizontalOverflow("End task confirmation");

    await confirmEndTask();
    await browser.waitUntil(
      () =>
        browser.execute(
          (name, expectedPid) =>
            document
              .querySelector('[aria-live="polite"]')
              ?.innerText.includes(`${name} (PID ${expectedPid}) closed normally`) ?? false,
          processName,
          pid,
        ),
      { timeout: 20_000, timeoutMsg: "the result banner never reported a normal close" },
    );

    const exitCode = await waitForExit(child);
    assert.notEqual(exitCode, null, `PID ${pid} was still running after the UI reported success`);
    assert.equal(processExists(pid), false, `PID ${pid} still exists in the OS after the UI reported success`);
    await screenshot("31-end-task-closed.png");
    await dismissResult();
  });
});
