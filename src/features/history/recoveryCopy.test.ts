import { describe, expect, it } from "vitest";
import type { QuarantineBatch } from "../../lib/types";
import { batchReviewLabel, batchSummary, pendingBatchLabel } from "./recoveryCopy";

function batch(overrides: Partial<QuarantineBatch> = {}): QuarantineBatch {
  return {
    runId: "run-1",
    createdAt: 1_765_000_000,
    expiresAt: 1_765_604_800,
    bytes: 908_288,
    fileCount: 21,
    dir: "C:\\Users\\Pahente\\AppData\\Roaming\\dev.cyron.uninstaller\\quarantine\\run-1",
    targetIds: ["npm-cache"],
    hasRegistryBackup: false,
    ...overrides,
  };
}

describe("quarantine retention labels", () => {
  it("calls the stored date a review reminder, not an expiry", () => {
    const now = 1_765_000_000;
    const future = batchReviewLabel(now + 86_400, now);
    const past = batchReviewLabel(now - 86_400, now);

    expect(future).toContain("7-day review window ends");
    expect(past).toContain("7-day review window ended");
    expect(future).not.toContain("expires");
    expect(past).not.toContain("expires");
  });

  it("uses a singular file count on a one-file batch", () => {
    expect(batchSummary(batch({ fileCount: 1 }))).toContain("1 file ·");
    expect(batchSummary(batch({ fileCount: 1 }))).not.toContain("1 files");
  });

  it("names the batch's date, file count and size before a permanent delete", () => {
    const label = pendingBatchLabel([batch()]);

    expect(label).toContain("the batch from");
    expect(label).toContain("21 files");
    expect(label).toContain("887 KB");
  });

  it("summarises multiple selected batches without hiding their totals", () => {
    const label = pendingBatchLabel([batch(), batch({ runId: "run-2", fileCount: 4, bytes: 4096 })]);

    expect(label).toContain("2 batches");
    expect(label).toContain("25 files");
    expect(label).toContain("KB");
  });
});
