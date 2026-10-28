import { useLayoutEffect, useRef, type RefObject } from "react";

/**
 * Big difference here is that here we use the `showModal` method to show the modal instaed of `show`.
 * That actually makes the dialog isolated from the rest of the app, and you cannot tab to stuff behind
 * in the background. We also focus the first element here.
 *
 * Escape calls `onCancel`; without one, the dialog stays open.
 *
 * React's `autoFocus` runs before the dialog is shown, while it is still hidden, so it has no
 * effect here. Mark the control to focus first with `data-autofocus` instead.
 */
export function useModalDialog(dialog: RefObject<HTMLDialogElement | null>, active: boolean, onCancel?: () => void) {
  const opener = useRef<Element | null>(null);
  const wasActive = useRef(false);
  const cancel = useRef(onCancel);
  cancel.current = onCancel;

  // Read while rendering, before anything inside the dialog takes focus from the opener.
  if (active && !wasActive.current) opener.current = document.activeElement;
  wasActive.current = active;

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!active || !element) return;

    element.showModal();
    element.querySelector<HTMLElement>("[data-autofocus]")?.focus();

    const handleCancel = (event: Event) => {
      event.preventDefault();
      cancel.current?.();
    };
    // Repeated Escapes can force-close a dialog despite preventDefault; treat that as a cancel.
    // The close event is queued, so one from an earlier close() can arrive after a reopen.
    const handleClose = () => {
      if (element.open) return;
      if (cancel.current) cancel.current();
      else element.showModal();
    };
    element.addEventListener("cancel", handleCancel);
    element.addEventListener("close", handleClose);

    return () => {
      element.removeEventListener("cancel", handleCancel);
      element.removeEventListener("close", handleClose);
      if (element.open) element.close();
      if (opener.current instanceof HTMLElement && opener.current.isConnected) opener.current.focus();
    };
  }, [active, dialog]);
}
