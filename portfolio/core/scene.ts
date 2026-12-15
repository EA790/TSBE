/**
 * Scene builder.
 *
 * A thin layer over `Painter` that also collects hit regions, so a component
 * builds its paint list and its interaction list in one pass and cannot forget
 * one of them. The frame and label helpers exist because all ten components
 * share the same shell: a plate with a hairline, an eyebrow, a title, and a body
 * area.
 */

import type { HitRegion } from '../../ui/core/draw';
import { Painter } from '../../ui/core/draw';
import type { Rect } from '../../ui/core/layout';
import { inset } from '../../ui/core/layout';
import { SPACE, TYPE } from '../../ui/core/tokens';
import type { Scene } from './feature';
import type { PortfolioPalette } from './palette';

export class Stage extends Painter {
  readonly regions: HitRegion[] = [];

  /** Register an interactive region alongside the shape that paints it. */
  hit(region: HitRegion): this {
    this.regions.push(region);
    return this;
  }

  done(): Scene {
    return { nodes: this.nodes, regions: this.regions };
  }
}

/** A rounded plate with a hairline, the base layer of every component. */
export function plate(stage: Stage, area: Rect, palette: PortfolioPalette, radius = 18, fill = palette.plate): Rect {
  stage.rect(area, { fill, stroke: palette.hairline, strokeWidth: 1, radius });
  return area;
}

/**
 * Eyebrow + title at the top of a plate. Returns the remaining stage area as an
 * inset, so a component never has to recompute the header height.
 */
export function heading(
  stage: Stage,
  area: Rect,
  palette: PortfolioPalette,
  eyebrow: string,
  title: string,
): Rect {
  const pad = SPACE[5];
  const x = area.x + pad;
  stage.text(eyebrow.toUpperCase(), x, area.y + pad + 8, TYPE.label, palette.signal, { baseline: 'alphabetic' });
  stage.text(title, x, area.y + pad + 34, TYPE.title, palette.mist, { baseline: 'alphabetic' });
  return inset(area, { t: pad + 48, r: pad, b: pad, l: pad });
}

/**
 * Body copy wrapped at `width` by an average advance of 0.52em. The host does
 * not wrap text itself, so a component that needs a paragraph must break it.
 */
export function paragraph(
  stage: Stage,
  text: string,
  x: number,
  y: number,
  width: number,
  palette: PortfolioPalette,
  style = TYPE.small,
): number {
  const words = text.split(' ');
  let line = '';
  let cursorY = y;
  for (const word of words) {
    const next = line.length === 0 ? word : `${line} ${word}`;
    if (next.length * style.size * 0.52 > width && line.length > 0) {
      stage.text(line, x, cursorY, style, palette.muted);
      cursorY += style.size * style.lineHeight;
      line = word;
    } else {
      line = next;
    }
  }
  if (line.length > 0) stage.text(line, x, cursorY, style, palette.muted);
  return cursorY + style.size * style.lineHeight;
}

/** A caption in the muted colour, aligned to a point. */
export function caption(
  stage: Stage,
  text: string,
  x: number,
  y: number,
  palette: PortfolioPalette,
  align: 'left' | 'center' | 'right' = 'left',
): void {
  stage.text(text, x, y, TYPE.caption, palette.muted, { align });
}
