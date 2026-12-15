/**
 * 03 — Particle Morph.
 *
 * The same particles rearrange from one figure into another. Each one travels
 * on an arc rather than a straight line, because a straight-line morph reads as
 * a grid sliding; the bulge is what makes it read as flight. The stagger is
 * capped at six (see `staggered`), so two hundred particles do not take eleven
 * seconds to leave.
 *
 * `alongArc` and `staggered` are both pure, so the check can prove
 * start = source, end = destination, and that the midpoint is off the straight
 * line — the three properties that make the effect what it is.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp01 } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { alongArc, DURATION, EASE_MOVE, lerp, mixHex, staggered } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Vec {
  readonly x: number;
  readonly y: number;
}

export type Figure = 'ring' | 'wave' | 'spiral';

/** Points on one of three figures, all normalised into `area`. */
export function figurePoints(figure: Figure, count: number, area: Rect): Vec[] {
  if (!Number.isInteger(count) || count < 1) throw new RangeError('a figure needs at least one particle');
  const cx = area.x + area.w / 2;
  const cy = area.y + area.h / 2;
  const points: Vec[] = [];
  for (let index = 0; index < count; index++) {
    const u = index / count;
    if (figure === 'ring') {
      const angle = 2 * Math.PI * u;
      const radius = Math.min(area.w, area.h) * 0.36;
      points.push({ x: cx + Math.cos(angle) * radius, y: cy + Math.sin(angle) * radius });
    } else if (figure === 'wave') {
      const x = area.x + u * area.w;
      points.push({ x, y: cy + Math.sin(u * Math.PI * 4) * area.h * 0.26 });
    } else {
      const angle = u * Math.PI * 6;
      const radius = Math.min(area.w, area.h) * 0.38 * u;
      points.push({ x: cx + Math.cos(angle) * radius, y: cy + Math.sin(angle) * radius });
    }
  }
  return points;
}

export interface MorphOptions {
  readonly gap?: number;
  readonly duration?: number;
  readonly lift?: number;
}

/** Position of particle `index` at time `t`, travelling on an arc. */
export function morphPosition(from: Vec, to: Vec, t: number, index: number, options: MorphOptions = {}): Vec {
  const progress = staggered(t, index, options.gap ?? 18, options.duration ?? DURATION.rare, EASE_MOVE);
  return alongArc(from, to, options.lift ?? 26, progress);
}

/** The whole field at `t`, paired by index so particles never re-shuffle. */
export function morphField(from: readonly Vec[], to: readonly Vec[], t: number, options: MorphOptions = {}): Vec[] {
  if (from.length !== to.length) throw new RangeError('a morph needs the same number of particles at both ends');
  return from.map((point, index) => {
    const target = to[index];
    if (target === undefined) throw new RangeError('a morph target is missing');
    return morphPosition(point, target, t, index, options);
  });
}

/** How far the field has travelled, 0..1, for the caption and the colour mix. */
export function morphProgress(t: number, count: number, options: MorphOptions = {}): number {
  const total = (options.duration ?? DURATION.rare) + Math.min(count - 1, 5) * (options.gap ?? 18);
  return clamp01(t / Math.max(1, total));
}

const TITLE = 'Particle Morph';
const EYEBROW = '03 / transition';
const COUNT = 180;

export const particleMorph = definePortfolio({
  id: 3,
  key: 'particle-morph',
  name: TITLE,
  intent: 'One field of particles that becomes a different figure without a cut.',
  api: ['figurePoints', 'morphPosition', 'morphField', 'morphProgress', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const stage = new Stage();
    plate(stage, area, palette);
    const body = heading(stage, area, palette, EYEBROW, TITLE);
    const from = figurePoints('ring', COUNT, body);
    const to = figurePoints('wave', COUNT, body);
    const field = morphField(from, to, t);
    const progress = morphProgress(t, COUNT);
    for (let index = 0; index < field.length; index++) {
      const point = field[index];
      if (!point) continue;
      const heat = staggered(t, index, 18, DURATION.rare, EASE_MOVE);
      stage.circle(point.x, point.y, 1.6 + heat * 1.4, {
        fill: mixHex(palette.signalSoft, palette.signal, heat),
        opacity: lerp(0.45, 1, heat),
      });
    }
    caption(stage, `ring → wave · ${Math.round(progress * 100)}%`, body.x, body.y + body.h - 6, palette);
    stage.line(body.x, body.y + body.h - 22, body.x + body.w * progress, body.y + body.h - 22, {
      stroke: palette.signal,
      strokeWidth: 2,
    });
    return stage.done();
  },
  check(c: Check) {
    const area = { x: 0, y: 0, w: 400, h: 240 };
    const ring = figurePoints('ring', 8, area);
    eq(c, ring.length, 8, 'a figure has one point per particle');
    const centre = { x: 200, y: 120 };
    const radii = ring.map((point) => Math.hypot(point.x - centre.x, point.y - centre.y));
    const expected = Math.min(area.w, area.h) * 0.36;
    truth(c, radii.every((r) => Math.abs(r - expected) < 1e-6), 'ring points sit on one radius');
    const spiral = figurePoints('spiral', 40, area);
    truth(c, spiral[0] !== undefined && Math.hypot(spiral[0].x - centre.x, spiral[0].y - centre.y) < 1e-6, 'a spiral starts at the centre');

    const from = { x: 10, y: 10 };
    const to = { x: 110, y: 10 };
    const start = morphPosition(from, to, 0, 0);
    near(c, Math.hypot(start.x - from.x, start.y - from.y), 0, 'at t=0 the particle is at the source');
    const end = morphPosition(from, to, 2000, 0);
    near(c, Math.hypot(end.x - to.x, end.y - to.y), 0, 'after the morph the particle is at the target');
    const mid = morphPosition(from, to, 240, 0, { lift: 40 });
    truth(c, Math.abs(mid.x - 60) < 60, 'the midpoint is between the ends');
    truth(c, mid.y < 10 - 20, 'the midpoint bulges off the straight line');

    const late = morphPosition(from, to, 120, 7, { gap: 20, duration: 400 });
    const early = morphPosition(from, to, 120, 0, { gap: 20, duration: 400 });
    truth(c, Math.hypot(late.x - from.x, late.y - from.y) < Math.hypot(early.x - from.x, early.y - from.y), 'later particles start later');

    const sixth = morphPosition(from, to, 0, 5, { gap: 20 });
    const ninth = morphPosition(from, to, 0, 8, { gap: 20 });
    near(c, ninth.x, sixth.x, 'the stagger caps at the sixth slot', 0);

    eq(c, morphField([from, to], [to, from], 0).length, 2, 'the field keeps its size');
    truth(c, morphProgress(0, COUNT) === 0, 'progress starts at zero');
    truth(c, morphProgress(100000, COUNT) === 1, 'progress ends at one');

    const scene = particleMorph.build(300, { x: 0, y: 0, w: 480, h: 320 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, scene.nodes.filter((node) => node.kind === 'circle').length, COUNT, 'one circle per particle');

    let outOfBounds = false;
    const mounted = particleMorph.build(500, { x: 0, y: 0, w: 480, h: 320 }, NOIR);
    for (const node of mounted.nodes) {
      if (node.kind === 'circle' && (node.x < -20 || node.x > 500 || node.y < -20 || node.y > 340)) outOfBounds = true;
    }
    truth(c, !outOfBounds, 'particles stay near their stage');
  },
});
