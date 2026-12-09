import { useEffect, useRef, useState } from "react";
import { BulkSelection, RowCheckbox } from "../../components/BulkSelection";
import { api, errorMessage, invalidateInstalledApps } from "../../lib/api";
import { displayPath, formatBytes, formatCount } from "../../lib/format";
import { useBulkSelection } from "../../lib/listView";
import type {
  AppProcess,
  BrokenEntryPlan,
  InstalledApp,
  LeftoverCleanReport,
  LeftoverScanReport,
  StoreUninstallPlan,
  UninstallExecutionResult,
  UninstallPlan,
} from "../../lib/types";
import { Badge, Banner, Button, Drawer, KeyValue, Spinner, type BadgeTone } from "../../components/ui";
import {
  DRAWER_COPY,
  FORCED_FALLBACK_ACTION,
  MODE_DESCRIPTION,
  MODE_TITLE,
  NEXT_STEP,
  primaryActionLabel,
  processStepActionLabel,
  wizardModeForApp,
} from "./uninstallCopy";
import { QUARANTINE_RESTORE_HINT } from "../../lib/quarantineCopy";
import { getUninstallOutcome } from "./uninstallerFlow";
import {
  IconFile,
  IconFolder,
  IconRefresh,
  IconShield,
  IconStop,
  IconTrash,
} from "../../components/Icons";
import "./uninstallWizard.css";

export type WizardStep = "mode" | "processes" | "execute" | "leftovers" | "complete";
export type UninstallMode = "standard" | "store" | "forced" | "clean_entry";

interface UninstallWizardProps {
  app: InstalledApp | null;
  isOpen: boolean;
  initialMode?: UninstallMode;
  onClose: () => void;
  onComplete?: () => void;
}

export function UninstallWizard({
  app,
  isOpen,
  initialMode,
  onClose,
  onComplete,
}: UninstallWizardProps) {
  const [step, setStep] = useState<WizardStep>("mode");
  const [mode, setMode] = useState<UninstallMode>("standard");
  const [isQuiet, setIsQuiet] = useState(false);

  // Process manager state
  const [processes, setProcesses] = useState<AppProcess[]>([]);
  const processSelection = useBulkSelection(processes.filter((process) => !process.isCritical), (process) => `${process.pid}:${process.creationTime}`);
  const [loadingProcesses, setLoadingProcesses] = useState(false);
  const [processError, setProcessError] = useState<string | null>(null);
  const [terminating, setTerminating] = useState(false);
  const [terminateForce, setTerminateForce] = useState(false);

  // Execution state
  const [uninstalling, setUninstalling] = useState(false);
  const [uninstallResult, setUninstallResult] = useState<UninstallExecutionResult | null>(null);
  const [uninstallError, setUninstallError] = useState<string | null>(null);
  const [uninstallPlan, setUninstallPlan] = useState<UninstallPlan | null>(null);
  const [preparingUninstall, setPreparingUninstall] = useState(false);
  const [storePlan, setStorePlan] = useState<StoreUninstallPlan | null>(null);
  const [preparingStore, setPreparingStore] = useState(false);
  const [storeError, setStoreError] = useState<string | null>(null);
  const [storeRefresh, setStoreRefresh] = useState(0);
  const [elapsedSecs, setElapsedSecs] = useState(0);

  // Leftovers state
  const [leftoverReport, setLeftoverReport] = useState<LeftoverScanReport | null>(null);
  const [scanningLeftovers, setScanningLeftovers] = useState(false);
  const [leftoverError, setLeftoverError] = useState<string | null>(null);
  const [selectedCandidateIds, setSelectedCandidateIds] = useState<Set<string>>(new Set());
  const [cleaning, setCleaning] = useState(false);
  const [cleanReport, setCleanReport] = useState<LeftoverCleanReport | null>(null);
  const [cleanError, setCleanError] = useState<string | null>(null);
  const [brokenPlan, setBrokenPlan] = useState<BrokenEntryPlan | null>(null);
  const [preparingBrokenPlan, setPreparingBrokenPlan] = useState(false);
  const [restoringRegistry, setRestoringRegistry] = useState(false);
  const [registryRestoreResult, setRegistryRestoreResult] = useState<string | null>(null);
  const [registryConflict, setRegistryConflict] = useState(false);

  const activeAppId = useRef<string | null>(null);
  const planRequest = useRef(0);
  activeAppId.current = isOpen ? app?.id ?? null : null;

  useEffect(() => {
    planRequest.current += 1;
    setBrokenPlan(null);
  }, [isOpen, app?.id, mode]);

  useEffect(() => {
    setUninstallPlan(null);
    if (!isOpen || !app || mode !== "standard" || app.isProtected || app.source === "store") return;
    let active = true;
    setPreparingUninstall(true);
    setUninstallError(null);
    api.prepareUninstall(app.id, isQuiet).then((plan) => {
      if (active) setUninstallPlan(plan);
    }).catch((error) => {
      if (active) setUninstallError(errorMessage(error));
    }).finally(() => { if (active) setPreparingUninstall(false); });
    return () => { active = false; };
  }, [isOpen, app?.id, mode, isQuiet]);

  // A Store plan is single-use and expires; prepare a fresh one whenever the
  // review is opened. Package identity is re-verified again by the backend.
  useEffect(() => {
    setStorePlan(null);
    setStoreError(null);
    if (!isOpen || !app || mode !== "store" || app.isProtected || app.source !== "store") return;
    let active = true;
    setPreparingStore(true);
    api.prepareStoreUninstall(app.id).then((plan) => {
      if (active) setStorePlan(plan);
    }).catch((error) => {
      if (active) setStoreError(errorMessage(error));
    }).finally(() => { if (active) setPreparingStore(false); });
    return () => { active = false; };
  }, [isOpen, app?.id, mode, storeRefresh]);

  // Initialize state when app changes or opens
  useEffect(() => {
    if (!isOpen || !app) return;

    setStep("mode");
    setProcessError(null);
    setUninstallError(null);
    setLeftoverError(null);
    setCleanError(null);
    setUninstallResult(null);
    setLeftoverReport(null);
    setCleanReport(null);
    setBrokenPlan(null);
    setRegistryRestoreResult(null);
    setStorePlan(null);
    setStoreError(null);
    setSelectedCandidateIds(new Set());
    setElapsedSecs(0);

    // Initial default mode. A broken listing is always reviewed as a listing
    // removal, whichever button or menu opened this wizard.
    setMode(wizardModeForApp(app, initialMode));

    // Cache backend identity snapshot immediately
    api.snapshotAppIdentity(app.id).catch(() => {});

    // Discover processes immediately so count is available
    loadProcesses(app.id);
  }, [isOpen, app?.id, initialMode]);

  // Elapsed timer during uninstallation
  useEffect(() => {
    if (!uninstalling) return;
    const interval = setInterval(() => {
      setElapsedSecs((s) => s + 1);
    }, 1000);
    return () => clearInterval(interval);
  }, [uninstalling]);

  if (!isOpen || !app) return null;

  const loadProcesses = async (appId?: string) => {
    const id = appId ?? app.id;
    setLoadingProcesses(true);
    setProcessError(null);
    try {
      const procs = await api.discoverAppProcesses(id);
      if (activeAppId.current === id) {
        processSelection.clear();
        setProcesses(procs);
      }
    } catch (err) {
      if (activeAppId.current === id) {
        setProcessError(errorMessage(err));
      }
    } finally {
      if (activeAppId.current === id) {
        setLoadingProcesses(false);
      }
    }
  };

  const handleTerminateProcesses = async (force: boolean) => {
    if (!processSelection.selected.length || terminating) return;
    setTerminating(true);
    setProcessError(null);
    try {
      const pids = processSelection.selected.map((process) => process.pid);
      const results = await api.terminateAppProcesses(app.id, pids, force);
      const failed = results.filter((r) => !r.success);
      if (failed.length > 0) {
        setProcessError(failed.map((f) => `${f.name}: ${f.error}`).join(" · "));
      }
      await loadProcesses(app.id);
    } catch (err) {
      setProcessError(errorMessage(err));
    } finally {
      setTerminating(false);
    }
  };

  const handleExecuteStandard = async () => {
    if (!uninstallPlan || uninstallPlan.appId !== app.id || uninstalling) return;
    const plan = uninstallPlan;
    setUninstallPlan(null);
    setUninstalling(true);
    setUninstallError(null);
    setElapsedSecs(0);
    try {
      const result = await api.executeUninstall(app.id, plan.planId);
      setUninstallResult(result);
      // Invalidate inventory cache
      invalidateInstalledApps();
    } catch (err) {
      setUninstallError(errorMessage(err));
    } finally {
      setUninstalling(false);
    }
  };

  const handleExecuteStore = async () => {
    if (!storePlan || storePlan.appId !== app.id || uninstalling) return;
    const plan = storePlan;
    setStorePlan(null);
    setUninstalling(true);
    setUninstallError(null);
    setElapsedSecs(0);
    setStep("execute");
    try {
      const result = await api.executeStoreUninstall(plan.planId);
      const status: UninstallExecutionResult["status"] =
        result.status === "completed"
          ? "completed"
          : result.status === "remaining"
          ? "remaining"
          : result.status === "restart_required"
          ? "restart_required"
          : result.status === "cancelled"
          ? "cancelled"
          : "failed";
      setUninstallResult({
        appId: result.appId,
        exitCode: null,
        status,
        restartRequired: false,
        message: result.message,
        elapsedMs: result.elapsedMs,
      });
      invalidateInstalledApps();
    } catch (err) {
      setUninstallError(errorMessage(err));
    } finally {
      setUninstalling(false);
    }
  };

  const handleScanLeftovers = async () => {
    setScanningLeftovers(true);
    setLeftoverError(null);
    try {
      const report = await api.scanAppLeftovers(app.id);
      if (activeAppId.current === app.id) {
        // Store packages have no Cyron registry cleanup. Filesystem residue may
        // still be reviewed, but registry keys are never offered here.
        const candidates =
          app.source === "store"
            ? report.candidates.filter((candidate) => candidate.kind !== "registry_key")
            : report.candidates;
        const visibleReport = app.source === "store"
          ? {
              ...report,
              candidates,
              totalSize: candidates.reduce((sum, candidate) => sum + candidate.size, 0),
              totalFiles: candidates.reduce((sum, candidate) => sum + candidate.fileCount, 0),
              registryKeysCount: 0,
            }
          : report;
        setLeftoverReport(visibleReport);
        // Pre-select all safe candidates
        const safeIds = new Set(
          visibleReport.candidates.filter((c) => c.risk === "safe" && c.selected).map((c) => c.id),
        );
        setSelectedCandidateIds(safeIds);
        setStep("leftovers");
      }
    } catch (err) {
      if (activeAppId.current === app.id) {
        setLeftoverError(errorMessage(err));
      }
    } finally {
      if (activeAppId.current === app.id) {
        setScanningLeftovers(false);
      }
    }
  };

  const handleCleanLeftovers = async () => {
    if (!leftoverReport || selectedCandidateIds.size === 0 || cleaning) return;
    setCleaning(true);
    setCleanError(null);
    try {
      const report = await api.cleanAppLeftovers(
        app.id,
        leftoverReport.planId,
        Array.from(selectedCandidateIds),
      );
      setCleanReport(report);
      invalidateInstalledApps();
      setStep("complete");
    } catch (err) {
      setCleanError(errorMessage(err));
    } finally {
      setCleaning(false);
    }
  };

  const handlePrepareCleanEntry = async () => {
    const request = ++planRequest.current;
    setBrokenPlan(null);
    setPreparingBrokenPlan(true);
    setCleanError(null);
    try {
      const plan = mode === "forced"
        ? await api.prepareForcedRemovalCleanup(app.id)
        : await api.prepareBrokenInventoryCleanup(app.id);
      if (request === planRequest.current && activeAppId.current === app.id) setBrokenPlan(plan);
    } catch (err) {
      setCleanError(errorMessage(err));
    } finally {
      setPreparingBrokenPlan(false);
    }
  };

  const handleExecuteCleanEntry = async () => {
    if (!brokenPlan || brokenPlan.appId !== app.id) return;
    const plan = brokenPlan;
    setBrokenPlan(null);
    setCleaning(true);
    setCleanError(null);
    try {
      const report = mode === "forced"
        ? await api.executeForcedRemovalCleanup(plan.planId, plan.registryKeyPath)
        : await api.executeBrokenInventoryCleanup(plan.planId, plan.registryKeyPath);
      setCleanReport(report);
      invalidateInstalledApps();
      setStep("complete");
    } catch (err) {
      setCleanError(errorMessage(err));
    } finally {
      setCleaning(false);
    }
  };

  const toggleCandidate = (id: string) => {
    setSelectedCandidateIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectAllCandidates = () => {
    if (!leftoverReport) return;
    setSelectedCandidateIds(new Set(leftoverReport.candidates.map((c) => c.id)));
  };

  const selectSafeCandidatesOnly = () => {
    if (!leftoverReport) return;
    setSelectedCandidateIds(
      new Set(leftoverReport.candidates.filter((c) => c.risk === "safe").map((c) => c.id)),
    );
  };

  const clearSelection = () => {
    setSelectedCandidateIds(new Set());
  };

  // Group candidates for structured display
  const groupedCandidates = {
    dirs: (leftoverReport?.candidates ?? []).filter((c) => c.kind === "directory"),
    files: (leftoverReport?.candidates ?? []).filter((c) => c.kind === "file"),
    registry: (leftoverReport?.candidates ?? []).filter((c) => c.kind === "registry_key"),
  };

  const getRiskTone = (risk: string): BadgeTone => {
    if (risk === "safe") return "safe";
    if (risk === "caution") return "caution";
    if (risk === "protected") return "danger";
    return "neutral";
  };

  const handleRestoreRegistry = async (overwrite = false) => {
    if (!cleanReport?.runId || restoringRegistry) return;
    setRestoringRegistry(true);
    setRegistryRestoreResult(null);
    try {
      const rep = await api.restoreRegistryBackup(cleanReport.runId, overwrite);
      setRegistryRestoreResult(
        `Restored ${rep.keysRestored} Windows entr${rep.keysRestored === 1 ? "y" : "ies"} and ${rep.valuesRestored} value${rep.valuesRestored === 1 ? "" : "s"} from the backup.`
      );
      setRegistryConflict(false);
    } catch (err) {
      const msg = errorMessage(err);
      setRegistryRestoreResult(`Could not restore the Windows entry: ${msg}`);
      if (msg.toLowerCase().includes("conflict") || msg.toLowerCase().includes("already exists")) {
        setRegistryConflict(true);
      }
    } finally {
      setRestoringRegistry(false);
    }
  };

  const selectedCandidatesList = (leftoverReport?.candidates ?? []).filter((c) =>
    selectedCandidateIds.has(c.id),
  );
  const selectedBytes = selectedCandidatesList.reduce((sum, c) => sum + c.size, 0);

  return (
    <Drawer
      open={isOpen}
      title={`Remove ${app.name}`}
      subtitle={
        [app.version ? `v${app.version}` : null, app.publisher].filter(Boolean).join(" · ") ||
        "Remove this app in a few steps"
      }
      onClose={() => { if (!uninstalling && !cleaning && !terminating) onClose(); }}
    >
      {/* Wizard Steps Header */}
      <div className="un-wizard-steps" aria-label="Uninstallation steps">
        <div
          className={`un-wizard-step ${
            step === "mode" ? "un-wizard-step--active" : "un-wizard-step--done"
          }`}
        >
          <span className="un-wizard-step-badge">1</span>
          <span>Method</span>
        </div>
        <div className="un-wizard-step-divider" />
        <div
          className={`un-wizard-step ${
            step === "processes"
              ? "un-wizard-step--active"
              : step === "execute" || step === "leftovers" || step === "complete"
              ? "un-wizard-step--done"
              : ""
          }`}
        >
          <span className="un-wizard-step-badge">2</span>
          <span>Running</span>
        </div>
        <div className="un-wizard-step-divider" />
        <div
          className={`un-wizard-step ${
            step === "execute"
              ? "un-wizard-step--active"
              : step === "leftovers" || step === "complete"
              ? "un-wizard-step--done"
              : ""
          }`}
        >
          <span className="un-wizard-step-badge">3</span>
          <span>{mode === "forced" ? "Scan" : "Remove"}</span>
        </div>
        <div className="un-wizard-step-divider" />
        <div
          className={`un-wizard-step ${
            step === "leftovers"
              ? "un-wizard-step--active"
              : step === "complete"
              ? "un-wizard-step--done"
              : ""
          }`}
        >
          <span className="un-wizard-step-badge">4</span>
          <span>Leftovers</span>
        </div>
        <div className="un-wizard-step-divider" />
        <div className={`un-wizard-step ${step === "complete" ? "un-wizard-step--active" : ""}`}>
          <span className="un-wizard-step-badge">5</span>
          <span>Done</span>
        </div>
      </div>

      {/* STEP 1: Verification & Removal Mode */}
      {step === "mode" && (
        <div className="stack" style={{ gap: 16 }}>
          <KeyValue
            items={[
              { label: "Application", value: app.name },
              { label: "Publisher", value: app.publisher ?? "Unknown" },
              {
                label: "Installed for",
                value: `${app.architecture === "x64" ? "64-bit" : app.architecture === "x86" ? "32-bit" : "Neutral"} · ${
                  app.scope === "machine" ? DRAWER_COPY.allUsers : DRAWER_COPY.thisAccount
                }`,
              },
            ]}
          />

          <details>
            <summary>{DRAWER_COPY.technicalDetails}</summary>
            <KeyValue
              items={[
                {
                  label: DRAWER_COPY.installFolder,
                  value: app.installLocation ?? "Not recorded",
                },
              ]}
            />
          </details>

          {app.isProtected && (
            <Banner tone="caution">
              <strong>Windows system component.</strong> Cyron marks this entry protected to
              prevent accidental damage to the operating system. Standard uninstallation is
              disabled.
            </Banner>
          )}

          <div style={{ marginTop: 8 }}>
            <h4 style={{ fontSize: 13, marginBottom: 8, color: "var(--text-strong)" }}>
              How should Cyron remove it?
            </h4>

            {/* Store Mode Card */}
            {app.source === "store" && (
              <div className={`un-mode-card ${mode === "store" ? "un-mode-card--selected" : ""}`}>
                <div className="un-mode-card-content">
                  <div className="un-mode-card-title">
                    <span>{MODE_TITLE.store}</span>
                    <Badge tone="accent">This account</Badge>
                  </div>
                  <div className="un-mode-card-desc">{MODE_DESCRIPTION.store}</div>
                  <div className="un-mode-card-desc" style={{ marginTop: 6 }}>
                    If Windows refuses, remove it in Settings → Apps → Installed apps. Cyron can
                    still review leftover files afterward.
                  </div>
                  <details style={{ marginTop: 8 }}>
                    <summary>{DRAWER_COPY.technicalDetails}</summary>
                    <code style={{ overflowWrap: "anywhere", display: "block", marginTop: 6 }}>
                      winget uninstall &quot;{app.name}&quot;
                    </code>
                  </details>
                </div>
              </div>
            )}

            {/* Standard Mode Card */}
            {app.source !== "store" && app.uninstallSupport !== "missing" && !app.isProtected && (
              <label
                className={`un-mode-card ${mode === "standard" ? "un-mode-card--selected" : ""}`}
                onClick={() => setMode("standard")}
              >
                <input
                  type="radio"
                  name="un-mode"
                  checked={mode === "standard"}
                  onChange={() => setMode("standard")}
                />
                <div className="un-mode-card-content">
                  <div className="un-mode-card-title">
                    <span>{MODE_TITLE.standard}</span>
                    <Badge tone="safe">Recommended</Badge>
                  </div>
                  <div className="un-mode-card-desc">{MODE_DESCRIPTION.standard}</div>
                  {mode === "standard" && app.quietUninstallString && (
                    <div style={{ marginTop: 8 }}>
                      <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
                        <input
                          type="checkbox"
                          checked={isQuiet}
                          onChange={(e) => setIsQuiet(e.target.checked)}
                        />
                        <span>Run it silently (no app prompts)</span>
                      </label>
                    </div>
                  )}
                </div>
              </label>
            )}

            {/* Clean Entry Only Card. Broken listings have no uninstaller, so
                this is the ordinary path and it comes before the advanced one. */}
            {app.source !== "store" && app.uninstallSupport === "missing" && !app.isProtected && (
              <label
                className={`un-mode-card ${mode === "clean_entry" ? "un-mode-card--selected" : ""}`}
                onClick={() => {
                  setMode("clean_entry");
                  setBrokenPlan(null);
                }}
              >
                <input
                  type="radio"
                  name="un-mode"
                  checked={mode === "clean_entry"}
                  onChange={() => {
                    setMode("clean_entry");
                    setBrokenPlan(null);
                  }}
                />
                <div className="un-mode-card-content">
                  <div className="un-mode-card-title">
                    <span>{MODE_TITLE.clean_entry}</span>
                    <span className="row" style={{ gap: 6 }}>
                      <Badge tone="safe">Recommended</Badge>
                      <Badge tone="neutral">No files</Badge>
                    </span>
                  </div>
                  <div className="un-mode-card-desc">{MODE_DESCRIPTION.clean_entry}</div>
                </div>
              </label>
            )}

            {/* Advanced removal card */}
            {app.source !== "store" && !app.isProtected && (
            <label
              className={`un-mode-card ${mode === "forced" ? "un-mode-card--selected" : ""}`}
              onClick={() => setMode("forced")}
            >
              <input
                type="radio"
                name="un-mode"
                checked={mode === "forced"}
                onChange={() => setMode("forced")}
              />
              <div className="un-mode-card-content">
                <div className="un-mode-card-title">
                  <span>{MODE_TITLE.forced}</span>
                  <Badge tone={app.uninstallSupport === "missing" ? "caution" : "neutral"}>
                    {app.uninstallSupport === "missing" ? "Also removes files" : "Advanced"}
                  </Badge>
                </div>
                <div className="un-mode-card-desc">{MODE_DESCRIPTION.forced}</div>
              </div>
            </label>
            )}

            {mode === "clean_entry" && brokenPlan && (
              <div style={{ marginTop: 12, padding: 12, background: "var(--surface-2)", borderRadius: 6, border: "1px solid var(--line)" }}>
                <div style={{ fontWeight: 600, fontSize: 13, marginBottom: 4 }}>
                  Ready to remove the broken listing
                </div>
                <p style={{ fontSize: 11.5, color: "var(--text-muted)", marginBottom: 6 }}>
                  Only the dead entry in Windows&apos; list of installed apps will be removed. No
                  files are touched. Cyron saves a backup first, which you can restore from History
                  &amp; Recovery.
                </p>
                <details>
                  <summary>{DRAWER_COPY.technicalDetails}</summary>
                  <code style={{ fontSize: 11, wordBreak: "break-all", display: "block", marginTop: 6 }}>
                    {brokenPlan.registryKeyPath}
                  </code>
                </details>
              </div>
            )}

            {cleanError && (
              <div style={{ marginTop: 8 }}>
                <Banner tone="danger">
                  {cleanError}
                </Banner>
              </div>
            )}
          </div>

          {mode === "standard" && (
            <div className="stack">
              {preparingUninstall ? <p>Preparing the app's uninstaller…</p> : uninstallPlan && (
                <details>
                  <summary>{DRAWER_COPY.technicalDetails}</summary>
                  <div className="stack" style={{ marginTop: 8 }}>
                    <strong>Command Windows will run</strong>
                    <code style={{ overflowWrap: "anywhere" }}>
                      {displayPath(uninstallPlan.executable)}
                      {uninstallPlan.arguments.length > 0 ? ` ${uninstallPlan.arguments.join(" ")}` : ""}
                    </code>
                    <p className="small muted">The app controls its own removal prompts. Cyron checks what remains afterward.</p>
                  </div>
                </details>
              )}
              {uninstallError && <Banner tone="danger">{uninstallError}</Banner>}
            </div>
          )}

          {mode === "store" && (
            <div className="stack">
              {preparingStore ? (
                <p>Preparing the Windows package removal for review…</p>
              ) : storePlan ? (
                <>
                  <strong>Exact package to remove for this Windows account</strong>
                  <code style={{ overflowWrap: "anywhere" }}>{storePlan.packageFullName}</code>
                  <p className="small muted">
                    Family: <span className="mono">{storePlan.packageFamilyName}</span>
                    {storePlan.publisher ? ` · Publisher: ${storePlan.publisher}` : ""}
                  </p>
                  <p className="small muted">
                    Windows performs the removal. This approval is valid for a few minutes and works once.
                  </p>
                </>
              ) : null}
              {storeError && <Banner tone="danger">{storeError}</Banner>}
            </div>
          )}

          <p className="small muted" style={{ marginTop: 12 }}>{NEXT_STEP[mode]}</p>

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 12 }}>
            <Button variant="ghost" onClick={onClose}>
              Cancel
            </Button>
            {mode === "store" ? (
              <Button
                variant="primary"
                loading={uninstalling}
                disabled={app.isProtected || preparingStore || !storePlan || !storePlan.appId || storePlan.appId !== app.id}
                onClick={() => {
                  if (processes.length === 0 && !processError) void handleExecuteStore();
                  else setStep("processes");
                }}
              >
                {primaryActionLabel("store", processes.length > 0, Boolean(processError))}
              </Button>
            ) : mode === "clean_entry" ? (
              brokenPlan ? (
                <Button
                  variant="danger"
                  loading={cleaning}
                  onClick={handleExecuteCleanEntry}
                >
                  Remove the listing now
                </Button>
              ) : (
                <Button
                  variant="primary"
                  loading={preparingBrokenPlan}
                  onClick={handlePrepareCleanEntry}
                >
                  {primaryActionLabel("clean_entry", false, false)}
                </Button>
              )
            ) : (
              <Button
                variant="primary"
                disabled={app.isProtected || loadingProcesses || (mode === "standard" && !uninstallPlan)}
                onClick={() => {
                  if (mode === "standard" && processes.length === 0 && !processError) {
                    setStep("execute");
                    void handleExecuteStandard();
                  } else setStep("processes");
                }}
              >
                {primaryActionLabel(mode, processes.length > 0, Boolean(processError))}
              </Button>
            )}
          </div>
        </div>
      )}

      {/* STEP 2: Running Processes */}
      {step === "processes" && (
        <div className="stack" style={{ gap: 16 }}>
          <div>
            <h4 style={{ fontSize: 13, marginBottom: 4, color: "var(--text-strong)" }}>
              Running programs
            </h4>
            <p style={{ fontSize: 12, color: "var(--text-muted)" }}>
              Close these before removal so their files are not locked. Windows system programs
              cannot be closed here.
            </p>
          </div>

          {loadingProcesses ? (
            <div style={{ padding: 24, textAlign: "center", color: "var(--text-muted)" }}>
              <Spinner size={20} />
              <p style={{ marginTop: 8, fontSize: 12 }}>Checking what is running…</p>
            </div>
          ) : processes.length === 0 ? (
            <Banner tone="safe">
              <span>Nothing from this app is running. You can continue.</span>
            </Banner>
          ) : (
            <div className="stack" style={{ gap: 8 }}>
              <Banner tone="caution">
                <strong>{processes.length} running program{processes.length === 1 ? "" : "s"} found.</strong>{" "}
                Close them so their files are not locked during removal.
              </Banner>
              <BulkSelection label="Application processes" {...processSelection.controls} disabled={terminating} />
              <div
                style={{
                  maxHeight: 220,
                  overflowY: "auto",
                  border: "1px solid var(--line)",
                  borderRadius: 6,
                }}
              >
                {processes.map((proc) => (
                  <div
                    key={proc.pid}
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      padding: "8px 12px",
                      borderBottom: "1px solid var(--line)",
                      fontSize: 12,
                    }}
                  >
                    <div className="row">
                      {!proc.isCritical && <RowCheckbox label={`${proc.name} (${proc.pid})`}
                        checked={processSelection.checked.has(`${proc.pid}:${proc.creationTime}`)}
                        onToggle={() => processSelection.toggle(proc)} disabled={terminating} />}
                      <strong>{proc.name}</strong>
                      {proc.title && (
                        <span style={{ color: "var(--text-muted)", marginLeft: 6 }}>
                          · {proc.title}
                        </span>
                      )}
                    </div>
                    {proc.isCritical && <Badge tone="danger">Windows system program</Badge>}
                  </div>
                ))}
              </div>

              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginTop: 8 }}>
                <label style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
                  <input
                    type="checkbox"
                    checked={terminateForce}
                    onChange={(e) => setTerminateForce(e.target.checked)}
                  />
                  <span>Close without asking it to save first (only if closing normally fails)</span>
                </label>
                <div style={{ display: "flex", gap: 8 }}>
                  <Button
                    variant="ghost"
                    icon={<IconRefresh size={14} />}
                    onClick={() => loadProcesses(app.id)}
                    disabled={terminating}
                  >
                    Check again
                  </Button>
                  <Button
                    variant="danger"
                    icon={<IconStop size={14} />}
                    loading={terminating}
                    disabled={!processSelection.selected.length}
                    onClick={() => handleTerminateProcesses(terminateForce)}
                  >
                    Close selected programs
                  </Button>
                </div>
              </div>
            </div>
          )}

          {processError && <Banner tone="danger">{processError}</Banner>}
          {leftoverError && <Banner tone="danger">{leftoverError}</Banner>}

          <div style={{ display: "flex", justifyContent: "space-between", flexWrap: "wrap", gap: 8, marginTop: 12 }}>
            <Button variant="ghost" onClick={() => setStep("mode")}>
              ← Back
            </Button>
            <Button
              variant="primary"
              loading={scanningLeftovers || uninstalling}
              disabled={
                (mode === "standard" && !uninstallPlan) ||
                (mode === "store" && !storePlan)
              }
              onClick={() => {
                if (mode === "standard") {
                  setStep("execute");
                  void handleExecuteStandard();
                } else if (mode === "store") {
                  void handleExecuteStore();
                } else {
                  // Forced removal moves directly to leftover scanning
                  void handleScanLeftovers();
                }
              }}
            >
              {processStepActionLabel(mode)}
            </Button>
          </div>
        </div>
      )}

      {/* STEP 3: Execute Uninstaller */}
      {step === "execute" && (
        <div className="stack" style={{ gap: 16 }}>
          <div>
            <h4 style={{ fontSize: 13, marginBottom: 4, color: "var(--text-strong)" }}>
              {mode === "store" ? "Removing with Windows" : "Opening the app's uninstaller"}
            </h4>
            <p style={{ fontSize: 12, color: "var(--text-muted)" }}>
              {mode === "store"
                ? "Windows is removing the app for this account. Cyron checks that it is gone afterward. Windows can still refuse the request."
                : "Cyron is watching the app's own uninstaller, then checking whether the app is gone. The app may open its own windows and ask its own questions."}
            </p>
          </div>

          {uninstalling ? (
            <div
              style={{
                padding: 32,
                textAlign: "center",
                background: "var(--surface)",
                borderRadius: 8,
                border: "1px solid var(--line)",
              }}
            >
              <Spinner size={24} />
              <p style={{ marginTop: 12, fontWeight: 600, color: "var(--text-strong)" }}>
                {mode === "store" ? "Windows is removing the app…" : "The app's uninstaller is running…"}
              </p>
              <p style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 4 }}>
                Elapsed time: {elapsedSecs}s
              </p>
              <p style={{ fontSize: 11, color: "var(--text-muted)", marginTop: 8 }}>
                {mode === "store"
                  ? "Cyron confirms success only after Windows no longer lists the app."
                  : "Please answer any prompts in the app's own uninstaller window."}
              </p>
            </div>
          ) : uninstallResult ? (
            <div className="stack" style={{ gap: 12 }}>
              <Banner tone={getUninstallOutcome(uninstallResult.status).tone}>
                <div>
                  <strong>{getUninstallOutcome(uninstallResult.status).title}: {uninstallResult.message}</strong>
                  <div style={{ fontSize: 11, color: "var(--text-muted)", marginTop: 2 }}>
                    Exit code: {uninstallResult.exitCode ?? "N/A"} · Duration:{" "}
                    {(uninstallResult.elapsedMs / 1000).toFixed(1)}s
                  </div>
                </div>
              </Banner>
              {uninstallResult.restartRequired && (
                <Banner tone="caution">
                  A Windows restart is required by this uninstaller to finalize removal of locked
                  in-use files.
                </Banner>
              )}
              {uninstallResult.status === "cancelled" && (
                <Banner tone="caution">The uninstaller was cancelled. The application may still be installed.</Banner>
              )}
              {uninstallResult.status === "remaining" && (
                <Banner tone="caution">The uninstaller exited, but the application is still registered. Cyron has not marked it as removed.</Banner>
              )}
              {uninstallResult.status !== "completed" && uninstallResult.status !== "restart_required" && (
                mode === "store" ? (
                  <Button
                    variant="primary"
                    onClick={() => {
                      setMode("store");
                      setStoreRefresh((value) => value + 1);
                      setStep("mode");
                    }}
                  >
                    Review Store removal again →
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    onClick={() => {
                      setMode("forced");
                      handleScanLeftovers();
                    }}
                  >
                    {FORCED_FALLBACK_ACTION}
                  </Button>
                )
              )}
            </div>
          ) : null}

          {uninstallError && (
            <div className="stack" style={{ gap: 8 }}>
              <Banner tone="danger">
                <strong>Could not start the app&apos;s uninstaller:</strong> {uninstallError}
              </Banner>
              <p style={{ fontSize: 12, color: "var(--text-muted)" }}>
                {mode === "store"
                  ? "Windows did not start the package removal. This is not proof the app was removed; refresh and review again, or use Settings → Apps → Installed apps."
                  : "The app's uninstaller may be corrupted or missing. You can remove its files and settings instead; Cyron shows them for review before anything moves."}
              </p>
              {mode === "store" ? (
                <Button
                  variant="primary"
                  onClick={() => {
                    setStoreRefresh((value) => value + 1);
                    setStep("mode");
                  }}
                >
                  Back to Store review →
                </Button>
              ) : (
                <Button
                  variant="primary"
                  onClick={() => {
                    setMode("forced");
                    handleScanLeftovers();
                  }}
                >
                  {FORCED_FALLBACK_ACTION}
                </Button>
              )}
            </div>
          )}

          {leftoverError && <Banner tone="danger">Leftover scan failed: {leftoverError}</Banner>}

          {uninstallResult?.status === "completed" && (
            <div style={{ display: "flex", justifyContent: "flex-end", marginTop: 12 }}>
              <Button
                variant="primary"
                loading={scanningLeftovers}
                onClick={handleScanLeftovers}
              >
                Review leftover files →
              </Button>
            </div>
          )}
        </div>
      )}

      {/* STEP 4: Residual & Leftover Review */}
      {step === "leftovers" && (
        <div className="stack" style={{ gap: 16 }}>
          <div>
            <h4 style={{ fontSize: 13, marginBottom: 4, color: "var(--text-strong)" }}>
              Review leftovers
            </h4>
            <p style={{ fontSize: 12, color: "var(--text-muted)" }}>
              {mode === "store"
                ? "Review residual files, folders, and shortcuts left outside the Windows package repository. Files will be moved to quarantine; Windows-managed package files and registry keys are not offered."
                : "Review residual files, folders, shortcuts, and registry entries. Files will be moved to quarantine and registry entries backed up to .reg before removal."}
            </p>
          </div>

          {scanningLeftovers ? (
            <div style={{ padding: 32, textAlign: "center", color: "var(--text-muted)" }}>
              <Spinner size={24} />
              <p style={{ marginTop: 12, fontSize: 12 }}>
                Scanning filesystem, shortcuts, and registry for leftovers...
              </p>
            </div>
          ) : leftoverReport ? (
            leftoverReport.candidates.length === 0 ? (
              <div className="stack" style={{ gap: 12 }}>
                <Banner tone="info">
                  <span>
                    No leftover candidates were found. This scan does not confirm whether the
                    application itself is still installed.
                  </span>
                </Banner>
                {mode === "forced" && (
                  <Banner tone="accent">
                    <span>
                      No leftover files were found. You can still remove the broken listing.
                    </span>
                  </Banner>
                )}
              </div>
            ) : (
              <div className="stack" style={{ gap: 12 }}>
                {/* Selection Toolbar */}
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    flexWrap: "wrap",
                    gap: 8,
                    padding: "8px 12px",
                    background: "var(--surface-2)",
                    borderRadius: 6,
                    fontSize: 12,
                  }}
                >
                  <span style={{ color: "var(--text-muted)", minWidth: 0, overflowWrap: "anywhere" }}>
                    {selectedCandidateIds.size} of {leftoverReport.candidates.length} items selected ·{" "}
                    <strong>{formatBytes(selectedBytes)}</strong> to quarantine
                  </span>
                  <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                    <button
                      type="button"
                      className="btn btn--sm btn--ghost"
                      onClick={selectSafeCandidatesOnly}
                    >
                      Safe Only
                    </button>
                    <button
                      type="button"
                      className="btn btn--sm btn--ghost"
                      onClick={selectAllCandidates}
                    >
                      All
                    </button>
                    <button
                      type="button"
                      className="btn btn--sm btn--ghost"
                      onClick={clearSelection}
                    >
                      None
                    </button>
                  </div>
                </div>

                {/* Candidate Groups */}
                <div style={{ maxHeight: 300, overflowY: "auto" }}>
                  {/* Folders */}
                  {groupedCandidates.dirs.length > 0 && (
                    <div className="un-leftover-group">
                      <div className="un-leftover-group-head">
                        <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          <IconFolder size={14} />
                          Installation & Data Folders ({groupedCandidates.dirs.length})
                        </span>
                      </div>
                      {groupedCandidates.dirs.map((cand) => (
                        <label key={cand.id} className="un-leftover-item">
                          <input
                            type="checkbox"
                            checked={selectedCandidateIds.has(cand.id)}
                            onChange={() => toggleCandidate(cand.id)}
                          />
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <div className="un-leftover-item-path">{cand.path}</div>
                            <div className="un-leftover-item-reason">
                              {cand.reason} · {formatBytes(cand.size)} ({formatCount(cand.fileCount)}{" "}
                              files)
                            </div>
                          </div>
                          <Badge tone={getRiskTone(cand.risk)}>
                            {cand.risk}
                          </Badge>
                        </label>
                      ))}
                    </div>
                  )}

                  {/* Shortcuts */}
                  {groupedCandidates.files.length > 0 && (
                    <div className="un-leftover-group">
                      <div className="un-leftover-group-head">
                        <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          <IconFile size={14} />
                          Application Shortcuts ({groupedCandidates.files.length})
                        </span>
                      </div>
                      {groupedCandidates.files.map((cand) => (
                        <label key={cand.id} className="un-leftover-item">
                          <input
                            type="checkbox"
                            checked={selectedCandidateIds.has(cand.id)}
                            onChange={() => toggleCandidate(cand.id)}
                          />
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <div className="un-leftover-item-path">{cand.path}</div>
                            <div className="un-leftover-item-reason">{cand.reason}</div>
                          </div>
                          <Badge tone={getRiskTone(cand.risk)}>{cand.risk}</Badge>
                        </label>
                      ))}
                    </div>
                  )}

                  {/* Registry Keys */}
                  {groupedCandidates.registry.length > 0 && (
                    <div className="un-leftover-group">
                      <div className="un-leftover-group-head">
                        <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          <IconShield size={14} />
                          Registry Keys ({groupedCandidates.registry.length})
                        </span>
                      </div>
                      {groupedCandidates.registry.map((cand) => (
                        <label key={cand.id} className="un-leftover-item">
                          <input
                            type="checkbox"
                            checked={selectedCandidateIds.has(cand.id)}
                            onChange={() => toggleCandidate(cand.id)}
                          />
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <div className="un-leftover-item-path">{cand.path}</div>
                            <div className="un-leftover-item-reason">{cand.reason}</div>
                          </div>
                          <Badge tone={getRiskTone(cand.risk)}>
                            {cand.risk}
                          </Badge>
                        </label>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )
          ) : null}

          {mode === "forced" && brokenPlan && (
            <Banner tone="caution">
              <strong>Review broken listing removal</strong>
              <p>Cyron will save a backup of the Windows entry first. This does not remove any files or prove the app is gone.</p>
              <details>
                <summary>{DRAWER_COPY.technicalDetails}</summary>
                <p className="mono" style={{ overflowWrap: "anywhere" }}>{brokenPlan.registryKeyPath}</p>
              </details>
            </Banner>
          )}
          {cleanError && <Banner tone="danger">{cleanError}</Banner>}
          {leftoverError && <Banner tone="danger">{leftoverError}</Banner>}

          <div style={{ display: "flex", justifyContent: "space-between", flexWrap: "wrap", gap: 8, marginTop: 12 }}>
            <Button variant="ghost" onClick={onClose}>
              {leftoverReport && leftoverReport.candidates.length === 0 ? "Finish & Close" : "Skip Leftovers & Close"}
            </Button>
            {leftoverReport && leftoverReport.candidates.length === 0 ? (
              mode !== "forced" ? (
                <Button
                  variant="primary"
                  onClick={() => {
                    setStep("complete");
                  }}
                >
                  Finish
                </Button>
              ) : (
                <Button
                  variant="danger"
                  icon={<IconTrash size={14} />}
                  loading={cleaning || preparingBrokenPlan}
                  onClick={brokenPlan ? handleExecuteCleanEntry : handlePrepareCleanEntry}
                >
                  {brokenPlan ? "Remove the listing now" : "Review the broken listing…"}
                </Button>
              )
            ) : (
              <Button
                variant="danger"
                icon={<IconTrash size={14} />}
                loading={cleaning}
                disabled={selectedCandidateIds.size === 0}
                onClick={handleCleanLeftovers}
              >
                Move selected to quarantine ({selectedCandidateIds.size})
              </Button>
            )}
          </div>
        </div>
      )}

      {/* STEP 5: Complete */}
      {step === "complete" && (
        <div className="stack" style={{ gap: 16 }}>
          <Banner tone={
            cleanReport
              ? cleanReport.errors.length ? "caution" : "safe"
              : getUninstallOutcome(uninstallResult?.status ?? "failed").tone
          }>
            <div>
              <strong style={{ fontSize: 14 }}>
                {cleanReport ? "Cleanup finished" : getUninstallOutcome(uninstallResult?.status ?? "failed").title}
              </strong>
              <p style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 2 }}>
                {cleanReport
                  ? `Cleanup results for ${app.name} are listed below.`
                  : getUninstallOutcome(uninstallResult?.status ?? "failed").verifiedRemoved
                    ? `${app.name} was confirmed removed from the live application inventory.`
                    : `${app.name} has not been confirmed removed.`}
              </p>
            </div>
          </Banner>

          {cleanReport && (
            <KeyValue
              items={[
                { label: "Files moved to quarantine", value: formatCount(cleanReport.quarantinedFiles) },
                { label: "Space in quarantine", value: formatBytes(cleanReport.quarantinedBytes) },
                {
                  label: "Windows entries removed",
                  value: formatCount(cleanReport.deletedRegistryKeys),
                },
                ...(cleanReport.registryBackupPath
                  ? [{ label: "Backup file", value: cleanReport.registryBackupPath }]
                  : []),
                ...(cleanReport.quarantineDir
                  ? [{ label: "Quarantine folder", value: cleanReport.quarantineDir }]
                  : []),
              ]}
            />
          )}

          {cleanReport?.errors && cleanReport.errors.length > 0 && (
            <Banner tone="caution">
              <strong>Some items could not be moved:</strong>
              <div style={{ fontSize: 11, marginTop: 4 }}>
                {cleanReport.errors.join(" · ")}
              </div>
            </Banner>
          )}

          {registryRestoreResult && (
            <Banner tone={registryRestoreResult.includes("failed") ? "danger" : "safe"}>
              {registryRestoreResult}
            </Banner>
          )}

          <div
            style={{
              padding: 12,
              background: "var(--surface-2)",
              borderRadius: 6,
              fontSize: 12,
              color: "var(--text-muted)",
              display: "flex",
              alignItems: "center",
              gap: 8,
            }}
          >
            <IconShield size={16} />
            <span>
              Files moved to quarantine and the Windows entry backup are kept in History &amp;
              Recovery → Recovery.{" "}
              {QUARANTINE_RESTORE_HINT}
            </span>
          </div>

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 12 }}>
            {cleanReport?.registryBackupPath && !registryRestoreResult?.includes("Successfully") && (
              registryConflict ? (
                <Button
                  variant="danger"
                  onClick={() => handleRestoreRegistry(true)}
                  loading={restoringRegistry}
                >
                  Replace and restore
                </Button>
              ) : (
                <Button
                  variant="secondary"
                  onClick={() => handleRestoreRegistry(false)}
                  loading={restoringRegistry}
                >
                  Restore Windows entry now
                </Button>
              )
            )}
            <Button variant="primary" onClick={() => (onComplete ? onComplete() : onClose())}>
              Done
            </Button>
          </div>
        </div>
      )}
    </Drawer>
  );
}
