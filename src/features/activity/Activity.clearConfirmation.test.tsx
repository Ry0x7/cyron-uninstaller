// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../lib/api";
import type { HistoryEntry } from "../../lib/types";
import { Activity } from "./Activity";

const entry: HistoryEntry = {
  id: "entry-1",
  kind: "scan",
  title: "C:\\Users",
  detail: "Scanned 12 files",
  at: 1_765_000_000,
  bytes: 4096,
  items: 12,
  status: "completed",
};

beforeEach(() => {
  localStorage.clear();
  vi.spyOn(api, "getHistory").mockResolvedValue([entry]);
  vi.spyOn(api, "clearHistory").mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Activity clear confirmation", () => {
  it("falls back to the page brand when a successful clear leaves no trigger", async () => {
    let releaseHistory!: (entries: HistoryEntry[]) => void;
    const slowReload = new Promise<HistoryEntry[]>((resolve) => {
      releaseHistory = resolve;
    });
    vi.mocked(api.getHistory).mockResolvedValueOnce([entry]).mockReturnValueOnce(slowReload);
    const user = userEvent.setup();
    render(
      <>
        <button type="button" className="sidebar__brand">
          Cyron home
        </button>
        <Activity embedded />
      </>,
    );

    const trigger = await screen.findByRole("button", { name: "Clear history" });
    trigger.focus();
    await user.keyboard("{Enter}");
    const dialog = screen.getByRole("alertdialog", { name: "Confirm clearing history" });
    expect(document.activeElement).toBe(dialog);

    await user.click(screen.getByRole("button", { name: "Clear all" }));
    const brand = screen.getByRole("button", { name: "Cyron home" });

    // Hold the refresh past the frame that restores focus to the old trigger,
    // then let the empty history arrive and remove that trigger.
    await new Promise((resolve) => setTimeout(resolve, 60));
    releaseHistory([]);

    await waitFor(() => expect(screen.queryByRole("button", { name: "Clear history" })).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(brand));
    expect(api.clearHistory).toHaveBeenCalledTimes(1);
  });

  it("opens a focused alertdialog from the keyboard, Escape returns focus and deletes nothing", async () => {
    const user = userEvent.setup();
    render(<Activity embedded />);

    const trigger = await screen.findByRole("button", { name: "Clear history" });
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    const dialog = screen.getByRole("alertdialog", { name: "Confirm clearing history" });

    expect(document.activeElement).toBe(dialog);
    expect(dialog.getAttribute("aria-describedby")).toBeTruthy();
    expect(dialog.textContent).toContain("Delete all entries?");
    expect(dialog.textContent).toContain("Files and quarantine stay.");

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    const restored = screen.getByRole("button", { name: "Clear history" });
    await waitFor(() => expect(document.activeElement).toBe(restored));
    expect(api.clearHistory).not.toHaveBeenCalled();
  });
});
