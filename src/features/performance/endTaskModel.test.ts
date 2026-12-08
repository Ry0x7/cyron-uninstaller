import { describe, expect, it } from "vitest";
import {
  executeFailedTerminal,
  expiredApprovalTerminal,
  identityChangedTerminal,
  prepareFailedTerminal,
  processGoneTerminal,
  terminalFromReport,
} from "./endTaskModel";
import type { EndTaskReport } from "../../lib/types";

function report(overrides: Partial<EndTaskReport> = {}): EndTaskReport {
  return {
    pid: 1412,
    name: "Code.exe",
    success: false,
    graceful: false,
    error: "The process was not ended.",
    outcome: "failed",
    ...overrides,
  };
}

describe("End task terminal states", () => {
  it("offers force only when Windows ignored the graceful close", () => {
    const terminal = terminalFromReport(
      report({
        outcome: "stillRunning",
        error: "Process did not exit after graceful close attempt. Force termination required.",
      }),
      "Code.exe",
    );
    expect(terminal.kind).toBe("stillRunning");
    expect(terminal.title).toBe("Code.exe is still running");
    expect(terminal.retry).toBe("force");
    expect(terminal.message).toContain("prepare a new approval");
  });

  it("offers a fresh approval after expiry", () => {
    const terminal = terminalFromReport(
      report({
        outcome: "expired",
        error: "The End task approval expired or was already used.",
      }),
      "Code.exe",
    );
    expect(terminal.kind).toBe("expired");
    expect(terminal.title).toBe("Approval expired");
    expect(terminal.retry).toBe("prepare");
  });

  it("never offers a retry for a process that is gone or changed identity", () => {
    const gone = terminalFromReport(
      report({ outcome: "processGone", error: "The process exited before the approval was used." }),
      "Code.exe",
    );
    expect(gone.title).toBe("Code.exe is no longer running");
    expect(gone.retry).toBeNull();

    const changed = terminalFromReport(
      report({ outcome: "identityChanged", error: "The executable behind this PID changed." }),
      "Code.exe",
    );
    expect(changed.title).toBe("This PID now belongs to another program");
    expect(changed.retry).toBeNull();
  });

  it("does not pretend a refused process can be retried", () => {
    const terminal = terminalFromReport(
      report({ outcome: "refused", error: "Windows protects this process." }),
      "csrss.exe",
    );
    expect(terminal.kind).toBe("refused");
    expect(terminal.title).toBe("csrss.exe cannot be ended");
    expect(terminal.retry).toBeNull();
  });

  it("lets a generic failure prepare a fresh approval", () => {
    const terminal = terminalFromReport(
      report({ outcome: "failed", error: "TerminateProcess failed for 1412: access denied" }),
      "Code.exe",
    );
    expect(terminal.kind).toBe("failed");
    expect(terminal.title).toBe("Code.exe was not ended");
    expect(terminal.retry).toBe("prepare");
    expect(terminal.message).toContain("cannot be tried again");
  });

  it("has explicit states for the client-side expiry, exit and prepare failures", () => {
    expect(expiredApprovalTerminal().retry).toBe("prepare");
    expect(processGoneTerminal("Code.exe").retry).toBeNull();
    expect(identityChangedTerminal("Code.exe").retry).toBeNull();
    expect(prepareFailedTerminal("The process is gone.").title).toBe(
      "A new approval could not be prepared",
    );
    expect(executeFailedTerminal("Code.exe", "State lock error").retry).toBe("prepare");
  });
});
