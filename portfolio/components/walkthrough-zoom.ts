/**
 * 10 — Walkthrough Zoom.
 *
 * A camera that dollies through a sequence of rooms. Position is interpolated
 * along the stop list and zoom climbs from 1× to 2.6× across the whole run, so
 * each stop is closer than the last — a walkthrough, not a slideshow.
 *
 * `ease` is injectable. The default is ease-move, which is what the eye should
 * see; the check passes `LINEAR` so it can land exactly on a stop and prove the
 * path passes through every room rather than merely starting and ending.
 */

import type { Rect } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { LINEAR, EASE_MOVE, lerp, mixHex, stage } from '../core/motion';
import type { Easing } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Stop {
  readonly x: number;
  readonly y: number;
  readonly label: string;
}

export interface DollyOptions {
  readonly duration?: number;
  readonly ease?: Easing;
  /** Zoom at the final stop. */
  readonly zoom?: number;
}

export interface Dolly {
  readonly x: number;
  readonly y: number;
  readonly z: number;
  readonly progress: number;
  /** Index of the room being approached. */
  readonly index: number;
  /** 0..1 within the current leg. */
  readonly leg: number;
}

/** The camera at `t` ms. Stops are rooms; the zoom is shared across the run. */
export function dollyAt(t: number, stops: readonly Stop[], options: DollyOptions = {}): Dolly {
  if (stops.length < 2) throw new RangeError('a walkthrough needs at least two stops');
  const duration = options.duration ?? 6000;
  const ease = options.ease ?? EASE_MOVE;
  const zoom = options.zoom ?? 2.6;
  if (!(duration > 0)) throw new RangeError('a walkthrough needs a positive duration');
  if (!(zoom > 1)) throw new RangeError('a walkthrough must end closer than it started');
  const progress = stage(t, 0, duration, ease);
  const span = stops.length - 1;
  const raw = progress * span;
  const index = Math.min(span - 1, Math.floor(raw));
  const leg = raw - index;
  const from = stops[index];
  const to = stops[index + 1];
  if (!from || !to) throw new RangeError('a walkthrough stop is missing');
  return {
    x: lerp(from.x, to.x, leg),
    y: lerp(from.y, to.y, leg),
    z: lerp(1, zoom, progress),
    progress,
    index,
    leg,
  };
}

/** A focus box: the camera's frame, scaled by zoom about its centre. */
export function focusBox(area: Rect, zoom: number): Rect {
  if (!(zoom >= 1)) throw new RangeError('a focus box cannot be smaller than the stage');
  const w = area.w / zoom;
  const h = area.h / zoom;
  return { x: area.x + (area.w - w) / 2, y: area.y + (area.h - h) / 2, w, h };
}

const TITLE = 'Walkthrough Zoom';
const EYEBROW = '10 / tour';
const STOPS: readonly Stop[] = [
  { x: 0.2, y: 0.62, label: 'ENTRY' },
  { x: 0.48, y: 0.38, label: 'STUDIO' },
  { x: 0.72, y: 0.56, label: 'GALLERY' },
  { x: 0.86, y: 0.28, label: 'ROOF' },
];

export const walkthroughZoom = definePortfolio({
  id: 10,
  key: 'walkthrough-zoom',
  name: TITLE,
  intent: 'A camera that walks through rooms and arrives closer at every stop.',
  api: ['dollyAt', 'focusBox', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const absolute = STOPS.map((stop) => ({ x: body.x + body.w * stop.x, y: body.y + body.h * stop.y, label: stop.label }));
    const camera = dollyAt(t, absolute);
    const focus = focusBox(body, camera.z);

    // Receding room frames, each scaled by its own depth.
    for (let depth = 3; depth >= 0; depth--) {
      const insetScale = 1 - depth * 0.11 * camera.progress;
      const w = body.w * insetScale;
      const h = body.h * insetScale;
      const rect: Rect = { x: body.x + (body.w - w) / 2, y: body.y + (body.h - h) / 2, w, h };
      sceneStage.rect(rect, {
        radius: 8,
        stroke: mixHex(palette.muted, palette.signal, camera.progress * (1 - depth / 4)),
        strokeWidth: 1,
        opacity: 0.25 + (1 - depth / 4) * camera.progress * 0.5,
      });
    }

    // The stop the camera is inside, and the one it is heading for.
    STOPS.forEach((stop, index) => {
      const target = absolute[index];
      if (!target) return;
      const reached = index <= camera.index + (camera.leg > 0.5 ? 1 : 0);
      sceneStage.circle(target.x, target.y, reached ? 5 : 3, {
        fill: reached ? palette.signal : palette.plateRaised,
        stroke: palette.signal,
        strokeWidth: 1,
      });
      sceneStage.text(stop.label, target.x + 9, target.y + 4, {
        role: 'mono', size: 11, weight: 600, lineHeight: 1.2, tracking: 0.08,
      }, reached ? palette.mist : palette.muted, { baseline: 'alphabetic' });
    });

    // Camera position and its focus frame.
    sceneStage.circle(camera.x, camera.y, 4, { fill: palette.ember });
    sceneStage.rect(focus, { radius: 4, stroke: palette.ember, strokeWidth: 1.2, dash: [6, 5] });

    caption(
      sceneStage,
      `${STOPS[camera.index]?.label ?? ''} → ${STOPS[camera.index + 1]?.label ?? ''} · ×${camera.z.toFixed(2)}`,
      body.x,
      body.y + body.h,
      palette,
    );
    return sceneStage.done();
  },
  check(c: Check) {
    const stops: Stop[] = [
      { x: 0, y: 0, label: 'A' },
      { x: 100, y: 50, label: 'B' },
      { x: 300, y: 100, label: 'C' },
    ];
    const start = dollyAt(0, stops);
    near(c, start.x, 0, 'the camera starts at the first stop');
    near(c, start.z, 1, 'the camera starts at 1×');
    eq(c, start.index, 0, 'the first leg is index 0');

    const end = dollyAt(6000, stops);
    near(c, end.x, 300, 'the camera ends at the last stop');
    near(c, end.y, 100, 'the camera ends at the last stop y');
    near(c, end.z, 2.6, 'the camera ends at 2.6×');
    truth(c, end.leg > 0.999, 'the final leg is complete');

    // With LINEAR, the midpoint of the run lands exactly on the middle stop.
    const middle = dollyAt(3000, stops, { ease: LINEAR });
    near(c, middle.x, 100, 'a linear run passes through the middle stop');
    near(c, middle.y, 50, 'the middle stop y is reached');
    near(c, middle.z, 1.8, 'the zoom at the middle stop is half way to 2.6×');
    eq(c, middle.index, 1, 'the middle stop is the second leg');

    let climbing = true;
    let previous = 0;
    for (let t = 0; t <= 6000; t += 60) {
      const z = dollyAt(t, stops).z;
      if (z < previous - 1e-9) climbing = false;
      previous = z;
    }
    truth(c, climbing, 'the camera only ever moves closer');

    const quarter = dollyAt(1500, stops, { ease: LINEAR });
    near(c, quarter.x, lerp(0, 100, 0.5), 'a linear quarter is exactly half of the first leg');
    truth(c, dollyAt(0, stops).progress === 0, 'progress starts at zero');
    truth(c, dollyAt(6000, stops).progress === 1, 'progress ends at one');

    const box = focusBox({ x: 0, y: 0, w: 400, h: 200 }, 2);
    near(c, box.w, 200, 'a 2× focus box is half the width');
    near(c, box.x, 100, 'the focus box is centred');
    near(c, focusBox({ x: 0, y: 0, w: 400, h: 200 }, 1).h, 200, 'a 1× focus box is the stage');

    const scene = walkthroughZoom.build(2400, { x: 0, y: 0, w: 560, h: 380 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, textOf(scene).includes('ENTRY'), true, 'the stops are labelled');
    eq(c, textOf(scene).includes('ROOF'), true, 'the last stop is labelled');
    truth(c, scene.nodes.some((node) => node.kind === 'rect' && node.dash !== undefined), 'the focus frame is dashed');
    eq(c, walkthroughZoom.build(60000, { x: 0, y: 0, w: 560, h: 380 }, NOIR).nodes.length, scene.nodes.length, 'the final frame is stable');
  },
});

/** Exported for the brief's documentation, not used by the build. */
export const TOUR: readonly Stop[] = STOPS;
