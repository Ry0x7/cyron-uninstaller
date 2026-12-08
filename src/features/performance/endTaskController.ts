import { useCallback, useEffect, useState } from "react";
import { api, errorMessage } from "../../lib/api";
import type { EndTaskPlanPreview, LiveProcess } from "../../lib/types";
import {
  executeFailedTerminal,
  expiredApprovalTerminal,
  identityChangedTerminal,
  prepareFailedTerminal,
  processGoneTerminal,
  terminalFromReport,
  type EndTaskRetry,
  type EndTaskTerminal,
} from "./endTaskModel";

export interface EndTaskResult {
  tone: "safe" | "danger";
  message: string;
}

/** Everything the confirmation dialog needs; the table never sees these. */
export interface EndTaskDialogState {
  target: EndTaskPlanPreview | null;
  terminal: EndTaskTerminal | null;
  force: boolean;
  ending: boolean;
  retrying: boolean;
  setForce: (force: boolean) => void;
  close: () => void;
  confirm: () => Promise<void>;
  retry: (mode: EndTaskRetry) => Promise<void>;
}

export interface EndTaskController {
  preparingPid: number | null;
  result: EndTaskResult | null;
  begin: (process: LiveProcess) => void;
  dismissResult: () => void;
  dialog: EndTaskDialogState;
}

export function isProtectedProcess(process: LiveProcess): boolean {
  return process.isCritical || process.isCyron;
}

/**
 * The single owner of the End task approval lifecycle: preparing a plan,
 * consuming it, expiry, the process-gone/identity checks, force retry and the
 * terminal outcome. The process table only calls `begin` and renders the
 * dialog/notice this hook returns.
 */
export function useEndTask(processes: LiveProcess[] | null): EndTaskController {
  const [target, setTarget] = useState<EndTaskPlanPreview | null>(null);
  const [terminal, setTerminal] = useState<EndTaskTerminal | null>(null);
  const [result, setResult] = useState<EndTaskResult | null>(null);
  const [force, setForce] = useState(false);
  const [preparingPid, setPreparingPid] = useState<number | null>(null);
  const [ending, setEnding] = useState(false);
  const [retrying, setRetrying] = useState(false);

  const begin = useCallback(async (process: LiveProcess) => {
    if (isProtectedProcess(process)) return;
    setPreparingPid(process.pid);
    setResult(null);
    setTerminal(null);
    try {
      const preview = await api.prepareEndTask(process.pid);
      setTarget(preview);
      setForce(!preview.hasWindow);
      if (preview.expiresAt * 1000 <= Date.now()) {
        setTerminal(expiredApprovalTerminal());
      }
    } catch (caught) {
      setResult({ tone: "danger", message: errorMessage(caught) });
    } finally {
      setPreparingPid(null);
    }
  }, []);

  const close = useCallback(() => {
    if (ending || retrying) return;
    setTarget(null);
    setTerminal(null);
  }, [ending, retrying]);

  const confirm = useCallback(async () => {
    if (!target || ending || terminal) return;
    setEnding(true);
    try {
      const report = await api.executeEndTask(target.planId, force);
      if (report.success) {
        setResult({
          tone: "safe",
          message: `${report.name} (PID ${report.pid}) ${report.graceful ? "closed normally" : "was ended"}.`,
        });
        setTarget(null);
        setTerminal(null);
      } else {
        // The server consumed the approval before acting. The dialog must become
        // terminal; an End task button here could only ever fail.
        setTerminal(terminalFromReport(report, target.name));
      }
    } catch (caught) {
      setTerminal(executeFailedTerminal(target.name, errorMessage(caught)));
    } finally {
      setEnding(false);
    }
  }, [target, force, ending, terminal]);

  const retry = useCallback(
    async (mode: EndTaskRetry) => {
      if (!target || retrying) return;
      const retryTarget = target;
      setRetrying(true);
      try {
        const preview = await api.prepareEndTask(retryTarget.pid);
        setTarget(preview);
        setForce(mode === "force" || !preview.hasWindow);
        setTerminal(preview.expiresAt * 1000 <= Date.now() ? expiredApprovalTerminal() : null);
      } catch (caught) {
        setTerminal(prepareFailedTerminal(errorMessage(caught)));
      } finally {
        setRetrying(false);
      }
    },
    [target, retrying],
  );

  // Leaving the confirmation open past the approval window must end the dialog,
  // not leave a button that the server will refuse.
  useEffect(() => {
    if (!target || terminal || ending || retrying) return;
    const remaining = target.expiresAt * 1000 - Date.now();
    if (remaining <= 0) {
      setTerminal(expiredApprovalTerminal());
      return;
    }
    const timer = window.setTimeout(() => setTerminal(expiredApprovalTerminal()), remaining);
    return () => window.clearTimeout(timer);
  }, [target, terminal, ending, retrying]);

  // A process can exit while the confirmation is open. Watching the live sample
  // closes the loop without waiting for a failed execute.
  useEffect(() => {
    if (!target || terminal || ending || retrying || !processes) return;
    const tracked = processes.find((process) => process.pid === target.pid);
    if (!tracked) {
      setTerminal(processGoneTerminal(target.name));
      return;
    }
    if (
      tracked.path &&
      target.path &&
      tracked.path.toLocaleLowerCase() !== target.path.toLocaleLowerCase()
    ) {
      setTerminal(identityChangedTerminal(target.name));
    }
  }, [processes, target, terminal, ending, retrying]);

  return {
    preparingPid,
    result,
    begin,
    dismissResult: () => setResult(null),
    dialog: {
      target,
      terminal,
      force,
      ending,
      retrying,
      setForce,
      close,
      confirm,
      retry,
    },
  };
}
