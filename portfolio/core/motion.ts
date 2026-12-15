/**
 * Portfolio motion core.
 *
 * The rules come from charles-ux-animation, and they live here as values rather
 * than as advice in a comment: one named curve per job, the duration table, a
 * 40–70ms stagger, exits 30% shorter than entrances, entrances that never start
 * from `scale(0)`, loops driven by a sine wave, and reduced motion that keeps
 * opacity while dropping every transform.
 *
 * Everything is a pure function of time. That is what lets a headless check
 * assert "at 180ms the card is 95% through its entrance and the rows have not
 * started" without a browser, a frame loop or a sleep.
 */

import { clamp01 } from '../../ui/core/layout';
import { cubicBezier, mix } from '../../ui/core/easing';
import type { Easing } from '../../ui/core/easing';

export type { Easing } from '../../ui/core/easing';
export { LINEAR } from '../../ui/core/easing';

/* ----------------------------------------------------------------- tokens */

/**
 * Entering and leaving the screen: ease-out, because it covers most of the
 * distance in the first frames and so reads as instant.
 */
export const EASE_OUT = cubicBezier(0.32, 0.72, 0, 1);
/** Moving or resizing while on screen: pull away, then brake. */
export const EASE_MOVE = cubicBezier(0.77, 0, 0.175, 1);
/** A long, deliberate reveal for a rare moment. */
export const EASE_REVEAL = cubicBezier(0.19, 1, 0.22, 1);

export const DURATION = {
  press: 140,
  tooltip: 125,
  popover: 200,
  modal: 260,
  move: 240,
  page: 340,
  rare: 480,
} as const;

export type DurationName = keyof typeof DURATION;

/** Exits are quieter and shorter; the same object must not linger. */
export const EXIT_RATIO = 0.7;

/** Entrances start at 0.95, never 0: nothing real appears from a point. */
export const ENTER_SCALE = 0.95;
/** A pressed control answers on the same frame, at 3%. */
export const PRESS_SCALE = 0.97;

/** Between copies of one element entering together. */
export const STAGGER_MS = 55;
/** A stagger only offsets the first six; the rest arrive with the sixth. */
export const STAGGER_LIMIT = 6;

export const ms = (value: number): number => value / 1000;

/* ---------------------------------------------------------------- helpers */

export const lerp = (from: number, to: number, t: number): number => from + (to - from) * t;

export function mapRange(value: number, from: readonly [number, number], to: readonly [number, number], clamp = true): number {
  const span = from[1] - from[0];
  if (span === 0) throw new RangeError('a mapped range cannot be empty');
  const raw = (value - from[0]) / span;
  const t = clamp ? clamp01(raw) : raw;
  return lerp(to[0], to[1], t);
}

/**
 * Eased progress of one stage, from 0 to 1. A delay before the start is not a
 * separate state: the value simply holds at 0, so scrubbing backwards is safe.
 */
export function stage(t: number, delayMs: number, durationMs: number, curve: Easing = EASE_OUT): number {
  if (!(durationMs > 0)) throw new RangeError('a stage needs a positive duration');
  if (!(delayMs >= 0)) throw new RangeError('a stage delay cannot be negative');
  return curve(clamp01((t - delayMs) / durationMs));
}

/** Progress for item `index` of a staggered group; the seventh waits for the sixth. */
export function staggered(t: number, index: number, gapMs: number = STAGGER_MS, durationMs: number = DURATION.modal, curve: Easing = EASE_OUT): number {
  if (!Number.isInteger(index) || index < 0) throw new RangeError('a stagger index is a non-negative whole number');
  const slot = Math.min(index, STAGGER_LIMIT - 1);
  return stage(t, slot * gapMs, durationMs, curve);
}

/**
 * An entrance as the host applies it. Reduced motion keeps the fade and drops
 * the transform, so the end state is identical and nothing moves.
 */
export interface Entrance {
  opacity: number;
  translateY: number;
  scale: number;
}

export function entrance(t: number, options: { delayMs?: number; durationMs?: number; distance?: number; reduced?: boolean; fromScale?: number } = {}): Entrance {
  const delay = options.delayMs ?? 0;
  const duration = options.durationMs ?? DURATION.modal;
  const distance = options.distance ?? 12;
  const fromScale = options.fromScale ?? ENTER_SCALE;
  if (!(fromScale > 0 && fromScale <= 1)) throw new RangeError('an entrance scale is within (0, 1]');
  const p = stage(t, delay, duration, EASE_OUT);
  if (options.reduced === true) return { opacity: p, translateY: 0, scale: 1 };
  return { opacity: p, translateY: (1 - p) * distance, scale: lerp(fromScale, 1, p) };
}

/** A press that glides back if the finger lifts mid-press. */
export const pressScale = (held: boolean, tSinceRelease = 0, reduced = false): number => {
  if (reduced) return 1;
  if (held) return PRESS_SCALE;
  return lerp(PRESS_SCALE, 1, stage(tSinceRelease, 0, DURATION.press));
};

/**
 * A damped spring, sampled analytically. Underdamped by default (bounce 0 is
 * critical damping), and it never overshoots by more than the bounce allows.
 * `t` is seconds since release.
 */
export function spring(t: number, options: { from?: number; to?: number; stiffness?: number; damping?: number; mass?: number } = {}): number {
  const from = options.from ?? 0;
  const to = options.to ?? 1;
  const stiffness = options.stiffness ?? 300;
  const damping = options.damping ?? 30;
  const mass = options.mass ?? 1;
  if (!(stiffness > 0) || !(damping >= 0) || !(mass > 0)) throw new RangeError('a spring needs positive stiffness and mass and a non-negative damping');
  if (!(t >= 0)) throw new RangeError('a spring time cannot be negative');
  const omega = Math.sqrt(stiffness / mass);
  const zeta = damping / (2 * Math.sqrt(stiffness * mass));
  if (zeta >= 1) {
    // Critically or over-damped: no oscillation, just an approach.
    const settle = Math.exp(-omega * t);
    return to + (from - to) * settle * (1 + omega * t);
  }
  const damped = omega * Math.sqrt(1 - zeta * zeta);
  const envelope = Math.exp(-zeta * omega * t);
  return to + (from - to) * envelope * (Math.cos(damped * t) + ((zeta * omega) / damped) * Math.sin(damped * t));
}

/** A loop, in cycles per second, offset in cycles so a row breathes as one thing. */
export const wave = (t: number, rate: number, offset = 0): number => Math.sin(2 * Math.PI * (rate * t + offset));

/** Drift in pixels within ±height, with two harmonics so it is not mechanical. */
export function drift(t: number, height = 10, rate = 0.35, offset = 0): number {
  const base = wave(t, rate, offset);
  const second = wave(t, rate * 2, offset + 0.25);
  return (height * (base + second / 2)) / 1.5;
}

/** Past a bound the pull keeps moving with diminishing returns. */
export function rubberBand(overshoot: number, deadZone = 12, softness = 150, ceiling = 64): number {
  const past = Math.max(0, Math.abs(overshoot) - deadZone);
  if (!(softness > 0) || !(ceiling >= 0)) throw new RangeError('rubber band constants must be usable');
  return Math.sign(overshoot) * ceiling * (past / (past + softness));
}

/**
 * Smoothstep falloff: 1 at the centre, 0 at the rim, with zero slope at both
 * ends. A linear edge would show a crease where a lens stops bending.
 */
export function falloff(distance: number, radius: number): number {
  if (!(radius > 0)) throw new RangeError('a falloff needs a positive radius');
  if (distance >= radius) return 0;
  const t = 1 - Math.max(0, distance) / radius;
  return t * t * (3 - 2 * t);
}

/** Travels between two points on a curve that bulges off the straight line. */
export function alongArc(start: { x: number; y: number }, end: { x: number; y: number }, lift: number, progress: number): { x: number; y: number } {
  const p = clamp01(progress);
  return {
    x: lerp(start.x, end.x, p),
    y: lerp(start.y, end.y, p) - lift * Math.sin(Math.PI * p),
  };
}

/** Scale peaks at 1.3 mid-flight, so the object reads as rising off the page. */
export const flightScale = (progress: number, peak = 1.3): number => 1 + (peak - 1) * Math.sin(Math.PI * clamp01(progress));

/* ---------------------------------------------------------------- colours */

/**
 * Mixes two colours in sRGB. The portfolio palette is already low-chroma, so
 * the muddy midpoint an sRGB mix can produce does not appear; a saturated
 * palette would want OKLCH instead.
 */
export function mixHex(from: string, to: string, t: number): string {
  const parse = (hex: string): [number, number, number] => {
    const text = hex.replace('#', '');
    if (!/^[0-9a-f]{6}$/i.test(text)) throw new Error(`not a six-digit colour: ${hex}`);
    return [parseInt(text.slice(0, 2), 16), parseInt(text.slice(2, 4), 16), parseInt(text.slice(4, 6), 16)];
  };
  const a = parse(from);
  const b = parse(to);
  const p = clamp01(t);
  const channel = (index: 0 | 1 | 2): string => Math.round(mix(a[index], b[index], p)).toString(16).padStart(2, '0');
  return `#${channel(0)}${channel(1)}${channel(2)}`;
}

/** A deterministic unit value from three whole numbers, for layout jitter. */
export function hashUnit(...parts: readonly number[]): number {
  let hash = 0x811c9dc5;
  for (const part of parts) {
    let value = Math.floor(part) | 0;
    for (let byte = 0; byte < 4; byte++) {
      hash ^= (value >>> (byte * 8)) & 0xff;
      hash = Math.imul(hash, 0x01000193) >>> 0;
    }
  }
  return hash / 0x100000000;
}

export { clamp01 };
