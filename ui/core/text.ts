/**
 * Text metrics without a DOM.
 *
 * A canvas component has to decide where a line breaks before the host paints
 * it. The engine therefore measures with a character-class model: each code
 * point is assigned an advance in em, adjusted for weight, plus letter tracking.
 * It is not a font's true kerning table — nothing here can read one — but it is
 * deterministic, monotonic in the string length, and accurate enough to keep a
 * label inside its box, which is the property every component check relies on.
 *
 * Two invariants are enforced rather than hoped for: a wrapped line never
 * exceeds its measure, and truncated text never exceeds it either.
 */

import type { TextStyle } from './tokens';

const NARROW = new Set([...'iljI.,:;\'`!|']);
const THIN = new Set([...'fjrt()[]{}-/\\']);
const WIDE_CAPS = new Set(['M', 'W']);
const DIGITS = new Set([...'0123456789']);

/** Advance of one code point in em. */
function advanceEm(ch: string): number {
  if (ch === ' ') return 0.28;
  if (ch === '\t') return 1.12;
  if (NARROW.has(ch)) return 0.27;
  if (THIN.has(ch)) return 0.36;
  if (WIDE_CAPS.has(ch)) return 0.92;
  if (ch === 'm' || ch === 'w') return 0.83;
  if (DIGITS.has(ch)) return 0.58;
  if (ch >= 'A' && ch <= 'Z') return 0.68;
  if (ch >= 'a' && ch <= 'z') return 0.53;
  if (ch === ' ') return 0.28;
  return 0.62;
}

/** Width of one glyph in pixels, including tracking and weight adjustment. */
export function advanceOf(ch: string, style: TextStyle): number {
  const boldness = style.weight >= 600 ? 1.035 : 1;
  return style.size * advanceEm(ch) * boldness + style.tracking * style.size;
}

/** Width of a single line; embedded newlines are counted as a space. */
export function measure(text: string, style: TextStyle): number {
  let width = 0;
  for (const ch of text) width += advanceOf(ch === '\n' ? ' ' : ch, style);
  return width;
}

/** Height of a block of `lineCount` lines at the style's leading. */
export const blockHeight = (lineCount: number, style: TextStyle): number =>
  lineCount * style.size * style.lineHeight;

/** True when the text fits on one line of `maxWidth`. */
export const fits = (text: string, style: TextStyle, maxWidth: number): boolean =>
  maxWidth > 0 && measure(text, style) <= maxWidth;

/**
 * Greedy word wrap. A word longer than the measure is broken at a code point
 * boundary instead of overflowing, so a pasted URL cannot escape its box.
 */
export function wrap(text: string, style: TextStyle, maxWidth: number): string[] {
  if (!(maxWidth > 0)) throw new RangeError('a wrap width must be positive');
  const words = text.replace(/\s+/g, ' ').trim().split(' ').filter((word) => word.length > 0);
  if (words.length === 0) return [];

  const lines: string[] = [];
  let current = '';
  for (const word of words) {
    const candidate = current === '' ? word : `${current} ${word}`;
    if (measure(candidate, style) <= maxWidth) {
      current = candidate;
      continue;
    }
    if (current !== '') {
      lines.push(current);
      current = '';
    }
    if (measure(word, style) <= maxWidth) {
      current = word;
      continue;
    }
    // Hard-break an oversized word.
    let piece = '';
    for (const ch of word) {
      if (piece !== '' && measure(piece + ch, style) > maxWidth) {
        lines.push(piece);
        piece = ch;
      } else {
        piece += ch;
      }
    }
    current = piece;
  }
  if (current !== '') lines.push(current);
  return lines;
}

export const ELLIPSIS = '\u2026';

/**
 * Shortens text to fit, at a code point boundary. The ellipsis is budgeted for
 * first, so the result can never be wider than the box the caller gave.
 */
export function truncate(text: string, style: TextStyle, maxWidth: number): { text: string; truncated: boolean } {
  if (!(maxWidth >= 0)) throw new RangeError('a truncation width cannot be negative');
  if (measure(text, style) <= maxWidth) return { text, truncated: false };
  const budget = maxWidth - measure(ELLIPSIS, style);
  if (budget <= 0) return { text: '', truncated: true };

  let out = '';
  let width = 0;
  for (const ch of text) {
    const advance = advanceOf(ch, style);
    if (width + advance > budget) break;
    out += ch;
    width += advance;
  }
  return { text: `${out.replace(/\s+$/, '')}${ELLIPSIS}`, truncated: true };
}

/** Lines, measured width and block height in one call. */
export function layoutText(
  text: string,
  style: TextStyle,
  maxWidth: number,
  maxLines = Number.POSITIVE_INFINITY,
): { lines: string[]; width: number; height: number; overflowed: boolean } {
  const all = wrap(text, style, maxWidth);
  const overflowed = all.length > maxLines;
  let lines = all;
  if (overflowed) {
    lines = all.slice(0, Math.max(0, maxLines));
    const last = lines[lines.length - 1];
    if (last !== undefined) lines[lines.length - 1] = truncate(`${last}\u2026`, style, maxWidth).text;
  }
  return {
    lines,
    width: Math.max(0, ...lines.map((line) => measure(line, style))),
    height: blockHeight(lines.length, style),
    overflowed,
  };
}

/** Characters per line, at the style's average advance — a prose guide. */
export function charsPerLine(style: TextStyle, maxWidth: number): number {
  const average = measure('abcdefghijklmnopqrstuvwxyz ', style) / 27;
  if (average <= 0) return 0;
  return Math.floor(maxWidth / average);
}
