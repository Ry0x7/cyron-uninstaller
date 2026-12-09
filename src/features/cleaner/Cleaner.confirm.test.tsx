// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../lib/api";
import { SettingsProvider } from "../../lib/settings";
import type { CacheInventory, CacheTarget, CleanupPreview, VolumeInfo } from "../../lib/types";
import { Cleaner } from "./Cleaner";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const volume: VolumeInfo = {
  mount: "C:\\",
  label: "System",
  fileSystem: "NTFS",
  total: 512_000_000_000,
  free: 256_000_000_000,
  kind: "fixed",
};

const target: CacheTarget = {
  id: "npm-cache",
  tool: "npm",
  label: "Package cache",
  path: "C:\\Users\\Pahente\\AppData\\Local\\npm-cache",
  exists: true,
  size: 2048,
  allocated: 4096,
  fileCount: 3,
  dirCount: 1,
  risk: "safe",
  category: "packages",
  note: "Regenerated on the next install",
  lastModified: 1_765_000_000,
  installState: "detected",
};

const inventory: CacheInventory = {
  targets: [target],
  totalSize: target.size,
  totalSafe: target.size,
  totalCaution: 0,
  totalProtected: 0,
  scannedAt: 1_765_000_000,
  warnings: [],
};

const preview: CleanupPreview = {
  planId: "plan-1",
  generatedAt: 1_765_000_000,
  expiresAt: 1_765_000_600,
  targets: [
    {
      ...target,
      impact: "Caches are rebuilt on the next install.",
      includable: true,
    },
  ],
  files: [
    {
      lastModified: 1_765_000_000,
      path: "C:\\Users\\Pahente\\AppData\\Local\\npm-cache\\index.json",
      size: 2048,
      targetId: target.id,
    },
  ],
  skipped: [],
  fileCount: 3,
  bytes: 2048,
  totalFiles: 3,
  readOnly: false,
  hiddenCount: 0,
  warnings: [],
  truncated: false,
};

beforeEach(() => {
  localStorage.clear();
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    value: vi.fn().mockReturnValue({
      matches: false,
      media: "(prefers-color-scheme: dark)",
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
  vi.spyOn(api, "listVolumes").mockResolvedValue([volume]);
  vi.spyOn(api, "listCaches").mockResolvedValue(inventory);
  vi.spyOn(api, "getCleanupMode").mockResolvedValue(false);
  vi.spyOn(api, "setCleanupMode").mockResolvedValue(false);
  vi.spyOn(api, "previewCleanup").mockResolvedValue(preview);
  vi.spyOn(api, "startCleanup").mockResolvedValue({
    runId: "run-1",
    planId: preview.planId,
    bytes: preview.bytes,
    spaceMoved: preview.bytes,
    spaceFreed: 0,
    files: 3,
    dirsRemoved: 1,
    quarantined: 3,
    skipped: 0,
    failed: 0,
    items: [],
    errors: [],
    elapsedMs: 10,
    cancelled: false,
    quarantineDir: "C:\\Temp\\quarantine\\run-1",
    purgeAt: 1_765_604_800,
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Cleaner review confirmation", () => {
  it("focuses the review alert, lets Escape close the whole Drawer, returns focus and runs no cleanup", async () => {
    const user = userEvent.setup();
    render(
      <SettingsProvider>
        <Cleaner initialTargetId={target.id} />
      </SettingsProvider>,
    );

    const opener = await screen.findByRole("button", { name: "Preview cleanup" });
    opener.focus();
    expect(document.activeElement).toBe(opener);

    await user.keyboard("{Enter}");
    const alert = await screen.findByRole("alert", { name: "Review before cleanup" });

    await waitFor(() => expect(document.activeElement).toBe(alert));
    expect(alert.textContent).toContain("into Cyron's quarantine");
    expect(alert.getAttribute("aria-describedby")).toBeTruthy();

    expect(screen.getByRole("dialog", { name: "Cleanup preview" })).toBeTruthy();
    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(opener));
    expect(api.startCleanup).not.toHaveBeenCalled();
  });
});
