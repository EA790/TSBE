/**
 * 06 — Floral Scramble.
 *
 * A headline arrives a character at a time: each glyph settles at its own
 * threshold and the unresolved ones cycle through a small pool. The scramble is
 * seeded, so a replay produces the same flicker instead of a new one, and it is
 * a pure function of progress — which lets the check assert the two states that
 * matter (fully scrambled at 0, exact at 1) without a timer.
 *
 * The "floral" half is the bloom behind each line: petals open as the line
 * resolves, then hold. They never loop, because a portfolio headline that keeps
 * moving behind the text is the thing charles-unslop warns about.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp01 } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { DURATION, EASE_REVEAL, hashUnit, mixHex, stage } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';
import { TYPE } from '../../ui/core/tokens';

/** ASCII only: the host's font fallback is not part of this package. */
const GLYPHS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#%&*+=<>/';

export interface Glyph {
  readonly char: string;
  readonly resolved: boolean;
  /** Progress at which this character settles. */
  readonly revealAt: number;
}

/**
 * One character at `progress`. A threshold per index spreads the settles across
 * the line; the glyph pool is indexed by a quantised progress so the same frame
 * always paints the same characters.
 */
export function glyphAt(text: string, index: number, progress: number, seed = 1): Glyph {
  const source = text[index];
  if (source === undefined) throw new RangeError(`no character at ${index}`);
  if (!Number.isInteger(index) || index < 0) throw new RangeError('a glyph index is a non-negative whole number');
  const revealAt = 0.12 + 0.72 * hashUnit(seed, index);
  if (source === ' ') return { char: ' ', resolved: true, revealAt: 0 };
  const resolved = clamp01(progress) >= revealAt;
  if (resolved) return { char: source, resolved: true, revealAt };
  const frame = Math.floor(clamp01(progress) * 24);
  const pool = GLYPHS[Math.floor(hashUnit(seed, index, frame) * GLYPHS.length) % GLYPHS.length] ?? '?';
  const char = source === source.toLowerCase() && source !== source.toUpperCase() ? pool.toLowerCase() : pool;
  return { char, resolved: false, revealAt };
}

/** The whole line, with spaces and lengths preserved. */
export function scramble(text: string, progress: number, seed = 1): string {
  let out = '';
  for (let index = 0; index < text.length; index++) out += glyphAt(text, index, progress, seed).char;
  return out;
}

/** Progress at which the last character settles. */
export function settlePoint(text: string, seed = 1): number {
  let last = 0;
  for (let index = 0; index < text.length; index++) last = Math.max(last, glyphAt(text, index, 0, seed).revealAt);
  return last;
}

const TITLE = 'Floral Scramble';
const EYEBROW = '06 / headline';
const LINES = ['A PORTFOLIO', 'IS A PROMISE', 'KEPT IN PUBLIC'] as const;

export const floralScramble = definePortfolio({
  id: 6,
  key: 'floral-scramble',
  name: TITLE,
  intent: 'A headline that settles glyph by glyph and then stays still.',
  api: ['glyphAt', 'scramble', 'settlePoint', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const lineHeight = Math.min(52, (body.h - 48) / LINES.length);

    LINES.forEach((line, lineIndex) => {
      const progress = stage(t, 180 * lineIndex, DURATION.rare * 1.6, EASE_REVEAL);
      const text = scramble(line, progress, 11 + lineIndex);
      const y = body.y + 40 + lineIndex * lineHeight;
      const resolvedRatio = line.split('').filter((_, index) => glyphAt(line, index, progress, 11 + lineIndex).resolved).length / line.length;

      // Petals open with the line and stop at the final radius.
      for (let petal = 0; petal < 5; petal++) {
        const angle = (petal / 5) * Math.PI * 2 + lineIndex * 0.4;
        const radius = 6 + progress * 10;
        sceneStage.circle(body.x + 5 + Math.cos(angle) * radius, y - 8 + Math.sin(angle) * radius, 2 + progress * 2.4, {
          fill: mixHex(palette.signalSoft, palette.signal, progress),
          opacity: 0.25 + progress * 0.6,
        });
      }

      sceneStage.text(text, body.x + 30, y, TYPE.display, mixHex(palette.muted, palette.mist, progress), {
        baseline: 'alphabetic',
      });
      caption(sceneStage, `${Math.round(resolvedRatio * 100)}%`, body.x + body.w, y, palette, 'right');
    });

    caption(sceneStage, 'each glyph settles once · no loop', body.x, body.y + body.h, palette);
    return sceneStage.done();
  },
  check(c: Check) {
    const text = 'BLOOM';
    eq(c, scramble(text, 0).length, text.length, 'the scramble preserves length');
    truth(c, scramble(text, 0) !== text, 'at progress 0 the word is not yet readable');
    eq(c, scramble(text, 0), scramble(text, 0), 'the same frame paints the same glyphs');
    eq(c, scramble(text, 1), text, 'at progress 1 the word is exact');
    truth(c, scramble(text, 0.2) !== scramble(text, 0.3), 'the flicker changes with progress');
    eq(c, scramble('A B', 0).indexOf(' '), 1, 'spaces are preserved');
    eq(c, scramble('A B', 0).length, 3, 'spaces do not change the length');
    eq(c, scramble(text, 0, 1) === scramble(text, 0, 2), false, 'different seeds paint differently');

    const settled = settlePoint(text);
    truth(c, settled >= 0 && settled < 1, 'the last glyph settles before the end');
    eq(c, scramble(text, settled), text, 'every glyph is readable at the settle point');

    const first = glyphAt(text, 0, 0, 7);
    eq(c, first.resolved, false, 'an early glyph is unresolved at the start');
    truth(c, first.revealAt > 0 && first.revealAt <= 1, 'a reveal threshold is a usable fraction');
    truth(c, glyphAt(text, 0, 1, 7).resolved, 'a glyph is resolved at the end');

    const scene = floralScramble.build(2400, { x: 0, y: 0, w: 560, h: 400 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, textOf(scene).includes('A PORTFOLIO'), true, 'the first line is fully settled at 2.4s');
    truth(c, scene.nodes.filter((node) => node.kind === 'circle').length >= 15, 'every line has petals');
    const mounted = floralScramble.build(0, { x: 0, y: 0, w: 560, h: 400 }, NOIR);
    eq(c, textOf(mounted).includes('A PORTFOLIO'), false, 'at mount the headline is still scrambled');
    near(c, floralScramble.build(60000, { x: 0, y: 0, w: 560, h: 400 }, NOIR).nodes.length, scene.nodes.length, 'the final state is stable', 0);
  },
});
