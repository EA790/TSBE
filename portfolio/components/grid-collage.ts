/**
 * 07 — Grid Collage.
 *
 * Two layouts of the same four tiles: a hero with a stack beside it, and a
 * clean 2×2. The transition interpolates every tile from its old rectangle to
 * its new one, staggered by 45 ms, so the grid re-sets rather than snapping.
 *
 * This is a FLIP by hand: measure the two states, then animate the delta. Doing
 * it as pure geometry means the check can prove t=0 is exactly layout A and the
 * end is exactly layout B — the two frames a designer actually judges.
 */

import type { Rect } from '../../ui/core/layout';
import { grid } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { DURATION, EASE_MOVE, lerp, mixHex, stage, staggered } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

const TITLE = 'Grid Collage';
const EYEBROW = '07 / layout';
const GAP = 12;

/** Hero on the left, three stacked on the right. */
export function layoutA(area: Rect): Rect[] {
  const heroW = area.w * 0.62 - GAP / 2;
  const sideX = area.x + area.w * 0.62 + GAP / 2;
  const sideW = area.w - heroW - GAP;
  const stack = grid({ x: sideX, y: area.y, w: sideW, h: area.h }, 1, 3, 0, GAP);
  return [{ x: area.x, y: area.y, w: heroW, h: area.h }, ...stack];
}

/** Four equal cells. */
export function layoutB(area: Rect): Rect[] {
  return grid(area, 2, 2, GAP, GAP);
}

/** One tile between two layouts. The stagger is in milliseconds since the change. */
export function reflow(from: Rect, to: Rect, t: number, index: number): Rect {
  const p = staggered(t, index, 45, DURATION.move, EASE_MOVE);
  return {
    x: lerp(from.x, to.x, p),
    y: lerp(from.y, to.y, p),
    w: lerp(from.w, to.w, p),
    h: lerp(from.h, to.h, p),
  };
}

export interface CollageFrame {
  readonly rects: readonly Rect[];
  readonly forward: boolean;
  readonly progress: number;
}

/**
 * The loop: A holds, morphs to B, holds, morphs back. `t` is milliseconds since
 * mount and the cycle is fixed, so the scene is reproducible at any timestamp.
 */
export function collageFrame(t: number, area: Rect, cycle = 5600): CollageFrame {
  if (!(cycle > 1000)) throw new RangeError('a collage cycle needs room to hold');
  const a = layoutA(area);
  const b = layoutB(area);
  const local = ((t % cycle) + cycle) % cycle;
  const forward = local < cycle / 2;
  const elapsed = forward ? local : local - cycle / 2;
  const progress = stage(elapsed, 0, DURATION.move * 1.6, EASE_MOVE);
  const from = forward ? a : b;
  const to = forward ? b : a;
  const rects = from.map((rect, index) => {
    const target = to[index];
    if (!target) throw new RangeError('the two layouts must have the same number of tiles');
    return reflow(rect, target, elapsed, index);
  });
  return { rects, forward, progress };
}

export const gridCollage = definePortfolio({
  id: 7,
  key: 'grid-collage',
  name: TITLE,
  intent: 'A grid that rearranges between two layouts without cutting.',
  api: ['layoutA', 'layoutB', 'reflow', 'collageFrame', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const frame = collageFrame(t, body);

    frame.rects.forEach((rect, index) => {
      const local = staggered(t % 5600, index, 45, DURATION.move, EASE_MOVE);
      const fill = index === 0
        ? mixHex(palette.plateRaised, palette.signalSoft, 0.4 + local * 0.3)
        : mixHex(palette.plateRaised, palette.signal, local * 0.18);
      sceneStage.rect(rect, {
        radius: 10,
        fill,
        stroke: index === 0 ? palette.signal : palette.hairline,
        strokeWidth: index === 0 ? 1.5 : 1,
      });
      sceneStage.text(String(index + 1).padStart(2, '0'), rect.x + 12, rect.y + 22, {
        role: 'mono', size: 12, weight: 600, lineHeight: 1.2, tracking: 0.08,
      }, index === 0 ? palette.onSignal : palette.muted, { baseline: 'alphabetic' });
    });

    caption(
      sceneStage,
      `${frame.forward ? 'A → B' : 'B → A'} · ${Math.round(frame.progress * 100)}%`,
      body.x,
      body.y + body.h,
      palette,
    );
    return sceneStage.done();
  },
  check(c: Check) {
    const area = { x: 0, y: 0, w: 520, h: 340 };
    const a = layoutA(area);
    const b = layoutB(area);
    eq(c, a.length, 4, 'layout A has four tiles');
    eq(c, b.length, 4, 'layout B has four tiles');

    for (const [name, rects] of [['A', a], ['B', b]] as const) {
      let overlap = false;
      for (let i = 0; i < rects.length; i++) {
        for (let j = i + 1; j < rects.length; j++) {
          const first = rects[i];
          const second = rects[j];
          if (!first || !second) continue;
          const dx = Math.min(first.x + first.w, second.x + second.w) - Math.max(first.x, second.x);
          const dy = Math.min(first.y + first.h, second.y + second.h) - Math.max(first.y, second.y);
          if (dx > 0.5 && dy > 0.5) overlap = true;
        }
      }
      truth(c, !overlap, `layout ${name} has no overlap`);
      truth(
        c,
        rects.every((rect) => rect.x >= area.x - 1e-6 && rect.y >= area.y - 1e-6 && rect.x + rect.w <= area.x + area.w + 1e-6 && rect.y + rect.h <= area.y + area.h + 1e-6),
        `layout ${name} stays inside the stage`,
      );
    }

    const from = a[2];
    const to = b[2];
    if (!from || !to) throw new Error('missing tile');
    eq(c, reflow(from, to, 0, 2), from, 'at t=0 a tile is exactly in layout A');
    eq(c, reflow(from, to, 5000, 2), to, 'after the change a tile is exactly in layout B');
    const middle = reflow(from, to, 260, 2);
    truth(c, middle.x > Math.min(from.x, to.x) - 1e-6 && middle.x < Math.max(from.x, to.x) + 1e-6, 'the midpoint is between the two x positions');
    const late = reflow(from, to, 120, 3);
    const early = reflow(from, to, 120, 0);
    truth(c, Math.abs(late.x - from.x) <= Math.abs(early.x - from.x) + 1e-6, 'later tiles start later');

    const start = collageFrame(0, area);
    eq(c, start.rects, a, 'the loop opens on layout A');
    const turned = collageFrame(5600 / 2, area);
    eq(c, turned.rects, b, 'the half cycle rests at layout B');
    const toB = collageFrame(900, area);
    eq(c, toB.forward, true, 'the first half travels A to B');
    const back = collageFrame(5600 - 900, area);
    eq(c, back.forward, false, 'the second half travels B to A');

    const scene = gridCollage.build(700, area, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, scene.nodes.filter((node) => node.kind === 'rect' && node.radius === 10).length, 4, 'four tiles are painted');

    let inside = true;
    for (const node of scene.nodes) {
      if (node.kind === 'rect' && node.radius === 10) {
        if (node.rect.x < -1 || node.rect.y < -1 || node.rect.x + node.rect.w > 540 || node.rect.y + node.rect.h > 360) inside = false;
      }
    }
    truth(c, inside, 'painted tiles stay on the stage');
    near(c, gridCollage.build(30000, area, NOIR).nodes.length, scene.nodes.length, 'the node count is stable', 0);
  },
});
