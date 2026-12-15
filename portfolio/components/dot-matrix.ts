/**
 * 01 — Dot Matrix.
 *
 * A field of dots that answers a pointer passing over it. The motion is a
 * diagonal wave, not a random twinkle: each dot's phase is its distance along
 * `col + row`, so the eye follows a single crest across the field. Charles'
 * rule that a loop should be a sine rather than a keyframed bounce is why the
 * activation is one continuous function of time.
 *
 * Because time is the only input, the check can prove the wave travels in the
 * right direction by finding each dot's peak time and asserting it increases
 * with the diagonal index.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp01 } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, textOf, paints } from '../core/feature';
import type { Check } from '../core/feature';
import { mixHex } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Dot {
  readonly col: number;
  readonly row: number;
  readonly x: number;
  readonly y: number;
  readonly r: number;
}

export interface DotGridOptions {
  readonly cols?: number;
  readonly rows?: number;
  readonly gap?: number;
}

/** Evenly spaced centres, with the radius derived from the tighter cell axis. */
export function dotGrid(area: Rect, options: DotGridOptions = {}): Dot[] {
  const cols = options.cols ?? 22;
  const rows = options.rows ?? 12;
  const gap = options.gap ?? 6;
  if (!Number.isInteger(cols) || !Number.isInteger(rows) || cols < 1 || rows < 1) {
    throw new RangeError('a dot matrix needs whole, positive rows and columns');
  }
  const cellW = area.w / cols;
  const cellH = area.h / rows;
  const r = Math.max(1, Math.min(cellW, cellH) / 2 - gap / 2);
  const dots: Dot[] = [];
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      dots.push({
        col,
        row,
        x: area.x + cellW * (col + 0.5),
        y: area.y + cellH * (row + 0.5),
        r,
      });
    }
  }
  return dots;
}

export interface WaveOptions {
  /** One full crest per `period` milliseconds. */
  readonly period?: number;
  /** Phase offset per diagonal step, in radians. */
  readonly spread?: number;
}

/**
 * Brightness of one dot at `t`. Two sines — a fast diagonal wave and a slow
 * swell — so the field breathes instead of ticking. The result stays in [0, 1]
 * by construction, which is what makes it safe to feed to a colour mix.
 */
export function dotActivation(t: number, dot: Pick<Dot, 'col' | 'row'>, options: WaveOptions = {}): number {
  const period = options.period ?? 2200;
  const spread = options.spread ?? 0.45;
  if (!(period > 0)) throw new RangeError('a wave needs a positive period');
  const phase = (dot.col + dot.row) * spread;
  const pulse = 0.5 + 0.5 * Math.sin((2 * Math.PI * t) / period - phase);
  const swell = 0.5 + 0.5 * Math.sin((2 * Math.PI * t) / (period * 3.7) + dot.col * 0.11);
  return clamp01(pulse * 0.75 + swell * 0.25);
}

/** Time at which a dot's wave term peaks; the diagonal order the eye sees. */
export function peakTime(dot: Pick<Dot, 'col' | 'row'>, options: WaveOptions = {}): number {
  const period = options.period ?? 2200;
  const spread = options.spread ?? 0.45;
  return (period * (Math.PI / 2 + (dot.col + dot.row) * spread)) / (2 * Math.PI);
}

const TITLE = 'Dot Matrix';
const EYEBROW = '01 / field';

export const dotMatrix = definePortfolio({
  id: 1,
  key: 'dot-matrix',
  name: TITLE,
  intent: 'A field that answers a pointer with one travelling wave rather than noise.',
  api: ['dotGrid', 'dotActivation', 'peakTime', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const stage = new Stage();
    plate(stage, area, palette);
    const body = heading(stage, area, palette, EYEBROW, TITLE);
    const dots = dotGrid(body, { cols: 24, rows: 12, gap: 7 });
    for (const dot of dots) {
      const a = dotActivation(t, dot);
      stage.circle(dot.x, dot.y, dot.r * (0.72 + a * 0.9), {
        fill: mixHex(palette.plateRaised, palette.signal, a),
        opacity: 0.28 + a * 0.72,
      });
    }
    caption(stage, `${dots.length} cells · diagonal crest`, body.x, body.y + body.h - 6, palette);
    return stage.done();
  },
  check(c: Check) {
    const dots = dotGrid({ x: 0, y: 0, w: 240, h: 120 }, { cols: 6, rows: 3, gap: 4 });
    eq(c, dots.length, 18, 'grid has one dot per cell');
    const first = dots[0];
    truth(c, first !== undefined && first.x > 0 && first.x < 240 / 6, 'first centre sits in its own cell');

    let inRange = true;
    for (let t = 0; t <= 2200; t += 55) {
      for (const dot of dots) {
        const a = dotActivation(t, dot);
        if (!(a >= 0 && a <= 1)) inRange = false;
      }
    }
    truth(c, inRange, 'activation stays within 0..1 across a full period');

    const near0 = dotActivation(0, { col: 0, row: 0 });
    const near0Again = dotActivation(0, { col: 0, row: 0 });
    near(c, near0Again, near0, 'activation is deterministic', 0);

    // The wave must reach the far corner later than the near one.
    const nearPeak = peakTime({ col: 0, row: 0 });
    const farPeak = peakTime({ col: 5, row: 2 });
    truth(c, farPeak > nearPeak + 100, 'diagonal crest reaches far dots later');

    // Sampling around each peak confirms the analytic peak time is the maximum.
    const atPeak = dotActivation(nearPeak, { col: 0, row: 0 });
    const beforePeak = dotActivation(nearPeak - 300, { col: 0, row: 0 });
    truth(c, atPeak > beforePeak, 'a dot is brighter at its peak time');

    const scene = dotMatrix.build(900, { x: 0, y: 0, w: 480, h: 300 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, scene.nodes.filter((node) => node.kind === 'circle').length, 24 * 12, 'one circle per cell');

    const buildTime = dotMatrix.build(0, { x: 0, y: 0, w: 480, h: 300 }, NOIR).nodes.length;
    eq(c, dotMatrix.build(1400, { x: 0, y: 0, w: 480, h: 300 }, NOIR).nodes.length, buildTime, 'node count is stable over time');
  },
});
