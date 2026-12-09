import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ConfirmWarning } from "../../components/ConfirmWarning";
import { Banner, Button, Drawer, KeyValue, ProgressBar } from "../../components/ui";
import { api, errorMessage, invalidateCaches } from "../../lib/api";
import { displayPath, formatBytes, formatCount, formatDateTime, friendlyError, plural } from "../../lib/format";
import type { AnalyzerAction, AnalyzerActionPreview, AnalyzerActionProgress, AnalyzerActionReport, ScanNode } from "../../lib/types";

// Matches the backend's per-plan target limit. A folder counts as one target.
export const ANALYZER_PATH_LIMIT = 64;

export function canSelectAnalyzerNode(node: ScanNode | null): node is ScanNode {
  return Boolean(node?.path && node.kind !== "group" && !/^[a-z]:[\\/]?$/i.test(displayPath(node.path)));
}

export function AnalyzerActions({ selected, paths, onSelectionChange, onChanged, disabled = false, scope }: {
  selected?: ScanNode | null;
  paths: ReadonlySet<string>;
  onSelectionChange: (paths: Set<string>) => void;
  onChanged: () => void;
  disabled?: boolean;
  scope: string;
}) {
  const [open, setOpen] = useState(false);
  const [operation, setOperation] = useState<AnalyzerAction>("recycle");
  const [preview, setPreview] = useState<AnalyzerActionPreview | null>(null);
  const [report, setReport] = useState<AnalyzerActionReport | null>(null);
  const [progress, setProgress] = useState<AnalyzerActionProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const planRef = useRef<string | null>(null);
  const generation = useRef(0);

  // A new view or scan invalidates any pending review.
  useEffect(() => {
    generation.current += 1;
    setPreview(null);
  }, [disabled, scope]);

  useEffect(() => {
    let active = true;
    let stop: (() => void) | undefined;
    listen<AnalyzerActionProgress>("cyron-analyzer-action-progress", ({ payload }) => {
      if (payload.planId === planRef.current) setProgress(payload);
    }).then((unlisten) => { if (active) stop = unlisten; else unlisten(); }).catch(() => undefined);
    return () => { active = false; stop?.(); };
  }, []);

  const review = async (operation: AnalyzerAction) => {
    if (!paths.size || busy || running) return;
    const version = ++generation.current;
    setOperation(operation);
    setOpen(true);
    setBusy(true);
    setPreview(null);
    setReport(null);
    setError(null);
    setConfirmed(false);
    try {
      const next = await api.prepareAnalyzerAction([...paths], operation);
      if (version === generation.current) setPreview(next);
    } catch (err) {
      if (version === generation.current) setError(errorMessage(err));
    } finally { setBusy(false); }
  };

  const execute = async () => {
    if (!preview || !confirmed || running) return;
    planRef.current = preview.planId;
    setRunning(true);
    setError(null);
    setProgress(null);
    setReport(null);
    try { setReport(await api.executeAnalyzerAction(preview.planId)); }
    catch (err) { setError(errorMessage(err)); }
    finally {
      // Even an interrupted IPC may have changed files; discard every old snapshot.
      setRunning(false);
      setCancelling(false);
      setPreview(null);
      onSelectionChange(new Set());
      planRef.current = null;
      invalidateCaches();
      onChanged();
    }
  };

  const cancel = async () => {
    if (!planRef.current || cancelling) return;
    setCancelling(true);
    try { await api.cancelAnalyzerAction(planRef.current); }
    catch (err) { setError(errorMessage(err)); setCancelling(false); }
  };

  return <>
    <div className="az-actions" style={disabled ? { display: "none" } : undefined} role="region" aria-label="Selected filesystem items">
      {selected !== undefined && <Button size="sm"
        disabled={disabled || busy || running || !canSelectAnalyzerNode(selected) || paths.has(selected.path) || paths.size >= ANALYZER_PATH_LIMIT}
        onClick={() => canSelectAnalyzerNode(selected) && onSelectionChange(new Set([...paths, selected.path]))}>
        Add selected item
      </Button>}
      <span aria-live="polite">{formatCount(paths.size)} selected</span>
      <Button size="sm" disabled={disabled || !paths.size || busy || running}
        title="Moves the selected items to the Windows Recycle Bin. You can restore them there until it is emptied."
        onClick={() => void review("recycle")}>Move to Recycle Bin…</Button>
      <Button size="sm" variant="danger" disabled={disabled || !paths.size || busy || running}
        title="Permanently deletes the selected items. This cannot be undone and does not use the Recycle Bin."
        onClick={() => void review("permanent")}>Delete permanently…</Button>
      {paths.size > 0 && <Button size="sm" variant="ghost" disabled={busy || running} onClick={() => onSelectionChange(new Set())}>Clear selection</Button>}
      <p className="small muted">{selected !== undefined && "Select an item in the treemap, then add it. "}Folders include their contents. Recycle Bin moves can be undone from Windows. Permanent deletion cannot be undone.</p>
      {paths.size > 0 && <details><summary>Review selected paths</summary><ul>{[...paths].map((path) => <li key={path}><span className="mono">{displayPath(path)}</span>{" "}<Button size="sm" variant="ghost" disabled={busy || running} aria-label={`Exclude ${displayPath(path)}`} onClick={() => {
        const next = new Set(paths);
        next.delete(path);
        onSelectionChange(next);
      }}>Exclude</Button></li>)}</ul></details>}
    </div>
    <Drawer open={open} title={report ? "Filesystem results" : operation === "permanent" ? "Review permanent deletion" : "Review Recycle Bin move"}
      onClose={() => { if (!running) { generation.current += 1; setOpen(false); } }}
      footer={running ? <Button onClick={() => void cancel()} disabled={cancelling}>{cancelling ? "Stopping safely…" : "Cancel remaining items"}</Button> : <>
        {preview && <Button variant={preview.operation === "permanent" ? "danger" : "primary"} disabled={!confirmed || busy} onClick={() => void execute()}>{preview.operation === "permanent" ? "Delete permanently" : "Move to Recycle Bin"}</Button>}
        <Button variant="ghost" onClick={() => { generation.current += 1; setOpen(false); }}>Close</Button>
      </>}>
      {busy && <ProgressBar label="Inspecting selected paths" />}
      {error && <Banner tone="danger">{error}</Banner>}
      {preview && !running && <div className="stack">
        {preview.operation === "permanent" ? (
          <ConfirmWarning shape="alert" label="Permanent deletion warning">
            <Banner tone="caution">Cyron cannot restore permanently deleted data. This bypasses quarantine and the Recycle Bin.</Banner>
          </ConfirmWarning>
        ) : (
          <Banner tone="caution">Windows manages recovery from the Recycle Bin. Recycling does not free disk space until the bin is emptied. If recycling is unavailable, Cyron reports the failure and does not permanently delete instead.</Banner>
        )}
        <KeyValue items={[
          { label: "Operation", value: preview.operation === "permanent" ? "Permanent deletion" : "Move to Recycle Bin" },
          { label: "Affected items", value: `${plural(preview.totalFiles, "file")} · ${plural(preview.totalDirs, "folder")}` },
          { label: "Estimated logical size", value: formatBytes(preview.totalBytes) },
          { label: "Review valid until", value: formatDateTime(preview.expiresAt) },
        ]} />
        <ul>{preview.targets.map((target) => <li key={target.path}><p className="mono az-action-path">{displayPath(target.path)}</p><span className="small">{formatBytes(target.bytes)} · {plural(target.files, "file")} · {plural(target.dirs, "folder")}</span></li>)}</ul>
        {preview.warnings.map((warning) => <Banner key={warning} tone="caution">{friendlyError(warning)}</Banner>)}
        <label className="row"><input type="checkbox" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />I reviewed these paths, contents and the selected operation.</label>
      </div>}
      {running && <div className="stack" aria-live="polite"><ProgressBar label="Changing selected items" value={progress?.total ? progress.completed / progress.total : undefined} /><p>{progress ? `${progress.completed} of ${progress.total} items processed` : "Starting reviewed operation…"}</p><p className="mono az-action-path">{progress?.currentPath ? displayPath(progress.currentPath) : null}</p><p>Cancellation stops between safe operations. Completed changes remain in effect.</p></div>}
      {report && <div className="stack" aria-live="polite">
        <Banner tone={report.cancelled || report.items.some((item) => item.status !== "completed") ? "caution" : "safe"}>{report.cancelled ? "Stopped safely. " : "Operation finished. "}{plural(report.completedFiles, "file")} {report.operation === "recycle" ? "recycled" : "permanently deleted"}; {plural(report.completedDirs, "empty folder")} removed ({formatBytes(report.completedBytes)} logical bytes). Views are being rescanned.</Banner>
        {report.operation === "recycle" && <p>Recycled bytes remain on disk until Windows empties the Recycle Bin.</p>}
        <ul>{report.items.map((item) => <li key={item.path}><p className="mono az-action-path">{displayPath(item.path)}</p><strong>{item.status}</strong>{item.error && <p>{item.error}</p>}</li>)}</ul>
      </div>}
    </Drawer>
  </>;
}
