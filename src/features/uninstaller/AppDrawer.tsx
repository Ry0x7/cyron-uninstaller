import { useEffect, useRef, useState } from "react";
import { api, errorMessage } from "../../lib/api";
import { displayPath, formatBytes, formatCount, formatDate, formatDuration } from "../../lib/format";
import type {
  AppProcess,
  InstalledApp,
  LeftoverCleanReport,
  LeftoverScanReport,
  Measured,
  ParsedUninstallCommand,
  UninstallExecutionResult,
  UninstallPlan,
} from "../../lib/types";
import {
  Badge,
  Banner,
  Button,
  Drawer,
  KeyValue,
  Segmented,
} from "../../components/ui";
import {
  IconFolder,
  IconPlay,
  IconRefresh,
  IconShield,
  IconStop,
  IconTrash,
} from "../../components/Icons";
import { UninstallWizard, type UninstallMode } from "./UninstallWizard";
import {
  DRAWER_COPY,
  DRAWER_TABS,
  MODE_ACTION,
  primaryActionLabel,
  removalActionsForApp,
  wizardModeForApp,
} from "./uninstallCopy";

const HIVE_LABEL: Record<string, string> = {
  "machine-64": "HKLM · 64-bit view",
  "machine-32": "HKLM · 32-bit view",
  "user-64": "HKCU · 64-bit view",
  "user-32": "HKCU · 32-bit view",
};

type DrawerTab = "overview" | "processes" | "uninstall" | "leftovers";

export function AppDrawer({
  app,
  onClose,
  onUninstallSuccess,
}: {
  app: InstalledApp | null;
  onClose: () => void;
  onUninstallSuccess?: () => void;
}) {
  const [tab, setTab] = useState<DrawerTab>("overview");
  const [wizardOpen, setWizardOpen] = useState(false);
  const [wizardInitialMode, setWizardInitialMode] = useState<UninstallMode | undefined>(undefined);

  // Measurement state
  const [measurement, setMeasurement] = useState<{ appId: string; value: Measured } | null>(null);
  const measured = measurement && measurement.appId === app?.id ? measurement.value : null;
  const [measuring, setMeasuring] = useState(false);
  const [measureError, setMeasureError] = useState<string | null>(null);
  const [revealing, setRevealing] = useState(false);
  const [revealError, setRevealError] = useState<string | null>(null);

  // Process manager state
  const [processes, setProcesses] = useState<AppProcess[]>([]);
  const [loadingProcesses, setLoadingProcesses] = useState(false);
  const [processError, setProcessError] = useState<string | null>(null);
  const [terminating, setTerminating] = useState(false);
  const [terminateForce, setTerminateForce] = useState(false);

  // Uninstaller execution state
  const [parsedCmd, setParsedCmd] = useState<ParsedUninstallCommand | null>(null);
  const [uninstallPlan, setUninstallPlan] = useState<UninstallPlan | null>(null);
  const [uninstallConfirm, setUninstallConfirm] = useState(false);
  const [uninstalling, setUninstalling] = useState(false);
  const [uninstallResult, setUninstallResult] = useState<UninstallExecutionResult | null>(null);
  const [uninstallError, setUninstallError] = useState<string | null>(null);

  // Leftover scanner state
  const [leftoverReport, setLeftoverReport] = useState<LeftoverScanReport | null>(null);
  const [scanningLeftovers, setScanningLeftovers] = useState(false);
  const [leftoverError, setLeftoverError] = useState<string | null>(null);
  const [selectedCandidates, setSelectedCandidates] = useState<Set<string>>(new Set());
  const [cleanConfirm, setCleanConfirm] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [cleanReport, setCleanReport] = useState<LeftoverCleanReport | null>(null);

  const activeId = useRef<string | null>(null);
  activeId.current = app?.id ?? null;

  useEffect(() => {
    setTab("overview");
    setMeasurement(null);
    setMeasureError(null);
    setRevealError(null);
    setMeasuring(false);
    setRevealing(false);

    setProcesses([]);
    setLoadingProcesses(false);
    setProcessError(null);
    setTerminating(false);

    setParsedCmd(null);
    setUninstallPlan(null);
    setUninstallConfirm(false);
    setUninstalling(false);
    setUninstallResult(null);
    setUninstallError(null);

    setLeftoverReport(null);
    setScanningLeftovers(false);
    setLeftoverError(null);
    setSelectedCandidates(new Set());
    setCleanConfirm(false);
    setCleaning(false);
    setCleanReport(null);

    if (app?.id) {
      loadProcesses(app.id);

      if (!app.isProtected) {
        api.prepareUninstall(app.id, false)
          .then((plan) => {
            if (activeId.current === app.id) setUninstallPlan(plan);
          })
          .catch((err) => {
            if (activeId.current === app.id) {
              setUninstallError(errorMessage(err));
              if (app.uninstallString) {
                api.parseUninstallCommand(app.uninstallString)
                  .then((parsed) => {
                    if (activeId.current === app.id) setParsedCmd(parsed);
                  })
                  .catch(() => {});
              }
            }
          });
      }
    }
  }, [app?.id]);

  if (!app) return null;

  const location = app.installLocation;
  const subtitle =
    [app.version ? `Version ${app.version}` : null, app.publisher].filter(Boolean).join(" · ") ||
    "Installed application";

  const loadProcesses = async (appId?: string) => {
    const id = appId ?? app?.id;
    if (!id) return;
    setLoadingProcesses(true);
    setProcessError(null);
    try {
      const res = await api.discoverAppProcesses(id);
      if (activeId.current === id) setProcesses(res);
    } catch (err) {
      if (activeId.current === id) setProcessError(errorMessage(err));
    } finally {
      if (activeId.current === id) setLoadingProcesses(false);
    }
  };

  const terminateAllProcesses = async () => {
    if (processes.length === 0 || terminating) return;
    setTerminating(true);
    setProcessError(null);
    try {
      const pids = processes.map((p) => p.pid);
      const results = await api.terminateAppProcesses(app.id, pids, terminateForce);
      const failed = results.filter((r) => !r.success);
      if (failed.length > 0) {
        setProcessError(failed.map((f) => `${f.name}: ${f.error}`).join(" · "));
      }
      await loadProcesses();
    } catch (err) {
      setProcessError(errorMessage(err));
    } finally {
      setTerminating(false);
    }
  };

  const measure = async () => {
    if (!location || measuring) return;
    const id = app.id;
    setMeasuring(true);
    setMeasureError(null);
    try {
      const result = await api.measurePath(location);
      if (activeId.current === id) setMeasurement({ appId: id, value: result });
    } catch (error) {
      if (activeId.current === id) setMeasureError(errorMessage(error));
    } finally {
      if (activeId.current === id) setMeasuring(false);
    }
  };

  const reveal = async () => {
    if (!location || revealing) return;
    setRevealing(true);
    setRevealError(null);
    try {
      await api.revealPath(location);
    } catch (error) {
      if (activeId.current === app.id) setRevealError(errorMessage(error));
    } finally {
      if (activeId.current === app.id) setRevealing(false);
    }
  };

  const launchUninstall = async () => {
    if (!uninstallPlan || !uninstallConfirm || uninstalling) return;
    setUninstalling(true);
    setUninstallError(null);
    try {
      const res = await api.executeUninstall(app.id, uninstallPlan.planId);
      if (activeId.current === app.id) {
        setUninstallResult(res);
        if (res.status === "completed" && onUninstallSuccess) {
          onUninstallSuccess();
        }
      }
    } catch (err) {
      if (activeId.current === app.id) setUninstallError(errorMessage(err));
    } finally {
      if (activeId.current === app.id) setUninstalling(false);
    }
  };

  const startLeftoverScan = async () => {
    setScanningLeftovers(true);
    setLeftoverError(null);
    try {
      const report = await api.scanAppLeftovers(app.id);
      if (activeId.current === app.id) {
        setLeftoverReport(report);
        const defaults = new Set(
          report.candidates.filter((c) => c.selected && c.risk !== "protected").map((c) => c.id),
        );
        setSelectedCandidates(defaults);
      }
    } catch (err) {
      if (activeId.current === app.id) setLeftoverError(errorMessage(err));
    } finally {
      if (activeId.current === app.id) setScanningLeftovers(false);
    }
  };

  const toggleCandidate = (id: string) => {
    setSelectedCandidates((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const cleanSelectedLeftovers = async () => {
    if (!leftoverReport || selectedCandidates.size === 0 || !cleanConfirm || cleaning) return;
    setCleaning(true);
    setLeftoverError(null);
    try {
      const report = await api.cleanAppLeftovers(
        app.id,
        leftoverReport.planId,
        Array.from(selectedCandidates),
      );
      if (activeId.current === app.id) {
        setCleanReport(report);
        await startLeftoverScan();
      }
    } catch (err) {
      if (activeId.current === app.id) setLeftoverError(errorMessage(err));
    } finally {
      if (activeId.current === app.id) setCleaning(false);
    }
  };

  return (
    <Drawer
      open
      title={app.name}
      subtitle={subtitle}
      onClose={onClose}
      footer={
        <>
          <Button
            icon={<IconFolder size={15} />}
            loading={revealing}
            disabled={!location}
            onClick={reveal}
            title={location ? `Open ${location}` : "No install location recorded"}
          >
            {DRAWER_COPY.openFolder}
          </Button>
          <Button variant="ghost" onClick={onClose}>
            Close
          </Button>
        </>
      }
    >
      <div className="un-drawer-badges">
        <Badge tone={app.source === "store" ? "accent" : app.source === "steam" ? "accent" : app.source === "portable" ? "caution" : "neutral"}>
          {app.source === "store"
            ? "Microsoft Store"
            : app.source === "steam"
            ? "Steam"
            : app.source === "portable"
            ? "Portable app"
            : app.scope === "machine"
            ? DRAWER_COPY.allUsers
            : DRAWER_COPY.thisAccount}
        </Badge>
        <Badge tone="neutral">{app.architecture === "x64" ? "64-bit" : app.architecture === "x86" ? "32-bit" : "Neutral"}</Badge>
        {app.uninstallSupport === "missing" && <Badge tone="danger">{DRAWER_COPY.uninstallerMissing}</Badge>}
        {app.isProtected && <Badge tone="caution">{DRAWER_COPY.systemApp}</Badge>}
        {processes.length > 0 && <Badge tone="accent">{processes.length} running</Badge>}
      </div>

      <div className="un-drawer-nav">
        <Segmented
          ariaLabel="Application detail view"
          value={tab}
          onChange={(val) => setTab(val as DrawerTab)}
          options={[
            { value: "overview", label: DRAWER_TABS.overview },
            { value: "processes", label: DRAWER_TABS.processes, count: processes.length || undefined },
            { value: "uninstall", label: DRAWER_TABS.uninstall },
            { value: "leftovers", label: DRAWER_TABS.leftovers },
          ]}
        />
      </div>

      {app.isProtected && (
        <div className="un-protected">
          <IconShield size={16} />
          <div>
            <strong>Windows system app.</strong> Cyron will not remove this app or change its files.
          </div>
        </div>
      )}

      {/* Tab 1: Overview */}
      {tab === "overview" && (
        <>
          <div style={{ marginBottom: 14, display: "flex", flexWrap: "wrap", gap: 8 }}>
            {removalActionsForApp(app).map((action) => (
              <Button
                key={action.mode}
                id={`uninstall-action-${action.mode}`}
                variant={action.variant}
                icon={<IconTrash size={14} />}
                disabled={app.isProtected}
                onClick={() => {
                  setWizardInitialMode(wizardModeForApp(app, action.mode));
                  setWizardOpen(true);
                }}
                style={{ flex: 1, justifyContent: "center" }}
              >
                {action.label}
              </Button>
            ))}
          </div>

          <KeyValue
            items={[
              { label: "Publisher", value: app.publisher ?? "—" },
              { label: "Version", value: app.version ?? "—" },
              { label: "Installed", value: formatDate(app.installDate) },
              {
                label: DRAWER_COPY.reportedSize,
                value:
                  app.estimatedSize === null
                    ? "Not reported"
                    : formatBytes(app.estimatedSize),
              },
            ]}
          />

          <details>
            <summary>{DRAWER_COPY.technicalDetails}</summary>
            <KeyValue
              items={[
                {
                  label: DRAWER_COPY.installFolder,
                  value: location ? <span className="mono un-code">{location}</span> : "Not reported",
                },
                { label: "Registry view", value: HIVE_LABEL[app.hive] ?? app.hive },
                {
                  label: "Application source",
                  value:
                    app.source === "store"
                      ? "Microsoft Store / MSIX"
                      : app.source === "steam"
                      ? "Steam Game Library"
                      : app.source === "portable"
                      ? "Portable Heuristic"
                      : "Win32 Registry",
                },
                {
                  label: "Uninstall support",
                  value:
                    app.uninstallSupport === "standard"
                      ? "Standard uninstaller"
                      : app.uninstallSupport === "silent_only"
                      ? "Silent uninstaller only"
                      : app.uninstallSupport === "store_managed"
                      ? "Store-managed lifecycle"
                      : app.uninstallSupport === "manual_only"
                      ? "Manual removal only"
                      : "Missing uninstaller executable",
                },
                {
                  label: "Detection details",
                  value: app.detectionReason ?? "Windows Registry entry",
                },
              ]}
            />
          </details>

          <section className="un-section" aria-label="Measured install folder size">
            <div className="un-section__head">
              <span className="un-section__label">Actual space used</span>
              {measured && (
                <span className="un-elapsed">checked in {formatDuration(measured.elapsedMs)}</span>
              )}
            </div>

            {measured ? (
              <>
                <div className="un-measure">
                  <div>
                    <span className="un-measure__label">Total file size</span>
                    <span className="un-measure__value">{formatBytes(measured.size)}</span>
                  </div>
                  <div>
                    <span className="un-measure__label">Space on disk</span>
                    <span className="un-measure__value">{formatBytes(measured.allocated)}</span>
                  </div>
                  <div>
                    <span className="un-measure__label">Files</span>
                    <span className="un-measure__value">{formatCount(measured.fileCount)}</span>
                  </div>
                  <div>
                    <span className="un-measure__label">Folders</span>
                    <span className="un-measure__value">{formatCount(measured.dirCount)}</span>
                  </div>
                </div>
                {measured.errors.length > 0 && (
                  <p className="un-hint">
                    {measured.errors.length} location{measured.errors.length === 1 ? "" : "s"} could
                    not be read and may be missing from this total.
                  </p>
                )}
              </>
            ) : (
              <p className="un-hint">
                {measureError
                  ? "Cyron could not check this folder. The app may have been moved or deleted."
                  : "Check the real size of this app's folder. The installer's size above is only an estimate."}
              </p>
            )}

            {measureError && <p className="un-inline-error">{measureError}</p>}

            <div className="row">
              <Button
                size="sm"
                loading={measuring}
                disabled={!location}
                onClick={measure}
                title={location ? "Check the install folder size" : "No install folder recorded"}
              >
                {measured ? "Check again" : "Check folder size"}
              </Button>
            </div>
          </section>
        </>
      )}

      {/* Tab 2: Processes */}
      {tab === "processes" && (
        <section className="un-section" aria-label="Process manager">
          <div className="un-section__head">
            <span className="un-section__label">Running from this app</span>
            <Button
              size="sm"
              variant="ghost"
              icon={<IconRefresh size={13} />}
              loading={loadingProcesses}
              onClick={() => loadProcesses()}
            >
              Check again
            </Button>
          </div>

          <p className="un-hint">
            Close these before removing the app so its files are not locked. Windows system programs
            cannot be closed here.
          </p>

          {processError && <p className="un-inline-error">{processError}</p>}

          {processes.length === 0 ? (
            <Banner tone="info">Nothing from this app is running.</Banner>
          ) : (
            <div className="un-proc-list">
              {processes.map((proc) => (
                <div key={proc.pid} className="un-proc-item">
                  <div className="un-proc-info">
                    <strong>{proc.name}</strong>
                    {proc.title && <span className="un-proc-title">{proc.title}</span>}
                    <details>
                      <summary>File details</summary>
                      {proc.path && <span className="mono un-code">{proc.path}</span>}
                      <span className="un-hint">Process ID {proc.pid}</span>
                    </details>
                  </div>
                  <div>
                    {proc.isCritical ? (
                      <Badge tone="caution">{DRAWER_COPY.systemApp}</Badge>
                    ) : (
                      <Badge tone="accent">Running</Badge>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}

          {processes.length > 0 && (
            <div className="stack" style={{ gap: 8, marginTop: 8 }}>
              <label className="un-confirm-box">
                <input
                  type="checkbox"
                  checked={terminateForce}
                  onChange={(e) => setTerminateForce(e.target.checked)}
                />
                <span>Close without asking it to save first (only if closing normally fails)</span>
              </label>

              <Button
                variant="danger"
                size="sm"
                icon={<IconStop size={14} />}
                loading={terminating}
                onClick={terminateAllProcesses}
              >
                Close {processes.length} running program{processes.length === 1 ? "" : "s"}
              </Button>
            </div>
          )}
        </section>
      )}

      {/* Tab 3: Uninstall */}
      {tab === "uninstall" && (
        <section className="un-section" aria-label="Remove this app">
          <span className="un-section__label">Remove this app</span>

          {app.isProtected ? (
            <Banner tone="caution">
              This is a Windows system app. Cyron will not remove it.
            </Banner>
          ) : app.source === "store" ? (
            <Banner tone="info">
              <strong>This app came from the Microsoft Store.</strong>
              <p style={{ marginTop: 6 }}>
                Cyron asks Windows to remove it for this account. Windows can refuse if the app is
                in use, needed by another app, or managed by your organization. Cyron only confirms
                removal after Windows no longer lists the app.
              </p>
              <p style={{ marginTop: 6 }}>
                If Windows refuses, remove it in Settings → Apps → Installed apps.
              </p>
              <details style={{ marginTop: 8 }}>
                <summary>{DRAWER_COPY.technicalDetails}</summary>
                <code style={{ overflowWrap: "anywhere", display: "block", marginTop: 6 }}>
                  winget uninstall &quot;{app.name}&quot;
                </code>
              </details>
              <div style={{ marginTop: 10, display: "flex", gap: 8 }}>
                <Button
                  size="sm"
                  variant="primary"
                  icon={<IconTrash size={14} />}
                  disabled={app.isProtected}
                  onClick={() => {
                    setWizardInitialMode("store");
                    setWizardOpen(true);
                  }}
                >
                  {MODE_ACTION.store}
                </Button>
                <Button size="sm" onClick={() => setTab("leftovers")}>
                  Review leftover files
                </Button>
              </div>
            </Banner>
          ) : app.source === "portable" ? (
            <Banner tone="caution">
              <strong>This is a portable app.</strong>
              <p style={{ marginTop: 6 }}>
                Cyron found it in your personal Programs folder. Portable apps have no Windows
                uninstaller, so Cyron can only show what the app left behind and move it to
                quarantine.
              </p>
              <div style={{ marginTop: 10 }}>
                <Button size="sm" onClick={() => setTab("leftovers")}>
                  Review leftover files
                </Button>
              </div>
            </Banner>
          ) : app.uninstallSupport === "missing" ? (
            <Banner tone="danger">
              <strong>The app&apos;s uninstaller is missing.</strong>
              <p style={{ marginTop: 6 }}>
                Windows still lists this app, but the program that removes it is gone. Removing the
                listing does not delete any files. If you want the files gone, review them first.
              </p>
              <div style={{ marginTop: 10, display: "flex", gap: 8 }}>
                <Button
                  size="sm"
                  variant="danger"
                  onClick={() => {
                    setWizardInitialMode("clean_entry");
                    setWizardOpen(true);
                  }}
                >
                  {MODE_ACTION.clean_entry}
                </Button>
                <Button size="sm" onClick={() => setTab("leftovers")}>
                  Review leftover files
                </Button>
              </div>
            </Banner>
          ) : uninstallPlan ? (
            <>
              <p className="un-hint">
                Cyron checked that this app's own uninstaller is still where Windows says it is. It
                will open its own window and ask its own questions.
              </p>

              <details>
                <summary>{DRAWER_COPY.technicalDetails}</summary>
                <div className="stack" style={{ gap: 6, marginTop: 8 }}>
                  <div>
                    <span className="un-command__label">Executable</span>
                    <pre className="un-command" tabIndex={0}>
                      {displayPath(uninstallPlan.executable)}
                    </pre>
                  </div>
                  {uninstallPlan.arguments.length > 0 && (
                    <div>
                      <span className="un-command__label">Arguments</span>
                      <pre className="un-command" tabIndex={0}>
                        {uninstallPlan.arguments.join(" ")}
                      </pre>
                    </div>
                  )}
                  {uninstallPlan.isMsi && (
                    <Badge tone="accent">Windows Installer (MSI) package</Badge>
                  )}
                </div>
              </details>

              {uninstallResult && (
                <Banner
                  tone={
                    uninstallResult.status === "completed"
                      ? "safe"
                      : uninstallResult.restartRequired
                      ? "caution"
                      : "danger"
                  }
                >
                  <strong>{uninstallResult.message}</strong>
                  {uninstallResult.exitCode !== null && (
                    <details>
                      <summary>{DRAWER_COPY.technicalDetails}</summary>
                      <span className="un-hint">Result code: {uninstallResult.exitCode}</span>
                    </details>
                  )}
                  {uninstallResult.status === "completed" && (
                    <div style={{ marginTop: 8 }}>
                      <Button size="sm" onClick={() => setTab("leftovers")}>
                        Review leftover files now
                      </Button>
                    </div>
                  )}
                </Banner>
              )}

              {uninstallError && (
                <div>
                  <p className="un-inline-error">Cyron could not open the app&apos;s uninstaller.</p>
                  <details>
                    <summary>{DRAWER_COPY.technicalDetails}</summary>
                    <code style={{ overflowWrap: "anywhere", display: "block", marginTop: 6 }}>
                      {uninstallError}
                    </code>
                  </details>
                </div>
              )}

              <label className="un-confirm-box">
                <input
                  type="checkbox"
                  checked={uninstallConfirm}
                  onChange={(e) => setUninstallConfirm(e.target.checked)}
                />
                <span>
                  I understand this opens the app's own uninstaller. It may remove files and ask its
                  own questions.
                </span>
              </label>

              <div className="row">
                <Button
                  variant="primary"
                  icon={<IconPlay size={14} />}
                  loading={uninstalling}
                  disabled={!uninstallConfirm || uninstalling}
                  onClick={launchUninstall}
                >
                  {uninstalling ? "Opening the app's uninstaller…" : primaryActionLabel("standard", false, false)}
                </Button>
              </div>
            </>
          ) : (
            <Banner tone="caution">
              <p>
                Cyron could not find a working uninstaller for this app. You can review the files it
                left behind.
              </p>
              {(uninstallError || parsedCmd?.rejectionReason) && (
                <details>
                  <summary>{DRAWER_COPY.technicalDetails}</summary>
                  <code style={{ overflowWrap: "anywhere", display: "block", marginTop: 8 }}>
                    {uninstallError ?? parsedCmd?.rejectionReason}
                  </code>
                </details>
              )}
              {app.uninstallString && (
                <details>
                  <summary>{DRAWER_COPY.technicalDetails}</summary>
                  <code style={{ overflowWrap: "anywhere", display: "block", marginTop: 8 }}>
                    {app.uninstallString}
                  </code>
                </details>
              )}
            </Banner>
          )}
        </section>
      )}

      {/* Tab 4: Leftovers */}
      {tab === "leftovers" && (
        <section className="un-section" aria-label="Leftover files">
          <div className="un-section__head">
            <span className="un-section__label">Leftover files</span>
            <Button
              size="sm"
              icon={<IconRefresh size={13} />}
              loading={scanningLeftovers}
              disabled={app.isProtected}
              onClick={startLeftoverScan}
            >
              {leftoverReport ? "Check again" : "Find leftover files"}
            </Button>
          </div>

          <p className="un-hint">
            Cyron looks for folders and settings this app left behind. Chosen items move to
            quarantine, where you can restore them. Windows entries are backed up first.
          </p>

          {leftoverError && <p className="un-inline-error">{leftoverError}</p>}

          {cleanReport && (
            <Banner tone="safe">
              Moved {formatCount(cleanReport.quarantinedFiles)} files (
              {formatBytes(cleanReport.quarantinedBytes)}) to quarantine. Removed{" "}
              {formatCount(cleanReport.deletedRegistryKeys)} Windows entries, after saving a backup.
              {cleanReport.registryBackupPath && (
                <div style={{ marginTop: 4 }} className="mono un-code">
                  Backup file: {cleanReport.registryBackupPath}
                </div>
              )}
            </Banner>
          )}

          {leftoverReport && (
            <>
              {leftoverReport.candidates.length === 0 ? (
                <Banner tone="safe">No leftover files or Windows entries found.</Banner>
              ) : (
                <>
                  <div className="un-candidates-list">
                    {leftoverReport.candidates.map((cand) => (
                      <label key={cand.id} className="un-candidate-row">
                        <input
                          type="checkbox"
                          disabled={cand.risk === "protected"}
                          checked={selectedCandidates.has(cand.id)}
                          onChange={() => toggleCandidate(cand.id)}
                        />
                        <div className="un-candidate-body">
                          <div className="un-candidate-head">
                            <Badge tone={cand.kind === "directory" ? "neutral" : "accent"}>
                              {cand.kind === "directory" ? "Folder" : "Windows entry"}
                            </Badge>
                            <Badge tone={cand.confidence === "high" ? "safe" : "neutral"}>
                              {cand.confidence === "high" ? "High confidence" : "Check this item"}
                            </Badge>
                            {cand.size > 0 && <span className="mono">{formatBytes(cand.size)}</span>}
                          </div>
                          <span className="un-candidate-path">{cand.path}</span>
                          <span className="un-candidate-reason">{cand.reason}</span>
                        </div>
                      </label>
                    ))}
                  </div>

                  <div className="un-measure" style={{ marginTop: 6 }}>
                    <div>
                      <span className="un-measure__label">Selected items</span>
                      <span className="un-measure__value">
                        {selectedCandidates.size} of {leftoverReport.candidates.length}
                      </span>
                    </div>
                    <div>
                      <span className="un-measure__label">Windows entry backup</span>
                      <span className="un-measure__value">Saved before removal</span>
                    </div>
                  </div>

                  <label className="un-confirm-box">
                    <input
                      type="checkbox"
                      checked={cleanConfirm}
                      onChange={(e) => setCleanConfirm(e.target.checked)}
                    />
                    <span>
                      I understand these files move to quarantine, and Windows entries are backed up
                      before removal.
                    </span>
                  </label>

                  <div className="row">
                    <Button
                      variant="danger"
                      icon={<IconTrash size={14} />}
                      loading={cleaning}
                      disabled={selectedCandidates.size === 0 || !cleanConfirm || cleaning}
                      onClick={cleanSelectedLeftovers}
                    >
                      {cleaning
                        ? "Moving to quarantine…"
                        : `Move ${selectedCandidates.size} item${selectedCandidates.size === 1 ? "" : "s"} to quarantine`}
                    </Button>
                  </div>
                </>
              )}
            </>
          )}
        </section>
      )}

      {revealError && <p className="un-inline-error">{revealError}</p>}

      <UninstallWizard
        key={app.id}
        app={app}
        isOpen={wizardOpen}
        initialMode={wizardInitialMode}
        onClose={() => {
          setWizardOpen(false);
          setWizardInitialMode(undefined);
        }}
        onComplete={() => {
          setWizardOpen(false);
          setWizardInitialMode(undefined);
          onClose();
          onUninstallSuccess?.();
        }}
      />
    </Drawer>
  );
}
