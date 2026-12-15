/**
 * 09 — Warped Grid.
 *
 * A lattice with a gravitational pull: every intersection leans toward the
 * pointer, more so the closer it is, and nothing outside the radius moves at
 * all. The strength is capped below the radius, which is what guarantees the
 * grid deforms instead of folding through itself.
 *
 * The fold test is the important one. It walks a row near the pointer and
 * asserts the x positions stay strictly increasing, so no two lines can cross —
 * a property a screenshot cannot prove but a grid must have.
 */

import type { Rect } from '../../ui/core/layout';
import { definePortfolio, eq, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { falloff, mixHex, wave } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Vec {
  readonly x: number;
  readonly y: number;
}

/** A point pulled toward the pointer, never farther than `strength`. */
export function warpPoint(point: Vec, pointer: Vec, radius: number, strength: number): Vec {
  if (!(radius > 0)) throw new RangeError('a warp needs a positive radius');
  if (strength < 0) throw new RangeError('a warp cannot push away');
  if (strength > radius) throw new RangeError('a warp stronger than its radius could fold the grid');
  const dx = pointer.x - point.x;
  const dy = pointer.y - point.y;
  const distance = Math.hypot(dx, dy);
  if (distance === 0) return point;
  const pull = falloff(distance, radius) * strength;
  return { x: point.x + (dx / distance) * pull, y: point.y + (dy / distance) * pull };
}

export interface WarpOptions {
  readonly radius?: number;
  readonly strength?: number;
}

/** Every intersection of a cols×rows lattice, before and after the pull. */
export function warpGrid(area: Rect, cols: number, rows: number, pointer: Vec, options: WarpOptions = {}): { base: Vec; moved: Vec }[] {
  if (!Number.isInteger(cols) || !Number.isInteger(rows) || cols < 2 || rows < 2) {
    throw new RangeError('a warped grid needs at least two lines each way');
  }
  const radius = options.radius ?? 130;
  const strength = options.strength ?? 22;
  const points: { base: Vec; moved: Vec }[] = [];
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      const base = {
        x: area.x + (col / (cols - 1)) * area.w,
        y: area.y + (row / (rows - 1)) * area.h,
      };
      points.push({ base, moved: warpPoint(base, pointer, radius, strength) });
    }
  }
  return points;
}

/** A pointer on a slow Lissajous path, so the warp is always somewhere useful. */
export function warpPointer(t: number, area: Rect): Vec {
  const x = 0.5 + 0.3 * wave(t / 1000, 0.09);
  const y = 0.5 + 0.3 * wave(t / 1000, 0.13, 0.25);
  return { x: area.x + area.w * x, y: area.y + area.h * y };
}

const TITLE = 'Warped Grid';
const EYEBROW = '09 / field';

export const warpedGrid = definePortfolio({
  id: 9,
  key: 'warped-grid',
  name: TITLE,
  intent: 'A lattice that leans toward the pointer without ever folding.',
  api: ['warpPoint', 'warpGrid', 'warpPointer', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const cols = 15;
    const rows = 9;
    const pointer = warpPointer(t, body);
    const grid = warpGrid(body, cols, rows, pointer, { radius: Math.min(body.w, body.h) * 0.34, strength: 26 });
    const at = (col: number, row: number): Vec | undefined => grid[row * cols + col]?.moved;

    const strokeFor = (point: Vec): { stroke: string; opacity: number } => {
      const pull = falloff(Math.hypot(point.x - pointer.x, point.y - pointer.y), Math.min(body.w, body.h) * 0.34);
      return { stroke: mixHex(palette.muted, palette.signal, pull), opacity: 0.18 + pull * 0.7 };
    };

    for (let row = 0; row < rows; row++) {
      for (let col = 0; col < cols - 1; col++) {
        const from = at(col, row);
        const to = at(col + 1, row);
        if (!from || !to) continue;
        sceneStage.line(from.x, from.y, to.x, to.y, { ...strokeFor(from), strokeWidth: 1 });
      }
    }
    for (let col = 0; col < cols; col++) {
      for (let row = 0; row < rows - 1; row++) {
        const from = at(col, row);
        const to = at(col, row + 1);
        if (!from || !to) continue;
        sceneStage.line(from.x, from.y, to.x, to.y, { ...strokeFor(from), strokeWidth: 1 });
      }
    }
    for (const point of grid) {
      const pull = falloff(Math.hypot(point.moved.x - pointer.x, point.moved.y - pointer.y), Math.min(body.w, body.h) * 0.34);
      if (pull > 0.15) sceneStage.circle(point.moved.x, point.moved.y, 1 + pull * 2, { fill: palette.signal, opacity: 0.4 + pull * 0.6 });
    }
    sceneStage.circle(pointer.x, pointer.y, 3, { fill: palette.signal });
    caption(sceneStage, `${cols}×${rows} · pull ${Math.round(26)}px max`, body.x, body.y + body.h, palette);
    return sceneStage.done();
  },
  check(c: Check) {
    const pointer = { x: 200, y: 150 };
    const still = warpPoint({ x: 0, y: 0 }, pointer, 100, 20);
    eq(c, still, { x: 0, y: 0 }, 'a far point is untouched');
    const centre = warpPoint(pointer, pointer, 100, 20);
    eq(c, centre, pointer, 'the pointer itself is fixed');
    const near = warpPoint({ x: 190, y: 150 }, pointer, 100, 20);
    truth(c, near.x > 190, 'a nearby point is pulled toward the pointer');
    truth(c, Math.hypot(near.x - 190, near.y - 150) <= 20 + 1e-9, 'the pull never exceeds its strength');
    const farther = warpPoint({ x: 150, y: 150 }, pointer, 100, 20);
    truth(c, Math.abs(near.x - 190) > Math.abs(farther.x - 150), 'closer points move further');
    truth(c, warpPoint({ x: 100, y: 150 }, pointer, 100, 20).x === 100, 'the radius boundary is untouched');

    const area = { x: 0, y: 0, w: 400, h: 300 };
    const samples = warpGrid(area, 9, 7, pointer, { radius: 120, strength: 18 });
    eq(c, samples.length, 63, 'one point per intersection');
    truth(c, samples.every((sample) => sample.moved.x >= -1e-9 && sample.moved.x <= 400 + 1e-9), 'warped points stay on the stage');

    // No fold: a row near the pointer keeps its x order.
    let ordered = true;
    let previous = -Infinity;
    for (const sample of samples.filter((_, index) => Math.floor(index / 9) === 3)) {
      if (sample.moved.x <= previous) ordered = false;
      previous = sample.moved.x;
    }
    truth(c, ordered, 'the warped row never crosses itself');

    const scene = warpedGrid.build(1200, area, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    truth(c, scene.nodes.filter((node) => node.kind === 'line').length >= (15 * 8 + 8 * 14), 'every lattice edge is drawn');
    const mounted = warpedGrid.build(0, area, NOIR);
    truth(c, Math.abs(mounted.nodes.length - scene.nodes.length) <= 6, 'the node count holds as the pointer moves');
  },
});
