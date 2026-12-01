import type { ReactNode } from "react";
import { formatCount } from "../lib/format";
import { copyText } from "./ContextMenu";
import { Button } from "./ui";

interface BulkSelectionProps {
  label: string;
  shown: number;
  count: number;
  onToggleAll: () => void;
  disabled?: boolean;
  selectLabel?: string;
  children?: ReactNode;
}

export function BulkSelection({ label, shown, count, onToggleAll, disabled, selectLabel, children }: BulkSelectionProps) {
  if (!shown) return null;
  return (
    <div className="row bulk-selection" role="group" aria-label={label}>
      <Button size="sm" variant="ghost" disabled={disabled} onClick={onToggleAll}>
        {count === shown ? "Deselect all shown" : selectLabel ?? "Select all shown"}
      </Button>
      <span className="small muted" aria-live="polite">{formatCount(count)} selected</span>
      {children}
    </div>
  );
}

export function CopySelection({ values, label }: { values: readonly string[]; label: string }) {
  return (
    <Button size="sm" variant="ghost" disabled={!values.length}
      onClick={() => copyText([...new Set(values)].join("\r\n"))}>
      {label}
    </Button>
  );
}

export function RowCheckbox({ label, checked, disabled, onToggle }: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onToggle: () => void;
}) {
  return (
    <input type="checkbox" className="bulk-row-check" aria-label={`Select ${label}`}
      checked={checked} disabled={disabled} onChange={onToggle}
      onClick={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => event.stopPropagation()} />
  );
}
