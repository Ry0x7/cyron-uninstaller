import { describe, expect, it } from "vitest";
import {
  DRAWER_COPY,
  DRAWER_TABS,
  FORCED_FALLBACK_ACTION,
  MODE_ACTION,
  MODE_DESCRIPTION,
  MODE_TITLE,
  NEXT_STEP,
  appActionLabel,
  appActionMode,
  appActionTitle,
  primaryActionLabel,
  processStepActionLabel,
  removalActionsForApp,
  wizardModeForApp,
} from "./uninstallCopy";

describe("uninstall copy", () => {
  it("names the standard path by what the user will see", () => {
    expect(MODE_TITLE.standard).toContain("app's own uninstaller");
    expect(MODE_DESCRIPTION.standard).toContain("may ask its own questions");
    expect(primaryActionLabel("standard", false, false)).toBe("Open the app's uninstaller");
    expect(primaryActionLabel("standard", true, false)).toBe("Review running programs →");
  });

  it("marks forced removal as advanced instead of hiding it behind jargon", () => {
    expect(MODE_TITLE.forced).toContain("without the app's uninstaller");
    expect(MODE_TITLE.forced).not.toContain("Forced removal");
    expect(MODE_DESCRIPTION.forced).toContain("Files go to quarantine");
    expect(MODE_DESCRIPTION.forced).not.toMatch(/7-day|seven days|registration purge/i);
    expect(MODE_ACTION.forced).toBe("Remove files and settings…");
    expect(primaryActionLabel("forced", false, false)).toBe("Review running programs →");
  });

  it("gives the drawer and menus one action list with the mode each opens", () => {
    expect(removalActionsForApp({ source: "win32", uninstallSupport: "standard" })).toEqual([
      { mode: "standard", label: MODE_ACTION.standard, variant: "danger" },
      { mode: "forced", label: MODE_ACTION.forced, variant: "secondary" },
    ]);
    expect(removalActionsForApp({ source: "win32", uninstallSupport: "missing" })).toEqual([
      { mode: "clean_entry", label: MODE_ACTION.clean_entry, variant: "danger" },
    ]);
    expect(removalActionsForApp({ source: "store", uninstallSupport: "store_managed" })).toEqual([
      { mode: "store", label: MODE_ACTION.store, variant: "primary" },
    ]);
  });

  it("matches the row action to the mode it names", () => {
    expect(appActionMode({ source: "win32", uninstallSupport: "missing" })).toBe("clean_entry");
    expect(appActionMode({ source: "store", uninstallSupport: "store_managed" })).toBe("store");
    expect(appActionMode({ source: "win32", uninstallSupport: "standard" })).toBe("standard");
    expect(
      appActionTitle({ isProtected: false, source: "win32", uninstallSupport: "missing" }),
    ).toContain("No files are touched");
  });

  it("forces any broken-listing entry point into listing-only mode", () => {
    const broken = { source: "win32", uninstallSupport: "missing" };
    expect(wizardModeForApp(broken)).toBe("clean_entry");
    expect(wizardModeForApp(broken, "forced")).toBe("clean_entry");
    expect(wizardModeForApp(broken, "standard")).toBe("clean_entry");
    expect(wizardModeForApp({ source: "store", uninstallSupport: "store_managed" }, "forced")).toBe(
      "store",
    );
    expect(wizardModeForApp({ source: "win32", uninstallSupport: "standard" }, "forced")).toBe(
      "forced",
    );
  });

  it("does not reuse the old developer labels", () => {
    for (const label of Object.values(MODE_ACTION)) {
      expect(label).not.toMatch(/Safe Uninstall|Forced Removal|Vendor uninstaller|Ghost Entry/i);
    }
    expect(MODE_ACTION.clean_entry).toContain("broken listing");
  });

  it("states the next step for every mode", () => {
    expect(NEXT_STEP.standard).toContain("may close and ask its own questions");
    expect(NEXT_STEP.forced).toContain("close any running programs");
    expect(NEXT_STEP.forced).toContain("review everything before it moves");
    expect(NEXT_STEP.clean_entry).toContain("No files are touched");
  });

  it("uses plain labels when the uninstaller has to fall back", () => {
    expect(processStepActionLabel("standard")).toContain("app's uninstaller");
    expect(processStepActionLabel("forced")).toContain("files and settings");
    expect(processStepActionLabel("forced")).not.toMatch(/Forced Removal/i);
    expect(FORCED_FALLBACK_ACTION).toContain("files and settings");
  });

  it("gives protected rows a reason instead of an unexplained disabled button", () => {
    const protectedApp = { isProtected: true, source: "win32", uninstallSupport: "standard" };
    expect(appActionLabel(protectedApp)).toBe("Protected");
    expect(appActionTitle(protectedApp)).toContain("will not remove it");
    expect(appActionLabel({ isProtected: false, source: "store", uninstallSupport: "standard" })).toBe("Remove");
    expect(appActionLabel({ isProtected: false, source: "win32", uninstallSupport: "missing" })).toBe(
      "Remove listing",
    );
  });

  it("keeps drawer tabs and technical labels in the same vocabulary", () => {
    expect(DRAWER_TABS).toEqual({
      overview: "Overview",
      processes: "Running now",
      uninstall: "Remove app",
      leftovers: "Leftover files",
    });
    expect(DRAWER_COPY.technicalDetails).toBe("Technical details");
    expect(DRAWER_COPY.installFolder).toBe("Install folder");
    expect(DRAWER_COPY.uninstallerMissing).toBe("Uninstaller missing");
  });
});
