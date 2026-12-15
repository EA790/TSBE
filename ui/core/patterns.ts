/**
 * Shared behaviour that more than one component needs.
 *
 * These existed as copies in the first draft of each component; they live here
 * so a fix lands once. The three that matter most:
 *
 *  - `Pressable` cancels a press when the pointer leaves, which is what native
 *    buttons do and what makes a drag-off feel like a mistake rather than a tap.
 *  - `placePanel` keeps a floating panel inside the viewport and flips it when
 *    the preferred side has no room.
 *  - `menuStep` moves through a menu skipping separators and disabled rows,
 *    wrapping at the ends.
 */

import type { Painter } from './draw';
import type { Palette } from './tokens';
import {
  bottom,
  clamp,
  right,
  type Align,
  type Rect,
} from './layout';

/* ------------------------------------------------------------------------ press */

export type PressPhase = 'idle' | 'hover' | 'focus' | 'pressed' | 'disabled';

/**
 * Pointer and focus state for one control. `pointer('up')` returns true only when
 * the press began on this control, so releasing after a drag-off does nothing.
 */
export class Pressable {
  private hovering = false;
  private pressing = false;
  private focused = false;

  constructor(readonly disabled = false) {}

  get phase(): PressPhase {
    if (this.disabled) return 'disabled';
    if (this.pressing) return 'pressed';
    if (this.focused) return 'focus';
    if (this.hovering) return 'hover';
    return 'idle';
  }

  get isHovering(): boolean {
    return this.hovering && !this.disabled;
  }

  get isPressing(): boolean {
    return this.pressing && !this.disabled;
  }

  get isFocused(): boolean {
    return this.focused;
  }

  pointer(event: 'enter' | 'leave' | 'down' | 'up' | 'cancel'): boolean {
    if (this.disabled) return false;
    switch (event) {
      case 'enter':
        this.hovering = true;
        return false;
      case 'leave':
        this.hovering = false;
        this.pressing = false;
        return false;
      case 'down':
        this.pressing = true;
        return false;
      case 'up': {
        const activated = this.pressing;
        this.pressing = false;
        return activated;
      }
      case 'cancel':
        this.pressing = false;
        this.hovering = false;
        return false;
    }
  }

  focus(value: boolean): void {
    this.focused = value;
  }

  /** Space and Enter activate a focused control; disabled controls ignore both. */
  key(key: 'space' | 'enter' | 'escape'): boolean {
    if (this.disabled) return false;
    if (key === 'escape') {
      this.pressing = false;
      return false;
    }
    return this.focused;
  }
}

/* --------------------------------------------------------------------- surface */

/** Standard panel chrome: one fill, one hairline, one radius. */
export function panel(
  p: Painter,
  r: Rect,
  palette: Palette,
  opts: { radius?: number; raised?: boolean; stroke?: string } = {},
): void {
  p.rect(r, {
    radius: opts.radius ?? 12,
    fill: opts.raised ? palette.panelRaised : palette.panel,
    stroke: opts.stroke ?? palette.hairline,
    strokeWidth: 1,
  });
}

export const hairline = (p: Painter, r: Rect, palette: Palette): void => {
  p.line(r.x, r.y + r.h / 2, right(r), r.y + r.h / 2, { stroke: palette.hairline, strokeWidth: 1 });
};

/** Label / control / hint stack used by every field-like component. */
export interface FieldBoxes {
  label: Rect;
  control: Rect;
  meta: Rect;
}

export function fieldBoxes(area: Rect, opts: { label?: boolean; meta?: boolean } = {}): FieldBoxes {
  const labelH = opts.label === false ? 0 : 18;
  const metaH = opts.meta === false ? 0 : 18;
  const gap = 6;
  const controlY = area.y + labelH + (labelH > 0 ? gap : 0);
  const controlH = Math.max(0, area.h - labelH - metaH - (labelH > 0 ? gap : 0) - (metaH > 0 ? gap : 0));
  return {
    label: { x: area.x, y: area.y, w: area.w, h: labelH },
    control: { x: area.x, y: controlY, w: area.w, h: controlH },
    meta: { x: area.x, y: bottom(area) - metaH, w: area.w, h: metaH },
  };
}

/* ------------------------------------------------------------------- placement */

export type Side = 'bottom' | 'top' | 'left' | 'right';

export interface PlacementOptions {
  side?: Side;
  align?: Align;
  margin?: number;
  gap?: number;
  flip?: boolean;
}

export interface Placement {
  x: number;
  y: number;
  w: number;
  h: number;
  side: Side;
  align: Align;
  flipped: boolean;
  clamped: boolean;
}

const OPPOSITE: Record<Side, Side> = { bottom: 'top', top: 'bottom', left: 'right', right: 'left' };

/**
 * Positions a floating panel next to its anchor. Tries the preferred side, flips
 * to the opposite one when it does not fit, then clamps to the viewport margin so
 * a menu opened near an edge is still fully reachable.
 */
export function placePanel(
  anchor: Rect,
  panel: { w: number; h: number },
  viewport: { w: number; h: number },
  opts: PlacementOptions = {},
): Placement {
  const margin = opts.margin ?? 12;
  const gap = opts.gap ?? 6;
  const align = opts.align ?? 'start';
  const preferred = opts.side ?? 'bottom';
  const flip = opts.flip ?? true;

  const fits = (side: Side): boolean => {
    if (side === 'bottom') return anchor.y + anchor.h + gap + panel.h <= viewport.h - margin;
    if (side === 'top') return anchor.y - gap - panel.h >= margin;
    if (side === 'right') return anchor.x + anchor.w + gap + panel.w <= viewport.w - margin;
    return anchor.x - gap - panel.w >= margin;
  };

  let side = preferred;
  let flipped = false;
  if (!fits(side) && flip) {
    const other = OPPOSITE[side];
    if (fits(other)) {
      side = other;
      flipped = true;
    }
  }

  let x: number;
  let y: number;
  if (side === 'bottom' || side === 'top') {
    y = side === 'bottom' ? anchor.y + anchor.h + gap : anchor.y - gap - panel.h;
    x = align === 'start' ? anchor.x : align === 'center' ? anchor.x + anchor.w / 2 - panel.w / 2 : right(anchor) - panel.w;
  } else {
    x = side === 'right' ? anchor.x + anchor.w + gap : anchor.x - gap - panel.w;
    y = align === 'start' ? anchor.y : align === 'center' ? anchor.y + anchor.h / 2 - panel.h / 2 : bottom(anchor) - panel.h;
  }

  const maxX = Math.max(margin, viewport.w - panel.w - margin);
  const maxY = Math.max(margin, viewport.h - panel.h - margin);
  const clampedX = clamp(x, margin, maxX);
  const clampedY = clamp(y, margin, maxY);
  return {
    x: clampedX,
    y: clampedY,
    w: panel.w,
    h: panel.h,
    side,
    align,
    flipped,
    clamped: clampedX !== x || clampedY !== y,
  };
}

/* --------------------------------------------------------------------- overlay */

export type OverlayPhase = 'closed' | 'opening' | 'open' | 'closing';

/** Lifecycle for a modal, sheet or popover, including focus return on close. */
export class Overlay {
  private current: OverlayPhase = 'closed';
  private previousFocus: string | null = null;

  get phase(): OverlayPhase {
    return this.current;
  }

  get isVisible(): boolean {
    return this.current === 'opening' || this.current === 'open';
  }

  /** Focusable id that must regain focus when this closes. */
  get restores(): string | null {
    return this.previousFocus;
  }

  open(fromFocus: string | null = null): void {
    if (this.current === 'open' || this.current === 'opening') return;
    this.previousFocus = fromFocus;
    this.current = 'opening';
  }

  settle(): void {
    if (this.current === 'opening') this.current = 'open';
  }

  /** Returns true when the close was accepted. A second request is ignored. */
  requestClose(): boolean {
    if (this.current !== 'open' && this.current !== 'opening') return false;
    this.current = 'closing';
    return true;
  }

  finish(): string | null {
    if (this.current !== 'closing') return null;
    this.current = 'closed';
    const target = this.previousFocus;
    this.previousFocus = null;
    return target;
  }
}

/* ------------------------------------------------------------------ list window */

export interface Window {
  start: number;
  /** Exclusive. */
  end: number;
  above: number;
  below: number;
}

/** The slice of a long list that is on screen, clamped to the list bounds. */
export function listWindow(total: number, first: number, visible: number): Window {
  if (total < 0 || visible < 1) throw new RangeError('a list window needs a non-negative size and at least one visible row');
  const start = Math.min(Math.max(0, Math.floor(first)), Math.max(0, total - visible));
  const end = Math.min(total, start + visible);
  return { start, end, above: start, below: Math.max(0, total - end) };
}

/* ----------------------------------------------------------------------- menus */

export interface MenuItem {
  id: string;
  label: string;
  disabled?: boolean;
  separator?: boolean;
  shortcut?: string;
  submenu?: readonly MenuItem[];
}

/** Drops leading, trailing and doubled separators; a menu that opens with a rule looks broken. */
export function normaliseMenu(items: readonly MenuItem[]): MenuItem[] {
  const out: MenuItem[] = [];
  for (const item of items) {
    if (item.separator) {
      if (out.length === 0 || out[out.length - 1]?.separator === true) continue;
      out.push(item);
      continue;
    }
    out.push(item);
  }
  while (out.length > 0 && out[out.length - 1]?.separator === true) out.pop();
  return out;
}

/** Next selectable row, wrapping. Returns -1 when nothing is selectable. */
export function menuStep(items: readonly MenuItem[], from: number, delta: 1 | -1): number {
  const n = items.length;
  if (n === 0) return -1;
  for (let step = 1; step <= n; step++) {
    const index = (((from + delta * step) % n) + n) % n;
    const item = items[index];
    if (item && !item.disabled && !item.separator) return index;
  }
  return -1;
}

/** Case-insensitive prefix match for typeahead, including the first letter only. */
export function menuTypeahead(items: readonly MenuItem[], query: string): number {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) return -1;
  return items.findIndex((item) => !item.disabled && !item.separator && item.label.toLowerCase().startsWith(needle));
}
