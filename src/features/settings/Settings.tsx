import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorMessage } from "../../lib/api";
import { useSettings, type ThemePreference } from "../../lib/settings";
import { useBulkSelection } from "../../lib/listView";
import { setSelectedStartupItems } from "../../lib/startupSelection";
import { BulkSelection, CopySelection, RowCheckbox } from "../../components/BulkSelection";
import {
  checkForUpdate,
  formatDownloadProgress,
  relaunchApp,
  supportsInAppUpdates,
  useInstalledBundleType,
  useInstalledVersion,
  type AvailableUpdate,
  type UpdateProgress,
} from "../../lib/updates";
import type { ExplorerIntegrationStatus, StartupItem } from "../../lib/types";
import {
  Badge,
  Banner,
  Button,
  Field,
  KeyValue,
  Modal,
  Panel,
  ProgressBar,
  Toggle,
  ViewHeader,
  cx,
} from "../../components/ui";
import {
  IconCheck,
  IconCopy,
  IconDownload,
  IconExternal,
  IconFolderOpen,
  IconHeart,
  IconInfo,
  IconLock,
  IconMonitor,
  IconMoon,
  IconPlay,
  IconRefresh,
  IconShield,
  IconSliders,
  IconSun,
  type IconProps,
} from "../../components/Icons";
import "./settings.css";

const THEME_OPTIONS: {
  value: ThemePreference;
  label: string;
  icon: (props: IconProps) => ReactNode;
}[] = [
  { value: "system", label: "System", icon: IconMonitor },
  { value: "light", label: "Light", icon: IconSun },
  { value: "dark", label: "Dark", icon: IconMoon },
];

const DRIVE_PATH = /^[a-zA-Z]:\\/;
const UNC_PATH = /^\\\\[^\\]+\\[^\\]+/;
const INVALID_PATH_CHARS = /[<>:"|?*\u0000-\u001f]/;
const MAX_EXCLUSIONS = 200;

interface ParsedExclusions {
  paths: string[];
  invalid: string[];
}

/** A path segment that navigates upward cannot be applied as a prefix. */
function hasTraversal(path: string): boolean {
  return path.split("\\").some((segment) => segment === "." || segment === "..");
}

/** Accepts one absolute Windows folder per line; comments and blanks are ignored. */
function parseExclusions(raw: string): ParsedExclusions {
  const paths: string[] = [];
  const invalid: string[] = [];
  const seen = new Set<string>();

  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    const unquoted = trimmed.replace(/^"(.*)"$/, "$1").trim();
    const withBackslashes = unquoted.replace(/\//g, "\\");
    const normalized =
      withBackslashes.length > 3 ? withBackslashes.replace(/\\+$/, "") : withBackslashes;

    const withoutDrive = normalized.replace(/^[a-zA-Z]:/, "");
    const absolute = DRIVE_PATH.test(normalized) || UNC_PATH.test(normalized);
    if (
      !absolute ||
      hasTraversal(normalized) ||
      INVALID_PATH_CHARS.test(withoutDrive) ||
      paths.length >= MAX_EXCLUSIONS
    ) {
      invalid.push(trimmed);
      continue;
    }

    const key = normalized.toLowerCase();
    if (seen.has(key)) {
      invalid.push(trimmed);
      continue;
    }
    seen.add(key);
    paths.push(normalized);
  }

  return { paths, invalid };
}

type SettingsTab = "appearance" | "scanning" | "startup" | "explorer" | "safety" | "about";

type UpdatePhase =
  | "idle"
  | "checking"
  | "current"
  | "available"
  | "downloading"
  | "installing"
  | "ready"
  | "restarting"
  | "error";

function updateStatus(phase: UpdatePhase): {
  tone: "neutral" | "accent" | "safe" | "caution" | "danger";
  label: string;
} {
  switch (phase) {
    case "idle":
      return { tone: "neutral", label: "Not checked" };
    case "checking":
      return { tone: "accent", label: "Checking…" };
    case "current":
      return { tone: "safe", label: "Up to date" };
    case "available":
      return { tone: "accent", label: "Update available" };
    case "downloading":
      return { tone: "accent", label: "Downloading…" };
    case "installing":
      return { tone: "caution", label: "Installing…" };
    case "ready":
      return { tone: "safe", label: "Installed — restart needed" };
    case "restarting":
      return { tone: "caution", label: "Restarting…" };
    case "error":
      return { tone: "danger", label: "Update failed" };
  }
}

const SECTIONS: {
  value: SettingsTab;
  label: string;
  icon: (props: IconProps) => ReactNode;
}[] = [
  { value: "appearance", label: "Appearance", icon: IconSliders },
  { value: "scanning", label: "Scanning", icon: IconFolderOpen },
  { value: "startup", label: "Startup", icon: IconPlay },
  { value: "explorer", label: "Explorer", icon: IconExternal },
  { value: "safety", label: "Safety", icon: IconShield },
  { value: "about", label: "About", icon: IconInfo },
];

export function Settings({ initialTab = "appearance" }: { initialTab?: SettingsTab } = {}) {
  const {
    settings,
    setTheme,
    setIncludeHidden,
    setExclusions,
    setReadOnly,
    reset,
  } = useSettings();

  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [administrator, setAdministrator] = useState<boolean | null>(null);
  const [administratorRequest, setAdministratorRequest] = useState<boolean | null>(null);
  const [restarting, setRestarting] = useState(false);
  const [administratorError, setAdministratorError] = useState<string | null>(null);

  useEffect(() => {
    if (tab !== "safety") return;
    void api.getAdministratorMode().then(setAdministrator).catch((error) => setAdministratorError(errorMessage(error)));
  }, [tab]);

  const changeAdministratorMode = async () => {
    if (administratorRequest === null || restarting) return;
    setRestarting(true);
    setAdministratorError(null);
    try {
      await api.restartWithAdministratorMode(administratorRequest);
    } catch (error) {
      setAdministratorError(errorMessage(error));
    } finally {
      setAdministratorRequest(null);
      setRestarting(false);
    }
  };

  const [updatePhase, setUpdatePhase] = useState<UpdatePhase>("idle");
  const [availableUpdate, setAvailableUpdate] = useState<AvailableUpdate | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const pendingUpdate = useRef<AvailableUpdate | null>(null);
  const installedVersion = useInstalledVersion();
  const bundleType = useInstalledBundleType();
  const msiInstall = bundleType === "msi";
  const updateSupported = supportsInAppUpdates(bundleType);

  useEffect(
    () => () => {
      const pending = pendingUpdate.current;
      pendingUpdate.current = null;
      if (pending) void pending.close().catch(() => {});
    },
    [],
  );

  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const [exclusionText, setExclusionText] = useState(settings.exclusions.join("\n"));
  const [resetDone, setResetDone] = useState(false);
  const lastSynced = useRef(settings.exclusions.join("\n"));
  const parsed = useMemo(() => parseExclusions(exclusionText), [exclusionText]);
  const savedExclusions = settings.exclusions.join("\n");
  const parsedText = parsed.paths.join("\n");
  const pending = parsedText !== savedExclusions;

  // Pull in external changes such as Reset to defaults.
  useEffect(() => {
    if (savedExclusions !== lastSynced.current) {
      lastSynced.current = savedExclusions;
      setExclusionText(savedExclusions);
    }
  }, [savedExclusions]);

  const [explorerStatus, setExplorerStatus] = useState<ExplorerIntegrationStatus | null>(null);
  const [standardExplorer, setStandardExplorer] = useState(false);
  const [advancedExplorer, setAdvancedExplorer] = useState(false);
  const [explorerLoading, setExplorerLoading] = useState(false);
  const [explorerMsg, setExplorerMsg] = useState<{ tone: "safe" | "caution" | "danger"; text: string } | null>(null);

  const loadExplorerStatus = () => {
    api.getExplorerIntegrationStatus()
      .then((status) => {
        setExplorerStatus(status);
        setStandardExplorer(status.standardActionsRegistered ?? status.isRegistered);
        setAdvancedExplorer(status.advancedActionsRegistered ?? false);
      })
      .catch(() => {});
  };

  useEffect(() => {
    loadExplorerStatus();
  }, []);

  const handleApplyExplorer = async (standard: boolean, advanced: boolean) => {
    setExplorerLoading(true);
    setExplorerMsg(null);
    try {
      await api.setExplorerIntegration(standard, advanced);
      setStandardExplorer(standard);
      setAdvancedExplorer(advanced);
      setExplorerMsg({
        tone: "safe",
        text: (standard || advanced)
          ? "Windows Explorer context-menu verbs registered in HKCU."
          : "Windows Explorer integration cleanly unregistered.",
      });
      loadExplorerStatus();
    } catch (err) {
      setExplorerMsg({ tone: "danger", text: errorMessage(err) });
    } finally {
      setExplorerLoading(false);
    }
  };

  const handleRepairExplorer = async () => {
    setExplorerLoading(true);
    setExplorerMsg(null);
    try {
      await api.repairExplorerIntegration();
      setExplorerMsg({
        tone: "safe",
        text: "Windows Explorer integration repaired and pointed to the current binary path.",
      });
      loadExplorerStatus();
    } catch (err) {
      setExplorerMsg({ tone: "danger", text: errorMessage(err) });
    } finally {
      setExplorerLoading(false);
    }
  };

  // Persist the parsed list shortly after typing stops.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      if (parsedText !== savedExclusions) {
        lastSynced.current = parsedText;
        setExclusions(parsed.paths);
      }
    }, 450);
    return () => window.clearTimeout(timer);
  }, [parsed, parsedText, savedExclusions, setExclusions]);

  // Blur commits immediately, so closing the window right after editing keeps
  // the exclusion list instead of dropping the pending debounce.
  const commitExclusions = () => {
    if (parsedText !== savedExclusions) {
      lastSynced.current = parsedText;
      setExclusions(parsed.paths);
    }
  };

  useEffect(() => {
    if (!resetDone) return;
    const timer = window.setTimeout(() => setResetDone(false), 3000);
    return () => window.clearTimeout(timer);
  }, [resetDone]);

  const handleReset = () => {
    reset();
    setExclusionText("");
    lastSynced.current = "";
    setResetDone(true);
  };

  const [startupItems, setStartupItems] = useState<StartupItem[]>([]);
  const [startupLoading, setStartupLoading] = useState(false);
  const [startupError, setStartupError] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [copiedStartup, setCopiedStartup] = useState<string | null>(null);
  const startupSelection = useBulkSelection(startupItems, (item) => item.id);

  const loadStartup = () => {
    setStartupLoading(true);
    setStartupError(null);
    api.listStartupItems()
      .then((items) => {
        setStartupItems(items);
        setStartupLoading(false);
      })
      .catch((err) => {
        setStartupError(errorMessage(err));
        setStartupLoading(false);
      });
  };

  const handleToggleStartup = async (items: readonly StartupItem[], enabled: boolean) => {
    if (togglingId || !items.length) return;
    setTogglingId(items[0].id);
    setStartupError(null);
    try {
      const result = await setSelectedStartupItems(items, enabled);
      if (!result) return;
      const updated = new Map(result.updated.map((item) => [item.id, item]));
      setStartupItems((current) => current.map((item) => updated.get(item.id) ?? item));
      if (result.errors.length) setStartupError(result.errors.join(" "));
    } catch (err) {
      setStartupError(errorMessage(err));
    } finally {
      setTogglingId(null);
    }
  };

  useEffect(() => {
    loadStartup();
  }, []);

  useEffect(() => {
    if (!copiedStartup) return;
    const timer = window.setTimeout(() => setCopiedStartup(null), 2000);
    return () => window.clearTimeout(timer);
  }, [copiedStartup]);

  const copyStartupCommand = async (item: StartupItem) => {
    try {
      await navigator.clipboard.writeText(item.command);
      setCopiedStartup(item.id);
    } catch (err) {
      setStartupError(`Could not copy the command: ${errorMessage(err)}`);
    }
  };

  const closePendingUpdate = () => {
    const pending = pendingUpdate.current;
    pendingUpdate.current = null;
    if (pending) void pending.close().catch(() => {});
  };

  const handleCheckForUpdate = async () => {
    if (!updateSupported) return;
    if (updatePhase === "checking" || updatePhase === "downloading" || updatePhase === "installing" || updatePhase === "restarting") {
      return;
    }
    closePendingUpdate();
    setAvailableUpdate(null);
    setUpdateProgress(null);
    setUpdateError(null);
    setUpdatePhase("checking");
    try {
      const next = await checkForUpdate();
      if (!next) {
        setUpdatePhase("current");
        return;
      }
      pendingUpdate.current = next;
      setAvailableUpdate(next);
      setUpdatePhase("available");
    } catch (err) {
      setUpdatePhase("error");
      setUpdateError(errorMessage(err));
    }
  };

  const handleInstallUpdate = async () => {
    if (!availableUpdate || updatePhase === "downloading" || updatePhase === "installing") return;
    let confirmed = false;
    try {
      confirmed = await ask(
        `Download and install Cyron ${availableUpdate.info.version}? Cyron will close and restart after installation.`,
        {
          title: "Install update?",
          kind: "info",
          okLabel: "Download & install",
          cancelLabel: "Cancel",
        },
      );
    } catch (err) {
      setUpdateError(errorMessage(err));
      return;
    }
    if (!confirmed) return;

    setUpdateError(null);
    setUpdateProgress({ downloaded: 0, total: null, percent: null });
    setUpdatePhase("downloading");
    try {
      await availableUpdate.downloadAndInstall({
        onProgress: setUpdateProgress,
        onDownloaded: () => setUpdatePhase("installing"),
      });
      setUpdatePhase("ready");
    } catch (err) {
      setUpdatePhase("error");
      setUpdateError(errorMessage(err));
    }
  };

  const handleRestart = async () => {
    setUpdateError(null);
    setUpdatePhase("restarting");
    try {
      await relaunchApp();
    } catch (err) {
      setUpdatePhase("ready");
      setUpdateError(errorMessage(err));
    }
  };

  const resolved = settings.theme === "system" ? (systemDark ? "dark" : "light") : settings.theme;
  const themeSource = settings.theme === "system" ? "Following system preference" : "Chosen manually";
  const updateBadge = updateStatus(updatePhase);
  const updateBusy =
    updatePhase === "checking" ||
    updatePhase === "downloading" ||
    updatePhase === "installing" ||
    updatePhase === "restarting";

  return (
    <>
      <ViewHeader
        title="Settings"
        description="Appearance, scan scope and safety. Preferences are stored locally in this Windows profile."
      />

      <div className="view-body">
        <div className="settings-layout">
          <nav className="settings-nav" aria-label="Settings sections">
            {SECTIONS.map((section) => {
              const Icon = section.icon;
              return (
                <button
                  key={section.value}
                  type="button"
                  className={cx("settings-nav__item", tab === section.value && "is-active")}
                  aria-current={tab === section.value ? "page" : undefined}
                  onClick={() => setTab(section.value)}
                >
                  <Icon size={16} />
                  <span>{section.label}</span>
                </button>
              );
            })}
          </nav>

          <div className="settings-content">
            {tab === "appearance" && (
              <div className="set-stack">
                <Panel title="Theme" subtitle="Applies immediately to this window.">
                  <div className="set-theme" role="group" aria-label="Theme">
                    {THEME_OPTIONS.map((option) => {
                      const ThemeIcon = option.icon;
                      return (
                        <button
                          key={option.value}
                          type="button"
                          className="set-theme__item"
                          aria-pressed={settings.theme === option.value}
                          onClick={() => setTheme(option.value)}
                        >
                          <ThemeIcon size={17} />
                          <span>{option.label}</span>
                        </button>
                      );
                    })}
                  </div>
                  <p className="set-theme__current">
                    <span className="set-theme__dot" aria-hidden="true" />
                    {resolved === "dark" ? "Dark" : "Light"} theme
                    <span className="set-theme__source">· {themeSource}</span>
                  </p>
                </Panel>

                <Panel title="Data & privacy">
                  <div className="set-status">
                    <Badge tone="safe">
                      <IconShield size={12} />
                      Local only
                    </Badge>
                  </div>
                  <p className="set-note set-note--spaced">
                    Scans run locally. Cyron sends nothing over the network and contains zero
                    telemetry. Settings and scan history stay in this Windows profile.
                  </p>
                </Panel>
              </div>
            )}

            {tab === "scanning" && (
              <div className="set-stack">
                <Panel
                  title="Scanning scope"
                  subtitle="Applied the next time you start a disk scan or cache analysis."
                >
                  <Toggle
                    checked={settings.includeHidden}
                    onChange={setIncludeHidden}
                    label="Include hidden and system files"
                    description="Hidden folders often hold the largest developer caches. Turning this off skips files and folders marked hidden or system, so the reported size can be lower than what the drive holds."
                  />

                  <hr className="hairline" />

                  <Field
                    label="Excluded folders"
                    htmlFor="cyron-exclusions"
                    hint="One absolute folder per line, up to 200. Folders at or below these paths are skipped the next time you start a scan. Wildcards and relative paths are rejected."
                  >
                    <textarea
                      id="cyron-exclusions"
                      className="textarea set-exclusions"
                      value={exclusionText}
                      spellCheck={false}
                      placeholder={"e.g. C:\\Users\\Me\\Projects\\large-repo\ne.g. D:\\Virtual Machines"}
                      onChange={(event) => setExclusionText(event.target.value)}
                      onBlur={commitExclusions}
                    />
                  </Field>

                  <div className="set-exclusions__meta" aria-live="polite">
                    <span>
                      {resetDone
                        ? "Defaults restored. Changes apply to the next scan."
                        : pending
                          ? "Saving exclusion list…"
                          : settings.exclusions.length === 0
                            ? "No folders excluded"
                            : `${settings.exclusions.length} ${
                                settings.exclusions.length === 1 ? "folder" : "folders"
                              } excluded · applies to the next scan`}
                    </span>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => {
                        if (exclusionText.length === 0) return;
                        lastSynced.current = "";
                        setExclusionText("");
                        setExclusions([]);
                        setResetDone(false);
                      }}
                    >
                      Clear all
                    </Button>
                  </div>

                  {parsed.invalid.length > 0 && (
                    <div className="set-invalid" role="status">
                      <strong>
                        {parsed.invalid.length === 1
                          ? "1 line was ignored"
                          : `${parsed.invalid.length} lines were ignored`}
                        :
                      </strong>{" "}
                      each path must be an absolute drive or UNC folder, without wildcards or traversal
                      segments (maximum {MAX_EXCLUSIONS}).
                      <ul className="set-invalid__list">
                        {parsed.invalid.slice(0, 4).map((line, index) => (
                          <li key={`${index}-${line}`}>
                            <code>{line}</code>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}

                  <div className="set-actions">
                    <p className="set-note">
                      Reset restores the system theme, hidden-file scanning, an empty exclusion list and
                      read-only cleaning.
                    </p>
                    <Button variant="secondary" size="sm" onClick={handleReset}>
                      Reset to defaults
                    </Button>
                  </div>
                </Panel>
              </div>
            )}

            {tab === "startup" && (
              <Panel
                title="Startup applications"
                subtitle="Programs registered to launch automatically when Windows boots."
                actions={
                  <Button
                    size="sm"
                    variant="ghost"
                    icon={<IconRefresh size={13} />}
                    loading={startupLoading}
                    onClick={loadStartup}
                  >
                    Refresh
                  </Button>
                }
              >
                {startupError && <Banner tone="caution">{startupError}</Banner>}
                {startupItems.length === 0 ? (
                  <p className="set-note">
                    {startupLoading ? "Reading startup entries…" : "No startup applications detected."}
                  </p>
                ) : (
                  <>
                    <p className="set-note set-note--spaced">
                      Turning an app off keeps its startup entry and only stops Windows from
                      launching it. You can turn it back on at any time; nothing is deleted.
                    </p>
                    <BulkSelection label="Startup applications" {...startupSelection.controls} disabled={togglingId !== null}>
                      <CopySelection label="Copy selected commands" values={startupSelection.selected.map((item) => item.command)} />
                      <Button size="sm" disabled={togglingId !== null || !startupSelection.selected.some((item) => item.canToggle && !item.isProtected && !item.enabled)}
                        onClick={() => void handleToggleStartup(startupSelection.selected, true)}>Enable selected…</Button>
                      <Button size="sm" disabled={togglingId !== null || !startupSelection.selected.some((item) => item.canToggle && !item.isProtected && item.enabled)}
                        onClick={() => void handleToggleStartup(startupSelection.selected, false)}>Disable selected…</Button>
                    </BulkSelection>
                    <ul className="set-startup-list">
                      {startupItems.map((item) => (
                        <li className="set-startup-item" key={item.id}>
                          <div className="set-startup-info">
                            <div className="set-startup-name">
                              <RowCheckbox label={item.name} checked={startupSelection.checked.has(item.id)}
                                disabled={togglingId !== null} onToggle={() => startupSelection.toggle(item)} />
                              <span className="set-startup-title">{item.name}</span>
                              <span className="set-startup-badges">
                                <Badge tone="neutral">{item.location}</Badge>
                                <Badge tone={item.enabled ? "safe" : "neutral"}>
                                  {item.enabled ? "Enabled" : "Disabled"}
                                </Badge>
                                {item.isProtected && (
                                  <Badge tone="caution">System protected</Badge>
                                )}
                              </span>
                            </div>
                            <span className="set-startup-cmd" title={item.command}>
                              {item.command}
                            </span>
                          </div>
                          <div className="set-startup-actions">
                            {item.canToggle && (
                              <Button
                                size="sm"
                                variant={item.enabled ? "secondary" : "primary"}
                                loading={togglingId === item.id}
                                disabled={togglingId !== null}
                                onClick={() => void handleToggleStartup([item], !item.enabled)}
                              >
                                {item.enabled ? "Disable" : "Enable"}
                              </Button>
                            )}
                            <Button
                              size="sm"
                              variant="ghost"
                              icon={
                                copiedStartup === item.id ? (
                                  <IconCheck size={12} />
                                ) : (
                                  <IconCopy size={12} />
                                )
                              }
                              title="Copy command line"
                              onClick={() => void copyStartupCommand(item)}
                            >
                              {copiedStartup === item.id ? "Copied" : "Copy"}
                            </Button>
                          </div>
                        </li>
                      ))}
                    </ul>
                  </>
                )}
              </Panel>
            )}

            {tab === "explorer" && (
              <div className="set-stack">
                <Panel title="Windows Explorer integration">
                  <div className="set-status">
                    {explorerStatus?.standardActionsRegistered && (
                      <Badge tone="safe">Standard verbs registered</Badge>
                    )}
                    {explorerStatus?.advancedActionsRegistered && (
                      <Badge tone="accent">Advanced verbs registered</Badge>
                    )}
                    {!explorerStatus?.isRegistered && <Badge tone="neutral">Not registered</Badge>}
                    {explorerStatus?.needsRepair && (
                      <Badge tone="caution">Needs repair / path mismatch</Badge>
                    )}
                  </div>

                  <p className="set-note set-note--spaced">
                    Optional native Windows right-click menu integration for folders, drives and
                    executables. Registered exclusively in{" "}
                    <code>HKEY_CURRENT_USER\Software\Classes</code> without administrator privileges.
                    Explorer commands always open a Cyron review dialog before anything is executed.
                  </p>

                  {explorerMsg && <Banner tone={explorerMsg.tone}>{explorerMsg.text}</Banner>}

                  <div className="set-options">
                    <label className={cx("set-option-card", standardExplorer && "is-selected")}>
                      <input
                        type="checkbox"
                        checked={standardExplorer}
                        disabled={explorerLoading}
                        onChange={(event) =>
                          handleApplyExplorer(event.target.checked, advancedExplorer)
                        }
                      />
                      <div className="set-option-copy">
                        <span className="set-option-title">Standard context menu actions</span>
                        <span className="set-option-description">
                          Adds safe analysis and discovery verbs to folder and drive context menus.
                        </span>
                        <ul className="set-guards set-guards--compact">
                          <li className="set-guard">
                            <IconCheck size={13} />
                            <span>
                              <strong>Folders &amp; drives:</strong> Analyze, find duplicates, view
                              storage breakdown
                            </span>
                          </li>
                          <li className="set-guard">
                            <IconCheck size={13} />
                            <span>
                              <strong>Executables:</strong> Uninstall, find related files
                            </span>
                          </li>
                        </ul>
                      </div>
                    </label>

                    <label className={cx("set-option-card", advancedExplorer && "is-selected")}>
                      <input
                        type="checkbox"
                        checked={advancedExplorer}
                        disabled={explorerLoading}
                        onChange={(event) =>
                          handleApplyExplorer(standardExplorer, event.target.checked)
                        }
                      />
                      <div className="set-option-copy">
                        <span className="set-option-title">Advanced and destructive actions</span>
                        <span className="set-option-description">
                          Adds verified force deletion, handle inspection and process termination
                          verbs to context menus.
                        </span>
                        <ul className="set-guards set-guards--compact">
                          <li className="set-guard">
                            <IconCheck size={13} />
                            <span>
                              <strong>Files &amp; folders:</strong> Force delete, find locking
                              processes
                            </span>
                          </li>
                          <li className="set-guard">
                            <IconCheck size={13} />
                            <span>
                              <strong>Executables:</strong> Kill running process
                            </span>
                          </li>
                          <li className="set-guard">
                            <IconCheck size={13} />
                            <span>
                              <strong>Review first:</strong> every action opens a Cyron confirmation;
                              Explorer never deletes or kills silently
                            </span>
                          </li>
                        </ul>
                      </div>
                    </label>
                  </div>

                  <div className="set-actions">
                    {explorerStatus?.isRegistered ? (
                      <div className="set-actions__group">
                        <Button
                          variant="secondary"
                          size="sm"
                          loading={explorerLoading}
                          onClick={() => handleApplyExplorer(false, false)}
                        >
                          Disable all integration
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          loading={explorerLoading}
                          onClick={handleRepairExplorer}
                        >
                          Repair / re-register verbs
                        </Button>
                      </div>
                    ) : (
                      <Button
                        variant="primary"
                        size="sm"
                        loading={explorerLoading}
                        onClick={() => handleApplyExplorer(true, true)}
                      >
                        Enable all Explorer integration
                      </Button>
                    )}
                  </div>
                </Panel>
              </div>
            )}

            {tab === "safety" && (
              <div className="set-stack">
                <Panel title="Windows privileges">
                  <Toggle
                    checked={administrator === true}
                    disabled={administrator === null || restarting}
                    label="Administrator mode"
                    description="Restart Cyron with administrator access for features such as fast NTFS scans. Turn it off to restart in standard mode. This switch applies to the current session."
                    onChange={setAdministratorRequest}
                  />
                  {administratorError && <Banner tone="caution">{administratorError}</Banner>}
                </Panel>
                <Modal
                  open={administratorRequest !== null}
                  title={administratorRequest ? "Restart as administrator?" : "Restart in standard mode?"}
                  onClose={() => { if (!restarting) setAdministratorRequest(null); }}
                  footer={<>
                    <Button variant="ghost" disabled={restarting} onClick={() => setAdministratorRequest(null)}>Cancel</Button>
                    <Button variant="primary" loading={restarting} onClick={() => void changeAdministratorMode()}>Restart</Button>
                  </>}
                >
                  <p>{administratorRequest
                    ? "Cyron will close its current scans and reviews. Windows will ask you to approve administrator access."
                    : "Cyron will close its current scans and reviews and restart with your desktop account's standard privileges."}</p>
                </Modal>
                <Panel title="Safety and quarantine">
                  <div className="set-status">
                    <Badge tone={settings.readOnly ? "accent" : "caution"}>
                      <IconLock size={11} />
                      {settings.readOnly ? "Read-only" : "Cleaning enabled"}
                    </Badge>
                    <span className="set-note">
                      {settings.readOnly
                        ? "Cyron can measure and preview, but the backend refuses to move any file."
                        : "Cyron may move eligible cache files to quarantine after you confirm a preview."}
                    </span>
                  </div>

                  <Toggle
                    checked={!settings.readOnly}
                    onChange={(enabled) => setReadOnly(!enabled)}
                    label="Cleaning enabled"
                    description="Off by default. Cyron previews each cleanup and asks you to confirm. Eligible files move to a quarantine you can restore from History & Recovery."
                  />

                  <hr className="hairline" />

                  <h3 className="set-subhead">Cyron never touches</h3>
                  <ul className="set-guards">
                    {[
                      "Conversation histories and chat logs from AI tools",
                      "Local AI models, checkpoints and downloaded weights",
                      "Credentials, tokens and tool settings",
                      "Your source repositories and project folders",
                      "Docker volumes and WSL disks",
                      "Windows system and program files",
                    ].map((item) => (
                      <li className="set-guard" key={item}>
                        <IconCheck size={14} />
                        <span>{item}</span>
                      </li>
                    ))}
                  </ul>

                  <p className="set-note set-note--spaced">
                    The Cleaner previews every cleanup before anything moves, quarantines what it does
                    move, and refuses protected locations in the backend even if a request asks for
                    them. Application uninstallation, process management and residual cleanup are
                    review-first and require server-verified confirmation plans.
                  </p>
                </Panel>
              </div>
            )}

            {tab === "about" && (
              <div className="set-stack">
                <Panel
                  title="Software updates"
                  subtitle="Cyron checks GitHub Releases only when you ask. No telemetry or background polling."
                  actions={
                    <Button
                      size="sm"
                      variant="secondary"
                      icon={<IconRefresh size={13} />}
                      loading={updatePhase === "checking"}
                      disabled={updateBusy || updatePhase === "ready" || !updateSupported}
                      onClick={() => void handleCheckForUpdate()}
                    >
                      Check for updates
                    </Button>
                  }
                >
                  <div className="set-status">
                    <Badge tone={updateBadge.tone}>{updateBadge.label}</Badge>
                    <span className="set-note">Installed version {installedVersion ?? "…"}</span>
                  </div>

                  {msiInstall && (
                    <p className="set-note set-note--spaced">
                      This installation was packaged as an MSI for all users. In-app updates use
                      the per-user NSIS setup, so MSI installations update by downloading the next
                      release from the project page. This avoids replacing an MSI install with a
                      second, per-user copy.
                    </p>
                  )}
                  {bundleType === null && (
                    <p className="set-note set-note--spaced">
                      This copy was not installed by the per-user NSIS setup, so in-app updates are
                      unavailable. Download the next release from the project page and replace this
                      copy.
                    </p>
                  )}
                  {updateSupported && updatePhase === "idle" && (
                    <p className="set-note set-note--spaced">
                      The check sends a request for the signed release manifest to this project's
                      GitHub Releases page. It contains no account, usage or machine data. Nothing
                      is downloaded or installed until you confirm it.
                    </p>
                  )}
                  {updatePhase === "checking" && (
                    <p className="set-note set-note--spaced">Contacting the signed release feed…</p>
                  )}
                  {updatePhase === "current" && (
                    <p className="set-note set-note--spaced">
                      You are running the latest published version.
                    </p>
                  )}

                  {availableUpdate && (
                    <div className="set-update">
                      <div className="set-update__heading">
                        <div>
                          <span className="set-update__version">
                            Version {availableUpdate.info.version}
                          </span>
                          <span className="set-update__meta">
                            Installed {availableUpdate.info.currentVersion}
                            {availableUpdate.info.date
                              ? ` · published ${availableUpdate.info.date}`
                              : ""}
                          </span>
                        </div>
                      </div>

                      {availableUpdate.info.body && (
                        <pre className="set-update__notes">{availableUpdate.info.body}</pre>
                      )}

                      {(updatePhase === "downloading" ||
                        updatePhase === "installing" ||
                        updatePhase === "restarting") &&
                        updateProgress && (
                          <div className="set-update__progress">
                            <div className="set-update__progress-meta">
                              <span>{formatDownloadProgress(updateProgress)}</span>
                              <span>
                                {updateProgress.percent === null
                                  ? "Verifying download…"
                                  : `${updateProgress.percent}%`}
                              </span>
                            </div>
                            <ProgressBar
                              value={
                                updateProgress.percent === null
                                  ? undefined
                                  : updateProgress.percent / 100
                              }
                              label="Update download"
                            />
                          </div>
                        )}

                      {updatePhase === "available" && (
                        <div className="set-update__actions">
                          <Button
                            variant="primary"
                            icon={<IconDownload size={14} />}
                            onClick={() => void handleInstallUpdate()}
                          >
                            Download &amp; install
                          </Button>
                        </div>
                      )}

                      {updatePhase === "downloading" && (
                        <p className="set-note">
                          Keep Cyron open while the update downloads. The signed package is
                          verified before the installer runs.
                        </p>
                      )}
                      {updatePhase === "installing" && (
                        <p className="set-note">
                          The installer is running. Cyron may close and reopen automatically.
                        </p>
                      )}
                      {updatePhase === "ready" && (
                        <div className="set-update__actions">
                          <p className="set-note">
                            The update is installed. Restart Cyron to use it.
                          </p>
                          <Button variant="primary" onClick={() => void handleRestart()}>
                            Restart now
                          </Button>
                        </div>
                      )}
                      {updatePhase === "restarting" && (
                        <p className="set-note">Restarting Cyron…</p>
                      )}
                    </div>
                  )}

                  {updateError && (
                    <Banner tone="danger">
                      <strong>Could not update Cyron.</strong> {updateError}
                    </Banner>
                  )}

                  <p className="set-note set-note--spaced">
                    Update packages are signed with Cyron's updater key and verified before
                    installation. A failed check or download leaves the installed app unchanged.
                  </p>
                </Panel>

                <Panel title="About Cyron" subtitle="A local Windows utility for removal, disk space and performance.">
                  <KeyValue
                    items={[
                      { label: "Name", value: "Cyron" },
                      { label: "Version", value: installedVersion ?? "…" },
                      { label: "Stage", value: "Stable release (unsigned)" },
                      { label: "Publisher", value: "Chryypt" },
                      { label: "Stack", value: "Tauri v2 · Rust · React · TypeScript" },
                      {
                        label: "Repository",
                        value: (
                          <button
                            type="button"
                            className="set-link"
                            onClick={() => void api.openRepositoryPage().catch(() => undefined)}
                          >
                            Ry0x7/cyron-uninstaller
                            <IconExternal size={12} />
                          </button>
                        ),
                      },
                      {
                        label: "Support",
                        value: (
                          <button
                            type="button"
                            className="set-link"
                            onClick={() => void api.openSupportPage().catch(() => undefined)}
                          >
                            <IconHeart size={12} />
                            Support Cyron on Ko-fi
                            <IconExternal size={12} />
                          </button>
                        ),
                      },
                    ]}
                  />
                  <p className="set-note set-note--spaced">
                    Cyron is free and built in the open. If it helps you, a coffee on Ko-fi keeps
                    it going. Links open in your default browser.
                  </p>
                  <p className="set-note set-note--spaced">
                    Application sizes come from installer metadata when the publisher recorded it.
                    Measure a folder from the application details to get the real on-disk size.
                  </p>
                </Panel>
              </div>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
