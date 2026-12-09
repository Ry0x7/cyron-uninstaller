import {
  QUARANTINE_DELETE_WARNING,
  QUARANTINE_KEPT,
  QUARANTINE_RESTORE_HINT,
} from "../../lib/quarantineCopy";

export function cleanupBannerBody(readOnly: boolean): string {
  if (readOnly) {
    return "Cyron measures and previews only until you enable cleaning. Every run still needs an explicit confirmation.";
  }
  return `Each confirmed cleanup moves the selected files into Cyron's quarantine — a holding area on this PC. ${QUARANTINE_KEPT} ${QUARANTINE_DELETE_WARNING} Protected data is never offered.`;
}

export function cleanupPreviewNote(): string {
  return `${QUARANTINE_RESTORE_HINT} ${QUARANTINE_DELETE_WARNING}`;
}
