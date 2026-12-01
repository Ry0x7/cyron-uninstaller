import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorMessage } from "./api";
import type { StartupItem } from "./types";

type StartupTarget = Pick<StartupItem, "id" | "name" | "enabled" | "canToggle" | "isProtected">;

export async function setSelectedStartupItems(items: readonly StartupTarget[], enabled: boolean) {
  const targets = items.filter((item) => item.canToggle && !item.isProtected && item.enabled !== enabled);
  if (!targets.length) return null;
  const verb = enabled ? "Enable" : "Disable";
  const names = targets.slice(0, 12).map((item) => item.name).join("\n");
  const more = targets.length > 12 ? `\n…and ${targets.length - 12} more.` : "";
  const confirmed = await ask(
    `${verb} ${targets.length} ${targets.length === 1 ? "entry" : "entries"} at startup?\n\n${names}${more}`,
    { title: `${verb} at startup?`, kind: "warning", okLabel: verb, cancelLabel: "Cancel" },
  );
  if (!confirmed) return null;

  const updated: StartupItem[] = [];
  const errors: string[] = [];
  for (const item of targets) {
    try {
      updated.push(await api.setStartupItemEnabled(item.id, enabled));
    } catch (error) {
      errors.push(`${item.name}: ${errorMessage(error)}`);
    }
  }
  return { updated, errors };
}
