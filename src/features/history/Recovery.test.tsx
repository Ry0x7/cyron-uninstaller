// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../lib/api";
import type { QuarantineBatch } from "../../lib/types";
import { Recovery } from "./Recovery";

const batch: QuarantineBatch = {
  runId: "run-1",
  createdAt: 1_765_000_000,
  expiresAt: 1_765_604_800,
  bytes: 2048,
  fileCount: 1,
  dir: "C:\\Temp\\quarantine\\run-1",
  targetIds: ["cache"],
  hasRegistryBackup: false,
};

beforeEach(() => {
  localStorage.clear();
  vi.spyOn(api, "listQuarantine").mockResolvedValue([batch]);
  vi.spyOn(api, "getCleanupLog").mockResolvedValue([]);
  vi.spyOn(api, "purgeQuarantine").mockResolvedValue({
    runId: batch.runId,
    removedFiles: 1,
    freedBytes: batch.bytes,
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("quarantine purge confirmation", () => {
  it("opens a focused alertdialog from the keyboard and Escape dismisses it", async () => {
    const user = userEvent.setup();
    render(<Recovery />);

    const trigger = await screen.findByRole("button", {
      name: /Delete the batch from .* permanently/,
    });
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    const dialog = screen.getByRole("alertdialog", { name: "Confirm permanent deletion" });

    expect(document.activeElement).toBe(dialog);
    expect(dialog.textContent).toContain("Permanently delete the batch from");
    expect(dialog.textContent).toContain("1 file");
    expect(dialog.textContent).toContain("will be unrecoverable.");

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(document.activeElement).toBe(trigger);
    expect(api.purgeQuarantine).not.toHaveBeenCalled();
  });
});
