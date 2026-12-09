/**
 * One source of truth for quarantine wording. Quarantine is never deleted on a
 * timer; the seven-day date is a review reminder. Copy must not promise an
 * expiry that the backend does not enforce.
 */
export const QUARANTINE_KEPT = "Files stay there until you restore or delete them.";
export const QUARANTINE_RESTORE_HINT =
  "You can restore files from History & Recovery until you delete the batch.";
export const QUARANTINE_DELETE_WARNING = "Deleting a batch is permanent.";
