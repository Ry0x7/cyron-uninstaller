# Destructive confirmation accessibility — 2026-12-10

Scope: one reusable confirmation primitive for destructive actions, wired into quarantine purge,
Analyzer permanent deletion, Force Delete permanent mode and Activity's history clear. The Cleaner
review is announced inside its existing Drawer. Visible copy, layout and removal capability are
unchanged.

## What changed

`src/components/ConfirmWarning.tsx` now owns the warning focus and announcement behavior.

- `shape="dialog"` renders a labelled `alertdialog`, focuses it when it appears, closes on
  Escape unless the action is busy, and returns focus to the control that opened it. If that
  control is gone, focus falls back to the sidebar brand rather than the document body.
- `shape="alert"` is for warnings embedded in an existing Drawer or Modal. It is announced and
  focused, while the parent dialog keeps ownership of Escape and of restoring focus when the
  review closes.
- Both shapes scroll the warning into view. With `prefers-reduced-motion: reduce` the movement is
  `auto`; otherwise it is `smooth`.

Wire-up:

| Action | File | Shape |
| --- | --- | --- |
| Quarantine purge (single, bulk and context menu) | `src/features/history/Recovery.tsx` | `dialog` |
| Analyzer permanent deletion warning | `src/features/analyzer/AnalyzerActions.tsx` | `alert` |
| Force Delete permanent warning | `src/features/explorer/ForceDeleteModal.tsx` | `alert` |
| Activity → Clear history | `src/features/activity/Activity.tsx` | `dialog` |
| Cleaner cleanup review | `src/features/cleaner/Cleaner.tsx` | `alert` |

Recovery's restore and registry-merge confirmations share the same pending banner, so they use the
same primitive; their copy and behavior are otherwise unchanged.

Activity's trigger is replaced by the confirmation, so it passes `returnFocus`; focus returns to
the re-rendered **Clear history** control after one frame instead of the document body. When a
successful clear refreshes to an empty history, that trigger never returns: the delayed-refresh
test showed focus falling to the document body, so Activity now moves focus to the sidebar brand
once the empty history arrives.

The Cleaner Drawer already traps Tab, owns Escape and returns focus to the control that opened it.
Only announcement and focus were missing, so the review checkbox is wrapped as an `alert`; the
Drawer keeps Escape and focus restoration and no second handler is added. The test confirms the
alert is focused, Escape closes the whole Drawer rather than only the alert, focus returns to
**Preview cleanup**, and no cleanup IPC runs. The checkbox itself stays inline because the Drawer
is the review surface and a nested dialog would double-trap focus.

## Tests

Added `jsdom`, `@testing-library/react` and `@testing-library/user-event` as development
dependencies. Twelve new tests exercise the behavior:

- `src/components/ConfirmWarning.test.tsx`
  - opens from a keyboard-focused trigger as a focused `alertdialog` with a description;
  - Escape dismisses and returns focus to the trigger;
  - Escape is ignored while busy;
  - an embedded warning is a focused `alert`;
  - reduced motion uses `behavior: "auto"`; normal motion uses `"smooth"`.
- `src/features/history/Recovery.test.tsx`
  - focuses the purge row button, presses Enter, asserts the `Confirm permanent deletion`
    alertdialog is focused with the batch copy, presses Escape, asserts it is gone, focus is back
    on the row button, and `purgeQuarantine` was not called.
- `src/features/analyzer/AnalyzerActions.confirm.test.tsx`
  - focuses `Delete permanently…`, presses Enter, asserts the permanent-deletion `alert` is
    focused, presses Escape, asserts the review closed and focus returned to the trigger.
- `src/features/explorer/ForceDeleteModal.confirm.test.tsx`
  - opens the modal from the keyboard, selects **Delete permanently** with Space, asserts the
    warning `alert` is focused with the existing consent copy, presses Escape, asserts the modal
    closed and focus returned to the trigger.
- `src/features/cleaner/Cleaner.confirm.test.tsx`
  - opens the Cleaner review with **Preview cleanup** from the keyboard, asserts the focused
    `Review before cleanup` alert with the quarantine copy, presses Escape, asserts the whole
    `Cleanup preview` Drawer closed rather than only the alert, focus returned to **Preview
    cleanup**, and `startCleanup` was not called.
- `src/features/activity/Activity.clearConfirmation.test.tsx`
  - focuses **Clear history**, presses Enter, asserts the `Confirm clearing history` alertdialog is
    focused with the existing "Delete all entries? Files and quarantine stay." copy, presses
    Escape, asserts focus returns to the re-rendered trigger and `clearHistory` was not called.
  - clicks **Clear all** while the history refresh is held open, releases an empty history after the
    trigger is gone, asserts the trigger disappears and focus lands on the sidebar brand.

Verification:

- `npm run typecheck` — passed.
- `npm test` — 200 tests in 37 files passed.
- `npm run build` — passed (the existing Vite chunk-size warning only).
- `npm run docs:check` — passed, 118 Markdown files.
- `npm run test:desktop` core journeys — 7 of 7 passed on the earlier pass, before the Activity
  focus fallback was added; not re-run for this change.

## Live demonstration

Captured from the development build against this PC's existing quarantine batches. The
confirmation was opened and dismissed with Escape; no purge was executed.

![Focused purge confirmation](./ux-pass/after-purge-confirmation-focus.png)

Chromium accessibility tree for the focused node
([raw JSON](./ux-pass/after-purge-confirmation-ax.json)):

```json
[
  {
    "role": "alertdialog",
    "name": "Confirm permanent deletion",
    "description": "Permanently delete the batch from 2 Dec 2026 (21 files, 150 KB)? 21 files (150 KB) will be unrecoverable. Cancel Delete permanently",
    "focused": true
  }
]
```

Observed in the running app:

- opening the row's **Delete permanently…** put `document.activeElement` on the
  `role="alertdialog"` element;
- the accessibility tree reported `focused: true` with the full warning as its description;
- dispatching Escape removed the alertdialog and returned `document.activeElement` to the row's
  `Delete the batch from 2 Dec 2026 permanently` button.

Limitation: the WebView2 window was not foreground while capturing, so `document.hasFocus()` was
false and the native focus ring is not visible in the screenshot. The accessibility tree still
reports the node as focused, and the DOM tests assert `document.activeElement` directly.

## Destructive actions still outside this pattern

These were found while wiring the named actions and were not changed in this pass:

- **CleanerRemnants → Preview for quarantine** (`src/features/cleaner/CleanerRemnants.tsx`): routes
  into the Cleaner Drawer above; the candidate review itself has no confirmation role.
- **DeveloperStorage review** (`src/features/cleaner/DeveloperStorage.tsx`): the confirmation
  checkbox lives in a Drawer; the warning is not announced or focused when the review opens.
- **Uninstaller removal review** (`src/features/uninstaller/UninstallWizard.tsx`): a full Drawer
  dialog, but the destructive mode card and execute step are not announced as an alert or focused
  when the choice changes.
- **KillProcessModal force close** (`src/features/explorer/KillProcessModal.tsx`): an accessible
  Modal, but the force-close warning is the button label and the selected-process list; no alert
  is focused when force mode is chosen.
- **Analyzer Recycle Bin move**: recoverable, so it deliberately stays outside the destructive
  pattern.

Deliberately inline: the Cleaner review checkbox stays inside its Drawer, because the Drawer is the
review surface and a nested modal would trap focus twice; it is now announced and focused.

## Limits

- Only the quarantine purge confirmation was demonstrated in the running app. Analyzer permanent
  deletion and Force Delete permanent mode are covered by DOM tests, not a live WebView capture.
- The accessibility tree was captured through the Chromium DevTools protocol, not a screen reader;
  it proves role, name, description and focus state, not a narrator's spoken output.
- No file, registry key or quarantine batch was deleted during the demonstration.
