import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { BulkSelection, RowCheckbox } from "../../components/BulkSelection";
import {
  IconChevronRight,
  IconCleaner,
  IconDownload,
  IconDrive,
  IconExternal,
  IconFolder,
  IconRefresh,
  IconStop,
} from "../../components/Icons";
import {
  Badge,
  Banner,
  Button,
  EmptyState,
  KeyValue,
  Panel,
  ProgressBar,
  SectionHeader,
  Segmented,
  Skeleton,
  Spinner,
  Stat,
  ViewHeader,
  cx,
} from "../../components/ui";
import { api, errorMessage } from "../../lib/api";
import { toggleSelection } from "../../lib/cleanup";
import { toggleShownRows } from "../../lib/listView";
import {
  CATEGORY_COLOR,
  CATEGORY_LABEL,
  categoryForExtension,
  categoryForFile,
  type CategoryKey,
} from "../../lib/categories";
import {
  formatBytes,
  formatCount,
  formatDate,
  formatDuration,
  formatPercent,
  parentPath,
  truncateMiddle,
} from "../../lib/format";
import { useAsync } from "../../lib/hooks";
import { useSettings } from "../../lib/settings";
import { SCAN_EVENT, type CleanableInspection, type ScanNode, type ScanProgress, type ScanResult } from "../../lib/types";
import { Treemap } from "./Treemap";
import { AnalyzerActions } from "./AnalyzerActions";
import { TreeView } from "./TreeView";
import { DetailedListing } from "./DetailedListing";
import { ItemPropertiesDialog } from "./ItemPropertiesDialog";
import { AnalyzerFilterBar } from "./AnalyzerFilters";
import { DuplicatesPanel } from "./DuplicatesPanel";
import { StoragePanel } from "./StoragePanel";
import {
  defaultFilters,
  filteredTotals,
  matchesFile,
  type AnalyzerFilters,
} from "../../lib/analyzerFilters";
import "./analyzer.css";

const CATEGORY_ORDER: CategoryKey[] = [
  "code",
  "image",
  "video",
  "audio",
  "archive",
  "document",
  "app",
  "other",
];

const VOLUME_KIND: Record<string, string> = {
  fixed: "Local disk",
  removable: "Removable",
  network: "Network",
  optical: "Optical",
  other: "Drive",
};

const RAIL_TABS = [
  { value: "selection" as const, label: "Selection" },
  { value: "largest" as const, label: "Largest" },
  { value: "types" as const, label: "Types" },
];

type RailTab = (typeof RAIL_TABS)[number]["value"];

const MODES = [
  { value: "map" as const, label: "Map" },
  { value: "details" as const, label: "Files" },
  { value: "duplicates" as const, label: "Duplicates" },
  { value: "storage" as const, label: "By type" },
];

type AnalyzerMode = (typeof MODES)[number]["value"];

const TREE_WIDTH_MIN = 220;
const TREE_WIDTH_MAX = 520;
const TREE_WIDTH_DEFAULT = 300;
const NO_ACTION_PATHS = new Set<string>();

function clampTreeWidth(width: number): number {
  if (!Number.isFinite(width)) return TREE_WIDTH_DEFAULT;
  return Math.min(TREE_WIDTH_MAX, Math.max(TREE_WIDTH_MIN, Math.round(width)));
}

function readTreeWidth(): number {
  try {
    const stored = Number(window.localStorage.getItem("cyron.analyzer.treeWidth"));
    return stored ? clampTreeWidth(stored) : TREE_WIDTH_DEFAULT;
  } catch {
    return TREE_WIDTH_DEFAULT;
  }
}

const KIND_LABEL: Record<ScanNode["kind"], string> = {
  dir: "Folder",
  file: "File",
  group: "Grouped items",
};

/** A folder the scan summarized: it has contents, but they were not sent. */
export function canLoadContents(node: ScanNode): boolean {
  return (
    node.kind === "dir" &&
    Boolean(node.path) &&
    node.children.length === 0 &&
    (node.fileCount > 0 || node.dirCount > 0)
  );
}

/** Folder contents fetched per drill: enough tiles to fill the map. */
const LAZY_PAGE_SIZE = 300;
/** Subfolders whose contents are prefetched so the opened folder draws nested. */
const LAZY_PREFETCH = 10;

interface ScanFailure {
  message: string;
  retryable: boolean;
}

/** crypto.randomUUID only exists in secure contexts; the fallback keeps scans working. */
function createJobId(): string {
  if (typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const bytes = new Uint8Array(16);
  if (typeof crypto.getRandomValues === "function") crypto.getRandomValues(bytes);
  else for (let index = 0; index < bytes.length; index += 1) bytes[index] = Math.floor(Math.random() * 256);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

function isAbsoluteWindowsPath(value: string): boolean {
  if (/^[a-zA-Z]:[\\/]/.test(value)) return true;
  // UNC share (\\server\share), including extended-length paths.
  return value.startsWith("\\\\") && value.length > 2 && value[2] !== "\\";
}

function exportScanCsv(result: ScanResult) {
  const rows: string[] = ["Path,Name,Kind,Size,Allocated,Files,Folders,Modified"];
  const walk = (node: ScanNode) => {
    const escapedPath = `"${(node.path || "").replace(/"/g, '""')}"`;
    const escapedName = `"${node.name.replace(/"/g, '""')}"`;
    rows.push(
      `${escapedPath},${escapedName},${node.kind},${node.size},${node.allocated},${node.fileCount},${node.dirCount},${node.modified ?? ""}`,
    );
    node.children.forEach(walk);
  };
  walk(result.root);
  const blob = new Blob([rows.join("\r\n")], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `cyron-scan-${result.rootPath.replace(/[^a-zA-Z0-9]/g, "_")}.csv`;
  a.click();
  URL.revokeObjectURL(url);
}

function exportScanJson(result: ScanResult) {
  const blob = new Blob([JSON.stringify(result, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `cyron-scan-${result.rootPath.replace(/[^a-zA-Z0-9]/g, "_")}.json`;
  a.click();
  URL.revokeObjectURL(url);
}

export function Analyzer({
  initialPath,
  initialMode,
  onNavigateToCleaner,
  embedded = false,
}: {
  initialPath?: string | null;
  initialMode?: "map" | "details" | "duplicates" | "storage" | null;
  onNavigateToCleaner?: (targetId?: string) => void;
  embedded?: boolean;
} = {}) {
  const { settings } = useSettings();
  const volumes = useAsync(() => api.listVolumes(), []);
  const [phase, setPhase] = useState<"idle" | "scanning" | "result">("idle");
  const [path, setPath] = useState(initialPath ?? "");
  const [lastPath, setLastPath] = useState("");
  const [scannedRoots, setScannedRoots] = useState<Record<string, ScanResult>>({});
  const [activeRootKey, setActiveRootKey] = useState<string>("default");
  const [propertiesItem, setPropertiesItem] = useState<ScanNode | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [error, setError] = useState<ScanFailure | null>(null);
  const [stack, setStack] = useState<ScanNode[]>([]);
  const [selected, setSelected] = useState<ScanNode | null>(null);
  const [railTab, setRailTab] = useState<RailTab>("selection");
  const [mode, setMode] = useState<AnalyzerMode>(initialMode === "details" ? "details" : (initialMode ?? "map"));
  const [filters, setFilters] = useState<AnalyzerFilters>(defaultFilters);
  const [detailsFilter, setDetailsFilter] = useState("");
  const [checkedPaths, setCheckedPaths] = useState({ scope: "", paths: NO_ACTION_PATHS });
  const [treeWidth, setTreeWidth] = useState(readTreeWidth);
  const [treeOpen, setTreeOpen] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [cancelling, setCancelling] = useState(false);
  /** Bumped when folder contents are grafted into the tree after a lazy load. */
  const [treeVersion, setTreeVersion] = useState(0);
  const [loadingPath, setLoadingPath] = useState<string | null>(null);
  const loadingRef = useRef(new Set<string>());
  useEffect(() => {
    setSelected(null);
    setPropertiesItem(null);
    if (activeRootKey === "all") setMode("map");
  }, [activeRootKey]);
  // Frozen at scan start so the result describes the scan that actually ran.
  const [appliedOptions, setAppliedOptions] = useState({
    includeHidden: settings.includeHidden,
    exclusions: settings.exclusions.length,
  });

  const jobRef = useRef<string | null>(null);
  const startedRef = useRef(0);
  const aliveRef = useRef(true);
  const initialTriggered = useRef(false);

  useEffect(() => {
    let subscribe = true;
    let unlisten: (() => void) | undefined;
    listen<ScanProgress>(SCAN_EVENT, (event) => {
      const active = jobRef.current;
      if (!active || event.payload.jobId !== active) return;
      // Events are throttled, not sequenced: never let a late event shrink the counts.
      setProgress((previous) =>
        previous
          ? {
              ...event.payload,
              files: Math.max(previous.files, event.payload.files),
              dirs: Math.max(previous.dirs, event.payload.dirs),
              bytes: Math.max(previous.bytes, event.payload.bytes),
              currentDir: event.payload.currentDir || previous.currentDir,
            }
          : event.payload,
      );
    })
      .then((stop) => {
        if (subscribe) unlisten = stop;
        else stop();
      })
      .catch(() => {
        // Events are optional; the scan still returns its full result.
      });
    return () => {
      subscribe = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (phase !== "scanning") return;
    const timer = window.setInterval(() => {
      setElapsed(performance.now() - startedRef.current);
    }, 250);
    return () => window.clearInterval(timer);
  }, [phase]);

  // Cancellation normally returns within a directory read. If the backend is
  // slow to settle, re-enable the control instead of disabling it forever.
  useEffect(() => {
    if (!cancelling) return;
    const timer = window.setTimeout(() => setCancelling(false), 8000);
    return () => window.clearTimeout(timer);
  }, [cancelling]);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      const active = jobRef.current;
      if (active) void api.cancelScan(active).catch(() => undefined);
    };
  }, []);

  const combinedResult = useMemo<ScanResult | null>(() => {
    const rootList = Object.values(scannedRoots);
    if (rootList.length === 0) return null;
    if (rootList.length === 1) return rootList[0];

    const totalSize = rootList.reduce((sum, r) => sum + r.totalSize, 0);
    const totalAllocated = rootList.reduce((sum, r) => sum + r.totalAllocated, 0);
    const fileCount = rootList.reduce((sum, r) => sum + r.fileCount, 0);
    const dirCount = rootList.reduce((sum, r) => sum + r.dirCount, 0);

    const root: ScanNode = {
      name: "All Scanned Drives",
      path: "",
      kind: "dir",
      size: totalSize,
      allocated: totalAllocated,
      fileCount,
      dirCount,
      modified: null,
      children: rootList.map((r) => r.root),
    };

    return {
      jobId: "combined-workspace",
      rootPath: "All Scanned Drives",
      root,
      totalSize,
      totalAllocated,
      fileCount,
      dirCount,
      dedupedFiles: rootList.reduce((sum, scan) => sum + scan.dedupedFiles, 0),
      skippedReparse: rootList.reduce((sum, scan) => sum + scan.skippedReparse, 0),
      errors: rootList.flatMap((r) => r.errors),
      extensionStats: [],
      largestFiles: rootList.flatMap((r) => r.largestFiles).sort((a, b) => b.size - a.size).slice(0, 100),
      elapsedMs: rootList.reduce((sum, scan) => sum + scan.elapsedMs, 0),
      cancelled: rootList.some((scan) => scan.cancelled),
      truncated: rootList.some((scan) => scan.truncated),
      method: "workspace",
      methodNote: null,
      categories: [],
      ageBuckets: [],
      insights: [],
    };
  }, [scannedRoots]);

  const result = useMemo<ScanResult | null>(() => {
    if (activeRootKey === "all") return combinedResult;
    return scannedRoots[activeRootKey] ?? combinedResult;
  }, [activeRootKey, scannedRoots, combinedResult]);

  const current = stack.length > 0 ? stack[stack.length - 1] : result?.root ?? null;
  const actionScope = JSON.stringify([
    phase, activeRootKey, result?.jobId, mode,
    mode === "details" ? [current?.path, detailsFilter] : [railTab, filters],
  ]);
  const actionPaths = checkedPaths.scope === actionScope ? checkedPaths.paths : NO_ACTION_PATHS;
  const setActionPaths = (paths: Set<string>) => setCheckedPaths({ scope: actionScope, paths });
  useEffect(() => {
    setCheckedPaths((current) => current.scope === actionScope ? current : { scope: actionScope, paths: NO_ACTION_PATHS });
  }, [actionScope]);

  // One pass builds both lookups. Parent links make "where is this node"
  // O(depth) instead of a full-tree search on every click.
  const { nodesByPath, parentOf } = useMemo(() => {
    const byPath = new Map<string, ScanNode>();
    const parents = new Map<ScanNode, ScanNode | null>();
    if (!result) return { nodesByPath: byPath, parentOf: parents };
    const stack: Array<[ScanNode, ScanNode | null]> = [[result.root, null]];
    while (stack.length > 0) {
      const [node, parent] = stack.pop()!;
      parents.set(node, parent);
      if (node.path) byPath.set(node.path.toLowerCase(), node);
      for (const child of node.children) stack.push([child, node]);
    }
    return { nodesByPath: byPath, parentOf: parents };
    // treeVersion: lazily loaded folders are grafted into the same tree.
  }, [result, treeVersion]);

  const visibleTotals = useMemo(
    () => (result ? filteredTotals(result.root, filters) : { bytes: 0, files: 0 }),
    [result, filters],
  );
  const visibleLargest = useMemo(
    () => (result ? result.largestFiles.filter((file) => matchesFile(file, filters)) : []),
    [result, filters],
  );
  const shownLargest = visibleLargest.slice(0, 40);
  const visibleTypes = useMemo(() => {
    if (!result) return [];
    const extension = filters.extension.trim().replace(/^\./, "").toLocaleLowerCase();
    return result.extensionStats.filter((stat) => {
      if (filters.minSize > 0 && stat.size < filters.minSize) return false;
      if (extension && stat.extension.toLocaleLowerCase() !== extension) return false;
      if (filters.category !== "all" && categoryForExtension(stat.extension) !== filters.category) {
        return false;
      }
      return true;
    });
  }, [result, filters]);

  const persistTreeWidth = (width: number) => {
    try {
      window.localStorage.setItem("cyron.analyzer.treeWidth", String(width));
    } catch {
      // Persistence is optional.
    }
  };

  const applyTreeWidth = (next: number, persist = true) => {
    const width = clampTreeWidth(next);
    setTreeWidth(width);
    // Writing storage on every pointer move made dragging the splitter stutter.
    if (persist) persistTreeWidth(width);
    return width;
  };

  const runScan = async (target: string) => {
    const trimmed = target.trim();
    if (!trimmed) {
      setError({ message: "Choose a folder or drive before scanning.", retryable: false });
      return;
    }
    if (!isAbsoluteWindowsPath(trimmed)) {
      setError({
        message: "Enter an absolute Windows path, for example C:\\Users\\you\\Downloads.",
        retryable: false,
      });
      return;
    }

    // A second scan must stop the first one; otherwise two walks compete for disk.
    const previousJob = jobRef.current;
    if (previousJob) void api.cancelScan(previousJob).catch(() => undefined);

    const jobId = createJobId();
    jobRef.current = jobId;
    startedRef.current = performance.now();
    setPhase("scanning");
    setProgress(null);
    setError(null);
    setSelected(null);
    setStack([]);
    setElapsed(0);
    setCancelling(false);
    setAppliedOptions({
      includeHidden: settings.includeHidden,
      exclusions: settings.exclusions.length,
    });
    setLastPath(trimmed);
    setMode("map");

    try {
      const scan = await api.startScan(jobId, trimmed, {
        includeHidden: settings.includeHidden,
        exclusions: settings.exclusions,
        collectTree: true,
        maxDepth: 48,
        method: "auto",
      });
      if (!aliveRef.current || jobRef.current !== jobId) return;
      jobRef.current = null;
      setProgress(null);
      setCancelling(false);
      setScannedRoots((prev) => ({
        ...prev,
        [scan.rootPath]: scan,
      }));
      setActiveRootKey(scan.rootPath);
      setStack([scan.root]);
      setPath(scan.rootPath);
      setPhase("result");
    } catch (scanError) {
      if (!aliveRef.current || jobRef.current !== jobId) return;
      jobRef.current = null;
      setProgress(null);
      setCancelling(false);
      setPhase("idle");
      setError({ message: errorMessage(scanError), retryable: true });
    }
  };

  useEffect(() => {
    if (initialPath && !initialTriggered.current) {
      initialTriggered.current = true;
      if (initialMode) {
        setMode(initialMode);
      }
      void runScan(initialPath);
    }
  }, [initialPath, initialMode]);

  const cancel = () => {
    const jobId = jobRef.current;
    if (!jobId || cancelling) return;
    setCancelling(true);
    api.cancelScan(jobId).catch((cancelError: unknown) => {
      setCancelling(false);
      setError({ message: errorMessage(cancelError), retryable: false });
    });
  };

  const chooseFolder = async () => {
    try {
      const selection = await open({ directory: true, multiple: false, title: "Scan a folder" });
      const picked = Array.isArray(selection) ? selection[0] : selection;
      if (typeof picked !== "string" || !picked.trim()) return;
      const target = picked.trim();
      setPath(target);
      void runScan(target);
    } catch (pickerError) {
      setError({ message: errorMessage(pickerError), retryable: false });
    }
  };

  const reveal = async (target: string) => {
    if (!target) return;
    try {
      await api.revealPath(target);
    } catch (revealError) {
      setError({ message: errorMessage(revealError), retryable: false });
    }
  };

  const selectNode = (node: ScanNode) => {
    setSelected(node);
    setRailTab("selection");
  };

  const chainToNode = (node: ScanNode): ScanNode[] => {
    const start = parentOf.has(node) ? node : node.path ? nodesByPath.get(node.path.toLowerCase()) : undefined;
    if (!start) return [];
    const chain: ScanNode[] = [];
    let cursor: ScanNode | null | undefined = start;
    while (cursor) {
      chain.push(cursor);
      cursor = parentOf.get(cursor) ?? null;
    }
    return chain.reverse();
  };

  /** The scan a node belongs to, so its index can be queried. */
  const scanForPath = (path: string): ScanResult | null => {
    const lower = path.toLowerCase();
    let best: ScanResult | null = null;
    for (const scan of Object.values(scannedRoots)) {
      const root = scan.rootPath.toLowerCase().replace(/[\\/]+$/, "");
      if ((lower === root || lower.startsWith(`${root}\\`) || lower.startsWith(`${root}/`)) &&
        (!best || scan.rootPath.length > best.rootPath.length)) {
        best = scan;
      }
    }
    return best;
  };

  const queryContents = async (scan: ScanResult, node: ScanNode): Promise<ScanNode[]> => {
    const page = await api.queryDirectoryChildren({
      jobId: scan.jobId,
      dirPath: node.path,
      page: 1,
      pageSize: LAZY_PAGE_SIZE,
      sortField: "size",
      sortDir: "desc",
    });
    return page.entries.map((entry) => ({ ...entry, children: entry.children ?? [] }));
  };

  /**
   * Loads a summarized folder's contents. The directory-walk index answers
   * instantly; an MFT scan has no index, so a focused read-only walk of just
   * that folder fills it in. Its largest subfolders are prefetched so the
   * opened folder still draws nested.
   */
  const ensureContents = async (node: ScanNode): Promise<boolean> => {
    if (!canLoadContents(node)) return node.children.length > 0;
    const key = node.path.toLowerCase();
    if (loadingRef.current.has(key)) return false;
    loadingRef.current.add(key);
    setLoadingPath(node.path);
    try {
      const scan = scanForPath(node.path);
      let children: ScanNode[] = [];
      let fromIndex = false;
      if (scan && scan.method === "directory") {
        children = await queryContents(scan, node).catch(() => []);
        fromIndex = children.length > 0;
      }
      if (children.length === 0) {
        const focused = await api.startScan(createJobId(), node.path, {
          includeHidden: appliedOptions.includeHidden,
          exclusions: settings.exclusions,
          collectTree: true,
          maxDepth: 48,
          method: "directory",
        });
        children = focused.root.children;
      }
      if (!aliveRef.current) return false;
      node.children = children.sort((left, right) => (right.size || right.allocated) - (left.size || left.allocated));
      if (fromIndex && scan) {
        const prefetch = node.children.filter(canLoadContents).slice(0, LAZY_PREFETCH);
        await Promise.all(
          prefetch.map(async (child) => {
            const grand = await queryContents(scan, child).catch(() => []);
            if (grand.length > 0) child.children = grand;
          }),
        );
      }
      setTreeVersion((version) => version + 1);
      return node.children.length > 0;
    } catch (loadError) {
      if (aliveRef.current) setError({ message: errorMessage(loadError), retryable: false });
      return false;
    } finally {
      loadingRef.current.delete(key);
      if (aliveRef.current) setLoadingPath((current) => (current === node.path ? null : current));
    }
  };

  const drill = (node: ScanNode) => {
    if (node.kind !== "dir") return;
    const open = () => {
      const chain = chainToNode(node);
      if (chain.length) setStack(chain);
      setSelected(node);
    };
    if (node.children.length > 0) {
      open();
      return;
    }
    if (!canLoadContents(node)) return;
    void ensureContents(node).then((loaded) => {
      if (loaded) open();
    });
  };

  const selectTreeNode = (node: ScanNode) => {
    setSelected(node);
    setRailTab("selection");
    const chain = chainToNode(node);
    if (chain.length) {
      // Keep the selected item visible in the treemap by showing its parent
      // folder; the selection itself is highlighted there when it is a tile.
      setStack(chain.length > 1 ? chain.slice(0, -1) : chain);
    }
  };

  const selectFileParent = (filePath: string) => {
    // The deep tree is summarized, so the exact parent may be absent. Walk up
    // until a node the treemap actually contains is found instead of doing
    // nothing when a largest file is clicked.
    let parent = parentPath(filePath);
    while (parent) {
      const node = nodesByPath.get(parent.toLowerCase());
      if (node) {
        selectNode(node);
        return;
      }
      parent = parentPath(parent);
    }
    setSelected(null);
    setRailTab("selection");
  };

  const activeExclusions = settings.exclusions.length;

  const headerActions =
    phase === "scanning" ? (
      <Button
        variant="secondary"
        icon={cancelling ? undefined : <IconStop size={14} />}
        loading={cancelling}
        onClick={cancel}
      >
        {cancelling ? "Cancelling" : "Cancel scan"}
      </Button>
    ) : (
      <>
        <Button variant="primary" icon={<IconFolder size={15} />} onClick={() => void chooseFolder()}>
          Choose folder
        </Button>
        {result && (
          <div className="az-header-tools" role="group" aria-label="Scan results">
            <Button
              variant="ghost"
              size="sm"
              icon={<IconRefresh size={14} />}
              onClick={() => void runScan(lastPath || result.rootPath)}
            >
              Rescan
            </Button>
            <Button
              variant="ghost"
              size="sm"
              icon={<IconDownload size={14} />}
              onClick={() => exportScanCsv(result)}
              title="Export scan hierarchy as CSV"
            >
              CSV
            </Button>
            <Button
              variant="ghost"
              size="sm"
              icon={<IconDownload size={14} />}
              onClick={() => exportScanJson(result)}
              title="Export complete scan details as JSON"
            >
              JSON
            </Button>
          </div>
        )}
      </>
    );

  return (
    <>
      {embedded ? (
        <SectionHeader
          title="Disk space"
          description="Map disk usage with a read-only scan. Review selected items separately before recycling or permanent deletion."
          actions={headerActions}
        />
      ) : (
        <ViewHeader
          title="Disk space"
          description="Map disk usage with a read-only scan. Review selected items separately before recycling or permanent deletion."
          actions={headerActions}
        />
      )}
      <div className={cx("view-body", embedded && "view-body--embedded")}>
        {error && (
          <Banner
            tone="danger"
            actions={
              <>
                {error.retryable && lastPath && (
                  <Button size="sm" variant="ghost" onClick={() => void runScan(lastPath)}>
                    Retry scan
                  </Button>
                )}
                <Button size="sm" variant="ghost" onClick={() => setError(null)}>
                  Dismiss
                </Button>
              </>
            }
          >
            {error.message}
          </Banner>
        )}

        {phase === "scanning" && (
          <ScanningPanel progress={progress} elapsed={elapsed} options={appliedOptions} />
        )}

        {phase === "idle" && (
          <div className="az-start">
            <Panel
              title="Volumes"
              subtitle="Choose a drive to map everything on it."
              className="az-start__volumes"
              flush
            >
              {volumes.status === "loading" && (
                <div className="az-volume-list">
                  {[0, 1, 2].map((row) => (
                    <div className="az-volume az-volume--skeleton" key={row}>
                      <Skeleton width={34} height={34} />
                      <div className="stack">
                        <Skeleton width={150} height={12} />
                        <Skeleton width={220} height={9} />
                      </div>
                    </div>
                  ))}
                </div>
              )}
              {volumes.status === "error" && (
                <EmptyState
                  compact
                  icon={IconDrive}
                  title="Volumes could not be read"
                  description={volumes.error ?? "The desktop backend returned an error."}
                  action={
                    <Button size="sm" onClick={volumes.reload}>
                      Try again
                    </Button>
                  }
                />
              )}
              {volumes.status === "ready" && (volumes.data?.length ?? 0) === 0 && (
                <EmptyState
                  compact
                  icon={IconDrive}
                  title="No volumes found"
                  description="Windows did not report any mounted drives. You can still scan a folder by path."
                />
              )}
              {volumes.status === "ready" && (volumes.data?.length ?? 0) > 0 && (
                <div className="az-volume-list">
                  {volumes.data?.map((volume) => {
                    const used = Math.max(volume.total - volume.free, 0);
                    const ratio = volume.total > 0 ? used / volume.total : 0;
                    return (
                      <div className="az-volume" key={volume.mount}>
                        <span className="az-volume__icon">
                          <IconDrive size={17} />
                        </span>
                        <div className="az-volume__info">
                          <div className="az-volume__title">
                            <span className="az-volume__mount">{volume.mount}</span>
                            {volume.label && (
                              <span className="az-volume__label" title={volume.label}>
                                {volume.label}
                              </span>
                            )}
                            <span className="az-volume__kind">
                              {VOLUME_KIND[volume.kind] ?? "Drive"} · {volume.fileSystem || "unknown"}
                            </span>
                          </div>
                          <div className="az-volume__bar">
                            <ProgressBar value={ratio} label={`${volume.mount} usage`} />
                            <div className="az-volume__figures">
                              <span>{formatBytes(used)} used</span>
                              <span className="faint">{formatBytes(volume.free)} free</span>
                              <span className="faint">{formatBytes(volume.total)} total</span>
                            </div>
                          </div>
                        </div>
                        <Button size="sm" onClick={() => void runScan(volume.mount)}>
                          Scan
                        </Button>
                      </div>
                    );
                  })}
                </div>
              )}
            </Panel>

            <Panel title="Scan a folder" subtitle="Folders are measured recursively." className="az-start__path">
              <div className="az-path">
                <Button variant="primary" icon={<IconFolder size={15} />} onClick={() => void chooseFolder()}>
                  Choose folder…
                </Button>
                <form
                  className="az-path__form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void runScan(path);
                  }}
                >
                  <input
                    className="input az-path__input"
                    value={path}
                    onChange={(event) => setPath(event.target.value)}
                    placeholder={"C:\\Users\\you\\Downloads"}
                    aria-label="Folder path to scan"
                    spellCheck={false}
                    autoComplete="off"
                  />
                  <Button type="submit" disabled={!path.trim()}>
                    Scan
                  </Button>
                </form>
                <ul className="az-notes">
                  <li>Read-only: sizes come from filesystem metadata.</li>
                  <li>Junctions and symlinks are skipped, so loops and double counts are avoided.</li>
                  <li>
                    {activeExclusions > 0
                      ? `${formatCount(activeExclusions)} exclusion${activeExclusions === 1 ? "" : "s"} from Settings will be skipped.`
                      : "No folder exclusions are set in Settings."}{" "}
                    {settings.includeHidden
                      ? "Hidden and system files are included."
                      : "Hidden and system files are skipped."}
                  </li>
                </ul>
              </div>
            </Panel>
          </div>
        )}

        <AnalyzerActions scope={actionScope} selected={mode === "map" && railTab !== "largest" ? selected : undefined}
          paths={actionPaths} onSelectionChange={setActionPaths}
          disabled={phase !== "result" || (mode !== "map" && mode !== "details")}
          onChanged={() => {
            const root = result?.root.path ? result.rootPath : lastPath;
            setSelected(null);
            setPropertiesItem(null);
            setScannedRoots({});
            setStack([]);
            if (root) void runScan(root);
          }} />

        {phase === "result" && result && current && (
          <>
            {result.cancelled && (
              <Banner
                tone="caution"
                actions={
                  <Button size="sm" onClick={() => void runScan(lastPath || result.rootPath)}>
                    Scan again
                  </Button>
                }
              >
                <strong>Scan cancelled.</strong> These figures only cover what was measured before
                you stopped it; the tree is a partial snapshot, not a broken scan.
              </Banner>
            )}
            {result.errors.length > 0 && (
              <Banner tone="caution">
                <strong>
                  {formatCount(result.errors.length)} folder
                  {result.errors.length === 1 ? "" : "s"} could not be read.
                </strong>{" "}
                Sizes for those folders are incomplete.{" "}
                <span className="faint">{result.errors[0]}</span>
              </Banner>
            )}
            {result.truncated && (
              <Banner tone="info">
                This tree is summarized at the deepest levels so the view stays responsive. Sizes are
                still complete.
              </Banner>
            )}

            <div className="az-summary">
              <Stat label="Size" value={formatBytes(result.totalSize)} meta="sum of file sizes" />
              <Stat label="On disk" value={formatBytes(result.totalAllocated)} meta="space actually used" />
              <Stat label="Files" value={formatCount(result.fileCount)} />
              <Stat label="Folders" value={formatCount(result.dirCount)} />
              <Stat
                label="Linked files"
                value={formatCount(result.dedupedFiles)}
                meta="counted once"
              />
              <Stat
                label="Links skipped"
                value={formatCount(result.skippedReparse)}
                meta="junctions and symlinks"
              />
              <Stat label="Scan time" value={formatDuration(result.elapsedMs)} meta="elapsed" />
            </div>

            <p className="az-scan-note">
              {appliedOptions.includeHidden
                ? "Hidden and system files included"
                : "Hidden and system files skipped"}
              {appliedOptions.exclusions > 0 &&
                ` · ${formatCount(appliedOptions.exclusions)} exclusion${appliedOptions.exclusions === 1 ? "" : "s"} applied`}
              {" · "}Size is the sum of file sizes; on disk is the space Windows actually uses.
            </p>

            {Object.keys(scannedRoots).length > 1 && (
              <div className="az-drive-tabs" role="tablist" aria-label="Scanned drives">
                <button
                  type="button"
                  className={cx("az-drive-tab", activeRootKey === "all" && "is-active")}
                  onClick={() => {
                    setActiveRootKey("all");
                    setStack([]);
                  }}
                >
                  All Scanned Drives ({Object.keys(scannedRoots).length})
                </button>
                {Object.keys(scannedRoots).map((rootKey) => (
                  <button
                    key={rootKey}
                    type="button"
                    className={cx("az-drive-tab", activeRootKey === rootKey && "is-active")}
                    onClick={() => {
                      setActiveRootKey(rootKey);
                      if (scannedRoots[rootKey]) {
                        setStack([scannedRoots[rootKey].root]);
                      }
                    }}
                  >
                    <span>{rootKey}</span>
                    <span className="az-drive-tab__meta">
                      {formatBytes(scannedRoots[rootKey].totalSize)}
                    </span>
                  </button>
                ))}
              </div>
            )}

            <div className="az-modes">
              <Segmented
                size="sm"
                options={activeRootKey === "all" ? MODES.filter((item) => item.value === "map" || item.value === "details") : MODES}
                value={mode}
                onChange={(value) => setMode(value as AnalyzerMode)}
                ariaLabel="Analyzer mode"
              />
            </div>

            {mode === "details" && (
              <DetailedListing
                node={current}
                selectedPath={selected?.path ?? ""}
                filterText={detailsFilter}
                onFilterChange={setDetailsFilter}
                checked={actionPaths}
                onCheckedChange={setActionPaths}
                onSelect={setSelected}
                onDrill={drill}
                onReveal={reveal}
                onShowProperties={setPropertiesItem}
              />
            )}

            {mode === "duplicates" && (
              <DuplicatesPanel
                rootPath={result.rootPath}
                includeHidden={appliedOptions.includeHidden}
                exclusions={settings.exclusions}
              />
            )}

            {mode === "storage" && <StoragePanel result={result} />}

            {mode === "map" && (
              <>
                <AnalyzerFilterBar
                  filters={filters}
                  onChange={setFilters}
                  visible={visibleTotals}
                  total={{ bytes: result.totalSize, files: result.fileCount }}
                  method={result.method}
                  methodNote={result.methodNote}
                  treeOpen={treeOpen}
                  onToggleTree={() => setTreeOpen((open) => !open)}
                />

                <div
                  className={cx("az-split", treeOpen && "az-split--tree-open")}
                  style={{ "--az-tree-width": `${treeWidth}px` } as React.CSSProperties}
                >
                  <aside className="az-split__tree" aria-label="Folder tree">
                    <div className="az-tree-panel">
                      <div className="az-tree-panel__head">
                        <span>Folder tree</span>
                        <span className="az-tree-panel__meta">
                          {formatCount(visibleTotals.files)} files
                        </span>
                      </div>
                      <TreeView
                        root={result.root}
                        version={treeVersion}
                        onLoadContents={(node) => void ensureContents(node)}
                        selectedNode={selected}
                        currentPath={current.path}
                        filters={filters}
                        checked={railTab === "largest" ? undefined : actionPaths}
                        onCheckedChange={setActionPaths}
                        onSelect={selectTreeNode}
                        onDrill={drill}
                      />
                    </div>
                  </aside>

                  <div
                    className="az-split__divider"
                    role="separator"
                    aria-orientation="vertical"
                    aria-label="Resize folder tree"
                    aria-valuemin={TREE_WIDTH_MIN}
                    aria-valuemax={TREE_WIDTH_MAX}
                    aria-valuenow={treeWidth}
                    tabIndex={0}
                    onPointerDown={(event) => {
                      event.preventDefault();
                      const startX = event.clientX;
                      const startWidth = treeWidth;
                      const target = event.currentTarget;
                      target.setPointerCapture(event.pointerId);
                      let latest = startWidth;
                      let frame = 0;
                      const move = (moveEvent: PointerEvent) => {
                        const next = startWidth + moveEvent.clientX - startX;
                        cancelAnimationFrame(frame);
                        frame = requestAnimationFrame(() => {
                          latest = applyTreeWidth(next, false);
                        });
                      };
                      const stop = () => {
                        cancelAnimationFrame(frame);
                        persistTreeWidth(latest);
                        target.removeEventListener("pointermove", move);
                        target.removeEventListener("pointerup", stop);
                        target.removeEventListener("pointercancel", stop);
                      };
                      target.addEventListener("pointermove", move);
                      target.addEventListener("pointerup", stop);
                      target.addEventListener("pointercancel", stop);
                    }}
                    onKeyDown={(event) => {
                      if (event.key === "ArrowLeft") {
                        event.preventDefault();
                        applyTreeWidth(treeWidth - 16);
                      } else if (event.key === "ArrowRight") {
                        event.preventDefault();
                        applyTreeWidth(treeWidth + 16);
                      } else if (event.key === "Home") {
                        event.preventDefault();
                        applyTreeWidth(TREE_WIDTH_MIN);
                      } else if (event.key === "End") {
                        event.preventDefault();
                        applyTreeWidth(TREE_WIDTH_MAX);
                      }
                    }}
                  >
                    <span className="az-split__grip" aria-hidden="true" />
                  </div>

                  <div className="az-grid az-grid--split">
                    <div className="az-main">
                      <Panel
                        className="az-tree"
                  flush
                  title={
                    <nav className="az-breadcrumb" aria-label="Folder path">
                      {stack.map((node, index) => (
                        <span className="az-crumb-wrap" key={`${node.path}-${index}`}>
                          {index > 0 && <IconChevronRight size={12} className="az-crumb-sep" />}
                          <button
                            type="button"
                            className={cx("az-crumb", index === stack.length - 1 && "az-crumb--current")}
                            aria-current={index === stack.length - 1 ? "true" : undefined}
                            title={node.path || node.name}
                            onClick={() => {
                              setStack((previous) => previous.slice(0, index + 1));
                              setSelected(node);
                            }}
                          >
                            {node.name || node.path}
                          </button>
                        </span>
                      ))}
                    </nav>
                  }
                  actions={
                    <>
                      {loadingPath && (
                        <span className="az-loading" role="status">
                          <Spinner size={12} /> Reading {truncateMiddle(loadingPath, 36)}
                        </span>
                      )}
                      <span className="az-tree__count">
                        {formatCount(current.fileCount)} files
                      </span>
                      <Button
                        size="sm"
                        variant="ghost"
                        icon={<IconExternal size={14} />}
                        disabled={!current.path}
                        onClick={() => void reveal(current.path)}
                      >
                        Open in Explorer
                      </Button>
                    </>
                  }
                >
                  <div className="az-canvas">
                    <Treemap
                      node={current}
                      version={treeVersion}
                      selectedPath={selected?.path ?? ""}
                      onSelect={selectNode}
                      onDrill={drill}
                    />
                  </div>
                  <div className="az-legend">
                    {CATEGORY_ORDER.map((category) => (
                      <span className="az-legend__item" key={category}>
                        <span
                          className="az-legend__dot"
                          style={{ background: CATEGORY_COLOR[category] }}
                        />
                        {CATEGORY_LABEL[category]}
                      </span>
                    ))}
                    <span className="az-legend__item">
                      <span className="az-legend__dot az-legend__dot--folder" />
                      Folders
                    </span>
                  </div>
                </Panel>
              </div>

              <aside className="az-rail">
                <Panel flush className="az-rail-panel">
                  <div className="az-rail__tabs">
                    <Segmented
                      size="sm"
                      options={RAIL_TABS}
                      value={railTab}
                      onChange={setRailTab}
                      ariaLabel="Analyzer details"
                    />
                  </div>
                  <div
                    className={cx(
                      "az-rail__body",
                      railTab !== "selection" && "az-rail__body--flush",
                    )}
                  >
                    {railTab === "selection" && (
                      <SelectionDetails
                        node={selected ?? current}
                        viewNode={current}
                        totalSize={result.totalSize}
                        onDrill={drill}
                        onReveal={reveal}
                        onNavigateToCleaner={onNavigateToCleaner}
                      />
                    )}

                    {railTab === "largest" && (
                      <div className="az-list" role="list">
                        {visibleLargest.length === 0 && (
                          <EmptyState
                            compact
                            icon={IconDrive}
                            title="No large files"
                            description={
                              result.largestFiles.length === 0
                                ? "This scan did not record any sizable files."
                                : "No recorded large file matches the current filters."
                            }
                          />
                        )}
                        <BulkSelection label="Largest files" shown={shownLargest.length} count={actionPaths.size}
                          onToggleAll={() => setActionPaths(toggleShownRows(shownLargest.map((file) => file.path), actionPaths))} />
                        {shownLargest.map((file) => (
                          <div className="row az-largest-row" key={file.path}>
                          <RowCheckbox label={file.name} checked={actionPaths.has(file.path)}
                            onToggle={() => setActionPaths(toggleSelection(actionPaths, file.path))} />
                          <button
                            type="button"
                            className="az-list__row"
                            onClick={() => selectFileParent(file.path)}
                            title={`${file.path} — ${formatBytes(file.size)}`}
                          >
                            <span
                              className="az-row__dot"
                              style={{ background: CATEGORY_COLOR[categoryForFile(file.name)] }}
                            />
                            <span className="az-row__text">
                              <span className="az-row__name">{file.name}</span>
                              <span className="az-row__meta" title={file.path}>
                                {truncateMiddle(file.path, 46)}
                              </span>
                            </span>
                            <span className="az-row__size">{formatBytes(file.size)}</span>
                          </button>
                          </div>
                        ))}
                        {visibleLargest.length > 40 && (
                          <p className="az-list__foot">
                            Showing the 40 largest of {formatCount(visibleLargest.length)} matching
                            files. The backend returns the top 100 files from the walk.
                          </p>
                        )}
                      </div>
                    )}

                    {railTab === "types" && (
                      <div className="az-types" role="list">
                        {visibleTypes.length === 0 && (
                          <EmptyState
                            compact
                            icon={IconDrive}
                            title="No file types"
                            description={
                              result.extensionStats.length === 0
                                ? "Nothing measurable was found in this scan."
                                : "No recorded file type matches the current filters."
                            }
                          />
                        )}
                        {visibleTypes.map((stat) => {
                          const category = categoryForExtension(stat.extension);
                          const share = result.totalSize > 0 ? stat.size / result.totalSize : 0;
                          return (
                            <div className="az-type" key={stat.extension || "no-extension"}>
                              <span
                                className="az-row__dot"
                                style={{ background: CATEGORY_COLOR[category] }}
                              />
                              <span
                                className="az-type__name"
                                title={stat.extension ? `.${stat.extension}` : "no extension"}
                              >
                                {stat.extension ? `.${stat.extension}` : "no extension"}
                              </span>
                              <span className="az-type__count">{formatCount(stat.fileCount)} files</span>
                              <span className="az-type__size">{formatBytes(stat.size)}</span>
                              <span className="az-type__bar">
                                <span
                                  style={{
                                    width: `${Math.min(share * 100, 100)}%`,
                                    background: CATEGORY_COLOR[category],
                                  }}
                                />
                              </span>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </Panel>
              </aside>
                  </div>
                </div>
              </>
            )}
          </>
        )}
      </div>
      <ItemPropertiesDialog
        item={propertiesItem}
        onClose={() => setPropertiesItem(null)}
        onReveal={reveal}
      />
    </>
  );
}

function ScanningPanel({
  progress,
  elapsed,
  options,
}: {
  progress: ScanProgress | null;
  elapsed: number;
  options: { includeHidden: boolean; exclusions: number };
}) {
  return (
    <Panel className="az-scanning" title="Scanning" subtitle="Reading file metadata in the background.">
      <div className="az-scanning__body">
        <div className="az-scanning__path" title={progress?.currentDir ?? ""}>
          {progress?.currentDir ? truncateMiddle(progress.currentDir, 92) : "Starting scan…"}
        </div>
        <ProgressBar label="Scanning folders" />
        <div className="az-live" aria-busy="true">
          <div>
            <span className="stat__label">Files</span>
            <span className="az-live__value">{formatCount(progress?.files ?? 0)}</span>
          </div>
          <div>
            <span className="stat__label">Folders</span>
            <span className="az-live__value">{formatCount(progress?.dirs ?? 0)}</span>
          </div>
          <div>
            <span className="stat__label">Measured</span>
            <span className="az-live__value">{formatBytes(progress?.bytes ?? 0)}</span>
          </div>
          <div>
            <span className="stat__label">Elapsed</span>
            <span className="az-live__value">{formatDuration(elapsed)}</span>
          </div>
        </div>
        <p className="az-scan-options">
          {options.includeHidden
            ? "Hidden and system files included"
            : "Hidden and system files skipped"}
          {options.exclusions > 0 &&
            ` · ${formatCount(options.exclusions)} exclusion${options.exclusions === 1 ? "" : "s"} active`}
        </p>
        <p className="small muted">
          Large folders can take a while. The window stays responsive and you can cancel at any
          time.
        </p>
      </div>
    </Panel>
  );
}

interface SelectionProps {
  node: ScanNode;
  viewNode: ScanNode;
  totalSize: number;
  onDrill: (node: ScanNode) => void;
  onReveal: (path: string) => void;
  onNavigateToCleaner?: (targetId?: string) => void;
}

function SelectionDetails({
  node,
  viewNode,
  totalSize,
  onDrill,
  onReveal,
  onNavigateToCleaner,
}: SelectionProps) {
  const isView = node.path === viewNode.path;
  // Share percentages are always based on logical bytes; allocated bytes are
  // presented separately and must not substitute when logical size is zero.
  const logical = node.size;
  const viewTotal = viewNode.size;
  const denominator = isView ? totalSize : viewTotal;
  const share = denominator > 0 ? logical / denominator : 0;
  const canDrill = node.kind === "dir" && (node.children.length > 0 || canLoadContents(node)) && !isView;

  const [inspection, setInspection] = useState<CleanableInspection | null>(null);

  useEffect(() => {
    if (node.kind !== "dir" || !node.path) {
      setInspection(null);
      return;
    }
    let cancelled = false;
    api.inspectCleanableDirectory(node.path)
      .then((res) => {
        if (!cancelled) setInspection(res);
      })
      .catch(() => {
        if (!cancelled) setInspection(null);
      });
    return () => {
      cancelled = true;
    };
  }, [node.kind, node.path]);

  return (
    <div className="az-node">
      <div className="az-node__head">
        <span className={cx("badge", node.kind === "file" ? "badge--accent" : "badge--neutral")}>
          {KIND_LABEL[node.kind]}
        </span>
        {isView && <span className="az-node__hint">This view</span>}
      </div>
      <span className="az-node__name">{node.name}</span>
      <span className="az-node__path" title={node.path || undefined}>
        {node.path || "Synthetic group of smaller items"}
      </span>

      <KeyValue
        items={[
          { label: "Size", value: formatBytes(node.size) },
          { label: "On disk", value: formatBytes(node.allocated) },
          { label: isView ? "Share of scan" : "Share of view", value: formatPercent(share) },
          { label: "Files", value: formatCount(node.fileCount) },
          { label: "Folders", value: formatCount(node.dirCount) },
          { label: "Modified", value: formatDate(node.modified) },
        ]}
      />

      {inspection && inspection.isRecognized && (
        <div className="az-cleanable">
          <div className="az-cleanable__head">
            <Badge tone={inspection.risk === "protected" ? "caution" : inspection.risk === "safe" ? "safe" : "accent"}>
              {inspection.risk === "protected" ? "Protected folder" : "Cleanable cache"}
            </Badge>
            {inspection.toolLabel && <span className="small muted">{inspection.toolLabel}</span>}
          </div>
          <p className="small muted">{inspection.explanation}</p>
          {inspection.isCleanable && (
            <Button
              size="sm"
              variant="primary"
              icon={<IconCleaner size={13} />}
              onClick={() => onNavigateToCleaner?.(inspection.providerId ?? undefined)}
            >
              Review for Cleanup ({formatBytes(inspection.expectedReclaimableBytes)})
            </Button>
          )}
        </div>
      )}

      <div className="az-node__actions">
        {canDrill && (
          <Button size="sm" onClick={() => onDrill(node)}>
            Drill into folder
          </Button>
        )}
        {node.path && (
          <Button
            size="sm"
            variant="ghost"
            icon={<IconExternal size={13} />}
            onClick={() => onReveal(node.path)}
          >
            Open in Explorer
          </Button>
        )}
      </div>

      <div className="az-bar-block">
        <div className="spread small muted">
          <span>{isView ? "Share of scan" : "Share of this view"}</span>
          <span className="mono">{formatPercent(share)}</span>
        </div>
        <span className="az-share-bar">
          <span
            style={{
              width: `${Math.min(share * 100, 100)}%`,
              background:
                node.kind === "file" ? CATEGORY_COLOR[categoryForFile(node.name)] : "var(--accent)",
            }}
          />
        </span>
      </div>

      <p className="small faint">
        Sizes are logical unless marked on disk. Junctions and reparse points are never followed.
      </p>
    </div>
  );
}
