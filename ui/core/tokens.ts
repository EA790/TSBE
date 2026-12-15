/**
 * Design tokens for the UI package.
 *
 * Three faces, each doing one job: Playfair Display for headings (its high
 * stroke contrast reads as editorial rather than as an app default), Inter for
 * running text (open apertures survive 12px), and IBM Plex Mono for figures,
 * where tabular digits keep columns of numbers aligned. A single grotesk for
 * every role is the clearest tell of a generated interface, so the role →
 * family mapping is fixed rather than left to each component.
 *
 * Sizes are hand-tuned rather than a geometric ratio: 13px is the smallest
 * comfortable label, 16px the body default, and display sizes tighten their
 * tracking as they grow, which is what a type designer would set.
 */

export type FontRole = 'display' | 'text' | 'mono';

export interface TextStyle {
  readonly role: FontRole;
  readonly size: number;
  readonly weight: number;
  /** Multiplier of the font size, not pixels. */
  readonly lineHeight: number;
  /** Letter spacing in em, so it scales with the size. */
  readonly tracking: number;
}

export const FONT_FAMILY: Record<FontRole, string> = {
  display: '"Playfair Display", "Iowan Old Style", Georgia, serif',
  text: '"Inter", "Segoe UI", system-ui, sans-serif',
  mono: '"IBM Plex Mono", ui-monospace, "SFMono-Regular", monospace',
};

export function textStyle(
  role: FontRole,
  size: number,
  weight: number,
  lineHeight: number,
  tracking = 0,
): TextStyle {
  if (!(size > 0) || size > 200) throw new RangeError(`not a usable font size: ${size}`);
  if (!(lineHeight >= 1)) throw new RangeError('a line height below 1 clips descenders');
  if (weight < 100 || weight > 900 || weight % 100 !== 0) {
    throw new RangeError(`not a font weight: ${weight}`);
  }
  return { role, size, weight, lineHeight, tracking };
}

export const TYPE = {
  hero: textStyle('display', 54, 700, 1.04, -0.022),
  display: textStyle('display', 40, 700, 1.08, -0.016),
  title: textStyle('display', 28, 700, 1.15, -0.01),
  subtitle: textStyle('text', 18, 500, 1.35, 0.004),
  body: textStyle('text', 16, 400, 1.55, 0),
  bodyStrong: textStyle('text', 16, 600, 1.55, 0),
  small: textStyle('text', 14, 400, 1.45, 0.004),
  caption: textStyle('text', 12, 500, 1.35, 0.02),
  label: textStyle('text', 12, 700, 1.2, 0.1),
  mono: textStyle('mono', 13, 500, 1.4, 0.02),
  numeric: textStyle('mono', 22, 600, 1.1, 0.01),
} as const satisfies Record<string, TextStyle>;

/**
 * All-caps labels need more tracking the smaller they get; without this the
 * letters collide at 11px and drift apart at 20px. Monotonic by construction so
 * a component cannot invert it by accident.
 */
export function labelTracking(size: number): number {
  if (!(size > 0)) throw new RangeError('a label size must be positive');
  if (size <= 11) return 0.14;
  if (size <= 13) return 0.1;
  if (size <= 16) return 0.06;
  if (size <= 22) return 0.04;
  return 0.02;
}

/** A 4px-based spacing scale; the odd index values are deliberate half-steps. */
export const SPACE = [0, 4, 8, 12, 16, 24, 32, 48, 64, 96] as const;

export function space(step: number): number {
  const value = SPACE[step];
  if (value === undefined) throw new RangeError(`no spacing step ${step}`);
  return value;
}

export const RADIUS = { none: 0, sm: 6, md: 10, lg: 16, xl: 24, pill: 999 } as const;
export const STROKE = { hair: 1, regular: 1.5, strong: 2.5 } as const;

/** Interaction sizes that accessibility depends on. */
export const MEASURE = {
  touch: 44,
  row: 52,
  field: 48,
  prose: 640,
  icon: 20,
} as const;

export interface Palette {
  readonly ink: string;
  readonly inkDeep: string;
  readonly panel: string;
  readonly panelRaised: string;
  readonly hairline: string;
  readonly gold: string;
  readonly goldBright: string;
  readonly steel: string;
  readonly steelBright: string;
  readonly parchment: string;
  readonly text: string;
  readonly textMuted: string;
  readonly danger: string;
  readonly success: string;
  readonly warning: string;
  readonly scrim: string;
  readonly onAccent: string;
}

export const DARK: Palette = {
  ink: '#0A1128',
  inkDeep: '#070D1D',
  panel: '#121D34',
  panelRaised: '#18263F',
  hairline: 'rgba(212,175,55,0.24)',
  gold: '#D4AF37',
  goldBright: '#E8C765',
  steel: '#4A6FA5',
  steelBright: '#7FA0CC',
  parchment: '#F4EDE0',
  text: '#E7E1D4',
  textMuted: '#A79C8A',
  danger: '#C0475A',
  success: '#3F7D5B',
  warning: '#B5813A',
  scrim: 'rgba(7,13,29,0.72)',
  onAccent: '#101A2E',
};

export const LIGHT: Palette = {
  ink: '#F7F1E6',
  inkDeep: '#EDE4D4',
  panel: '#FFFBF2',
  panelRaised: '#FFFFFF',
  hairline: 'rgba(90,74,40,0.22)',
  gold: '#8A6A16',
  goldBright: '#6F540F',
  steel: '#31547F',
  steelBright: '#24405F',
  parchment: '#1D2536',
  text: '#2A3346',
  textMuted: '#5E6675',
  danger: '#97283A',
  success: '#2C6046',
  warning: '#8A5E1E',
  scrim: 'rgba(20,26,38,0.42)',
  onAccent: '#FFFBF2',
};

export type ThemeName = 'dark' | 'light';

export const theme = (name: ThemeName): Palette => (name === 'dark' ? DARK : LIGHT);
