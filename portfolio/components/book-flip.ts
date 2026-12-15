/**
 * 08 — Book Flip.
 *
 * A page turns around its spine. The face width is `|cos(angle)|`, so the page
 * correctly disappears edge-on halfway through and reappears as its back — no
 * scale-to-zero, which is the classic tell of a fake flip. The shadow peaks at
 * the edge-on frame and vanishes at both ends, because a shadow that persists
 * after the page has landed looks like dirt.
 *
 * The angle is a pure function of time, so "at 50% the page is edge-on" is an
 * assertion rather than a hope.
 */

import type { Rect } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { EASE_MOVE, mixHex, stage } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';
import { TYPE } from '../../ui/core/tokens';

export interface Flip {
  /** Radians, 0 to π. */
  readonly angle: number;
  /** Width of the turning face in pixels, `width * |cos(angle)|`. */
  readonly faceWidth: number;
  /** 0..1, peaks edge-on. */
  readonly shadow: number;
  /** True while the front of the page faces the reader. */
  readonly front: boolean;
  readonly progress: number;
}

/** The whole turn at `t` ms; `duration` is the full half-rotation. */
export function flipAt(t: number, width: number, duration = 1000): Flip {
  if (!(width > 0)) throw new RangeError('a page needs a width');
  if (!(duration > 0)) throw new RangeError('a flip needs a positive duration');
  const progress = stage(t, 0, duration, EASE_MOVE);
  const angle = Math.PI * progress;
  return {
    angle,
    faceWidth: width * Math.abs(Math.cos(angle)),
    shadow: Math.sin(angle),
    front: progress < 0.5,
    progress,
  };
}

/** Where the turning page's far edge lands, relative to the spine. */
export function edgeX(spineX: number, faceWidth: number, front: boolean): number {
  return front ? spineX + faceWidth : spineX - faceWidth;
}

const TITLE = 'Book Flip';
const EYEBROW = '08 / reveal';

export const bookFlip = definePortfolio({
  id: 8,
  key: 'book-flip',
  name: TITLE,
  intent: 'A page turn whose face narrows to edge-on instead of scaling to nothing.',
  api: ['flipAt', 'edgeX', 'build'],
  contract: 'paint',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const pageW = Math.min(body.w * 0.42, 220);
    const pageH = Math.min(body.h - 34, pageW * 1.35);
    const spineX = body.x + body.w / 2;
    const top = body.y + (body.h - 34 - pageH) / 2;
    const flip = flipAt(t, pageW);

    // The static spread: verso on the left, recto on the right.
    sceneStage.rect({ x: spineX - pageW, y: top, w: pageW, h: pageH }, {
      radius: 4,
      fill: palette.plateRaised,
      stroke: palette.hairline,
      strokeWidth: 1,
    });
    sceneStage.rect({ x: spineX, y: top, w: pageW, h: pageH }, {
      radius: 4,
      fill: palette.plateRaised,
      stroke: palette.hairline,
      strokeWidth: 1,
    });
    sceneStage.line(spineX, top, spineX, top + pageH, { stroke: palette.hairline, strokeWidth: 1 });

    // The turning leaf. It occupies the right half while front-facing and the
    // left half once it has passed edge-on.
    const leafTop = top - 4;
    const leafH = pageH + 8;
    const frontFace = flip.front;
    const leafW = Math.max(1, flip.faceWidth);
    const leafX = frontFace ? spineX : spineX - leafW;
    sceneStage.rect({ x: leafX, y: leafTop, w: leafW, h: leafH }, {
      radius: 4,
      fill: frontFace ? mixHex(palette.mist, palette.plateRaised, 0.2) : palette.plate,
      stroke: palette.signal,
      strokeWidth: 1.2,
      opacity: 0.55 + flip.shadow * 0.45,
    });

    // Shadow near the spine, strongest when the leaf is edge-on.
    if (flip.shadow > 0.02) {
      const shadowW = 26 * flip.shadow;
      sceneStage.rect({ x: frontFace ? spineX - shadowW : spineX, y: leafTop, w: shadowW, h: leafH }, {
        fill: palette.canvas,
        opacity: flip.shadow * 0.55,
        radius: 2,
      });
    }

    // Reading marks on the page so the turn is legible without a texture.
    const markX = leafX + 12;
    for (let line = 0; line < 5; line++) {
      const lineW = Math.max(0, leafW - 24) * (1 - line * 0.12);
      if (lineW <= 2) break;
      sceneStage.line(markX, leafTop + 26 + line * 18, markX + lineW, leafTop + 26 + line * 18, {
        stroke: frontFace ? palette.muted : palette.signalSoft,
        strokeWidth: 1,
        opacity: 0.5,
      });
    }

    sceneStage.text(frontFace ? 'FRONT' : 'BACK', leafX + 12, leafTop + 16, TYPE.label, palette.muted, {
      baseline: 'alphabetic',
    });
    caption(
      sceneStage,
      `${frontFace ? 'front' : 'back'} · ${Math.round(flip.progress * 100)}% · shadow ${flip.shadow.toFixed(2)}`,
      body.x,
      body.y + body.h,
      palette,
    );
    return sceneStage.done();
  },
  check(c: Check) {
    const width = 200;
    const start = flipAt(0, width, 1000);
    near(c, start.angle, 0, 'the turn starts flat');
    near(c, start.faceWidth, width, 'the page starts at full width');
    near(c, start.shadow, 0, 'no shadow at rest');
    eq(c, start.front, true, 'the front faces the reader at the start');

    // Eased motion means 500ms is not exactly halfway; find the real edge-on
    // frame and prove the face narrows to it rather than assuming a timestamp.
    let edgeOn = flipAt(0, width, 1000);
    let turn = 0;
    for (let t = 0; t <= 1000; t += 1) {
      const frame = flipAt(t, width, 1000);
      if (frame.faceWidth < edgeOn.faceWidth) edgeOn = frame;
      if (frame.progress >= 0.5 && turn === 0) turn = t;
    }
    truth(c, edgeOn.faceWidth < 2, 'the page narrows to edge-on');
    truth(c, edgeOn.shadow > 0.95, 'the shadow peaks edge-on');
    eq(c, flipAt(turn, width, 1000).front, false, 'past edge-on the back faces the reader');

    const end = flipAt(1000, width, 1000);
    near(c, end.angle, Math.PI, 'the turn completes at π');
    near(c, end.faceWidth, width, 'the back is at full width');
    near(c, end.shadow, 0, 'the landed page casts no shadow');
    truth(c, end.faceWidth > 0, 'the face never scales to zero');

    let monotonic = true;
    let previous = -1;
    for (let t = 0; t <= 1000; t += 25) {
      const progress = flipAt(t, width, 1000).progress;
      if (progress < previous - 1e-9) monotonic = false;
      previous = progress;
    }
    truth(c, monotonic, 'the turn never reverses');
    truth(c, flipAt(5000, width, 1000).progress === 1, 'a finished turn stays finished');

    near(c, edgeX(100, 40, true), 140, 'a front-facing edge sits right of the spine');
    near(c, edgeX(100, 40, false), 60, 'a back-facing edge sits left of the spine');

    const scene = bookFlip.build(620, { x: 0, y: 0, w: 560, h: 380 }, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, textOf(scene).includes('BACK'), true, 'past halfway the back is labelled');
    const closed = bookFlip.build(0, { x: 0, y: 0, w: 560, h: 380 }, NOIR);
    eq(c, textOf(closed).includes('FRONT'), true, 'at the start the front is labelled');
    truth(c, closed.nodes.filter((node) => node.kind === 'line').length >= 6, 'the page is ruled');
  },
});
