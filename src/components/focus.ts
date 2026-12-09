/**
 * Returns focus to the control that opened a transient surface, or to a stable
 * page control when that control no longer exists. Never focuses a detached
 * node or the document body.
 */
export function restoreFocus(target: HTMLElement | null | undefined): void {
  if (
    target &&
    target !== document.body &&
    target !== document.documentElement &&
    target.isConnected
  ) {
    target.focus();
    return;
  }
  document.querySelector<HTMLElement>(".sidebar__brand")?.focus();
}
