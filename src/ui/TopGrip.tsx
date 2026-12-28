// The top edge of what's docked at a panel's foot (a session's terminals, a card of questions),
// dragged to make it taller or shorter; a double-click puts it back. Its foot stays where it is,
// so the edge follows the pointer. The handle between panels side by side is Resizer.tsx.

import type { PointerEvent as ReactPointerEvent } from 'react';
import { scaleOf } from '../zoom';

/** How tall it is as a drag starts, and how short and how tall the drag can make it. */
export interface Tallness {
  height: number;
  least: number;
  most?: number;
}

interface TopGripProps {
  className: string;
  label: string;
  title?: string;
  start: () => Tallness;
  /** The height the pointer asks for, as it moves. */
  onHeight: (height: number) => void;
  onReset: () => void;
}

export function TopGrip({ className, label, title, start, onHeight, onReset }: TopGripProps) {
  const drag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const handle = e.currentTarget;
    const from = e.clientY;
    const scale = scaleOf(handle);
    const { height, least, most = Infinity } = start();
    // It starts after a few pixels, so a double-click stays a double-click.
    let moved = false;
    handle.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => {
      const up = (from - m.clientY) / scale;
      if (!moved && Math.abs(up) < 3) return;
      moved = true;
      onHeight(Math.round(Math.min(most, Math.max(least, height + up))));
    };
    const end = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', end);
      handle.removeEventListener('pointercancel', end);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', end);
    handle.addEventListener('pointercancel', end);
  };
  return (
    <div
      className={className}
      role="separator"
      aria-orientation="horizontal"
      aria-label={label}
      title={title}
      onPointerDown={drag}
      // Leaves focus where it was and starts no text selection.
      onMouseDown={(e) => e.preventDefault()}
      onDoubleClick={onReset}
    />
  );
}
