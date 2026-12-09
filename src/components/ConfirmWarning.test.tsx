// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmWarning } from "./ConfirmWarning";
import { Banner, Button } from "./ui";

function DialogHarness({ busy = false }: { busy?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Delete permanently…
      </button>
      {open && (
        <ConfirmWarning
          shape="dialog"
          label="Confirm permanent deletion"
          busy={busy}
          onDismiss={() => setOpen(false)}
        >
          <Banner
            tone="danger"
            actions={
              <>
                <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
                  Cancel
                </Button>
                <Button size="sm" variant="danger" onClick={() => setOpen(false)}>
                  Delete permanently
                </Button>
              </>
            }
          >
            <strong>Permanently delete the batch from 10 Dec?</strong> 3 files will be
            unrecoverable.
          </Banner>
        </ConfirmWarning>
      )}
    </>
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("destructive confirmation", () => {
  it("opens from the keyboard as a focused, labelled alertdialog", async () => {
    const user = userEvent.setup();
    render(<DialogHarness />);

    await user.tab();
    const trigger = screen.getByRole("button", { name: "Delete permanently…" });
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    const dialog = screen.getByRole("alertdialog", { name: "Confirm permanent deletion" });

    expect(document.activeElement).toBe(dialog);
    expect(dialog.getAttribute("aria-describedby")).toBeTruthy();
    expect(dialog.textContent).toContain("3 files will be unrecoverable.");
  });

  it("dismisses with Escape and returns focus to the trigger", async () => {
    const user = userEvent.setup();
    render(<DialogHarness />);

    await user.tab();
    const trigger = screen.getByRole("button", { name: "Delete permanently…" });
    await user.keyboard("{Enter}");
    expect(screen.getByRole("alertdialog")).toBeTruthy();

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it("ignores Escape while the confirmation is busy", async () => {
    const user = userEvent.setup();
    render(<DialogHarness busy />);

    await user.tab();
    await user.keyboard("{Enter}");
    expect(screen.getByRole("alertdialog")).toBeTruthy();

    await user.keyboard("{Escape}");
    expect(screen.getByRole("alertdialog")).toBeTruthy();
  });

  it("announces an embedded warning as an alert and focuses it", () => {
    render(
      <ConfirmWarning shape="alert" label="Permanent deletion warning">
        <Banner tone="caution">This cannot be undone.</Banner>
      </ConfirmWarning>,
    );

    const alert = screen.getByRole("alert", { name: "Permanent deletion warning" });
    expect(document.activeElement).toBe(alert);
    expect(alert.getAttribute("aria-describedby")).toBeTruthy();
    expect(alert.textContent).toContain("This cannot be undone.");
  });

  it("scrolls without animation when reduced motion is requested", () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    window.matchMedia = vi.fn().mockReturnValue({ matches: true }) as unknown as typeof window.matchMedia;

    render(
      <ConfirmWarning shape="alert" label="Permanent deletion warning">
        <Banner tone="caution">This cannot be undone.</Banner>
      </ConfirmWarning>,
    );

    expect(scroll).toHaveBeenCalledWith({ block: "nearest", behavior: "auto" });
  });

  it("keeps the smooth movement for people who did not ask for reduced motion", () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    window.matchMedia = vi.fn().mockReturnValue({ matches: false }) as unknown as typeof window.matchMedia;

    render(
      <ConfirmWarning shape="alert" label="Permanent deletion warning">
        <Banner tone="caution">This cannot be undone.</Banner>
      </ConfirmWarning>,
    );

    expect(scroll).toHaveBeenCalledWith({ block: "nearest", behavior: "smooth" });
  });
});
