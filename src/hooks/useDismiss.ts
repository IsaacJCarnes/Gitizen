import { useEffect } from "react";

/**
 * While `open`, closes a dropdown (calls `setOpen(false)`) on a pointer
 * press outside `root` or on Escape. Pass a state setter or another stable
 * function, so the listeners aren't added again on every render.
 */
export function useDismiss(
  open: boolean,
  root: React.RefObject<HTMLElement>,
  setOpen: (open: boolean) => void,
): void {
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent): void => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open, root, setOpen]);
}
