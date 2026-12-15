/**
 * A display list: components describe shapes, the host paints them.
 *
 * Keeping the output as data rather than drawing calls is what makes a visual
 * component testable at all — a check can assert that a disabled button emits a
 * muted fill, or that a truncated label stayed inside its box, without a canvas.
 * Interactive components also emit hit regions, and hit testing resolves them in
 * reverse paint order, because the topmost control is the one a finger reaches.
 */

import type { Rect } from './layout';
import type { TextStyle } from './tokens';
import { measure } from './text';

export type TextAlign = 'left' | 'center' | 'right';
export type TextBaseline = 'top' | 'middle' | 'alphabetic' | 'bottom';

export interface Paint {
  fill?: string;
  stroke?: string;
  strokeWidth?: number;
  opacity?: number;
  dash?: readonly number[];
}

export type Node =
  | ({ kind: 'rect'; rect: Rect; radius: number } & Paint)
  | ({ kind: 'circle'; x: number; y: number; r: number } & Paint)
  | ({ kind: 'line'; x1: number; y1: number; x2: number; y2: number } & Paint)
  | {
      kind: 'text';
      x: number;
      y: number;
      text: string;
      style: TextStyle;
      color: string;
      align: TextAlign;
      baseline: TextBaseline;
    };

export type A11yRole =
  | 'button'
  | 'link'
  | 'tab'
  | 'menuitem'
  | 'checkbox'
  | 'radio'
  | 'switch'
  | 'slider'
  | 'textbox'
  | 'listitem'
  | 'heading'
  | 'dialog'
  | 'status'
  | 'img';

/** Roles a keyboard or screen reader can land on. */
const FOCUSABLE: ReadonlySet<A11yRole> = new Set<A11yRole>([
  'button',
  'link',
  'tab',
  'menuitem',
  'checkbox',
  'radio',
  'switch',
  'slider',
  'textbox',
]);

export interface HitRegion {
  id: string;
  rect: Rect;
  role: A11yRole;
  /** The accessible name. Never empty for an interactive role. */
  label: string;
  disabled?: boolean;
  hint?: string;
  /** Current value for slider/switch/checkbox roles, as a string. */
  value?: string;
}

export class Painter {
  readonly nodes: Node[] = [];

  rect(r: Rect, paint: Paint & { radius?: number } = {}): this {
    this.nodes.push({ kind: 'rect', rect: r, radius: paint.radius ?? 0, ...rest(paint) });
    return this;
  }

  circle(x: number, y: number, r: number, paint: Paint = {}): this {
    this.nodes.push({ kind: 'circle', x, y, r, ...rest(paint) });
    return this;
  }

  line(x1: number, y1: number, x2: number, y2: number, paint: Paint = {}): this {
    this.nodes.push({ kind: 'line', x1, y1, x2, y2, ...rest(paint) });
    return this;
  }

  text(
    text: string,
    x: number,
    y: number,
    style: TextStyle,
    color: string,
    opts: { align?: TextAlign; baseline?: TextBaseline } = {},
  ): this {
    this.nodes.push({
      kind: 'text',
      text,
      x,
      y,
      style,
      color,
      align: opts.align ?? 'left',
      baseline: opts.baseline ?? 'alphabetic',
    });
    return this;
  }
}

function rest(paint: Paint & { radius?: number }): Paint {
  const out: Paint = {};
  if (paint.fill !== undefined) out.fill = paint.fill;
  if (paint.stroke !== undefined) out.stroke = paint.stroke;
  if (paint.strokeWidth !== undefined) out.strokeWidth = paint.strokeWidth;
  if (paint.opacity !== undefined) out.opacity = paint.opacity;
  if (paint.dash !== undefined) out.dash = paint.dash;
  return out;
}

/** Width of a text node as the host will measure it. */
export const nodeWidth = (node: Extract<Node, { kind: 'text' }>): number => measure(node.text, node.style);

export const textNodes = (nodes: readonly Node[]): Extract<Node, { kind: 'text' }>[] =>
  nodes.filter((node): node is Extract<Node, { kind: 'text' }> => node.kind === 'text');

/** Every string a display list paints, in paint order. */
export const paintedText = (nodes: readonly Node[]): string[] => textNodes(nodes).map((node) => node.text);

/** Topmost region containing the point; a disabled control still swallows it. */
export function hitTest(regions: readonly HitRegion[], x: number, y: number): HitRegion | null {
  for (let i = regions.length - 1; i >= 0; i--) {
    const region = regions[i];
    if (!region) continue;
    if (x >= region.rect.x && x <= region.rect.x + region.rect.w && y >= region.rect.y && y <= region.rect.y + region.rect.h) {
      return region;
    }
  }
  return null;
}

/** Topmost *enabled* region; use when deciding whether a press activates. */
export function hitTestEnabled(regions: readonly HitRegion[], x: number, y: number): HitRegion | null {
  const hit = hitTest(regions, x, y);
  return hit && !hit.disabled ? hit : null;
}

/** Regions in keyboard order, skipping disabled controls. */
export const focusables = (regions: readonly HitRegion[]): HitRegion[] =>
  regions.filter((region) => !region.disabled && FOCUSABLE.has(region.role));

/** Moves focus by `delta` and returns the index within the region array. */
export function stepFocus(regions: readonly HitRegion[], index: number, delta: 1 | -1): number {
  const list = focusables(regions);
  if (list.length === 0) return -1;
  const ids = list.map((region) => region.id);
  const currentId = index >= 0 ? regions[index]?.id : undefined;
  const at = currentId === undefined ? -1 : ids.indexOf(currentId);
  const nextId = at < 0 ? ids[delta > 0 ? 0 : ids.length - 1] : ids[(at + delta + ids.length) % ids.length];
  return regions.findIndex((region) => region.id === nextId);
}

/** Screen-reader sentence for any interactive region. */
export function describe(region: HitRegion): string {
  const parts: string[] = [region.label];
  if (region.value !== undefined) parts.push(region.value);
  if (region.disabled) parts.push('disabled');
  if (region.hint) parts.push(region.hint);
  const text = parts.join(', ').trim();
  if (text.length === 0) throw new Error('an interactive region needs an accessible name');
  return text;
}
