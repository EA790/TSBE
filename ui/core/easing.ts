/**
 * Easing curves, solved without a library.
 *
 * CSS-style cubic Béziers are the shared vocabulary between the UI package
 * (menu and sheet entrance) and the UX package (motion tokens), so they live
 * here rather than being redefined per package. The solver is a bisection on
 * the x axis: 24 iterations is well below a millisecond and, unlike a
 * Newton step with a bad derivative, cannot diverge on a flat curve.
 */

import { clamp01 } from './layout';

export type Easing = (t: number) => number;

const bezier = (u: number, a: number, b: number): number => {
  const v = 1 - u;
  return 3 * v * v * u * a + 3 * v * u * u * b + u * u * u;
};

export function cubicBezier(x1: number, y1: number, x2: number, y2: number): Easing {
  for (const x of [x1, x2]) {
    if (!(x >= 0 && x <= 1)) throw new RangeError(`a control point x must be within 0..1: ${x}`);
  }
  return (t: number): number => {
    const target = clamp01(t);
    if (target === 0 || target === 1) return target;
    let lo = 0;
    let hi = 1;
    let u = target;
    for (let i = 0; i < 24; i++) {
      u = (lo + hi) / 2;
      if (bezier(u, x1, x2) < target) lo = u;
      else hi = u;
    }
    // Only the input is clamped; an overshooting curve is a legitimate style.
    return bezier(u, y1, y2);
  };
}

export const LINEAR: Easing = (t) => clamp01(t);

/** Decelerating; the default for anything entering the screen. */
export const STANDARD = cubicBezier(0.2, 0, 0, 1);
export const ENTER = cubicBezier(0, 0, 0.2, 1);
export const EXIT = cubicBezier(0.4, 0, 1, 1);
/** A long tail that settles rather than stops; used for sheets. */
export const EMPHASIZED = cubicBezier(0.16, 1, 0.3, 1);

/** Linear interpolation, used for crossfades and scroll offsets. */
export const mix = (from: number, to: number, t: number): number => from + (to - from) * clamp01(t);
