import { formatBytes, formatDate, plural } from "../../lib/format";
import type { QuarantineBatch } from "../../lib/types";

/**
 * Quarantine is never deleted automatically. The stored date is the end of the
 * seven-day review reminder, so the UI must not call it an expiry.
 */
export function batchReviewLabel(expiresAt: number, nowSeconds = Date.now() / 1000): string {
  const date = formatDate(expiresAt);
  return expiresAt <= nowSeconds
    ? `7-day review window ended ${date}`
    : `7-day review window ends ${date}`;
}

/** One-line row summary that keeps singular counts grammatical. */
export function batchSummary(batch: QuarantineBatch): string {
  return `${plural(batch.fileCount, "file")} · ${formatBytes(batch.bytes)}`;
}

/** Names exactly which batch a confirmation will restore or delete. */
export function pendingBatchLabel(batches: QuarantineBatch[]): string {
  if (batches.length === 1) {
    const batch = batches[0];
    return `the batch from ${formatDate(batch.createdAt)} (${plural(batch.fileCount, "file")}, ${formatBytes(batch.bytes)})`;
  }
  const files = batches.reduce((total, batch) => total + batch.fileCount, 0);
  const bytes = batches.reduce((total, batch) => total + batch.bytes, 0);
  return `${plural(batches.length, "batch", "batches")} (${plural(files, "file")}, ${formatBytes(bytes)})`;
}
