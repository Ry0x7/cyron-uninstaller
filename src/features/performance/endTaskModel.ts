import type { EndTaskOutcome, EndTaskReport } from "../../lib/types";

export type EndTaskTerminalKind = Exclude<EndTaskOutcome, "closed" | "forced">;
export type EndTaskRetry = "prepare" | "force";

export interface EndTaskTerminal {
  kind: EndTaskTerminalKind;
  title: string;
  message: string;
  retry: EndTaskRetry | null;
}

/** The approval ran out while the confirmation was open, before anything ran. */
export function expiredApprovalTerminal(): EndTaskTerminal {
  return {
    kind: "expired",
    title: "Approval expired",
    message:
      "The single-use approval expired before it was used. Nothing was ended. Prepare a new approval to try again.",
    retry: "prepare",
  };
}

/** The process disappeared before Cyron could act on it. */
export function processGoneTerminal(name: string): EndTaskTerminal {
  return {
    kind: "processGone",
    title: `${name} is no longer running`,
    message:
      "The process exited before the approval could be used. There is nothing left to close.",
    retry: null,
  };
}

/** The PID now names a different executable; ending it would target the wrong program. */
export function identityChangedTerminal(name: string): EndTaskTerminal {
  return {
    kind: "identityChanged",
    title: "This PID now belongs to another program",
    message: `${name} is no longer the process behind this PID, so Cyron did not end it.`,
    retry: null,
  };
}

/** A fresh approval could not be built, usually because the process is gone. */
export function prepareFailedTerminal(message: string): EndTaskTerminal {
  return {
    kind: "failed",
    title: "A new approval could not be prepared",
    message,
    retry: null,
  };
}

/** The execute command itself failed; the old approval has already been consumed. */
export function executeFailedTerminal(name: string, message: string): EndTaskTerminal {
  return {
    kind: "failed",
    title: `${name} was not ended`,
    message,
    retry: "prepare",
  };
}

/**
 * Every non-success report lands in a terminal state. The dialog never keeps an
 * `End task` button for a plan the server has already consumed.
 */
export function terminalFromReport(report: EndTaskReport, name: string): EndTaskTerminal {
  const message = report.error ?? "The process was not ended. Nothing else was changed.";
  switch (report.outcome) {
    case "stillRunning":
      return {
        kind: "stillRunning",
        title: `${name} is still running`,
        message: `${message} The approval was used; prepare a new approval to try again with force.`,
        retry: "force",
      };
    case "expired":
      return {
        kind: "expired",
        title: "Approval expired",
        message: report.error ?? expiredApprovalTerminal().message,
        retry: "prepare",
      };
    case "processGone":
      return {
        ...processGoneTerminal(name),
        message: report.error ?? processGoneTerminal(name).message,
      };
    case "identityChanged":
      return {
        ...identityChangedTerminal(name),
        message: report.error ?? identityChangedTerminal(name).message,
      };
    case "refused":
      return {
        kind: "refused",
        title: `${name} cannot be ended`,
        message: report.error ?? "Windows protects this process; Cyron will not end it.",
        retry: null,
      };
    case "failed":
    case "closed":
    case "forced":
      return {
        kind: "failed",
        title: `${name} was not ended`,
        message: `${message} The approval was used and cannot be tried again.`,
        retry: "prepare",
      };
  }
}
