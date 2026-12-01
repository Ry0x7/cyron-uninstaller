import { Button, IconButton, SearchField, Segmented, Select } from "./ui";
import { IconChevronDown, IconChevronUp } from "./Icons";
import type { SortDir } from "../lib/listView";
import "./listToolbar.css";

interface Option {
  value: string;
  label: string;
}

interface ListToolbarProps {
  /** Omit `onQuery` for lists with nothing meaningful to search. */
  query?: string;
  onQuery?: (value: string) => void;
  placeholder?: string;
  sorts: Option[];
  sort: string;
  dir: SortDir;
  onSort: (value: string) => void;
  onToggleDir: () => void;
  filters?: Array<Option & { count?: number }>;
  filter?: string;
  onFilter?: (value: string) => void;
  filterLabel?: string;
  shown: number;
  total: number;
  /** Shown only when sort or filter differs from the default. */
  onReset?: () => void;
}

/** Search, filter chips, sort and direction for a list, with a live "x of y" count. */
export function ListToolbar({
  query = "",
  onQuery,
  placeholder = "Search",
  sorts,
  sort,
  dir,
  onSort,
  onToggleDir,
  filters,
  filter,
  onFilter,
  filterLabel = "Filter",
  shown,
  total,
  onReset,
}: ListToolbarProps) {
  return (
    <div className="list-toolbar" role="toolbar" aria-label="Search, filter and sort">
      {onQuery && (
        <SearchField
          className="list-toolbar__search"
          value={query}
          onChange={onQuery}
          placeholder={placeholder}
        />
      )}
      {filters && filter !== undefined && onFilter && (
        <Segmented size="sm" ariaLabel={filterLabel} options={filters} value={filter} onChange={onFilter} />
      )}
      <div className="list-toolbar__sort">
        <Select ariaLabel="Sort by" value={sort} onChange={onSort} options={sorts} />
        <IconButton
          label={dir === "asc" ? "Ascending. Switch to descending" : "Descending. Switch to ascending"}
          onClick={onToggleDir}
        >
          {dir === "asc" ? <IconChevronUp size={14} /> : <IconChevronDown size={14} />}
        </IconButton>
      </div>
      <span className="list-toolbar__count" aria-live="polite">
        {shown === total ? `${total} shown` : `${shown} of ${total}`}
      </span>
      {onReset && (
        <Button size="sm" variant="ghost" onClick={onReset}>
          Reset
        </Button>
      )}
    </div>
  );
}
