import { memo, useMemo } from "react";
import {
  IconChevronDown,
  IconCopy,
  IconExternal,
  IconFolder,
  IconInfo,
  IconSearch,
} from "../../components/Icons";
import { ContextMenu, copyText, useContextMenu } from "../../components/ContextMenu";
import { BulkSelection, RowCheckbox } from "../../components/BulkSelection";
import { toggleSelection } from "../../lib/cleanup";
import { formatBytes, formatCount, formatDate, formatPercent } from "../../lib/format";
import { useListPrefs } from "../../lib/listView";
import type { ScanNode } from "../../lib/types";
import { ANALYZER_PATH_LIMIT, canSelectAnalyzerNode } from "./AnalyzerActions";
import "./detailedListing.css";

export type ColumnKey = "name" | "size" | "allocated" | "percent" | "files" | "dirs" | "modified";

const COLUMN_KEYS: ColumnKey[] = ["name", "size", "allocated", "percent", "files", "dirs", "modified"];
const LIST_DEFAULTS = { sort: "size", dir: "desc", filter: "" } as const;

interface DetailedListingProps {
  node: ScanNode;
  selectedPath: string;
  filterText: string;
  onFilterChange: (value: string) => void;
  checked: Set<string>;
  onCheckedChange: (paths: Set<string>) => void;
  onSelect: (node: ScanNode) => void;
  onDrill: (node: ScanNode) => void;
  onReveal: (path: string) => void;
  onShowProperties: (node: ScanNode) => void;
}

export const DetailedListing = memo(function DetailedListing({
  node,
  selectedPath,
  filterText,
  onFilterChange,
  checked,
  onCheckedChange,
  onSelect,
  onDrill,
  onReveal,
  onShowProperties,
}: DetailedListingProps) {
  // Column and direction are remembered between visits; the filter text is not.
  const list = useListPrefs("analyzer-listing", LIST_DEFAULTS, { sorts: COLUMN_KEYS });
  const sortField = list.prefs.sort as ColumnKey;
  const sortAsc = list.prefs.dir === "asc";
  const rowMenu = useContextMenu<ScanNode>();

  const parentSize = node.size || 1;

  // Name starts ascending, numbers descending.
  const handleHeaderClick = (key: ColumnKey) => list.setSort(key, key === "name" ? "asc" : "desc");

  const items = useMemo(() => {
    let list = node.children.slice();
    if (filterText.trim()) {
      const q = filterText.trim().toLowerCase();
      list = list.filter((child) => child.name.toLowerCase().includes(q));
    }

    list.sort((a, b) => {
      // Folders first
      if (a.kind !== b.kind) {
        return a.kind === "dir" ? -1 : 1;
      }

      let diff = 0;
      switch (sortField) {
        case "name":
          diff = a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });
          break;
        case "allocated":
          diff = a.allocated - b.allocated;
          break;
        case "percent":
        case "size":
          diff = a.size - b.size;
          break;
        case "files":
          diff = a.fileCount - b.fileCount;
          break;
        case "dirs":
          diff = a.dirCount - b.dirCount;
          break;
        case "modified":
          diff = (a.modified ?? 0) - (b.modified ?? 0);
          break;
      }
      return sortAsc ? diff : -diff;
    });

    return list;
  }, [node.children, filterText, sortField, sortAsc]);

  const selectable = items.filter(canSelectAnalyzerNode);
  const limit = Math.min(selectable.length, ANALYZER_PATH_LIMIT);

  return (
    <div className="az-details-wrap">
      <div className="az-details-toolbar">
        <div className="az-details-search">
          <IconSearch size={14} className="az-details-search-icon" />
          <input
            type="search"
            placeholder="Filter files in this folder..."
            value={filterText}
            onChange={(e) => onFilterChange(e.target.value)}
            className="az-details-search-input"
            aria-label="Filter files in this folder"
          />
        </div>
        <div className="az-details-summary">
          {formatCount(items.length)} item{items.length === 1 ? "" : "s"} &middot;{" "}
          {formatBytes(items.reduce((acc, cur) => acc + cur.size, 0))}
        </div>
      </div>

      <BulkSelection label="Files and folders" shown={limit} count={checked.size}
        selectLabel={selectable.length > limit ? `Select first ${limit} shown` : undefined}
        onToggleAll={() => onCheckedChange(checked.size === limit
          ? new Set()
          : new Set(selectable.slice(0, limit).map((child) => child.path)))} />

      <div className="az-details-table-scroll">
        <table className="az-details-table" role="grid">
          <thead>
            <tr>
              <th className="az-col-check" aria-label="Include in cleanup" />
              <th
                className={`az-col-name ${sortField === "name" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("name")}
                aria-sort={sortField === "name" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>Name</span>
                {sortField === "name" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
              <th
                className={`az-col-size ${sortField === "size" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("size")}
                aria-sort={sortField === "size" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>Size</span>
                {sortField === "size" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
              <th
                className={`az-col-allocated ${sortField === "allocated" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("allocated")}
                aria-sort={sortField === "allocated" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>Allocated</span>
                {sortField === "allocated" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
              <th
                className={`az-col-percent ${sortField === "percent" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("percent")}
                aria-sort={sortField === "percent" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>% Parent</span>
                {sortField === "percent" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
              <th
                className={`az-col-files ${sortField === "files" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("files")}
                aria-sort={sortField === "files" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>Items</span>
                {sortField === "files" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
              <th
                className={`az-col-modified ${sortField === "modified" ? "is-sorted" : ""}`}
                onClick={() => handleHeaderClick("modified")}
                aria-sort={sortField === "modified" ? (sortAsc ? "ascending" : "descending") : undefined}
              >
                <span>Modified</span>
                {sortField === "modified" && (
                  <IconChevronDown
                    size={12}
                    className={`sort-chevron ${sortAsc ? "sort-chevron--asc" : ""}`}
                  />
                )}
              </th>
            </tr>
          </thead>
          <tbody>
            {items.length === 0 ? (
              <tr>
                <td colSpan={7} className="az-details-empty">
                  No items in this folder match the filter.
                </td>
              </tr>
            ) : (
              items.map((child, idx) => {
                const isSelected = child.path && selectedPath === child.path;
                const ratio = parentSize > 0 ? child.size / parentSize : 0;
                return (
                  <tr
                    key={child.path || `${child.name}-${idx}`}
                    className={`az-details-row ${isSelected ? "is-selected" : ""}`}
                    tabIndex={child.path ? 0 : undefined}
                    aria-selected={Boolean(isSelected)}
                    onKeyDown={(event) => {
                      if (event.key === " " || event.key === "Enter") {
                        event.preventDefault();
                        onSelect(child);
                      }
                      if (event.key === "ArrowRight" && child.kind === "dir") onDrill(child);
                    }}
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelect(child);
                    }}
                    onDoubleClick={() => {
                      if (child.kind === "dir") {
                        onDrill(child);
                      }
                    }}
                    onContextMenu={(e) => {
                      onSelect(child);
                      rowMenu.open(e, child);
                    }}
                  >
                    <td className="az-col-check">
                      {canSelectAnalyzerNode(child) && <RowCheckbox label={child.name}
                        checked={checked.has(child.path)}
                        disabled={checked.size >= ANALYZER_PATH_LIMIT && !checked.has(child.path)}
                        onToggle={() => onCheckedChange(toggleSelection(checked, child.path))} />}
                    </td>
                    <td className="az-col-name">
                      <div className="az-name-cell">
                        <span className={`az-item-icon az-item-icon--${child.kind}`}>
                          {child.kind === "dir" ? <IconFolder size={14} /> : "·"}
                        </span>
                        <span className="az-item-title" title={child.path || child.name}>
                          {child.name}
                        </span>
                      </div>
                    </td>
                    <td className="az-col-size">{formatBytes(child.size)}</td>
                    <td className="az-col-allocated">{formatBytes(child.allocated)}</td>
                    <td className="az-col-percent">
                      <div className="az-percent-cell">
                        <span className="az-percent-bar-wrap">
                          <span
                            className="az-percent-bar"
                            style={{ width: `${Math.min(100, ratio * 100).toFixed(1)}%` }}
                          />
                        </span>
                        <span className="az-percent-label">{formatPercent(ratio)}</span>
                      </div>
                    </td>
                    <td className="az-col-files">
                      {child.kind === "dir" ? formatCount(child.fileCount) : "—"}
                    </td>
                    <td className="az-col-modified">
                      {child.modified ? formatDate(child.modified) : "—"}
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      {rowMenu.menu && (
        <ContextMenu
          x={rowMenu.menu.x}
          y={rowMenu.menu.y}
          label="Item actions"
          onClose={rowMenu.close}
          items={[
            rowMenu.menu.target.kind === "dir" && {
              label: "Drill into folder",
              icon: <IconFolder size={14} />,
              onSelect: () => onDrill(rowMenu.menu!.target),
            },
            ...(rowMenu.menu.target.path
              ? [
                  {
                    label: "Show in Explorer",
                    icon: <IconExternal size={14} />,
                    onSelect: () => onReveal(rowMenu.menu!.target.path),
                  },
                  {
                    label: "Copy full path",
                    icon: <IconCopy size={14} />,
                    onSelect: () => copyText(rowMenu.menu!.target.path),
                  },
                ]
              : []),
            {
              label: "Properties",
              icon: <IconInfo size={14} />,
              onSelect: () => onShowProperties(rowMenu.menu!.target),
            },
          ]}
        />
      )}
    </div>
  );
});
