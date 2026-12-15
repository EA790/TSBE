/** Rectangular geometry, shared by every component and menu. */

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Insets {
  t: number;
  r: number;
  b: number;
  l: number;
}

export type Span = number;

export const rect = (x: number, y: number, w: number, h: number): Rect => ({ x, y, w, h });

export const clamp = (value: number, min: number, max: number): number =>
  value < min ? min : value > max ? max : value;

export const clamp01 = (value: number): number => clamp(value, 0, 1);

export function inset(r: Rect, by: number | Insets): Rect {
  const i = typeof by === 'number' ? { t: by, r: by, b: by, l: by } : by;
  return { x: r.x + i.l, y: r.y + i.t, w: Math.max(0, r.w - i.l - i.r), h: Math.max(0, r.h - i.t - i.b) };
}

export const contains = (r: Rect, px: number, py: number): boolean =>
  px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h;

export const right = (r: Rect): number => r.x + r.w;
export const bottom = (r: Rect): number => r.y + r.h;
export const centerX = (r: Rect): number => r.x + r.w / 2;
export const centerY = (r: Rect): number => r.y + r.h / 2;

/** Overlap area in square pixels; zero when the rects are disjoint. */
export function overlapArea(a: Rect, b: Rect): number {
  const w = Math.min(right(a), right(b)) - Math.max(a.x, b.x);
  const h = Math.min(bottom(a), bottom(b)) - Math.max(a.y, b.y);
  return w > 0 && h > 0 ? w * h : 0;
}

export function intersects(a: Rect, b: Rect): boolean {
  return overlapArea(a, b) > 0;
}

/** Bounding box of a non-empty list. */
export function union(rects: readonly Rect[]): Rect {
  const first = rects[0];
  if (!first) throw new RangeError('a union needs at least one rect');
  let x1 = first.x;
  let y1 = first.y;
  let x2 = right(first);
  let y2 = bottom(first);
  for (const r of rects.slice(1)) {
    x1 = Math.min(x1, r.x);
    y1 = Math.min(y1, r.y);
    x2 = Math.max(x2, right(r));
    y2 = Math.max(y2, bottom(r));
  }
  return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
}

export function intersect(a: Rect, b: Rect): Rect | null {
  const x1 = Math.max(a.x, b.x);
  const y1 = Math.max(a.y, b.y);
  const x2 = Math.min(right(a), right(b));
  const y2 = Math.min(bottom(a), bottom(b));
  return x2 > x1 && y2 > y1 ? { x: x1, y: y1, w: x2 - x1, h: y2 - y1 } : null;
}

/** Splits a row into proportional cells separated by a fixed gap. */
export function row(area: Rect, weights: readonly Span[], gap = 0): Rect[] {
  if (weights.length === 0) return [];
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  if (total <= 0) throw new RangeError('row weights must sum to more than zero');
  const free = area.w - gap * (weights.length - 1);
  if (free < 0) throw new RangeError('the gaps do not fit in the row');
  const out: Rect[] = [];
  let x = area.x;
  for (const weight of weights) {
    const w = (free * weight) / total;
    out.push({ x, y: area.y, w, h: area.h });
    x += w + gap;
  }
  // Correct floating-point drift on the last cell so the row ends exactly.
  const last = out[out.length - 1];
  if (last) last.w = right(area) - last.x;
  return out;
}

/** Splits a column into proportional cells separated by a fixed gap. */
export function column(area: Rect, weights: readonly Span[], gap = 0): Rect[] {
  if (weights.length === 0) return [];
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  if (total <= 0) throw new RangeError('column weights must sum to more than zero');
  const free = area.h - gap * (weights.length - 1);
  if (free < 0) throw new RangeError('the gaps do not fit in the column');
  const out: Rect[] = [];
  let y = area.y;
  weights.forEach((weight) => {
    const h = (free * weight) / total;
    out.push({ x: area.x, y, w: area.w, h });
    y += h + gap;
  });
  const last = out[out.length - 1];
  if (last) last.h = bottom(area) - last.y;
  return out;
}

/** Equal cells in reading order. */
export function grid(area: Rect, cols: number, rows: number, gapX = 0, gapY = gapX): Rect[] {
  if (!Number.isInteger(cols) || !Number.isInteger(rows) || cols < 1 || rows < 1) {
    throw new RangeError('a grid needs whole, positive columns and rows');
  }
  const cells: Rect[] = [];
  const rowHeights = column(area, Array.from({ length: rows }, () => 1), gapY);
  const colWidths = row(area, Array.from({ length: cols }, () => 1), gapX);
  for (const band of rowHeights) {
    for (let c = 0; c < cols; c++) {
      const cell = colWidths[c];
      if (cell) cells.push({ x: cell.x, y: band.y, w: cell.w, h: band.h });
    }
  }
  return cells;
}

/**
 * Evenly divides a rect into `count` equal cells along one axis, with an exact
 * final edge. Several components used to do this arithmetic by hand and drifted
 * by fractions of a pixel at the last cell.
 */
export function spread(area: Rect, count: number, gap = 0, axis: 'x' | 'y' = 'x'): Rect[] {
  if (!Number.isInteger(count) || count < 1) throw new RangeError('a spread needs whole, positive cells');
  const weights = Array.from({ length: count }, () => 1);
  return axis === 'x' ? row(area, weights, gap) : column(area, weights, gap);
}

/** Centres an inner box of `w`×`h` inside `area`. */
export const centerIn = (area: Rect, w: number, h: number): Rect => ({
  x: area.x + (area.w - w) / 2,
  y: area.y + (area.h - h) / 2,
  w,
  h,
});

export type Align = 'start' | 'center' | 'end';

export function alignIn(area: Rect, w: number, h: number, ax: Align = 'start', ay: Align = 'start'): Rect {
  const x = ax === 'start' ? area.x : ax === 'center' ? area.x + (area.w - w) / 2 : right(area) - w;
  const y = ay === 'start' ? area.y : ay === 'center' ? area.y + (area.h - h) / 2 : bottom(area) - h;
  return { x, y, w, h };
}

/**
 * Expands a control to the minimum touch size without moving its centre, then
 * pulls it back inside `bounds` so the enlarged area never leaves the screen.
 * Every interactive component in this package goes through this.
 */
export function touchTarget(r: Rect, min = 44, bounds?: Rect): Rect {
  const w = Math.max(r.w, min);
  const h = Math.max(r.h, min);
  let out: Rect = { x: centerX(r) - w / 2, y: centerY(r) - h / 2, w, h };
  if (bounds) {
    out = {
      x: clamp(out.x, bounds.x, Math.max(bounds.x, right(bounds) - w)),
      y: clamp(out.y, bounds.y, Math.max(bounds.y, bottom(bounds) - h)),
      w,
      h,
    };
  }
  return out;
}
