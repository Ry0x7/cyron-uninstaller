export type UninstallModeCopy = "standard" | "store" | "forced" | "clean_entry";

export const DRAWER_TABS = {
  overview: "Overview",
  processes: "Running now",
  uninstall: "Remove app",
  leftovers: "Leftover files",
} as const;

export const DRAWER_COPY = {
  technicalDetails: "Technical details",
  installFolder: "Install folder",
  allUsers: "All users",
  thisAccount: "This account",
  uninstallerMissing: "Uninstaller missing",
  systemApp: "Windows system app",
  openFolder: "Open app folder",
  reportedSize: "Reported by installer",
} as const;

export const MODE_TITLE: Record<UninstallModeCopy, string> = {
  standard: "Use the app's own uninstaller",
  store: "Remove with Windows",
  forced: "Remove without the app's uninstaller",
  clean_entry: "Remove the broken listing only",
};

/** Action labels for the overviews and menus that open a removal mode. */
export const MODE_ACTION: Record<UninstallModeCopy, string> = {
  standard: "Use the app's own uninstaller…",
  store: "Remove with Windows…",
  forced: "Remove files and settings…",
  clean_entry: "Remove the broken listing only…",
};

export const MODE_DESCRIPTION: Record<UninstallModeCopy, string> = {
  standard:
    "Windows opens the app's normal uninstaller. It may ask its own questions and close the app. When it finishes, Cyron checks what is left so you can review it.",
  store:
    "Cyron asks Windows to remove this package for your account only. Windows may refuse or send you to Settings.",
  forced:
    "Use this only when the normal uninstaller is missing, broken or does not finish. Cyron finds the app's files and settings records itself. Files go to quarantine so you can restore them; settings entries are backed up before removal.",
  clean_entry:
    "Removes only the dead entry in Windows' list of installed apps. It does not remove files, because the app is already gone.",
};

export const NEXT_STEP: Record<UninstallModeCopy, string> = {
  standard:
    "Next: Cyron opens the app's uninstaller. The app may close and ask its own questions. When it finishes, you will review anything it left behind.",
  store:
    "Next: Windows removes this package. Cyron checks that it is gone, then you can review anything left behind.",
  forced:
    "Next: close any running programs, then Cyron finds this app's files and settings. You will review everything before it moves to quarantine.",
  clean_entry:
    "Next: Cyron checks the Windows entry once more, then removes it. No files are touched.",
};

export const FORCED_FALLBACK_ACTION = "Remove files and settings →";

export interface RemovalAction {
  mode: UninstallModeCopy;
  label: string;
  variant: "primary" | "danger" | "secondary";
}

/**
 * The mode a removal screen may actually open. A broken listing has no
 * uninstaller and is exactly the case `clean_entry` exists for, so every entry
 * point is normalised here instead of trusting each button to pass the right
 * mode. Store packages likewise have only one removal path.
 */
export function wizardModeForApp(
  app: { source: string; uninstallSupport: string },
  requested?: UninstallModeCopy,
): UninstallModeCopy {
  if (app.source === "store") return "store";
  if (app.uninstallSupport === "missing") return "clean_entry";
  return requested ?? "standard";
}

/**
 * The action a row's single removal button performs. Store packages use the
 * package plan, broken entries remove only the dead listing, and everything
 * else opens the app's own uninstaller.
 */
export function appActionMode(app: {
  source: string;
  uninstallSupport: string;
}): UninstallModeCopy {
  return wizardModeForApp(app);
}

/**
 * Every removal action shown for an app, paired with the mode it opens.
 * AppDrawer, the context menu and the row button all render from this list so
 * a label can never point at a different mode than the one it names.
 */
export function removalActionsForApp(app: {
  source: string;
  uninstallSupport: string;
}): RemovalAction[] {
  if (app.source === "store") {
    return [{ mode: "store", label: MODE_ACTION.store, variant: "primary" }];
  }
  if (app.uninstallSupport === "missing") {
    return [{ mode: "clean_entry", label: MODE_ACTION.clean_entry, variant: "danger" }];
  }
  return [
    { mode: "standard", label: MODE_ACTION.standard, variant: "danger" },
    { mode: "forced", label: MODE_ACTION.forced, variant: "secondary" },
  ];
}

export function appActionLabel(app: {
  isProtected: boolean;
  source: string;
  uninstallSupport: string;
}): string {
  if (app.isProtected) return "Protected";
  if (app.source === "store") return "Remove";
  if (app.uninstallSupport === "missing") return "Remove listing";
  return "Uninstall";
}

export function appActionTitle(app: {
  isProtected: boolean;
  source: string;
  uninstallSupport: string;
}): string {
  if (app.isProtected) return "Windows system app — Cyron will not remove it.";
  if (app.source === "store") {
    return "Ask Windows to remove this app for this account. Windows may refuse or require Settings.";
  }
  if (app.uninstallSupport === "missing") {
    return "Remove the broken listing only. No files are touched.";
  }
  return "Use the app's own uninstaller, then review leftovers.";
}

export function primaryActionLabel(
  mode: UninstallModeCopy,
  hasProcesses: boolean,
  processError: boolean,
): string {
  if (mode === "standard") {
    return hasProcesses || processError ? "Review running programs →" : "Open the app's uninstaller";
  }
  if (mode === "store") return hasProcesses || processError ? "Review running programs →" : "Remove with Windows…";
  if (mode === "clean_entry") return "Review the broken listing →";
  return "Review running programs →";
}

/** The button that continues from the process step into the selected mode. */
export function processStepActionLabel(mode: UninstallModeCopy): string {
  if (mode === "standard") return "Continue to the app's uninstaller →";
  if (mode === "store") return "Continue to Windows removal →";
  if (mode === "clean_entry") return "Continue →";
  return "Scan files and settings →";
}
