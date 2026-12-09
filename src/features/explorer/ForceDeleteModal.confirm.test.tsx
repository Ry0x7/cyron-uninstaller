// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { api } from "../../lib/api";
import type { ForceDeletePlanPreview } from "../../lib/types";
import { ForceDeleteModal } from "./ForceDeleteModal";

const plan: ForceDeletePlanPreview = {
  planId: "force-1",
  inspection: {
    path: "C:\\Temp\\big.bin",
    canonicalPath: "C:\\Temp\\big.bin",
    isDirectory: false,
    exists: true,
    sizeBytes: 4096,
    fileCount: 1,
    dirCount: 0,
    isReadonly: false,
    isHidden: false,
    isSystem: false,
    isReparsePoint: false,
    owner: null,
    reasonsForFailure: [],
    sampleItems: [],
  },
  lockingProcesses: [],
  expiresAt: 1_800_000_000,
};

function Harness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Review deletion
      </button>
      <ForceDeleteModal
        open={open}
        targetPath={open ? plan.inspection.path : null}
        onClose={() => setOpen(false)}
      />
    </>
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("force delete permanent warning", () => {
  it("focuses the warning alert when permanent mode is chosen by keyboard", async () => {
    vi.spyOn(api, "prepareForceDeletePlan").mockResolvedValue(plan);
    const user = userEvent.setup();

    render(<Harness />);
    await user.tab();
    const trigger = screen.getByRole("button", { name: "Review deletion" });
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    const permanent = await screen.findByRole("radio", { name: /Delete permanently/ });
    permanent.focus();
    await user.keyboard(" ");

    const alert = await screen.findByRole("alert", { name: "Permanent deletion warning" });
    expect(document.activeElement).toBe(alert);
    expect(alert.textContent).toContain(
      "I understand this permanently deletes this file without recovery.",
    );

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });
});
