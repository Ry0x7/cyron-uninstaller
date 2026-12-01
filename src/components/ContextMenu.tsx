import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { IconCopy, IconFolderOpen } from "./Icons";
import "./contextMenu.css";

export type MenuEntry =
  | { label: string; icon?: ReactNode; onSelect: () => void; danger?: boolean; disabled?: boolean }
  | "divider"
  | false
  | null
  | undefined;

/** Right-click state for a list: `open` goes on a row's `onContextMenu`. */
export function useContextMenu<T>() {
  const [menu, setMenu] = useState<{ x: number; y: number; target: T } | null>(null);
  const open = useCallback((event: ReactMouseEvent, target: T) => {
    event.preventDefault();
    event.stopPropagation();
    setMenu({ x: event.clientX, y: event.clientY, target });
  }, []);
  const close = useCallback(() => setMenu(null), []);
  return { menu, open, close };
}

/** Clipboard write that never throws; a blocked clipboard simply does nothing. */
export function copyText(text: string) {
  try {
    void navigator.clipboard.writeText(text).catch(() => {});
  } catch {
    // Clipboard unavailable.
  }
}

/** The two utilities every path-bearing row offers. */
export function pathEntries(path: string | null | undefined, noun = "path"): MenuEntry[] {
  if (!path) return [];
  return [
    {
      label: "Show in Explorer",
      icon: <IconFolderOpen size={14} />,
      onSelect: () => void api.revealPath(path).catch(() => {}),
    },
    { label: `Copy ${noun}`, icon: <IconCopy size={14} />, onSelect: () => copyText(path) },
  ];
}

/** Joins groups of entries with dividers, skipping empty groups. */
export function menuGroups(...groups: MenuEntry[][]): MenuEntry[] {
  const out: MenuEntry[] = [];
  for (const group of groups) {
    const real = group.filter(Boolean);
    if (real.length === 0) continue;
    if (out.length > 0) out.push("divider");
    out.push(...real);
  }
  return out;
}

interface ContextMenuProps {
  x: number;
  y: number;
  items: MenuEntry[];
  onClose: () => void;
  label?: string;
}

export function ContextMenu({ x, y, items, onClose, label = "Actions" }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  const entries = items.filter((item): item is Exclude<MenuEntry, "divider" | false | null | undefined> | "divider" =>
    Boolean(item),
  );

  // Keep the menu inside the window, measured after it renders.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      x: Math.max(4, Math.min(x, window.innerWidth - width - 4)),
      y: Math.max(4, Math.min(y, window.innerHeight - height - 4)),
    });
  }, [x, y, items.length]);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    const outside = (event: Event) => {
      if (!ref.current?.contains(event.target as Node)) onClose();
    };
    const dismiss = () => onClose();
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    window.addEventListener("blur", dismiss);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("blur", dismiss);
      previous?.focus?.();
    };
  }, [onClose]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const buttons = Array.from(ref.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const move = (index: number) => {
      event.preventDefault();
      buttons[(index + buttons.length) % buttons.length]?.focus();
    };
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === "ArrowDown") move(at + 1);
    else if (event.key === "ArrowUp") move(at < 0 ? -1 : at - 1);
    else if (event.key === "Home") move(0);
    else if (event.key === "End") move(-1);
    else if (event.key === "Tab") onClose();
  };

  if (entries.length === 0) return null;
  return createPortal(
    <div
      ref={ref}
      className="ctx-menu"
      role="menu"
      aria-label={label}
      style={{ top: pos.y, left: pos.x }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {entries.map((item, index) =>
        item === "divider" ? (
          <div key={`d${index}`} className="ctx-divider" role="separator" />
        ) : (
          <button
            key={`${item.label}${index}`}
            type="button"
            role="menuitem"
            className={item.danger ? "ctx-item ctx-item--danger" : "ctx-item"}
            disabled={item.disabled}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
          >
            <span className="ctx-item__icon" aria-hidden="true">
              {item.icon}
            </span>
            {item.label}
          </button>
        ),
      )}
    </div>,
    document.body,
  );
}
