/**
 * 04 — Record Wall.
 *
 * A wall of sleeves, one per reference. Nothing moves in a resting wall: the
 * hover is what lifts a record off the wall, tilts it toward the pointer and
 * lets it drift on a slow sine. The restraint is the point — a portfolio wall
 * that animates by itself is noise, so the default state has zero rotation.
 *
 * The drag-through helper allows a finger to pull a record sideways past its
 * sleeve; `rubberBand` caps how far, so a record never leaves the wall.
 */

import type { Rect } from '../../ui/core/layout';
import { clamp, contains } from '../../ui/core/layout';
import { definePortfolio, eq, near, truth, paints, textOf } from '../core/feature';
import type { Check } from '../core/feature';
import { DURATION, drift, mixHex, rubberBand, stage, wave } from '../core/motion';
import type { PortfolioPalette } from '../core/palette';
import { NOIR } from '../core/palette';
import { caption, heading, plate, Stage } from '../core/scene';

export interface Sleeve {
  readonly id: number;
  readonly rect: Rect;
}

export interface WallOptions {
  readonly cols?: number;
  readonly gap?: number;
  /** Width / height of one sleeve. */
  readonly aspect?: number;
}

/** A grid of sleeve rectangles, each fully inside `area`. */
export function wallLayout(area: Rect, count: number, options: WallOptions = {}): Sleeve[] {
  const cols = options.cols ?? 4;
  const gap = options.gap ?? 16;
  const aspect = options.aspect ?? 0.82;
  if (!Number.isInteger(count) || count < 1) throw new RangeError('a wall needs at least one record');
  if (!Number.isInteger(cols) || cols < 1) throw new RangeError('a wall needs whole columns');
  const rows = Math.ceil(count / cols);
  const cellW = (area.w - gap * (cols - 1)) / cols;
  const cellH = (area.h - gap * (rows - 1)) / rows;
  const w = Math.min(cellW, cellH * aspect);
  const h = w / aspect;
  const sleeves: Sleeve[] = [];
  for (let index = 0; index < count; index++) {
    const col = index % cols;
    const row = Math.floor(index / cols);
    sleeves.push({
      id: index,
      rect: {
        x: area.x + col * (cellW + gap) + (cellW - w) / 2,
        y: area.y + row * (cellH + gap) + (cellH - h) / 2,
        w,
        h,
      },
    });
  }
  return sleeves;
}

/** Tilt in degrees. Zero at rest; the hovered record leans and breathes. */
export function recordTilt(id: number, t: number, hovered: number | null): number {
  if (hovered !== id) return 0;
  return drift(t, 3.4, 0.4, id * 0.17);
}

/** Vertical lift in pixels for the hovered record. */
export function recordLift(id: number, t: number, hovered: number | null): number {
  if (hovered !== id) return 0;
  const settle = stage(t, 0, DURATION.popover);
  return -6 * settle + drift(t, 2, 0.5, id * 0.31);
}

/**
 * Horizontal drag past the sleeve. `pointerX` is where the finger is; the
 * result is how far the record has been carried, capped by the rubber band.
 */
export function recordDrag(rect: Rect, pointerX: number, maxDrag = 48): number {
  if (maxDrag <= 0) throw new RangeError('a drag needs room to move');
  const past = pointerX - (rect.x + rect.w);
  if (past <= 0) return 0;
  return clamp(rubberBand(past, 8, 90, maxDrag), 0, maxDrag);
}

/** The record a pointer is over, or null. */
export function hoveredRecord(sleeves: readonly Sleeve[], pointer: { x: number; y: number } | null): number | null {
  if (!pointer) return null;
  for (const sleeve of sleeves) if (contains(sleeve.rect, pointer.x, pointer.y)) return sleeve.id;
  return null;
}

/** A pointer path that crosses the wall, so the scene is inspectable headless. */
export function sweepPointer(t: number, area: Rect): { x: number; y: number } {
  return {
    x: area.x + ((t / 7000) % 1) * area.w,
    y: area.y + area.h * (0.35 + 0.2 * wave(t / 1000, 0.11)),
  };
}

const TITLE = 'Record Wall';
const EYEBROW = '04 / index';
export const recordWall = definePortfolio({
  id: 4,
  key: 'record-wall',
  name: TITLE,
  intent: 'A quiet wall of sleeves where only the hovered record moves.',
  reference: 'https://motionsites.ai/?prompt=record-wall',
  api: ['wallLayout', 'recordTilt', 'recordLift', 'recordDrag', 'hoveredRecord', 'sweepPointer', 'build'],
  contract: 'paint+input',
  build(t: number, area: Rect, palette: PortfolioPalette = NOIR) {
    const sceneStage = new Stage();
    plate(sceneStage, area, palette);
    const body = heading(sceneStage, area, palette, EYEBROW, TITLE);
    const sleeves = wallLayout(body, 8, { cols: 4, gap: 18, aspect: 0.84 });
    const pointer = sweepPointer(t, body);
    const hovered = hoveredRecord(sleeves, pointer);

    for (const sleeve of sleeves) {
      const isHovered = hovered === sleeve.id;
      const lift = recordLift(sleeve.id, t, hovered);
      const tilt = recordTilt(sleeve.id, t, hovered);
      const drag = recordDrag(sleeve.rect, pointer.x);
      const rect: Rect = { ...sleeve.rect, x: sleeve.rect.x + drag * (isHovered ? 1 : 0), y: sleeve.rect.y + lift };
      sceneStage.rect(rect, {
        radius: 8,
        fill: isHovered ? palette.plateRaised : palette.plate,
        stroke: isHovered ? palette.signal : palette.hairline,
        strokeWidth: isHovered ? 1.5 : 1,
      });
      const cx = rect.x + rect.w / 2;
      const cy = rect.y + rect.h / 2;
      const radius = Math.min(rect.w, rect.h) * 0.4;
      sceneStage.circle(cx, cy, radius, { fill: mixHex(palette.canvas, palette.mist, 0.1) });
      sceneStage.circle(cx, cy, radius * 0.34, { fill: mixHex(palette.signalSoft, palette.signal, isHovered ? 0.8 : 0.25) });
      sceneStage.circle(cx, cy, 2.2, { fill: palette.canvas });
      // The tilt is painted as a marker line so it is visible without a transform.
      if (tilt !== 0) {
        const rad = (tilt * Math.PI) / 180;
        sceneStage.line(cx - Math.cos(rad) * radius, cy - Math.sin(rad) * radius, cx, cy, {
          stroke: palette.signal,
          strokeWidth: 1.5,
          opacity: 0.7,
        });
      }
      sceneStage.hit({
        id: `record-${sleeve.id}`,
        rect,
        role: 'button',
        label: `Record ${sleeve.id + 1}`,
        hint: 'Lift to preview',
      });
    }

    caption(
      sceneStage,
      hovered === null ? 'rest · nothing moves' : `hover · record ${hovered + 1}`,
      body.x,
      body.y + body.h - 6,
      palette,
    );
    return sceneStage.done();
  },
  check(c: Check) {
    const area = { x: 0, y: 0, w: 480, h: 300 };
    const sleeves = wallLayout(area, 8, { cols: 4, gap: 18, aspect: 0.84 });
    eq(c, sleeves.length, 8, 'every record gets a sleeve');

    let overlap = false;
    let outside = false;
    for (let a = 0; a < sleeves.length; a++) {
      const first = sleeves[a];
      if (!first) continue;
      if (first.rect.x < area.x || first.rect.y < area.y || first.rect.x + first.rect.w > area.x + area.w + 1e-6 || first.rect.y + first.rect.h > area.y + area.h + 1e-6) {
        outside = true;
      }
      for (let b = a + 1; b < sleeves.length; b++) {
        const second = sleeves[b];
        if (!second) continue;
        const dx = Math.min(first.rect.x + first.rect.w, second.rect.x + second.rect.w) - Math.max(first.rect.x, second.rect.x);
        const dy = Math.min(first.rect.y + first.rect.h, second.rect.y + second.rect.h) - Math.max(first.rect.y, second.rect.y);
        if (dx > 0.5 && dy > 0.5) overlap = true;
      }
    }
    truth(c, !overlap, 'sleeves do not overlap');
    truth(c, !outside, 'sleeves stay inside the stage');

    near(c, recordTilt(2, 1234, null), 0, 'a resting record does not tilt');
    near(c, recordLift(2, 1234, null), 0, 'a resting record does not lift');
    const tilt = recordTilt(2, 1234, 2);
    truth(c, Math.abs(tilt) <= 3.5, 'the hover tilt stays subtle');
    truth(c, recordLift(2, 600, 2) < 0, 'the hovered record lifts');

    const sleeve = sleeves[0];
    if (!sleeve) throw new Error('missing sleeve');
    near(c, recordDrag(sleeve.rect, sleeve.rect.x), 0, 'a pointer inside the sleeve does not drag it');
    truth(c, recordDrag(sleeve.rect, sleeve.rect.x + sleeve.rect.w + 100) <= 48, 'the drag is capped');
    truth(c, recordDrag(sleeve.rect, sleeve.rect.x + sleeve.rect.w + 20) > 0, 'a pointer past the sleeve drags it');

    const centre = { x: sleeve.rect.x + sleeve.rect.w / 2, y: sleeve.rect.y + sleeve.rect.h / 2 };
    eq(c, hoveredRecord(sleeves, centre), 0, 'hit testing finds the first record');
    eq(c, hoveredRecord(sleeves, null), null, 'no pointer means no hover');
    eq(c, hoveredRecord(sleeves, { x: -50, y: -50 }), null, 'a pointer outside the wall hovers nothing');

    const scene = recordWall.build(1200, area, NOIR);
    truth(c, paints(scene), 'the component paints something');
    eq(c, textOf(scene).includes(TITLE), true, 'title is painted');
    eq(c, scene.regions.length, 8, 'every record is reachable');
    const label = scene.regions[0]?.label ?? '';
    truth(c, label.length > 0, 'every record has an accessible name');
    eq(c, recordWall.build(0, area, NOIR).regions.length, 8, 'regions do not depend on the hover');

    // The hover state must actually differ, or "paint+input" would be a lie.
    let everyHoverResolves = true;
    for (const sleeve of sleeves) {
      const inside = { x: sleeve.rect.x + sleeve.rect.w / 2, y: sleeve.rect.y + sleeve.rect.h / 2 };
      if (hoveredRecord(sleeves, inside) !== sleeve.id) everyHoverResolves = false;
    }
    truth(c, everyHoverResolves, 'every sleeve centre hovers its own record');
  },
});
