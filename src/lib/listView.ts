import { useCallback, useEffect, useState } from "react";
import { toggleSelection } from "./cleanup";

export function selectedRows<T>(rows: readonly T[], key: (row: T) => string, checked: ReadonlySet<string>): T[] {
  return rows.filter((row) => checked.has(key(row)));
}

export function toggleShownRows(shown: readonly string[], checked: ReadonlySet<string>): Set<string> {
  return shown.every((id) => checked.has(id)) ? new Set() : new Set(shown);
}

export function useBulkSelection<T>(rows: readonly T[], key: (row: T) => string) {
  const [checked, setChecked] = useState(() => new Set<string>());
  const selected = checked.size ? selectedRows(rows, key, checked) : [];
  return {
    checked,
    selected,
    clear: () => setChecked(new Set()),
    toggle: (row: T) => setChecked((current) => toggleSelection(current, key(row))),
    controls: {
      shown: rows.length,
      count: selected.length,
      onToggleAll: () => setChecked((current) => toggleShownRows(rows.map(key), current)),
    },
  };
}

export type SortDir = "asc" | "desc";

/** What a list view remembers between visits. Search text is deliberately not saved. */
export interface ListPrefs {
  sort: string;
  dir: SortDir;
  filter: string;
}

export type SortValue = string | number | null | undefined;

function isEmpty(value: SortValue): value is null | undefined | "" {
  return value === null || value === undefined || value === "";
}

/**
 * Stable sort. Rows with no value for the key always sort last, in either direction,
 * so "Size: smallest first" does not bury every row without a size at the top.
 */
export function sortRows<T>(rows: readonly T[], key: (row: T) => SortValue, dir: SortDir): T[] {
  const sign = dir === "asc" ? 1 : -1;
  return rows
    .map((row, index) => ({ row, index, value: key(row) }))
    .sort((a, b) => {
      const aEmpty = isEmpty(a.value);
      const bEmpty = isEmpty(b.value);
      if (aEmpty || bEmpty) return aEmpty === bEmpty ? a.index - b.index : aEmpty ? 1 : -1;
      const order =
        typeof a.value === "number" && typeof b.value === "number"
          ? a.value - b.value
          : String(a.value).localeCompare(String(b.value), undefined, {
              numeric: true,
              sensitivity: "base",
            });
      return order * sign || a.index - b.index;
    })
    .map((entry) => entry.row);
}

/** True when every whitespace-separated term appears in at least one field. */
export function matchesQuery(query: string, ...fields: Array<string | null | undefined>): boolean {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return true;
  const haystack = fields.filter(Boolean).join("\n").toLowerCase();
  return terms.every((term) => haystack.includes(term));
}

/** Restores saved prefs only when every field is still valid; anything else falls back. */
export function readPrefs(
  raw: string | null,
  defaults: ListPrefs,
  allowed: { sorts: readonly string[]; filters?: readonly string[] },
): ListPrefs {
  if (!raw) return defaults;
  try {
    const parsed = JSON.parse(raw) as Partial<ListPrefs>;
    return {
      sort: typeof parsed.sort === "string" && allowed.sorts.includes(parsed.sort) ? parsed.sort : defaults.sort,
      dir: parsed.dir === "asc" || parsed.dir === "desc" ? parsed.dir : defaults.dir,
      filter:
        typeof parsed.filter === "string" && (allowed.filters ?? []).includes(parsed.filter)
          ? parsed.filter
          : defaults.filter,
    };
  } catch {
    return defaults;
  }
}

/**
 * Sort and filter state for one list view, remembered locally under `cyron.view.<id>.v1`.
 * A blocked or full localStorage never breaks the view; it just forgets.
 */
export function useListPrefs(
  id: string,
  defaults: ListPrefs,
  allowed: { sorts: readonly string[]; filters?: readonly string[] },
) {
  const storageKey = `cyron.view.${id}.v1`;
  const [prefs, setPrefs] = useState<ListPrefs>(() => {
    try {
      return readPrefs(window.localStorage.getItem(storageKey), defaults, allowed);
    } catch {
      return defaults;
    }
  });

  useEffect(() => {
    try {
      window.localStorage.setItem(storageKey, JSON.stringify(prefs));
    } catch {
      // Remembering is a convenience only.
    }
  }, [storageKey, prefs]);

  /** Picking the active column flips its direction; a new column starts at `firstDir`. */
  const setSort = useCallback((sort: string, firstDir: SortDir = "asc") => {
    setPrefs((current) =>
      current.sort === sort
        ? { ...current, dir: current.dir === "asc" ? "desc" : "asc" }
        : { ...current, sort, dir: firstDir },
    );
  }, []);
  const toggleDir = useCallback(
    () => setPrefs((current) => ({ ...current, dir: current.dir === "asc" ? "desc" : "asc" })),
    [],
  );
  const setFilter = useCallback((filter: string) => setPrefs((current) => ({ ...current, filter })), []);
  const reset = useCallback(() => setPrefs(defaults), [defaults]);
  const isDefault =
    prefs.sort === defaults.sort && prefs.dir === defaults.dir && prefs.filter === defaults.filter;

  return { prefs, setSort, toggleDir, setFilter, reset, isDefault };
}
