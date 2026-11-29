import { useRef, useState } from "react";
import { readStorage, writeStorage } from "../utils/storage";

/** How far each arrow key moves the handle, in pixels. */
const KEY_STEPS: Record<string, number> = { ArrowLeft: -16, ArrowRight: 16 };

interface ResizableWidth {
  width: number;
  /** True while the handle is being dragged. */
  dragging: boolean;
  /** Props for the drag handle, a vertical separator on the panel's edge. */
  handleProps: React.HTMLAttributes<HTMLDivElement>;
}

/**
 * Width of a panel that grows to the right when its handle is dragged, or
 * nudged with the arrow keys (Home goes back to `min`, as does a double-click).
 * It never goes below `min`, and leaves at least `room` pixels of the handle's
 * parent for the rest of the layout. The width is remembered under `key`.
 */
export function useResizableWidth(key: string, min: number, room: number): ResizableWidth {
  const [width, setWidth] = useState(() => Math.max(min, Number(readStorage(key)) || min));
  // Where the current drag started: pointer x and the width at that moment.
  const drag = useRef<{ x: number; width: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  // The width last applied, for saving it once capture is lost mid-drag.
  const latest = useRef(width);

  /** Clamps `next` between `min` and what the parent can spare, applies it and returns it. */
  const resize = (next: number, handle: HTMLElement): number => {
    const parentWidth = handle.parentElement?.clientWidth ?? Infinity;
    const clamped = Math.round(Math.max(min, Math.min(next, parentWidth - room)));
    setWidth(clamped);
    latest.current = clamped;
    return clamped;
  };

  const handleProps: ResizableWidth["handleProps"] = {
    role: "separator",
    tabIndex: 0,
    "aria-orientation": "vertical",
    "aria-valuemin": min,
    "aria-valuenow": width,
    onPointerDown: (event) => {
      if (event.button !== 0) return;
      // Stops the drag from selecting text on either side.
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
      // Start from the width on screen, which the CSS may have narrowed
      // since (a smaller window), so the edge doesn't jump.
      const handle = event.currentTarget.getBoundingClientRect();
      const parent = event.currentTarget.parentElement?.getBoundingClientRect();
      drag.current = { x: event.clientX, width: parent ? handle.left - parent.left : width };
      setDragging(true);
    },
    onPointerMove: (event) => {
      if (!drag.current) return;
      resize(drag.current.width + event.clientX - drag.current.x, event.currentTarget);
    },
    onPointerUp: (event) => {
      if (!drag.current) return;
      const final = resize(drag.current.width + event.clientX - drag.current.x, event.currentTarget);
      drag.current = null;
      setDragging(false);
      writeStorage(key, String(final));
    },
    // Capture can also end without a pointerup (e.g. the window losing
    // focus); keep the width reached so far.
    onLostPointerCapture: () => {
      if (!drag.current) return;
      drag.current = null;
      setDragging(false);
      writeStorage(key, String(latest.current));
    },
    onDoubleClick: (event) => writeStorage(key, String(resize(min, event.currentTarget))),
    onKeyDown: (event) => {
      const step = KEY_STEPS[event.key] as number | undefined;
      if (step === undefined && event.key !== "Home") return;
      event.preventDefault();
      const next = step === undefined ? min : width + step;
      writeStorage(key, String(resize(next, event.currentTarget)));
    },
  };

  return { width, dragging, handleProps };
}
