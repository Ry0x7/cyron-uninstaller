import { IconStop } from "../../components/Icons";
import { Banner, Button, Modal, cx } from "../../components/ui";
import type { EndTaskTerminal } from "./endTaskModel";
import type { EndTaskDialogState, EndTaskResult } from "./endTaskController";

function expiryTime(seconds: number): string {
  return new Date(seconds * 1000).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

function terminalTone(terminal: EndTaskTerminal): "caution" | "danger" {
  return terminal.kind === "expired" || terminal.kind === "stillRunning" ? "caution" : "danger";
}

export function EndTaskNotice({
  result,
  onDismiss,
}: {
  result: EndTaskResult | null;
  onDismiss: () => void;
}) {
  return (
    <div aria-live="polite">
      {result && (
        <Banner
          tone={result.tone}
          actions={
            <Button size="sm" variant="ghost" onClick={onDismiss}>
              Dismiss
            </Button>
          }
        >
          {result.message}
        </Banner>
      )}
    </div>
  );
}

export function EndTaskDialog({ dialog }: { dialog: EndTaskDialogState }) {
  const { target, terminal, force, ending, retrying } = dialog;
  const retryMode = terminal?.retry ?? null;

  return (
    <Modal
      open={target !== null}
      title={terminal ? terminal.title : target ? `End ${target.name}?` : "End task"}
      subtitle={
        target ? `PID ${target.pid} · ${target.path ?? "path unavailable"}` : undefined
      }
      onClose={dialog.close}
      maxWidth={520}
      footer={
        terminal ? (
          <>
            <Button variant="secondary" onClick={dialog.close} disabled={retrying}>
              Close
            </Button>
            {retryMode && (
              <Button
                variant={retryMode === "force" ? "danger" : "primary"}
                icon={retryMode === "force" ? <IconStop size={13} /> : undefined}
                loading={retrying}
                onClick={() => void dialog.retry(retryMode)}
              >
                {retryMode === "force" ? "Try again with force" : "Prepare a new approval"}
              </Button>
            )}
          </>
        ) : (
          <>
            <Button variant="secondary" onClick={dialog.close} disabled={ending}>
              Cancel
            </Button>
            <Button
              variant="danger"
              icon={<IconStop size={13} />}
              loading={ending}
              onClick={() => void dialog.confirm()}
            >
              End task
            </Button>
          </>
        )
      }
    >
      {terminal ? (
        <div className="procs-end">
          <Banner tone={terminalTone(terminal)}>{terminal.message}</Banner>
          <p className="procs-end__note">
            The previous approval is no longer usable.{" "}
            {retryMode === "force"
              ? "Try again with force creates a fresh single-use approval for this process."
              : retryMode === "prepare"
                ? "Prepare a new approval creates a fresh single-use approval for this process."
                : "Close this dialog to return to the process table."}
          </p>
        </div>
      ) : (
        target && (
          <div className="procs-end">
            <p className="procs-end__lead">
              {target.hasWindow ? (
                <>
                  Cyron will ask <strong>{target.name}</strong> to close. Unsaved work in this
                  program can be lost.
                </>
              ) : (
                <>
                  <strong>{target.name}</strong> has no window to ask to close, so Cyron will
                  terminate it. Unsaved work in this program can be lost.
                </>
              )}
            </p>
            <dl className="procs-end__meta">
              <div>
                <dt>Process</dt>
                <dd className="mono">{target.name}</dd>
              </div>
              <div>
                <dt>PID</dt>
                <dd className="mono">{target.pid}</dd>
              </div>
              <div>
                <dt>Window</dt>
                <dd>
                  {target.hasWindow
                    ? "Visible — a normal close will be attempted"
                    : "None — Windows cannot ask it to close"}
                </dd>
              </div>
              <div>
                <dt>Approval</dt>
                <dd>Single use, expires at {expiryTime(target.expiresAt)}</dd>
              </div>
            </dl>
            <label className={cx("procs-end__force", !target.hasWindow && "is-fixed")}>
              <input
                type="checkbox"
                checked={force}
                disabled={!target.hasWindow || ending}
                onChange={(event) => dialog.setForce(event.target.checked)}
              />
              <span>
                <strong>Force if it does not close</strong>
                <small>
                  {target.hasWindow
                    ? "Without this, Cyron only asks the program to close and reports back if it stays open."
                    : "A process without a window has no graceful close, so ending it means terminating it."}
                </small>
              </span>
            </label>
            <p className="procs-end__note">
              Cyron rechecks that this PID still belongs to the same executable and start time
              immediately before acting. Protected Windows processes are refused.
            </p>
          </div>
        )
      )}
    </Modal>
  );
}
