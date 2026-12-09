# Action-column containment regression — 2026-12-10

Scope: prove that the Applications action button stays inside its cell after a long
label is injected into a real row, at a wide and a narrow window. This is a focused
run of one desktop journey, not a full desktop-suite receipt.

## Command

```powershell
$env:CYRON_E2E_GREP = "action column"
$env:CYRON_E2E_EVIDENCE_DIR = "test-results/desktop/action-column"
npm run test:desktop -- --spec tests/desktop/02-secondary.spec.mjs
```

Observed at `HEAD e4d306c8e4c6899f2568e1632d695b66d1d11cf3` with a dirty working
tree, on Windows 11 Pro (10.0.26200), Node v24.23.0 and WebView2
158.0.4370.61. The focused run writes its output under `test-results/`; it does
not replace the committed `docs/evidence/phase7` record. Focused runs default to
`test-results/desktop/focused`; this run named its subdirectory with
`CYRON_E2E_EVIDENCE_DIR`.

## Result

`1 passing`: `action column keeps its widest label inside the cell at wide and
narrow widths`.

The test uses the fixture's real **Cyron Desktop E2E Broken** row, reads the real
action label, then replaces only the rendered label with
`Remove listing from this computer and every leftover file it ever wrote`. It
asserts:

- the button's left, right, top and bottom edges stay inside the action cell;
- the button's own `scrollWidth` and `scrollHeight` fit its client box, so the
  label is not clipped inside the button;
- the table wrapper does not scroll horizontally;
- the document does not scroll horizontally;
- the narrow window is actually narrower than the wide one.

No column or button width is asserted. The test only compares measured geometry,
so a redesign that changes the width still passes while containment holds.

Measurements from the passing run:

| Window | Label | Action cell | Button | Table client / scroll |
| --- | --- | ---: | ---: | ---: |
| 1440 | Real label | 141.0px | 115.9px | 1136 / 1136 |
| 1440 | Injected long label | 431.0px | 405.9px | 1136 / 1136 |
| 1000 | Injected long label | 325.0px | 300.0 × 44.5px, wrapped | 698 / 698 |

## Negative proof

The assertion was exercised against the reported failure shape, not only against
the passing tree. The measured action-column width was temporarily capped with
`Math.min(width, 144)`, the debug app was rebuilt, and the same focused command
failed with:

```text
action button stayed outside its cell for Cyron Desktop E2E Broken
1 failing
```

The cap was removed, the app was rebuilt, and the focused run passed again. The
final source has no `Math.min(width, 144)` and no new pixel width; the temporary
change is not part of the tree.

## Limits

- Only 1000px and 1440px were sampled. Widths between them, Windows text scaling,
  DPI changes, untested translations longer than the injected string, RTL and
  clipping by an ancestor with hidden overflow are not covered.
- The test checks containment and horizontal overflow, not that the other columns
  keep their proportions or that the action column stays frozen when filtering
  changes the visible labels.
- This focused run did not exercise the rest of the desktop suite. The focused
  output stays under `test-results/`; the committed `docs/evidence/phase7/results.json`
  and `revision.json` were restored to their committed content and do not record
  this run.
- The hosted `desktop-layout` CI job has not been observed on a GitHub runner in
  this pass; its configuration is report-only until a hosted green run is seen.
