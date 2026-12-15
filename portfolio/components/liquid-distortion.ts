/**
 * 02 — Liquid Distortion.
 *
 * A lens sitting on a still surface: everything near the centre is pulled
 * outward, everything far away is untouched. The falloff is smoothstep rather
 * than linear because a linear edge shows a crease where the displacement stops.
 *
 * The ripple is a set of rings launched on a stagger. Each ring's radius is a
 * pure function of time and its opacity decays as it expands, so the surface
 * settles instead of looping visibly. Reduced motion would freeze the rings and
 * keep only the lens, which is why the two are separable here.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp01 } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { falloff, mixHex } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Vec {
  readonly x: number;
  readonly y: number;
}

export interface Ring {
  readonly r: number;
  readonly opacity: number;
}

export { falloff };

/** Radial displacement of a point by a lens at `centre`. */
export function refract(point: Vec, centre: Vec, radius: number, strength: number): Vec {
  const dx = point.x - centre.x;
  const dy = point.y - centre.y;
  const distance = Math.hypot(dx, dy);
  if (distance === 0) return { x: 0, y: 0 };
  const pull = falloff(distance, radius) * strength;
  return { x: (dx / distance) * pull, y: (dy / distance) * pull };
}

/**
 * Rings expanding from the centre. Ring `k` launches `k * gap` ms after the
 * first and dies at `life` ms; radius grows on an ease-out so the leading edge
 * is fast and then slows, like a real wave losing energy.
 */
export function rippleRings(t: number, maxRadius: number, options: { count?: number; gap?: number; life?: number } = {}): Ring[] {
  const count = options.count ?? 4;
  const gap = options.gap ?? 260;
  const life = options.life ?? 1500;
  if (!(maxRadius > 0) || !(life > 0)) throw new RangeError('a ripple needs a positive radius and life');
  const rings: Ring[] = [];
  for (let index = 0; index < count; index++) {
    const age = t - index * gap;
    if (age < 0) {
      rings.push({ r: 0, opacity: 0 });
      continue;
    }
    const progress = clamp01(age / life);
    const eased = 1 - Math.pow(1 - progress, 2);
    rings.push({ r: maxRadius * eased, opacity: Math.pow(1 - progress, 2) });
  }
  return rings;
}

/** A synthetic pointer that orbits slowly, so the scene is alive headless. */
export function pointerAt(t: number, area: Rect): Vec {
  const angle = (2 * Math.PI * t) / 9000;
  return {
    x: area.x + area.w / 2 + Math.cos(angle) * area.w * 0.22,
    y: area.y + area.h / 2 + Math.sin(angle) * area.h * 0.18,
  };
}

const TITLE = 'Liquid Distortion';
const EYEBROW = '02 / lens';

export const liquidDistortion = definePortfolio({
  id: 2,
  key: 'liquid-distortion',
  name: TITLE,
  intent: 'A surface that bends around the pointer and settles without a visible loop.',
  api: ['falloff', 'refract', 'rippleRings', 'pointerAt', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const stage = new Stage();
    plate(stage, area, palette);
    const body = heading(stage, area, palette, EYEBROW, TITLE);
    const centre = pointerAt(t, body);
    const maxRadius = Math.min(body.w, body.h) * 0.42;

    for (const dot of dotField(body, 12, 7)) {
      const moved = refract(dot, centre, maxRadius, 9);
      const pull = falloff(Math.hypot(dot.x - centre.x, dot.y - centre.y), maxRadius);
      stage.circle(dot.x + moved.x, dot.y + moved.y, 1.4 + pull * 1.6, {
        fill: mixHex(palette.muted, palette.signal, pull),
        opacity: 0.35 + pull * 0.65,
      });
    }

    for (const ring of rippleRings(t, maxRadius)) {
      if (ring.opacity <= 0) continue;
      stage.circle(centre.x, centre.y, Math.max(1, ring.r), {
        stroke: mixHex(palette.signalSoft, palette.signal, ring.opacity),
        strokeWidth: 1 + ring.opacity,
        opacity: ring.opacity * 0.8,
      });
    }

    stage.circle(centre.x, centre.y, 5, { fill: palette.signal });
    caption(stage, 'lens follows the pointer · rings settle', body.x, body.y + body.h - 6, palette);
    return stage.done();
  },
  check(c: Check) {
    near(c, falloff(0, 100), 1, 'the centre is fully displaced');
    near(c, falloff(100, 100), 0, 'the rim is untouched');
    near(c, falloff(250, 100), 0, 'outside the lens nothing moves');
    const mid = falloff(50, 100);
    truth(c, mid > 0 && mid < 1, 'the falloff is between the two ends');

    const centre = { x: 0, y: 0 };
    const right = refract({ x: 40, y: 0 }, centre, 100, 10);
    near(c, right.x, 10 * falloff(40, 100), 'a point on the axis moves by the falloff');
    near(c, right.y, 0, 'no sideways pull on the axis');
    const diagonal = refract({ x: 30, y: 40 }, centre, 100, 10);
    near(c, Math.hypot(diagonal.x, diagonal.y), 10 * falloff(50, 100), 'the pull is radial regardless of quadrant');
    const inward = refract(centre, centre, 100, 10);
    near(c, inward.x, 0, 'the centre maps to itself');
    truth(c, refract({ x: 140, y: 0 }, centre, 100, 10).x === 0, 'points beyond the lens are unchanged');

    const rings = rippleRings(800, 100);
    eq(c, rings.length, 4, 'four rings are launched');
    const radii = rings.map((ring) => ring.r);
    truth(c, radii.every((r) => r >= 0 && r <= 100), 'every ring stays within the lens');
    truth(c, rings[0] !== undefined && rings[0].r > (rings[3]?.r ?? 0), 'the first ring leads the pack');
    const early = rippleRings(0, 100)[0];
    near(c, early?.r ?? -1, 0, 'at mount the first ring has not expanded');
    const late = rippleRings(1500, 100, { count: 1 });
    near(c, late[0]?.opacity ?? -1, 0, 'a ring is invisible when its life ends');
    truth(c, rippleRings(-10, 100)[0]?.opacity === 0, 'a ring that has not launched is invisible');

    const scene = liquidDistortion.build(760, { x: 0, y: 0, w: 480, h: 320 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    truth(c, scene.nodes.some((node) => node.kind === 'circle' && node.r === 5), 'the lens centre is marked');
    const moved = liquidDistortion.build(4000, { x: 0, y: 0, w: 480, h: 320 }, NOIR);
    const field = (nodes: readonly { kind: string; r?: number }[]): number =>
      nodes.filter((node) => node.kind === 'circle' && (node.r ?? 0) <= 3.2).length;
    eq(c, field(moved.nodes), field(scene.nodes), 'the lens field persists as the pointer moves');
    true;
  },
});

/** A dot field on a regular lattice, used only by this component. */
function dotField(area: Rect, cols: number, rows: number): Vec[] {
  const points: Vec[] = [];
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      points.push({
        x: area.x + ((col + 0.5) * area.w) / cols,
        y: area.y + ((row + 0.5) * area.h) / rows,
      });
    }
  }
  return points;
}
