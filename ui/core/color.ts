/**
 * Colour maths shared by the UI checks.
 *
 * These are pure functions, not components: contrast is a property of two
 * colours, so it belongs beside the tokens rather than in any one control. The
 * React colour picker renders the result; this module only measures it.
 */

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

const clampByte = (value: number): number => Math.max(0, Math.min(255, Math.round(value)));

export function hexToRgb(hex: string): Rgb {
  const text = hex.trim().replace(/^#/, '');
  const full = text.length === 3 ? text.split('').map((ch) => ch + ch).join('') : text;
  if (!/^[0-9a-fA-F]{6}$/.test(full)) throw new Error(`not a hex colour: ${hex}`);
  return {
    r: parseInt(full.slice(0, 2), 16),
    g: parseInt(full.slice(2, 4), 16),
    b: parseInt(full.slice(4, 6), 16),
  };
}

export const rgbToHex = (rgb: Rgb): string =>
  `#${[rgb.r, rgb.g, rgb.b].map((v) => clampByte(v).toString(16).padStart(2, '0')).join('').toUpperCase()}`;

export function hsvToRgb(h: number, s: number, v: number): Rgb {
  const hue = ((h % 360) + 360) % 360;
  const sat = Math.min(1, Math.max(0, s));
  const val = Math.min(1, Math.max(0, v));
  const chroma = val * sat;
  const x = chroma * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = val - chroma;
  const [r, g, b] =
    hue < 60 ? [chroma, x, 0] : hue < 120 ? [x, chroma, 0] : hue < 180 ? [0, chroma, x]
      : hue < 240 ? [0, x, chroma] : hue < 300 ? [x, 0, chroma] : [chroma, 0, x];
  return { r: clampByte((r + m) * 255), g: clampByte((g + m) * 255), b: clampByte((b + m) * 255) };
}

/** Relative luminance and contrast per WCAG 2.1, so a swatch can warn on its own. */
export function luminance(hex: string): number {
  const { r, g, b } = hexToRgb(hex);
  const channel = (value: number): number => {
    const v = value / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

export function contrastRatio(a: string, b: string): number {
  const la = luminance(a);
  const lb = luminance(b);
  const [light, dark] = la > lb ? [la, lb] : [lb, la];
  return (light + 0.05) / (dark + 0.05);
}

/** A readable foreground for a background swatch. */
export const readableOn = (hex: string): string => (contrastRatio(hex, '#FFFFFF') >= 4.5 ? '#FFFFFF' : '#101A2E');
