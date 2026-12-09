import { describe, expect, it } from "vitest";
import type { HistoryEntry } from "../../lib/types";
import { ACTIVITY_TOTALS_NOTE, PARTIAL_HINT, describeEntry } from "./activityCopy";

function entry(overrides: Partial<HistoryEntry> = {}): HistoryEntry {
  return {
    id: "entry-1",
    kind: "cleanup",
    title: "Cleanup",
    detail: "",
    at: 1_765_000_000,
    bytes: 1024,
    items: 2,
    status: "completed",
    ...overrides,
  };
}

describe("activity copy", () => {
  it("does not promise a seven-day expiry the backend does not enforce", () => {
    const text = describeEntry(entry());

    expect(text).toContain("History & Recovery");
    expect(text).not.toMatch(/7 days|seven days/i);
  });

  it("keeps cancelled and partial runs honest about what moved", () => {
    expect(describeEntry(entry({ status: "cancelled" }))).toContain("Files moved before the stop");
    expect(describeEntry(entry({ status: "partial" }))).toContain("Files that moved");
    expect(describeEntry(entry({ status: "failed" }))).toContain("No files were moved");
  });

  it("says the totals are not current disk usage and explains Partial", () => {
    expect(ACTIVITY_TOTALS_NOTE).toContain("not this PC's current disk usage");
    expect(PARTIAL_HINT).toContain("some files moved");
    expect(PARTIAL_HINT).toContain("Failed means no files moved");
  });
});
