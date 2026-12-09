// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { api } from "../../lib/api";
import type { AnalyzerActionPreview } from "../../lib/types";
import { AnalyzerActions } from "./AnalyzerActions";

const preview: AnalyzerActionPreview = {
  planId: "plan-1",
  operation: "permanent",
  targets: [{ path: "C:\\Temp\\big.bin", files: 1, dirs: 0, bytes: 4096 }],
  totalFiles: 1,
  totalDirs: 0,
  totalBytes: 4096,
  expiresAt: 1_800_000_000,
  warnings: [],
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("analyzer permanent deletion confirmation", () => {
  it("focuses the warning alert from a keyboard trigger and closes with Escape", async () => {
    vi.spyOn(api, "prepareAnalyzerAction").mockResolvedValue(preview);
    const user = userEvent.setup();

    render(
      <AnalyzerActions
        paths={new Set(["C:\\Temp\\big.bin"])}
        onSelectionChange={() => {}}
        onChanged={() => {}}
        scope="C:\\Temp"
      />,
    );

    const trigger = screen.getByRole("button", { name: "Delete permanently…" });
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    const alert = await screen.findByRole("alert", { name: "Permanent deletion warning" });

    expect(document.activeElement).toBe(alert);
    expect(alert.textContent).toContain("Cyron cannot restore permanently deleted data.");

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });
});
