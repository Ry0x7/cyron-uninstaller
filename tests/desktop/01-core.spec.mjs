import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { browser } from "@wdio/globals";
import {
  fixture,
  waitText,
  waitHeading,
  nav,
  clickButton,
  clickElement,
  clickRow,
  clickWithin,
  selectValue,
  searchApplications,
  waitRow,
  rowFor,
  rowNames,
  clickRowCheckbox,
  screenshot,
  enableCleaning,
  registryKeyExists,
  setWindow,
  setInput,
  noHorizontalOverflow,
} from "./helpers.mjs";

describe("Cyron desktop core journeys", () => {
  before(async () => {
    await waitHeading("Home", 60_000);
    await setWindow(1320, 860);
  });

  afterEach(async () => {
    await browser.keys("Escape").catch(() => {});
    await browser.pause(150);
  });

  it("first launch and every destination render real content", async () => {
    assert.match(await browser.getTitle(), /Cyron/);
    assert.equal(
      await browser.execute(() => document.body.innerText.includes("Review before cleanup")),
      false,
    );
    await screenshot("01-home-light.png");

    await nav("Applications");
    await waitText("Installed applications");
    await screenshot("02-applications-light.png");

    await nav("Storage & Cleanup");
    await waitText("Caches & leftovers");
    await screenshot("03-storage-loading-light.png");

    await nav("Performance");
    await waitText("Utilization");
    await screenshot("04-performance-loading-light.png");

    await nav("History & Recovery");
    await waitText("Recorded operations");
    await screenshot("05-history-empty-light.png");

    await nav("Settings");
    await waitText("Appearance, scan scope and safety");
    await screenshot("06-settings-light.png");

    await nav("Home");
    await screenshot("07-home-return-light.png");
  });

  it("Applications search, broken filter, sort and selection respond to real inventory", async () => {
    await nav("Applications");
    await waitRow(fixture.apps.removable.name, 60_000);
    await searchApplications("Cyron Desktop E2E");
    await waitRow(fixture.apps.remaining.name);
    assert.equal((await rowNames()).length, 4);

    await selectValue('select[aria-label="Filter by application source"]', "broken");
    assert.ok(await rowFor(fixture.apps.broken.name));
    assert.equal(await rowFor(fixture.apps.removable.name), false);
    await screenshot("08-applications-broken-filter.png");

    await selectValue('select[aria-label="Filter by application source"]', "all");
    await waitRow(fixture.apps.removable.name);
    const nameHeader = await browser.$('th[title="Sort by application name"]');
    await clickElement(nameHeader);
    await browser.pause(200);
    assert.equal((await rowNames())[0], fixture.apps.removable.name);
    await screenshot("09-applications-sorted.png");

    await clickRowCheckbox(fixture.apps.remaining.name);
    await waitText("1 application selected");
    await clickRowCheckbox(fixture.apps.cancelled.name);
    await waitText("2 applications selected");
    await clickButton("Clear");
    await waitText("Installed applications");
  });

  it("disk cleanup reviews and removes only checked files from the current filter", async () => {
    const folder = fixture.analyzer.root;
    const selected = ["bulk-plan-first.txt", "bulk-plan-second.txt"].map((name) => path.join(folder, name));
    const untouched = path.join(folder, "leave-out.txt");
    for (const file of [...selected, untouched]) fs.writeFileSync(file, "disposable desktop fixture\n");

    await nav("Storage & Cleanup");
    await clickButton("Disk space");
    await setInput('input[aria-label="Folder path to scan"]', folder);
    await clickElement(await browser.$('.az-path__form button[type="submit"]'));
    await clickButton("Files");
    const filter = 'input[aria-label="Filter files in this folder"]';
    const selection = await browser.$('[aria-label="Files and folders"]');
    await setInput(filter, "bulk-plan");
    await clickWithin(selection, "Select all shown");
    await browser.waitUntil(async () => (await selection.getText()).includes("2 selected"));
    await setInput(filter, "leave-out");
    assert.equal(await (await browser.$('//button[normalize-space()="Delete permanently…"]')).isEnabled(), false);
    await setInput(filter, "bulk-plan");
    await clickWithin(selection, "Select all shown");
    await clickButton("Delete permanently…");
    await waitText("Review permanent deletion");
    const drawer = await browser.$('[role="dialog"]');
    await browser.waitUntil(async () => (await drawer.getText()).includes("bulk-plan-second.txt"));
    assert.match(await drawer.getText(), /bulk-plan-first\.txt/);
    assert.doesNotMatch(await drawer.getText(), /leave-out\.txt/);
    const execute = await drawer.$('.//button[normalize-space()="Delete permanently"]');
    assert.equal(await execute.isEnabled(), false);
    for (const file of selected) assert.equal(fs.existsSync(file), true);
    await noHorizontalOverflow("Bulk file review");
    await screenshot("bulk-analyzer-review.png");
    await clickElement(await drawer.$('input[type="checkbox"]'));
    await clickElement(execute);
    await waitText("Filesystem results");
    for (const file of selected) assert.equal(fs.existsSync(file), false);
    assert.equal(fs.existsSync(untouched), true);
    await clickWithin(drawer, "Close");
  });

  it("administrator mode reflects the Windows token and a cancelled restart keeps the session", async () => {
    await nav("Settings");
    await clickButton("Safety");
    const toggle = await browser.$('//div[contains(@class,"toggle-row") and contains(.,"Administrator mode")]//button[@role="switch"]');
    await browser.waitUntil(async () => toggle.isEnabled());
    const elevated = await browser.execute(() => window.__TAURI_INTERNALS__.invoke("get_administrator_mode"));
    assert.equal(await toggle.getAttribute("aria-checked"), String(elevated));
    assert.equal(await browser.execute((value) => window.__TAURI_INTERNALS__.invoke(
      "restart_with_administrator_mode", { elevated: value }), elevated), false);
    await clickElement(toggle);
    await waitText(elevated ? "Restart in standard mode?" : "Restart as administrator?");
    await clickWithin(await browser.$('[role="dialog"]'), "Cancel");
    await browser.waitUntil(async () => toggle.isEnabled());
    assert.equal(await toggle.getAttribute("aria-checked"), String(elevated));
    await noHorizontalOverflow("Windows privileges panel");
    await screenshot("administrator-mode.png");
  });

  it("batch uninstall reports verified, remaining and cancelled outcomes", async () => {
    await nav("Applications");
    await waitRow(fixture.apps.remaining.name, 60_000);
    await searchApplications("Cyron Desktop E2E");
    await clickRowCheckbox(fixture.apps.remaining.name);
    await clickRowCheckbox(fixture.apps.cancelled.name);
    await waitText("2 applications selected");
    await clickButton("Batch Uninstall…");
    await waitText("Uninstall selected apps");
    await waitText("Queued applications");

    const confirmations = await browser.$$("label.un-confirm-box input");
    const visible = [];
    for (const input of confirmations) {
      if (await input.isDisplayed()) visible.push(input);
    }
    await clickElement(visible[visible.length - 1]);
    await clickButton("Start Batch Uninstall (2)");
    await waitText("Batch finished:", 120_000);
    const text = await browser.$("body").getText();
    assert.match(text, /1 still registered/);
    assert.match(text, /1 cancelled/);
    assert.match(text, /0 failed/);
    assert.ok(fs.existsSync(fixture.apps.remaining.marker));
    assert.ok(fs.existsSync(fixture.apps.cancelled.marker));
    await screenshot("10-batch-uninstall-result.png");
  });

  it("single uninstall launches the registered fixture uninstaller and verifies removal", async () => {
    await nav("Applications");
    await searchApplications(fixture.apps.removable.name);
    await waitRow(fixture.apps.removable.name, 60_000);
    await clickRow(fixture.apps.removable.name);
    const drawerNav = await browser.$(".un-drawer-nav");
    await drawerNav.waitForDisplayed();
    await clickWithin(drawerNav, "Remove app");
    await waitText("Remove this app", 30_000);

    const confirm = await browser.$("label.un-confirm-box input");
    await confirm.waitForDisplayed({ timeout: 30_000 });
    await clickElement(confirm);
    await clickButton("Open the app's uninstaller");
    await waitText("Removal is verified", 120_000);
    assert.ok(fs.existsSync(fixture.apps.removable.marker));
    assert.equal(registryKeyExists(fixture.apps.removable.key), false);
    await screenshot("11-single-uninstall-result.png");

    await clickButton("Review leftover files now");
    await waitText("Leftover files");
    await clickButton("Close");
    await waitText("Installed applications");
    await searchApplications(fixture.apps.removable.name);
    await browser.pause(400);
    assert.equal(await rowFor(fixture.apps.removable.name), false);
  });

  it("broken entry removal backs up the registry and restores it", async () => {
    await enableCleaning();
    await nav("Applications");
    await searchApplications(fixture.apps.broken.name);
    await waitRow(fixture.apps.broken.name, 60_000);
    await clickRow(fixture.apps.broken.name);
    await clickButton("Remove the broken listing only…");
    await waitText("Remove the broken listing only");
    await clickButton("Review the broken listing →");
    await waitText("Ready to remove the broken listing", 30_000);
    assert.equal(registryKeyExists(fixture.apps.broken.key), true);
    await clickButton("Remove the listing now");
    await waitText("Restore Windows entry now", 60_000);
    assert.equal(registryKeyExists(fixture.apps.broken.key), false);
    await screenshot("12-broken-entry-removed.png");

    await clickButton("Restore Windows entry now");
    await waitText("Restored", 30_000);
    assert.equal(registryKeyExists(fixture.apps.broken.key), true);
    await screenshot("13-broken-entry-restored.png");
    await clickButton("Done");
    await waitText("Installed applications");
    await searchApplications(fixture.apps.broken.name);
    await waitRow(fixture.apps.broken.name);
  });
});
