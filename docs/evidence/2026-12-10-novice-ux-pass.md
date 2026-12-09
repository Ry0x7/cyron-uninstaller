# Novice UX pass — 2026-12-10

Scope: the five destinations a first-time, non-technical user actually needs, walked in the
installed 0.2.8 build on this PC.

1. Remove an application.
2. Free space with a cleanup.
3. Find large files.
4. See what changed.
5. Recover something from quarantine.

This pass changed copy and labels, moved technical detail behind the existing **Technical
details** disclosure, and changed which existing mode the broken-listing controls request. It did
not add or alter any removal capability: a broken listing now opens the listing-only plan instead
of forced removal. Scanning, planning, quarantine, deletion and update behavior are otherwise
unchanged.

## What was wrong, ranked by the chance a novice gets stuck or misreads it

| Rank | Destination | What the screen said | Why it could mislead | Fix |
| --- | --- | --- | --- | --- |
| 1 | Recover from quarantine | Each batch said `expires 9 Dec` on 10 Dec, while still offering Restore. | The backend never deletes quarantine automatically, so “expires” was false. A novice could think the files were already gone or rush to purge. The delete confirmation also said only “this batch”. | “7-day review window ended …”, “Nothing here is deleted automatically”, and a confirmation that names the batch date, file count and size. |
| 2 | Free space / See what changed | “quarantine for seven days”, “restorable for 7 days”, “Data processed”, “Items counted”. | There is no seven-day deletion timer. “Data processed” sounded like current disk use, but the figure adds scans and moved bytes across every run. | Shared quarantine copy says files stay until the user restores or deletes them. The summary now says “Data involved”, “Files and folders”, and states plainly that the totals are not current disk usage. |
| 3 | Remove an application | “Standard uninstall”, “Forced removal”, a raw `msiexec` command, “Launch reviewed uninstaller”, no next step. | “Forced”, “registered command” and “reviewed uninstaller” are not everyday words. A novice could pick the advanced path out of confusion or hesitate because the app was about to close. | “Use the app’s own uninstaller”, “Remove without the app’s uninstaller”, a plain next-step sentence, the command moved under **Technical details**, and the action renamed “Open the app’s uninstaller”. |
| 4 | Find large files | “Move to Recycle Bin…” sat next to “Permanently delete…” with only a small “Folders include their contents” note. Statistics said “Hard links”, “Reparse points”, “wall clock”. | The difference between a recoverable move and an irreversible delete was not stated at the point of choice. | The action bar now says Recycle Bin moves can be undone and permanent deletion cannot. Scan statistics use “Size”, “On disk”, “Linked files”, “Links skipped” and “Scan time”. |
| 5 | Remove an application (list) | A protected app showed a disabled red **Uninstall** button. | Disabled plus “Uninstall” reads as a bug or a permission the user might grant, not as Windows protection. | The button now reads **Protected** and its tooltip says Cyron will not remove it. |
| 6 | Recover from quarantine | A one-file batch displayed `1 files`. | Small, but it reads as carelessness in a safety screen. | Rows use the existing `plural` helper. |
| 7 | Remove an application (drawer and broken row) | The drawer reached from a row still said **Safe Uninstall…**, **Forced Removal…**, **Vendor uninstaller**, and showed the executable and arguments; **Clean** on a broken row and the drawer's **Clean Broken Entry (Forced Removal)…** opened forced removal, which finds files and settings. | The primary click path never got the plain-language pass. Worse, a control that promised only to clean a dead listing asked for the mode that also removes files and registry entries. | One vocabulary module feeds the drawer, the list and the wizard; a broken listing always opens listing-only mode; the drawer has one **Remove the broken listing only…** action; technical detail is collapsed. |

## Before and after

The **before** images are native captures of the installed 0.2.8 app. The **after** images are
native captures of the same code running from `npm run dev:desktop` after these edits; the fixes
are not in a released installer yet.

### 1. Quarantine retention and batch identity

![Before: batch says expires 9 Dec](./ux-pass/before-recovery.png)

![After: review window, no automatic deletion](./ux-pass/after-recovery.png)

![Before: confirmation says this batch](./ux-pass/before-purge-dialog.png)

![After: confirmation names date, files and size](./ux-pass/after-purge-dialog.png)

### 2. Cleanup retention and Activity totals

![Before: quarantine for seven days](./ux-pass/before-cleanup.png)

![After: holding area, kept until restore or delete](./ux-pass/after-cleanup.png)

![Before: cleanup preview with purging copy](./ux-pass/before-cleanup-selected.png)

![After: restore path and permanent-delete warning](./ux-pass/after-cleanup-preview.png)

![Before: Data processed / Items counted](./ux-pass/before-activity.png)

![After: Data involved / Files and folders, with combined-totals note](./ux-pass/after-activity.png)

### 3. Uninstall review in plain language

![Before: Standard uninstall, Forced removal, raw command](./ux-pass/before-uninstall-review.png)

![After: app’s own uninstaller, technical details collapsed, stated next step](./ux-pass/after-uninstall-review.png)

### 3a. Application drawer — normal app

The drawer is the screen most people reach by clicking an application row. Before, it carried
**Safe Uninstall…**, **Forced Removal…**, the raw registry view and install folder on the face of
the overview, and developer tab names.

![Before: Safe Uninstall and Forced Removal, technical fields exposed](./ux-pass/before-app-drawer.png)

![After: app’s own uninstaller and files-and-settings actions, technical details collapsed](./ux-pass/after-app-drawer.png)

![After: Remove app tab states what will happen, with the command under disclosure](./ux-pass/after-app-drawer-remove-tab.png)

### 3b. Broken listing — drawer and row action

A broken listing has no uninstaller. Before, its drawer offered **Clean Broken Entry (Forced
Removal)…**, and its row action was **Clean**; both requested forced removal, although only the
dead listing needed cleaning.

![Before: Clean Broken Entry (Forced Removal) and Broken Uninstaller badge](./ux-pass/before-app-drawer-broken.png)

![After: one Remove the broken listing only action and Uninstaller missing badge](./ux-pass/after-app-drawer-broken.png)

![Before: forced removal preselected by the broken-listing control](./ux-pass/before-broken-clean-opens-forced.png)

![After: listing-only mode preselected, files option labelled Also removes files](./ux-pass/after-broken-listing-review.png)

![After: the row action opens the same listing-only review](./ux-pass/after-row-remove-listing.png)

Which mode each control opens, from `src/features/uninstaller/uninstallCopy.ts`:

| Control | Before | Now |
| --- | --- | --- |
| Normal row button **Uninstall** | standard wizard | standard (`appActionMode`) |
| Drawer **Use the app’s own uninstaller…** | **Safe Uninstall…** | standard |
| Drawer **Remove files and settings…** | **Forced Removal…** | forced |
| Broken row button | **Clean** → forced | **Remove listing** → `clean_entry` |
| Broken context menu | **Clean Broken Entry** → forced | only **Remove the broken listing only…** → `clean_entry` |
| Broken drawer action | **Clean Broken Entry (Forced Removal)…** → forced | only **Remove the broken listing only…** → `clean_entry` |
| Broken listing wizard | forced preselected; standard card shown | `clean_entry` preselected by `wizardModeForApp`; forced is an explicit alternative labelled **Also removes files** |

The forced-removal card remains in the wizard for a broken app, clearly labelled **Remove without
the app’s uninstaller** with an **Also removes files** badge. No capability was removed; the
mislabeled entry point no longer requests it.

### 4. Large-file actions and scan statistics

![Before: Recycle Bin and Permanently delete, technical stats](./ux-pass/before-disk-files.png)

![After: recoverable vs irreversible stated, plain stats](./ux-pass/after-disk-files.png)

### 5. Protected application row

![Before: disabled Uninstall on a protected app](./ux-pass/before-applications.png)

![After: Protected label and tooltip](./ux-pass/after-applications.png)

## Verification

- `npm run typecheck` — passed.
- `npm test` — 188 tests in 31 files passed, including new tests for:
  - quarantine review labels, named batch confirmations and singular counts;
  - cleanup retention copy and no seven-day claim;
  - Activity totals note, Partial hint and retention fallback;
  - the drawer’s plain labels, collapsed technical detail and one action id per mode;
  - the mode each app action, context-menu entry and wizard entry point requests, including
    `wizardModeForApp` forcing any broken-listing entry point to `clean_entry`;
  - Analyzer’s Recycle Bin versus permanent-deletion warning.
- `npm run build` — passed (Vite reports the existing chunk-size warning only).
- `npm run docs:check` — passed, 117 Markdown files.
- `npm run test:desktop` core journeys — 7 of 7 passed (57 s), including the single-uninstall and
  broken-entry remove/restore journeys against disposable fixtures. The broken-entry journey
  drives the drawer action, removes only the registry entry, and restores it from Recovery.
- `cargo check` — passed.
- `cargo test --lib` — 282 passed, 3 ignored, 0 failed.

One Rust test still asserted the old error string (`broken-registration cleanup`) and was updated
to the new **Remove listing from the application row** text. The desktop uninstall journey also
waited for the wizard-only text **Scan for leftovers now**; the drawer now stays open and reports
**Removal is verified** with **Review leftover files now**, so the test was updated to that state.
Neither change weakens the assertion; both keep the test on the current UI contract.

The walkthrough did not execute a cleanup, restore, purge or permanent deletion against real user
data. The cleanup preview was opened and closed without confirming. Cleaning was enabled only long
enough to capture the non-read-only cleanup banner, then set back to read-only and verified after a
reload. The uninstall and registry remove/restore flows in the desktop suite ran only against the
E2E fixture’s disposable HKCU keys and temporary folders.

### What this run does not prove

- The desktop harness exercises the **drawer** action for a broken listing end to end. It does not
  click the row’s **Remove listing** button or the context-menu entry; those modes are asserted by
  the unit tests on `appActionMode`, `removalActionsForApp` and `wizardModeForApp`, and both UI call
  sites use those helpers. This is unit-level, not WebView-level, proof for those two controls.
- The **after** screenshots were captured from the development build (`npm run dev:desktop`) on the
  same source tree, not from a freshly packaged 0.2.8 installer. No release bundle was rebuilt in
  this pass.
- `after-row-remove-listing.png` is the same wizard frame as `after-broken-listing-review.png`
  because both controls open the same mode; the separate file records the row-action invocation.
- This pass ran the seven core desktop journeys (`01-core.spec.mjs`). The secondary and end-task
  specs (`02-secondary.spec.mjs`, `03-end-task.spec.mjs`) were skipped by the grep used for this
  run because the uninstall-surface change does not touch them; they were not re-run here.
- This pass did not test an in-app version upgrade; that is a separate mission.

## Judged and deliberately left alone

- **Application filter density.** “All scopes / Machine / User” plus a source dropdown plus sort is
  busy, but every control still has a clear effect and a search field. Changing the information
  architecture is a redesign, not a wording fix.
- **Full paths and technical evidence.** Paths, package names, PIDs and command lines remain one
  level below the main decision. Only the uninstall command was collapsed because it occupied the
  space where a novice needs the next step.
- **The 7-day field.** `expiresAt` remains in the manifest, API and sort menu (renamed “Review
  date”). Removing it would change a capability, not just its presentation.
- **Home and Settings layouts.** Their quarantine sentences were corrected, but their structure was
  not redesigned.
- **Stale read-only indicator after changing the toggle elsewhere.** During screenshot setup,
  Settings showed read-only while the already-mounted Cleaner still showed its previous banner until
  a reload. This is a cross-view state refresh issue outside the five destinations; it is recorded
  here rather than changed in this pass.
- **First-run tour or onboarding.** A tour would be a new capability. The plain labels, stated next
  steps and warnings now carry the first run without one.
- **Batch queue wording.** The multi-app queue still says “registered vendor uninstaller”, “Executing
  queue…” and shows the validated executable and arguments inline. It is a secondary review screen
  for an advanced batch action; the concern scoped this pass to the drawer and the broken-listing
  controls, so converting it is a separate copy pass.
- **Portable app row action.** A portable app’s row button still reads **Uninstall** and opens the
  standard card, which then reports that no uninstaller is registered; the drawer’s **Remove app**
  tab already routes portable apps to leftover review. This pre-dates the broken-listing defect and
  was left unchanged to keep this pass to the two named defects.
