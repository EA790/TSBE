/**
 * Portfolio palette.
 *
 * Deliberately not the game's navy-and-gold: a portfolio is read on its own, and
 * charles-color-analysis asks for one accent rather than five. So the page is a
 * near-black canvas, text is warm off-white, and a single acid lime carries every
 * interactive signal. Ember exists for exactly one job — the thing being
 * destroyed or exited — and is never used as decoration.
 *
 * All values are six- or eight-digit hex/rgba so `mixHex` can interpolate the
 * opaque ones.
 */

export interface PortfolioPalette {
  /** The page behind everything. */
  readonly canvas: string;
  /** A card or stage sitting on the canvas. */
  readonly plate: string;
  /** A card raised above another card. */
  readonly plateRaised: string;
  readonly hairline: string;
  /** Text and shapes at full strength. */
  readonly mist: string;
  readonly muted: string;
  /** The one accent. */
  readonly signal: string;
  /** The accent at rest, for large fills. */
  readonly signalSoft: string;
  /** Used only for exits and the doomed copy. */
  readonly ember: string;
  readonly scrim: string;
  /** Ink laid on top of the accent. */
  readonly onSignal: string;
}

export const NOIR: PortfolioPalette = {
  canvas: '#07080B',
  plate: '#101218',
  plateRaised: '#171A22',
  hairline: 'rgba(255,255,255,0.09)',
  mist: '#F3F4F6',
  muted: '#8B909C',
  signal: '#C8F754',
  signalSoft: '#6E8A33',
  ember: '#FF6B4A',
  scrim: 'rgba(7,8,11,0.74)',
  onSignal: '#0B0E05',
};

/** Light counterpart, for a portfolio that ships with a theme switch. */
export const PAPER: PortfolioPalette = {
  canvas: '#F5F3EE',
  plate: '#FFFFFF',
  plateRaised: '#FAF8F3',
  hairline: 'rgba(20,22,28,0.12)',
  mist: '#15171C',
  muted: '#5C616B',
  signal: '#3E5B12',
  signalSoft: '#8FA85E',
  ember: '#B23C24',
  scrim: 'rgba(20,22,28,0.36)',
  onSignal: '#F7F8F3',
};
