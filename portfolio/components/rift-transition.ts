/**
 * 05 — Rift Transition.
 *
 * The page does not cross-fade; the screen tears open along a jagged seam and
 * the next page is already behind it. The tear is the transition, so it opens
 * on ease-move (the screen is being pulled apart) and closes faster than it
 * opened, because the old view has no reason to linger once the new one is
 * readable.
 *
 * The seam is a polyline, not a straight line: at rest it is flush, and its
 * jitter scales with how far open the rift is. `hashUnit` seeds the jitter, so
 * every replay tears along the same path instead of flickering.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp01 } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { DURATION, EASE_MOVE, EXIT_RATIO, hashUnit, lerp, mixHex, stage } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';
import { TYPE } from '../../ui/core/tokens';

export interface Vec {
  readonly x: number;
  readonly y: number;
}

export interface RiftFrame {
  /** 0 closed, 1 fully open. */
  readonly open: number;
  /** Width of the seam in pixels. */
  readonly gap: number;
  /** Opacity of the page behind the tear. */
  readonly incoming: number;
  /** How far the incoming page still has to travel. */
  readonly incomingShift: number;
  /** Push applied to the page being left. */
  readonly outgoingShift: number;
  readonly outgoingOpacity: number;
}

/**
 * The whole transition as a function of time. `width` is the stage width, since
 * the seam and the travel are fractions of it.
 */
export function rift(t: number, width: number, duration = DURATION.page * 2.6): RiftFrame {
  if (!(width > 0)) throw new RangeError('a rift needs a stage width');
  if (!(duration > 0)) throw new RangeError('a rift needs a positive duration');
  const entry = duration * 0.34;
  const exit = entry * EXIT_RATIO;
  const exitStart = duration - exit;
  const opening = stage(t, 0, entry, EASE_MOVE);
  const closing = stage(t, exitStart, exit);
  const open = clamp01(Math.min(opening, 1 - closing));
  // The old page retires as the tear opens and never comes back; the closing
  // seam closes over the new page, not over the one being left.
  return {
    open,
    gap: Math.min(width * 0.34, 180) * open,
    incoming: opening,
    incomingShift: width * 0.18 * (1 - opening),
    outgoingShift: -width * 0.04 * open,
    outgoingOpacity: 1 - opening,
  };
}

/**
 * The seam as a polyline from top to bottom. At `open = 0` every point shares
 * one x, so the path is invisible; as it opens the points fan out.
 */
export function tearPath(x: number, top: number, bottom: number, open: number, options: { steps?: number; seed?: number; spread?: number } = {}): Vec[] {
  const steps = options.steps ?? 22;
  const seed = options.seed ?? 7;
  const spread = options.spread ?? 16;
  if (!Number.isInteger(steps) || steps < 2) throw new RangeError('a seam needs at least two points');
  const points: Vec[] = [];
  for (let index = 0; index < steps; index++) {
    const u = index / (steps - 1);
    const jitter = (hashUnit(seed, index) - 0.5) * spread * clamp01(open);
    points.push({ x: x + jitter, y: lerp(top, bottom, u) });
  }
  return points;
}

const TITLE = 'Rift Transition';
const EYEBROW = '05 / page change';

export const riftTransition = definePortfolio({
  id: 5,
  key: 'rift-transition',
  name: TITLE,
  intent: 'A page change that tears open instead of cross-fading.',
  api: ['rift', 'tearPath', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const frame = rift(t, body.w);

    // Incoming page, sitting behind and still sliding.
    const incoming: Rect = {
      x: body.x + frame.incomingShift,
      y: body.y,
      w: body.w - frame.incomingShift,
      h: body.h - 26,
    };
    sceneStage.rect(incoming, {
      radius: 12,
      fill: mixHex(palette.plate, palette.signalSoft, 0.28 * frame.incoming),
      opacity: frame.incoming,
    });
    sceneStage.text('NEXT', incoming.x + 18, incoming.y + 28, TYPE.mono, palette.onSignal, {
      baseline: 'alphabetic',
    });

    // Outgoing page, torn along the seam.
    const outgoing: Rect = {
      x: body.x + frame.outgoingShift,
      y: body.y,
      w: body.w - frame.gap - frame.outgoingShift,
      h: body.h - 26,
    };
    sceneStage.rect(outgoing, {
      radius: 12,
      fill: palette.plateRaised,
      opacity: frame.outgoingOpacity,
    });
    sceneStage.text('NOW', outgoing.x + 18, outgoing.y + 28, TYPE.mono, palette.mist, {
      baseline: 'alphabetic',
    });

    const seamX = body.x + outgoing.w + frame.outgoingShift + frame.gap / 2;
    const points = tearPath(seamX, body.y, body.y + body.h - 26, frame.open);
    for (let index = 1; index < points.length; index++) {
      const from = points[index - 1];
      const to = points[index];
      if (!from || !to) continue;
      sceneStage.line(from.x, from.y, to.x, to.y, {
        stroke: palette.signal,
        strokeWidth: 1 + frame.open * 2,
        opacity: 0.35 + frame.open * 0.65,
      });
    }

    caption(
      sceneStage,
      `seam ${Math.round(frame.open * 100)}% · next ${Math.round(frame.incoming * 100)}%`,
      body.x,
      body.y + body.h,
      palette,
    );
    return sceneStage.done();
  },
  check(c: Check) {
    const width = 480;
    const duration = DURATION.page * 2.6;
    const start = rift(0, width, duration);
    near(c, start.open, 0, 'the rift starts closed');
    near(c, start.gap, 0, 'a closed rift has no gap');
    near(c, start.incoming, 0, 'the next page is not visible at the start');
    near(c, start.incomingShift, width * 0.18, 'the next page starts off to the side');

    const peak = rift(duration * 0.4, width, duration);
    near(c, peak.open, 1, 'the rift is fully open in the hold', 1e-6);
    truth(c, peak.gap > width * 0.2, 'the open seam is wide');
    near(c, peak.outgoingShift, -width * 0.04, 'the old page is pushed left', 1e-6);

    const end = rift(duration, width, duration);
    near(c, end.open, 0, 'the rift closes again');
    near(c, end.outgoingOpacity, 0, 'the old page has retired by the end');
    near(c, end.incoming, 1, 'the new page stays after the seam closes');
    near(c, end.incomingShift, 0, 'the new page has finished sliding');

    const entry = duration * 0.34;
    const exit = entry * EXIT_RATIO;
    truth(c, exit < entry, 'closing is shorter than opening');
    truth(c, rift(entry, width, duration).open > 0.99, 'opening completes in its own phase');

    // Monotonic opening, then monotonic closing: no bounce in the seam.
    let rising = true;
    let falling = true;
    let previous = 0;
    for (let t = 0; t <= entry; t += 10) {
      const open = rift(t, width, duration).open;
      if (open < previous - 1e-9) rising = false;
      previous = open;
    }
    previous = 1;
    for (let t = duration - exit; t <= duration; t += 5) {
      const open = rift(t, width, duration).open;
      if (open > previous + 1e-9) falling = false;
      previous = open;
    }
    truth(c, rising, 'the seam opens monotonically');
    truth(c, falling, 'the seam closes monotonically');

    const straight = tearPath(100, 0, 200, 0);
    truth(c, straight.every((point) => Math.abs(point.x - 100) < 1e-9), 'a closed seam is straight');
    const torn = tearPath(100, 0, 200, 1, { spread: 30 });
    truth(c, torn.some((point) => Math.abs(point.x - 100) > 3), 'an open seam is jagged');
    eq(c, torn[0]?.y, 0, 'the seam starts at the top');
    eq(c, torn[torn.length - 1]?.y, 200, 'the seam ends at the bottom');
    const same = tearPath(100, 0, 200, 1).map((point) => point.x);
    const again = tearPath(100, 0, 200, 1).map((point) => point.x);
    eq(c, again, same, 'the seam is deterministic');

    const scene = riftTransition.build(duration * 0.45, { x: 0, y: 0, w: 520, h: 340 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, textOf(scene).includes('NEXT'), true, 'the incoming page is labelled');
    truth(c, scene.nodes.filter((node) => node.kind === 'line').length >= 20, 'the seam is drawn as segments');
    truth(c, riftTransition.build(0, { x: 0, y: 0, w: 520, h: 340 }, NOIR).nodes.length > 0, 'the closed state still paints');
  },
});
