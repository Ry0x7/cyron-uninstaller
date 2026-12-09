import { formatBytes, plural } from "../../lib/format";
import type { HistoryEntry } from "../../lib/types";

const KIND_LABEL: Record<string, string> = {
  scan: "Disk scan",
  cleanup: "Cleanup",
  "cache-scan": "Cache scan",
  "app-scan": "Application scan",
};

export function kindLabel(kind: string): string {
  return KIND_LABEL[kind] ?? "Operation";
}

export const ACTIVITY_TOTALS_NOTE =
  "These totals add every run together, so they are not this PC's current disk usage.";

export const PARTIAL_HINT =
  "Partial means some files moved and others were skipped or failed. Failed means no files moved.";

/**
 * Older entries may carry an empty detail. Cleanup runs still explain
 * themselves, and a failed or cancelled run never claims files were moved.
 */
export function describeEntry(entry: HistoryEntry): string {
  if (entry.detail) return entry.detail;
  if (entry.kind === "cleanup") {
    if (entry.status === "completed") {
      return `${plural(entry.items, "file")} moved to quarantine · ${formatBytes(entry.bytes)} · restore any time from History & Recovery`;
    }
    if (entry.status === "cancelled") {
      return "Stopped early. Files moved before the stop stay in quarantine and can be restored from History & Recovery";
    }
    if (entry.status === "partial") {
      return "Stopped before every file was handled. Files that moved stay in quarantine and can be restored from History & Recovery";
    }
    return "No files were moved. Cyron reported the failure instead of retrying blindly";
  }
  return kindLabel(entry.kind);
}
