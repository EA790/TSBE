/**
 * Web UI: presentation.
 *
 * Four features that describe *how the page looks* without owning a DOM. Each
 * returns data a host can serialise: resolved track sizes, a breakpoint name, a
 * CSS custom-property map, a keyframes string. That keeps them checkable in Bun
 * and keeps the browser the only place that paints.
 */

import { defineWebFeature, eq, near, throws, truth } from '../core/feature';
import { assertNonNegative, assertPositive } from '../core/_shared';
import { DARK, FONT_FAMILY, LIGHT, TYPE, type Palette, type ThemeName } from '../../ui/core/tokens';
import { contrastRatio } from '../../ui/core/color';

/* ---------------------------------------------------------- 1 Web layouts */

export type Track = { kind: 'px'; value: number } | { kind: 'fr'; value: number } | { kind: 'auto'; value: number };

export const px = (value: number): Track => ({ kind: 'px', value });
export const fr = (value: number): Track => ({ kind: 'fr', value });
/** An intrinsic track with a measured content size, treated as fixed for layout. */
export const auto = (value: number): Track => ({ kind: 'auto', value });

export interface TrackSize {
  /** Resolved pixel size. */
  size: number;
  kind: Track['kind'];
  /** True when the track had to be clamped by `min`. */
  clamped: boolean;
}

/**
 * Resolves a CSS grid template. Gaps are subtracted first, then fixed tracks,
 * and whatever remains is split by `fr` weight — the same order the browser
 * uses, which is why a `1fr` next to a `100px` track is not a third of the
 * container.
 */
export function gridTracks(container: number, tracks: readonly Track[], gap = 0): TrackSize[] {
  assertNonNegative(container, 'a grid container');
  assertNonNegative(gap, 'a grid gap');
  if (tracks.length === 0) return [];
  const gaps = gap * (tracks.length - 1);

  let fixed = 0;
  let flexWeight = 0;
  for (const track of tracks) {
    if (!(track.value >= 0)) throw new RangeError('a track size cannot be negative');
    if (track.kind === 'fr') flexWeight += track.value;
    else fixed += track.value;
  }
  if (gaps > container) throw new RangeError('the gaps do not fit in the container');

  const remaining = Math.max(0, container - fixed - gaps);
  const unit = flexWeight > 0 ? remaining / flexWeight : 0;
  // Fixed tracks keep their declared size even when the total overflows: that
  // is what CSS does, and silently shrinking them would make the output lie
  // about the layout. Flex tracks absorb the remaining space, or none of it.
  return tracks.map<TrackSize>((track) =>
    track.kind === 'fr'
      ? { size: track.value * unit, kind: 'fr', clamped: remaining === 0 && track.value > 0 }
      : { size: track.value, kind: track.kind, clamped: false },
  );
}

/** True when fixed tracks and gaps exceed the container, so the grid overflows. */
export function gridOverflows(container: number, tracks: readonly Track[], gap = 0): boolean {
  assertNonNegative(container, 'a grid container');
  const gaps = gap * Math.max(0, tracks.length - 1);
  const fixed = tracks.filter((track) => track.kind !== 'fr').reduce((sum, track) => sum + track.value, 0);
  return fixed + gaps > container;
}

export interface FlexItem {
  basis: number;
  grow?: number;
  shrink?: number;
  /** Floor the item cannot shrink below. */
  min?: number;
}

export interface FlexResult {
  widths: number[];
  overflow: boolean;
  /** Extra space left when nothing grows. */
  free: number;
}

/**
 * Resolves one flex line: grow shares the positive free space, shrink removes
 * the negative space in proportion to basis, and a `min` floor is respected by
 * redistributing what the floored items could not absorb.
 */
export function flexLine(items: readonly FlexItem[], container: number, gap = 0): FlexResult {
  assertNonNegative(container, 'a flex container');
  assertNonNegative(gap, 'a flex gap');
  if (items.length === 0) return { widths: [], overflow: false, free: container };
  const gaps = gap * (items.length - 1);
  const basis = items.map((item) => {
    if (!(item.basis >= 0)) throw new RangeError('a flex basis cannot be negative');
    if (item.grow !== undefined && !(item.grow >= 0)) throw new RangeError('flex grow cannot be negative');
    if (item.shrink !== undefined && !(item.shrink >= 0)) throw new RangeError('flex shrink cannot be negative');
    if (item.min !== undefined && !(item.min >= 0)) throw new RangeError('a flex min cannot be negative');
    return item.basis;
  });

  const total = basis.reduce((sum, value) => sum + value, 0) + gaps;
  const free = container - total;
  const widths = [...basis];

  if (free >= 0) {
    const grow = items.map((item) => item.grow ?? 0);
    const weight = grow.reduce((sum, value) => sum + value, 0);
    if (weight > 0) for (let i = 0; i < widths.length; i++) widths[i] = (widths[i] as number) + (free * (grow[i] as number)) / weight;
    return { widths, overflow: false, free: weight > 0 ? 0 : free };
  }

  // Shrink: proportional to basis × shrink factor, floored at `min`.
  let deficit = -free;
  const frozen = new Set<number>();
  for (let pass = 0; pass < items.length && deficit > 0.001; pass++) {
    let pool = 0;
    for (let i = 0; i < widths.length; i++) if (!frozen.has(i)) pool += (basis[i] as number) * (items[i]?.shrink ?? 1);
    if (pool <= 0) break;
    let spent = 0;
    for (let i = 0; i < widths.length; i++) {
      if (frozen.has(i)) continue;
      const share = (deficit * ((basis[i] as number) * (items[i]?.shrink ?? 1))) / pool;
      const min = items[i]?.min ?? 0;
      const current = widths[i] as number;
      const take = Math.min(share, Math.max(0, current - min));
      widths[i] = current - take;
      spent += take;
      if (current - take <= min + 0.001) frozen.add(i);
    }
    if (spent <= 0.001) break;
    deficit -= spent;
  }
  return { widths, overflow: deficit > 0.001, free: -deficit };
}

/** Serialises a design-token map to a CSS custom-property block. */
export function cssVariables(vars: Record<string, string | number>): string {
  const lines = Object.entries(vars)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([name, value]) => {
      if (!/^[a-zA-Z][a-zA-Z0-9-]*$/.test(name)) throw new Error(`not a custom property name: ${name}`);
      const css = typeof value === 'number' ? String(value) : value.trim();
      if (/[;{}]/.test(css)) throw new Error(`custom property ${name} would break out of its declaration`);
      return `  --${name}: ${css};`;
    });
  return `:root {\n${lines.join('\n')}\n}`;
}

export const webLayoutsFeature = defineWebFeature({
  id: 1,
  key: 'web-layouts',
  name: 'Web layouts',
  area: 'ui',
  api: ['gridTracks', 'gridOverflows', 'flexLine', 'cssVariables', 'px', 'fr', 'auto'],
  boundary: 'pure',
  note: 'Returns resolved geometry; the host writes the CSS.',
  check(c) {
    const track = gridTracks(320, [px(100), fr(1), fr(2)], 16);
    eq(c, track.length, 3, 'one size per track');
    eq(c, track[0]?.size, 100, 'a fixed track keeps its size');
    near(c, track[1]?.size ?? 0, 62.666, 'a single fr takes a third of what is left after the gap', 0.01);
    near(c, track[2]?.size ?? 0, 125.333, 'two fr take twice that', 0.01);
    near(c, (track[1]?.size ?? 0) + (track[2]?.size ?? 0) + 100 + 32, 320, 'the tracks and gaps fill the container', 0.01);

    eq(c, gridTracks(300, [fr(1), fr(1)]).map((t) => t.size), [150, 150], 'equal fr split evenly');
    eq(c, gridTracks(300, [fr(1), fr(1)], 100)[0]?.size, 100, 'the gap is removed before the split');
    eq(c, gridTracks(300, [px(400)])[0]?.size, 400, 'a fixed track keeps its size even when it overflows, as CSS does');
    eq(c, gridOverflows(300, [px(400)]), true, 'and the overflow is reported rather than hidden');
    eq(c, gridOverflows(300, [px(100), fr(1)]), false, 'a grid that fits does not overflow');
    eq(c, gridTracks(50, [px(10), fr(1)], 40)[1]?.size, 0, 'a fr track gets nothing when the fixed tracks and gaps fill the container');
    eq(c, gridTracks(50, [px(10), fr(1)], 40)[1]?.clamped, true, 'and says it was clamped to zero');
    eq(c, gridOverflows(50, [px(10), px(10)], 40), true, 'gaps that cannot fit are an overflow, not an exception');
    throws(c, () => gridTracks(-1, [fr(1)]), 'a negative container is rejected');
    throws(c, () => gridTracks(100, [px(-5)]), 'a negative track is rejected');

    const grown = flexLine([{ basis: 100, grow: 1 }, { basis: 100, grow: 1 }], 300);
    eq(c, grown.widths, [150, 150], 'grow shares the free space');
    eq(c, grown.free, 0, 'and consumes it');
    eq(c, flexLine([{ basis: 100 }, { basis: 100 }], 300).free, 100, 'no grow leaves the space unused');
    eq(c, flexLine([{ basis: 100 }, { basis: 100 }], 300).widths, [100, 100], 'which does not change the items');
    const shrunk = flexLine([{ basis: 200 }, { basis: 200 }], 300);
    eq(c, shrunk.widths, [150, 150], 'overflow shrinks items in proportion');
    eq(c, shrunk.overflow, false, 'and the line fits afterwards');
    const floored = flexLine([{ basis: 200, min: 180 }, { basis: 200 }], 300);
    eq(c, floored.widths[0], 180, 'a min floor is respected');
    eq(c, floored.widths[1], 120, 'and the remaining deficit lands on the other item');
    eq(c, flexLine([{ basis: 200, min: 200 }, { basis: 200, min: 200 }], 300).overflow, true, 'when every item is floored the line overflows');
    near(c, (flexLine([{ basis: 100 }, { basis: 100 }], 320, 20).widths[0] ?? 0), 100, 'gaps do not change item basis', 0.001);

    const vars = cssVariables({ 'font-display': FONT_FAMILY.display, ink: DARK.ink, 'space-2': 8 });
    truth(c, vars.startsWith(':root {'), 'custom properties are wrapped in a root block');
    truth(c, vars.includes('--ink: #0A1128;'), 'a token becomes a custom property');
    truth(c, vars.includes('--space-2: 8;'), 'numbers are serialised without a unit');
    truth(c, vars.indexOf('--font-display') < vars.indexOf('--ink'), 'output is sorted, not insertion-ordered');
    throws(c, () => cssVariables({ 'bad name': 'x' }), 'an invalid property name is rejected');
    throws(c, () => cssVariables({ ok: 'red; } body { display: none' }), 'a value that could escape the block is rejected');
  },
});

/* --------------------------------------------------- 2 Responsive design */

export interface Breakpoint {
  name: 'mobile' | 'tablet' | 'desktop';
  minWidth: number;
}

/** Mobile-first: each breakpoint is the smallest width that uses it. */
export const BREAKPOINTS: readonly Breakpoint[] = [
  { name: 'mobile', minWidth: 0 },
  { name: 'tablet', minWidth: 600 },
  { name: 'desktop', minWidth: 1024 },
];

export function resolveBreakpoint(width: number): Breakpoint['name'] {
  assertNonNegative(width, 'a viewport width');
  let current: Breakpoint = BREAKPOINTS[0] as Breakpoint;
  for (const breakpoint of BREAKPOINTS) if (width >= breakpoint.minWidth) current = breakpoint;
  return current.name;
}

/** The media query for a breakpoint is a min-width, so rules cascade upward. */
export function mediaQuery(name: Breakpoint['name']): string {
  const breakpoint = BREAKPOINTS.find((item) => item.name === name);
  if (breakpoint === undefined) throw new RangeError(`not a breakpoint: ${name}`);
  return breakpoint.minWidth === 0 ? 'all' : `(min-width: ${breakpoint.minWidth}px)`;
}

/**
 * The value for the current breakpoint, falling back downwards. A tablet with
 * no tablet value uses the mobile one rather than nothing, which is what makes
 * mobile-first authoring safe.
 */
export function responsiveValue<T>(values: Partial<Record<Breakpoint['name'], T>>, width: number): T | undefined {
  const at = BREAKPOINTS.filter((item) => width >= item.minWidth).map((item) => item.name);
  for (let i = at.length - 1; i >= 0; i--) {
    const value = values[at[i] as Breakpoint['name']];
    if (value !== undefined) return value;
  }
  return undefined;
}

/** Breakpoint rules must not overlap; a width may match at most one. */
export function rulesForBreakpoints(): string[] {
  return BREAKPOINTS.filter((item) => item.minWidth > 0).map((item) => `@media ${mediaQuery(item.name)}`);
}

export const responsiveDesignFeature = defineWebFeature({
  id: 2,
  key: 'responsive-design',
  name: 'Responsive design',
  area: 'ui',
  api: ['resolveBreakpoint', 'mediaQuery', 'responsiveValue', 'BREAKPOINTS', 'rulesForBreakpoints'],
  boundary: 'pure',
  note: 'Width is supplied by the host; no matchMedia is touched here.',
  check(c) {
    eq(c, resolveBreakpoint(320), 'mobile', 'a phone is mobile');
    eq(c, resolveBreakpoint(599), 'mobile', 'right up to the tablet boundary');
    eq(c, resolveBreakpoint(600), 'tablet', 'the boundary belongs to the larger breakpoint');
    eq(c, resolveBreakpoint(1023), 'tablet', 'so a small laptop is still tablet');
    eq(c, resolveBreakpoint(1024), 'desktop', 'and the next pixel is desktop');
    eq(c, resolveBreakpoint(2560), 'desktop', 'a wide monitor is still desktop');
    eq(c, resolveBreakpoint(0), 'mobile', 'zero width is mobile, not an error');
    eq(c, mediaQuery('tablet'), '(min-width: 600px)', 'the tablet query is a min-width');
    eq(c, mediaQuery('desktop'), '(min-width: 1024px)', 'and so is desktop');
    eq(c, mediaQuery('mobile'), 'all', 'mobile needs no query, because it is the base');
    eq(c, responsiveValue({ mobile: 1, desktop: 3 }, 800), 1, 'a missing tablet value falls back to mobile');
    eq(c, responsiveValue({ mobile: 1, tablet: 2, desktop: 3 }, 800), 2, 'and a present one is used');
    eq(c, responsiveValue({ desktop: 3 }, 320), undefined, 'nothing below the smallest defined value');
    eq(c, responsiveValue({ tablet: 2 }, 1200), 2, 'a larger viewport keeps the last defined value');
    const queries = rulesForBreakpoints();
    eq(c, queries.length, 2, 'one query per non-base breakpoint');
    truth(c, queries.every((query) => query.startsWith('@media (min-width')), 'all of them are min-width rules');
    truth(c, BREAKPOINTS.every((item, index) => index === 0 || item.minWidth > (BREAKPOINTS[index - 1]?.minWidth ?? -1)), 'breakpoints are strictly increasing');
    throws(c, () => resolveBreakpoint(-1), 'a negative width is rejected');
    throws(c, () => mediaQuery('watch' as Breakpoint['name']), 'an unknown breakpoint is rejected');
  },
});

/* -------------------------------------------------------------- 4 Theming */

const PALETTE_VARS: readonly (keyof Palette)[] = [
  'ink',
  'inkDeep',
  'panel',
  'panelRaised',
  'hairline',
  'gold',
  'goldBright',
  'steel',
  'steelBright',
  'parchment',
  'text',
  'textMuted',
  'danger',
  'success',
  'warning',
  'onAccent',
];

const paletteOf = (name: ThemeName): Palette => {
  if (name === 'dark') return DARK;
  if (name === 'light') return LIGHT;
  throw new RangeError(`not a theme: ${String(name)}`);
};

/**
 * CSS custom properties for a theme. The three faces come from the engine's
 * type tokens rather than a web font picker, so a heading on the page and a
 * heading on the canvas are the same typeface.
 */
export function themeVariables(name: ThemeName): Record<string, string> {
  const palette = paletteOf(name);
  const vars: Record<string, string> = {};
  for (const key of PALETTE_VARS) vars[`color-${key.replace(/[A-Z]/g, (char) => `-${char.toLowerCase()}`)}`] = palette[key];
  for (const [role, family] of Object.entries(FONT_FAMILY)) vars[`font-${role}`] = family;
  for (const [key, style] of Object.entries(TYPE)) {
    vars[`type-${key}-size`] = `${style.size}px`;
    vars[`type-${key}-line`] = String(style.lineHeight);
    vars[`type-${key}-tracking`] = `${style.tracking}em`;
    vars[`type-${key}-weight`] = String(style.weight);
  }
  return vars;
}

export function themeStylesheet(): string {
  const dark = cssVariables(themeVariables('dark'));
  const light = cssVariables(themeVariables('light'));
  return [
    dark,
    `@media (prefers-color-scheme: light) {\n${light.replace(/^:root /, '  :root ')}\n}`,
    ':root { color-scheme: dark light; }',
  ].join('\n\n');
}

/** A custom property reference, validated so a name cannot inject a rule. */
export function cssVar(name: string, fallback?: string): string {
  if (!/^[a-zA-Z][a-zA-Z0-9-]*$/.test(name)) throw new Error(`not a custom property name: ${name}`);
  if (fallback === undefined) return `var(--${name})`;
  if (/[;{}()]/.test(fallback)) throw new Error('a fallback cannot contain CSS syntax');
  return `var(--${name}, ${fallback})`;
}

export const themingFeature = defineWebFeature({
  id: 4,
  key: 'web-theming',
  name: 'Theming: light, dark, fonts',
  area: 'ui',
  api: ['themeVariables', 'themeStylesheet', 'cssVar'],
  boundary: 'pure',
  note: 'Emits CSS text; the host injects the stylesheet and sets prefers-color-scheme.',
  check(c) {
    const dark = themeVariables('dark');
    const light = themeVariables('light');
    eq(c, dark['color-ink'], DARK.ink, 'the dark palette maps onto colour variables');
    eq(c, light['color-ink'], LIGHT.ink, 'and the light palette differs');
    truth(c, dark['color-ink'] !== light['color-ink'], 'the two themes are not the same object');
    eq(c, dark['font-display'], FONT_FAMILY.display, 'the display face is the engine token');
    eq(c, dark['font-text'], FONT_FAMILY.text, 'as is the text face');
    eq(c, dark['font-mono'], FONT_FAMILY.mono, 'and the figures face');
    truth(c, (dark['font-display'] ?? '').includes('Playfair'), 'the display face is Playfair, not a system sans');
    truth(c, (dark['font-mono'] ?? '').includes('IBM Plex Mono'), 'figures are IBM Plex Mono');
    eq(c, dark['type-body-size'], `${TYPE.body.size}px`, 'type sizes come from the same tokens');
    eq(c, dark['type-hero-tracking'], `${TYPE.hero.tracking}em`, 'tracking is expressed in em so it scales');

    for (const name of ['dark', 'light'] as const) {
      truth(c, contrastRatio(themeVariables(name)['color-text'] ?? '', themeVariables(name)['color-ink'] ?? '') >= 4.5, `body text passes AA on ${name}`);
      truth(c, contrastRatio(themeVariables(name)['color-on-accent'] ?? '', themeVariables(name)['color-gold'] ?? '') >= 3, `accent text is legible on ${name}`);
    }

    const sheet = themeStylesheet();
    truth(c, sheet.includes('--color-ink'), 'the stylesheet declares the palette');
    truth(c, sheet.includes('@media (prefers-color-scheme: light)'), 'light is applied by media query, not a class');
    truth(c, sheet.includes('color-scheme: dark light'), 'the browser is told both schemes are supported');
    truth(c, sheet.indexOf('prefers-color-scheme') > sheet.indexOf('--color-ink'), 'dark is the base and light the override');

    eq(c, cssVar('color-gold'), 'var(--color-gold)', 'a variable reference is built');
    eq(c, cssVar('color-gold', '#000'), 'var(--color-gold, #000)', 'a fallback is supported');
    throws(c, () => themeVariables('sepia' as ThemeName), 'an unknown theme is rejected');
    throws(c, () => cssVar('color-gold', 'red; } body{'), 'a fallback cannot inject CSS');
    throws(c, () => cssVar('bad name'), 'an invalid variable name is rejected');
  },
});

/* ------------------------------------------------------------ 5 Animations */

export interface Keyframe {
  /** 0–100, in ascending order. */
  offset: number;
  /** CSS declarations for this stop. */
  declarations: Record<string, string | number>;
}

const isCssProp = (name: string): boolean => /^[a-zA-Z-]+$/.test(name);

/**
 * Builds `@keyframes`. Frames must be in ascending offset order: a browser
 * tolerates any order, but a human reading the output expects it, and a
 * duplicate offset is almost always a mistake in the caller.
 */
export function keyframes(name: string, frames: readonly Keyframe[]): string {
  if (!/^[a-zA-Z][a-zA-Z0-9_-]*$/.test(name)) throw new Error(`not a keyframes name: ${name}`);
  if (frames.length < 2) throw new RangeError('a keyframe animation needs at least two stops');
  let previous = -1;
  const stops = frames.map((frame) => {
    const offset = assertNonNegative(frame.offset, 'a keyframe offset');
    if (offset > 100) throw new RangeError('a keyframe offset is a percentage of 100');
    if (offset <= previous) throw new RangeError('keyframe offsets must strictly increase');
    previous = offset;
    const body = Object.entries(frame.declarations)
      .filter(([prop]) => isCssProp(prop))
      .map(([prop, value]) => {
        const css = typeof value === 'number' ? String(value) : value;
        if (/[;{}]/.test(css)) throw new Error(`declaration ${prop} would break out of its block`);
        return `    ${prop}: ${css};`;
      });
    return `  ${offset}% {\n${body.join('\n')}\n  }`;
  });
  return `@keyframes ${name} {\n${stops.join('\n')}\n}`;
}

export function transition(properties: readonly string[], durationMs: number, easing: string): string {
  assertPositive(durationMs, 'a transition duration');
  if (properties.length === 0) throw new RangeError('a transition needs at least one property');
  if (/[;{}]/.test(easing)) throw new Error('an easing function cannot inject CSS');
  return properties.map((prop) => `${prop} ${durationMs}ms ${easing}`).join(', ');
}

/** The standard curve, as a CSS timing function rather than a JS easing. */
export const CSS_EASE = {
  standard: 'cubic-bezier(0.2, 0, 0.2, 1)',
  enter: 'cubic-bezier(0.16, 1, 0.3, 1)',
  exit: 'cubic-bezier(0.4, 0, 1, 1)',
} as const;

/**
 * Wraps animation declarations in a reduced-motion guard that removes the
 * animation rather than shortening it — a 1ms animation still fires events and
 * still costs a frame.
 */
export function motionSafe(declarations: string): string {
  if (/[{}]/.test(declarations) && !/^[^{}]*$/.test(declarations)) throw new Error('motion declarations must be a declaration list, not a rule');
  return [
    `@media (prefers-reduced-motion: no-preference) {\n  ${declarations.trim()}\n}`,
    '@media (prefers-reduced-motion: reduce) {\n  *, *::before, *::after { animation: none !important; transition: none !important; }\n}',
  ].join('\n');
}

/** Per-item delay, capped so item 40 does not appear two seconds late. */
export function stagger(count: number, stepMs = 40, maxMs = 240): number[] {
  if (!Number.isInteger(count) || count < 0) throw new RangeError('a stagger count must be a whole number');
  assertNonNegative(stepMs, 'a stagger step');
  assertNonNegative(maxMs, 'a stagger cap');
  return Array.from({ length: count }, (_, index) => Math.min(maxMs, index * stepMs));
}

export const animationFeature = defineWebFeature({
  id: 5,
  key: 'web-animations',
  name: 'Animations',
  area: 'ui',
  api: ['keyframes', 'transition', 'motionSafe', 'stagger', 'CSS_EASE'],
  boundary: 'pure',
  note: 'Emits CSS; the host links the stylesheet.',
  check(c) {
    const fade = keyframes('fade-in', [
      { offset: 0, declarations: { opacity: 0 } },
      { offset: 100, declarations: { opacity: 1 } },
    ]);
    truth(c, fade.startsWith('@keyframes fade-in {'), 'a keyframes block is named');
    truth(c, fade.includes('0% {'), 'the start stop is emitted');
    truth(c, fade.includes('opacity: 1;'), 'and the end value');
    truth(c, fade.indexOf('0%') < fade.indexOf('100%'), 'stops keep ascending order');

    const slide = keyframes('slide', [
      { offset: 0, declarations: { transform: 'translateY(8px)', opacity: 0 } },
      { offset: 100, declarations: { transform: 'translateY(0)' } },
    ]);
    truth(c, slide.includes('translateY(8px)'), 'transforms are emitted verbatim');
    truth(c, slide.includes('opacity: 0;'), 'and multiple declarations per stop are allowed');

    throws(c, () => keyframes('bad name', [{ offset: 0, declarations: {} }, { offset: 100, declarations: {} }]), 'an invalid animation name is rejected');
    throws(c, () => keyframes('one', [{ offset: 0, declarations: {} }]), 'a single stop is not an animation');
    throws(
      c,
      () =>
        keyframes('back', [
          { offset: 100, declarations: { opacity: 1 } },
          { offset: 0, declarations: { opacity: 0 } },
        ]),
      'out-of-order stops are rejected',
    );
    throws(c, () => keyframes('k', [{ offset: 0, declarations: {} }, { offset: 0, declarations: {} }]), 'duplicate offsets are rejected');
    throws(c, () => keyframes('k', [{ offset: 0, declarations: { opacity: 'red;}' } }, { offset: 100, declarations: {} }]), 'a declaration cannot inject a rule');

    eq(c, transition(['opacity', 'transform'], 200, CSS_EASE.standard), `opacity 200ms ${CSS_EASE.standard}, transform 200ms ${CSS_EASE.standard}`, 'a transition covers each property');
    truth(c, transition(['color'], 120, CSS_EASE.enter).includes('120ms'), 'the duration is included');
    throws(c, () => transition([], 100, 'linear'), 'a transition with no properties is rejected');
    throws(c, () => transition(['opacity'], 0, 'linear'), 'a zero duration is rejected');

    const safe = motionSafe('animation: fade-in 180ms ease-out;');
    truth(c, safe.includes('prefers-reduced-motion: no-preference'), 'motion runs only when it is welcome');
    truth(c, safe.includes('animation: none !important'), 'and is removed, not shortened, when it is not');
    truth(c, safe.includes('transition: none !important'), 'transitions are removed too');

    eq(c, stagger(4), [0, 40, 80, 120], 'a stagger steps by forty milliseconds');
    eq(c, stagger(10, 40, 100), [0, 40, 80, 100, 100, 100, 100, 100, 100, 100], 'and is capped');
    eq(c, stagger(0), [], 'no items means no delays');
    throws(c, () => stagger(-1), 'a negative count is rejected');
    throws(c, () => stagger(2.5), 'a fractional count is rejected');
  },
});
