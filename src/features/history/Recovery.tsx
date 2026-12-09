import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Badge,
  Banner,
  Button,
  EmptyState,
  Panel,
  Skeleton,
} from "../../components/ui";
import { ConfirmWarning } from "../../components/ConfirmWarning";
import { ContextMenu, copyText, menuGroups, pathEntries, useContextMenu } from "../../components/ContextMenu";
import { BulkSelection, CopySelection, RowCheckbox } from "../../components/BulkSelection";
import { IconCheck, IconRefresh, IconUndo } from "../../components/Icons";
import { ListToolbar } from "../../components/ListToolbar";
import { matchesQuery, sortRows, useBulkSelection, useListPrefs, type SortValue } from "../../lib/listView";
import { api, errorMessage } from "../../lib/api";
import {
  formatBytes,
  formatDate,
  formatDateTime,
  operationTitle,
  plural,
} from "../../lib/format";
import type { CleanupLogEntry, QuarantineBatch } from "../../lib/types";
import { batchReviewLabel, batchSummary, pendingBatchLabel } from "./recoveryCopy";

// "merge" is the second step of a restore whose registry key already exists.
type Pending = { kind: "restore" | "merge" | "purge"; batches: QuarantineBatch[] };

function isRegistryConflict(message: string): boolean {
  return /conflict|already exists/i.test(message);
}
type Status = "loading" | "ready" | "error";

const BATCH_SORTS = [
  { value: "created", label: "Created" },
  { value: "bytes", label: "Size" },
  { value: "files", label: "File count" },
  { value: "expires", label: "Review date" },
];
const BATCH_FILTERS = [
  { value: "all", label: "All" },
  { value: "registry", label: "Registry backup" },
];
const BATCH_DEFAULTS = { sort: "created", dir: "desc", filter: "all" } as const;
const BATCH_ALLOWED = {
  sorts: BATCH_SORTS.map((option) => option.value),
  filters: BATCH_FILTERS.map((option) => option.value),
};

const LOG_SORTS = [
  { value: "at", label: "Date" },
  { value: "bytes", label: "Size" },
];
const LOG_FILTERS = [
  { value: "all", label: "All" },
  { value: "completed", label: "Completed" },
  { value: "issues", label: "Needs attention" },
];
const LOG_DEFAULTS = { sort: "at", dir: "desc", filter: "all" } as const;
const LOG_ALLOWED = {
  sorts: LOG_SORTS.map((option) => option.value),
  filters: LOG_FILTERS.map((option) => option.value),
};

function batchKey(sort: string): (batch: QuarantineBatch) => SortValue {
  if (sort === "bytes") return (batch) => batch.bytes;
  if (sort === "files") return (batch) => batch.fileCount;
  if (sort === "expires") return (batch) => batch.expiresAt;
  return (batch) => batch.createdAt;
}

function batchTotal(batches: QuarantineBatch[]): number {
  return batches.reduce((total, batch) => total + batch.bytes, 0);
}

function logSummary(entry: CleanupLogEntry): string {
  return `${formatDateTime(entry.at)} · ${operationTitle(entry.title, "Cleanup")} · ${entry.detail}`;
}

function statusTone(status: CleanupLogEntry["status"]): "safe" | "caution" | "danger" | "neutral" {
  if (status === "completed") return "safe";
  if (status === "partial" || status === "cancelled") return "caution";
  if (status === "failed") return "danger";
  return "neutral";
}

export function Recovery() {
  const [batches, setBatches] = useState<QuarantineBatch[]>([]);
  const [log, setLog] = useState<CleanupLogEntry[]>([]);
  const [status, setStatus] = useState<Status>("loading");
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [logQuery, setLogQuery] = useState("");
  const batchList = useListPrefs("recovery-batches", BATCH_DEFAULTS, BATCH_ALLOWED);
  const logList = useListPrefs("recovery-log", LOG_DEFAULTS, LOG_ALLOWED);
  const batchMenu = useContextMenu<QuarantineBatch>();
  const logMenu = useContextMenu<CleanupLogEntry>();

  const load = useCallback(async () => {
    setStatus((current) => (current === "ready" ? current : "loading"));
    try {
      const [nextBatches, nextLog] = await Promise.all([
        api.listQuarantine(),
        api.getCleanupLog(),
      ]);
      setBatches(nextBatches);
      setLog(nextLog);
      setError(null);
      setStatus("ready");
    } catch (caught) {
      setError(errorMessage(caught));
      setStatus((current) => (batches.length > 0 ? current : "error"));
    }
  }, [batches.length]);

  useEffect(() => {
    void load();
    // Initial read only; later reads follow an explicit action.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const confirm = async () => {
    if (!pending || busy) return;
    const { kind, batches: selected } = pending;
    setBusy(selected[0].runId);
    setNote(null);
    setError(null);
    const notes: string[] = [];
    const errors: string[] = [];
    try {
      for (const batch of selected) {
        const prefix = selected.length > 1 ? `${batch.runId} — ` : "";
        let restoringRegistry = false;
        try {
          if (kind === "purge") {
            const result = await api.purgeQuarantine(batch.runId);
            notes.push(`${prefix}Permanently removed ${plural(result.removedFiles, "quarantined file")} and freed ${formatBytes(result.freedBytes)}.`);
            continue;
          }
          if (kind === "restore") {
            const result = await api.restoreQuarantine(batch.runId);
            const detail = result.failed > 0 && result.errors.length > 0 ? ` ${result.errors[0]}` : "";
            notes.push(`${prefix}Restored ${plural(result.restored, "file")}${result.skipped ? `, ${plural(result.skipped, "skipped")}` : ""}${result.failed ? `, ${plural(result.failed, "failed")}` : ""}.${detail}`);
          }
          if (batch.hasRegistryBackup) {
            restoringRegistry = true;
            const reg = await api.restoreRegistryBackup(batch.runId, kind === "merge");
            notes.push(`${prefix}Restored ${plural(reg.keysRestored, "registry key")} and ${plural(reg.valuesRestored, "value")}.${reg.errors.length > 0 ? ` ${reg.errors[0]}` : ""}`);
          }
        } catch (caught) {
          const message = errorMessage(caught);
          if (kind === "restore" && restoringRegistry && isRegistryConflict(message)) {
            if (selected.length === 1) {
              if (notes.length) setNote(notes.join("\n"));
              setPending({ kind: "merge", batches: [batch] });
              await load();
              return;
            }
            errors.push(`${prefix}Registry key already exists. Review this batch individually to merge the backup.`);
          } else {
            errors.push(`${prefix}${message}`);
          }
        }
      }
      if (notes.length) setNote(notes.join("\n"));
      setPending(null);
      batchSelection.clear();
      await load();
      if (errors.length) setError(errors.join("\n"));
      window.dispatchEvent(new Event("cyron:history-changed"));
    } finally {
      setBusy(null);
    }
  };

  const loading = status === "loading" && batches.length === 0 && log.length === 0;

  // Restore and Purge always go through the confirmation banner, from a button or the menu.
  const ask = (kind: Pending["kind"], selected: QuarantineBatch[]) => {
    if (!selected.length || busy) return;
    setNote(null);
    setPending({ kind, batches: selected });
  };

  const shownBatches = useMemo(
    () =>
      sortRows(
        batches.filter((batch) => batchList.prefs.filter !== "registry" || batch.hasRegistryBackup),
        batchKey(batchList.prefs.sort),
        batchList.prefs.dir,
      ),
    [batches, batchList.prefs],
  );

  const shownLog = useMemo(() => {
    const { sort, dir, filter } = logList.prefs;
    const rows = log.filter(
      (entry) =>
        (filter === "all" ||
          (filter === "completed" ? entry.status === "completed" : entry.status !== "completed")) &&
        matchesQuery(logQuery, operationTitle(entry.title, "Cleanup"), entry.detail),
    );
    return sortRows(rows, sort === "bytes" ? (entry) => entry.bytes : (entry) => entry.at, dir);
  }, [log, logList.prefs, logQuery]);
  const batchSelection = useBulkSelection(shownBatches, (batch) => batch.runId);
  const logSelection = useBulkSelection(shownLog, (entry) => entry.id);
  const pendingFiles = pending?.batches.reduce((files, batch) => files + batch.fileCount, 0) ?? 0;
  const pendingRegistry = pending?.batches.some((batch) => batch.hasRegistryBackup);
  const pendingLabel = pending ? pendingBatchLabel(pending.batches) : "this batch";

  return (
    <div className="recovery">
      <Panel
        title="Quarantine"
        subtitle="Files moved out of caches stay here until you restore or delete them. Nothing is removed automatically, and restoring never overwrites an existing file."
        actions={
          <Button size="sm" icon={<IconRefresh size={14} />} onClick={() => void load()}>
            Refresh
          </Button>
        }
      >
        {note && <Banner tone="safe"><span className="recovery-result">{note}</span></Banner>}
        {error && (
          <Banner tone="danger">
            <strong>Recovery needs attention.</strong> <span className="recovery-result">{error}</span>
          </Banner>
        )}

        {pending && (
          <ConfirmWarning
            shape="dialog"
            label={
              pending.kind === "purge"
                ? "Confirm permanent deletion"
                : pending.kind === "merge"
                  ? "Confirm registry merge"
                  : "Confirm restore"
            }
            busy={busy !== null}
            onDismiss={() => setPending(null)}
          >
            <Banner
              tone={pending.kind === "purge" ? "danger" : "caution"}
              actions={
                <>
                  <Button size="sm" variant="ghost" onClick={() => setPending(null)} disabled={busy !== null}>
                    Cancel
                  </Button>
                  <Button
                    size="sm"
                    variant={pending.kind === "purge" ? "danger" : "primary"}
                    loading={busy !== null}
                    onClick={() => void confirm()}
                  >
                    {pending.kind === "purge"
                      ? "Delete permanently"
                      : pending.kind === "merge"
                        ? "Merge values"
                        : "Restore"}
                  </Button>
                </>
              }
            >
              {pending.kind === "merge" ? (
                <>
                  <strong>This registry key already exists.</strong> Write the backed-up values into
                  it? Values with the same name are replaced; nothing else in the key is removed.
                </>
              ) : pending.kind === "purge" ? (
                <>
                  <strong>Permanently delete {pendingLabel}?</strong>{" "}
                  {plural(pendingFiles, "file")} ({formatBytes(batchTotal(pending.batches))}){pendingRegistry ? " and the registry backups" : ""} will be unrecoverable.
                </>
              ) : (
                <>
                  <strong>Restore {pendingLabel}?</strong> {plural(pendingFiles, "file")} will go
                  back to the original path. Existing files are never overwritten
                  {pendingRegistry
                    ? ". Registry backups with an existing key require a separate confirmation."
                    : "."}
                </>
              )}
              {pending.batches.length > 1 && <details>
                <summary>Review selected batches</summary>
                <ul>{pending.batches.map((batch) => (
                  <li key={batch.runId}>
                    {formatDate(batch.createdAt)} · {plural(batch.fileCount, "file")} · {formatBytes(batch.bytes)} · {batch.dir}
                  </li>
                ))}</ul>
              </details>}
            </Banner>
          </ConfirmWarning>
        )}

        {loading ? (
          <div className="recovery-skeleton" aria-busy="true" aria-label="Loading quarantine">
            {[0, 1, 2].map((index) => (
              <div className="recovery-skeleton__row" key={index}>
                <Skeleton width={180} height={12} />
                <Skeleton width="34%" height={10} />
                <Skeleton width={70} height={10} />
              </div>
            ))}
          </div>
        ) : batches.length === 0 ? (
          <EmptyState
            compact
            icon={IconCheck}
            title="Nothing is waiting in quarantine"
            description="Confirmed cache cleanups appear here with their recoverable files, size and date."
          />
        ) : (
          <>
            <div className="recovery-summary">
              <span>
                <strong>{plural(batches.length, "batch", "batches")}</strong> recoverable
              </span>
              <span>{formatBytes(batchTotal(batches))} in quarantine</span>
            </div>
            <p className="small muted">
              Nothing here is deleted automatically. The 7-day date is a reminder to review, not an expiry.
            </p>
            <ListToolbar
              sorts={BATCH_SORTS}
              sort={batchList.prefs.sort}
              dir={batchList.prefs.dir}
              onSort={(value) => batchList.setSort(value, "desc")}
              onToggleDir={batchList.toggleDir}
              filters={BATCH_FILTERS}
              filter={batchList.prefs.filter}
              onFilter={(filter) => { batchList.setFilter(filter); if (!busy) setPending(null); }}
              filterLabel="Filter batches"
              shown={shownBatches.length}
              total={batches.length}
              onReset={batchList.isDefault ? undefined : () => { batchList.reset(); if (!busy) setPending(null); }}
            />
            <BulkSelection label="Quarantine batches" {...batchSelection.controls} disabled={busy !== null}
              onToggleAll={() => { setPending(null); batchSelection.controls.onToggleAll(); }}>
              <Button size="sm" disabled={busy !== null || !batchSelection.selected.length}
                onClick={() => ask("restore", batchSelection.selected)}>Restore selected…</Button>
              <Button size="sm" variant="danger" disabled={busy !== null || !batchSelection.selected.length}
                onClick={() => ask("purge", batchSelection.selected)}>Delete selected permanently…</Button>
            </BulkSelection>
            <ul className="recovery-list">
              {shownBatches.map((batch) => (
                <li
                  className="recovery-row"
                  key={batch.runId}
                  onContextMenu={(event) => batchMenu.open(event, batch)}
                >
                  <span className="recovery-row__icon" aria-hidden="true">
                    <IconUndo size={16} />
                  </span>
                  <div className="recovery-row__main">
                    <span className="row recovery-row__title">
                      <RowCheckbox label={`batch ${batch.runId}`} checked={batchSelection.checked.has(batch.runId)}
                        disabled={busy !== null} onToggle={() => { setPending(null); batchSelection.toggle(batch); }} />
                      {batchSummary(batch)}
                    </span>
                    <span className="recovery-row__path" title={batch.dir}>
                      {batch.dir}
                    </span>
                    <span className="recovery-row__meta">
                      Created {formatDate(batch.createdAt)} · {batchReviewLabel(batch.expiresAt)}
                    </span>
                  </div>
                  <div className="recovery-row__actions">
                    <Button
                      size="sm"
                      aria-label={`Restore the batch from ${formatDate(batch.createdAt)}`}
                      onClick={() => ask("restore", [batch])}
                      disabled={busy !== null}
                    >
                      Restore…
                    </Button>
                    <Button
                      size="sm"
                      variant="danger"
                      aria-label={`Delete the batch from ${formatDate(batch.createdAt)} permanently`}
                      title="Permanently removes these files. This cannot be undone."
                      onClick={() => ask("purge", [batch])}
                      disabled={busy !== null}
                    >
                      Delete permanently…
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          </>
        )}
      </Panel>

      <Panel
        title="Cleanup log"
        subtitle="One line per run, kept on this PC. Per-file detail stays in the quarantine manifest."
        actions={
          <Button size="sm" icon={<IconRefresh size={14} />} onClick={() => void load()}>
            Refresh
          </Button>
        }
      >
        {loading ? (
          <div className="recovery-skeleton" aria-busy="true" aria-label="Loading cleanup log">
            {[0, 1, 2].map((index) => (
              <div className="recovery-skeleton__row" key={index}>
                <Skeleton width={130} height={11} />
                <Skeleton width="40%" height={10} />
                <Skeleton width={64} height={10} />
              </div>
            ))}
          </div>
        ) : log.length === 0 ? (
          <EmptyState
            compact
            title="No cleanup runs yet"
            description="Confirmed cleanups appear here with the bytes moved and the per-item outcome."
          />
        ) : (
          <>
            <ListToolbar
              query={logQuery}
              onQuery={setLogQuery}
              placeholder="Search the log"
              sorts={LOG_SORTS}
              sort={logList.prefs.sort}
              dir={logList.prefs.dir}
              onSort={(value) => logList.setSort(value, "desc")}
              onToggleDir={logList.toggleDir}
              filters={LOG_FILTERS}
              filter={logList.prefs.filter}
              onFilter={logList.setFilter}
              filterLabel="Filter log"
              shown={shownLog.length}
              total={log.length}
              onReset={logList.isDefault ? undefined : logList.reset}
            />
            <BulkSelection label="Cleanup log" {...logSelection.controls}>
              <CopySelection label="Copy selected summaries" values={logSelection.selected.map(logSummary)} />
            </BulkSelection>
            <ul className="recovery-log">
              {shownLog.map((entry) => (
                <li
                  className="recovery-log__row"
                  key={entry.id}
                  onContextMenu={(event) => logMenu.open(event, entry)}
                >
                <span className="row recovery-log__when">
                  <RowCheckbox label={`cleanup run at ${formatDateTime(entry.at)}`} checked={logSelection.checked.has(entry.id)}
                    onToggle={() => logSelection.toggle(entry)} />
                  {formatDateTime(entry.at)}
                </span>
                <span className="recovery-log__title">
                  {operationTitle(entry.title, "Cleanup")}
                </span>
                <span className="recovery-log__detail">{entry.detail}</span>
                <span className="recovery-log__bytes">{formatBytes(entry.bytes)}</span>
                <Badge tone={statusTone(entry.status)}>{entry.status}</Badge>
              </li>
            ))}
            </ul>
          </>
        )}
      </Panel>

      {batchMenu.menu && (
        <ContextMenu
          x={batchMenu.menu.x}
          y={batchMenu.menu.y}
          label="Quarantine batch"
          onClose={batchMenu.close}
          items={menuGroups(
            [
              {
                label: "Restore",
                disabled: busy !== null,
                onSelect: () => ask("restore", [batchMenu.menu!.target]),
              },
              {
                label: "Delete permanently",
                danger: true,
                disabled: busy !== null,
                onSelect: () => ask("purge", [batchMenu.menu!.target]),
              },
            ],
            pathEntries(batchMenu.menu.target.dir, "folder path"),
          )}
        />
      )}
      {logMenu.menu && (
        <ContextMenu
          x={logMenu.menu.x}
          y={logMenu.menu.y}
          label="Cleanup log entry"
          onClose={logMenu.close}
          items={[
            { label: "Copy details", onSelect: () => copyText(logMenu.menu!.target.detail) },
            {
              label: "Copy summary",
              onSelect: () => copyText(logSummary(logMenu.menu!.target)),
            },
          ]}
        />
      )}
    </div>
  );
}
