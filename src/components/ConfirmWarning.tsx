import { useEffect, useId, useRef, type ReactNode, type RefObject } from "react";
import { restoreFocus } from "./focus";

interface ConfirmWarningBase {
  label: string;
  children: ReactNode;
}

interface ConfirmWarningDialogProps extends ConfirmWarningBase {
  shape: "dialog";
  onDismiss: () => void;
  busy?: boolean;
  /** A trigger that remounts when the confirmation closes, such as a replaced action. */
  returnFocus?: RefObject<HTMLElement | null>;
}

interface ConfirmWarningAlertProps extends ConfirmWarningBase {
  shape: "alert";
}

type ConfirmWarningProps = ConfirmWarningDialogProps | ConfirmWarningAlertProps;

/**
 * One accessible host for a destructive confirmation.
 *
 * `dialog` is the inline shape used by Recovery: a labelled alertdialog that
 * takes focus, owns Escape and returns focus to the control that opened it.
 *
 * `alert` is the shape used inside an existing Drawer or Modal: the warning is
 * announced and focused, while the parent dialog keeps ownership of Escape and
 * of restoring focus when the review closes.
 */
export function ConfirmWarning(props: ConfirmWarningProps) {
  const { shape, label, children } = props;
  const dialog = shape === "dialog" ? props : null;
  const busy = dialog?.busy ?? false;
  const onDismiss = dialog?.onDismiss;
  const returnFocus = dialog?.returnFocus;
  const hostRef = useRef<HTMLDivElement>(null);
  const bodyId = useId();

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const previous =
      shape === "dialog" && document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;

    // Move the warning into focus. Focus itself scrolls it into view; the
    // explicit call keeps the placement predictable and never animates for a
    // person who asked for reduced motion.
    host.focus({ preventScroll: true });
    const reduceMotion =
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    host.scrollIntoView?.({
      block: "nearest",
      behavior: reduceMotion ? "auto" : "smooth",
    });

    return () => {
      if (shape !== "dialog") return;
      const restore = () => restoreFocus(returnFocus?.current ?? previous);
      // A replaced trigger remounts on the render that closes the confirmation;
      // wait one frame so focus can land on the new node.
      if (returnFocus) {
        if (typeof window.requestAnimationFrame === "function") {
          window.requestAnimationFrame(restore);
        } else {
          window.setTimeout(restore, 0);
        }
      } else {
        restore();
      }
    };
  }, [shape]);

  return (
    <div
      ref={hostRef}
      className="confirm-warning"
      role={shape === "dialog" ? "alertdialog" : "alert"}
      aria-label={label}
      aria-describedby={bodyId}
      tabIndex={-1}
      onKeyDown={(event) => {
        if (shape !== "dialog" || event.key !== "Escape" || busy || !onDismiss) return;
        event.preventDefault();
        event.stopPropagation();
        onDismiss();
      }}
    >
      <div id={bodyId}>{children}</div>
    </div>
  );
}
