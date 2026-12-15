/**
 * Fetch: photos, videos and text.
 *
 * A `Content-Type` header is a claim; the bytes are the fact. This module reads
 * the container headers itself — PNG, GIF, JPEG, WebP, AVIF, MP4, WebM — so a
 * server that labels an HTML error page as `image/png` is caught before the
 * renderer sees it. Dimensions come from the same parse, which makes a pixel
 * budget enforceable without decoding the image.
 *
 * Text is decoded with a small, documented charset list. HTML is reduced to
 * text for storage and search; the markup itself is never rendered here.
 */

import { utf8Decode } from '../web/core/_shared';
import { parseUrl } from '../web/core/url';

export type MediaKind = 'photo' | 'video' | 'text';
export type SniffKind = MediaKind | 'unknown';

export interface Sniffed {
  mime: string;
  kind: SniffKind;
  width?: number;
  height?: number;
  durationMs?: number;
  animated?: boolean;
  /** What the parser had to assume, when anything. */
  note?: string;
}

const ascii = (bytes: Uint8Array, offset: number, length: number): string => {
  let out = '';
  for (let index = 0; index < length; index++) out += String.fromCharCode(bytes[offset + index] ?? 0);
  return out;
};

const u16be = (bytes: Uint8Array, offset: number): number => ((bytes[offset] ?? 0) << 8) | (bytes[offset + 1] ?? 0);
const u16le = (bytes: Uint8Array, offset: number): number => (bytes[offset] ?? 0) | ((bytes[offset + 1] ?? 0) << 8);
const u32be = (bytes: Uint8Array, offset: number): number =>
  (((bytes[offset] ?? 0) << 24) | ((bytes[offset + 1] ?? 0) << 16) | ((bytes[offset + 2] ?? 0) << 8) | (bytes[offset + 3] ?? 0)) >>> 0;
const u32le = (bytes: Uint8Array, offset: number): number =>
  ((bytes[offset] ?? 0) | ((bytes[offset + 1] ?? 0) << 8) | ((bytes[offset + 2] ?? 0) << 16) | ((bytes[offset + 3] ?? 0) << 24)) >>> 0;
const u24le = (bytes: Uint8Array, offset: number): number =>
  (bytes[offset] ?? 0) | ((bytes[offset + 1] ?? 0) << 8) | ((bytes[offset + 2] ?? 0) << 16);

function indexOfAscii(bytes: Uint8Array, needle: string, from = 0): number {
  const first = needle.charCodeAt(0);
  for (let index = from; index <= bytes.length - needle.length; index++) {
    if (bytes[index] !== first) continue;
    let match = true;
    for (let cursor = 1; cursor < needle.length; cursor++) {
      if (bytes[index + cursor] !== needle.charCodeAt(cursor)) {
        match = false;
        break;
      }
    }
    if (match) return index;
  }
  return -1;
}

/** True when the bytes are valid enough UTF-8 to treat as text. */
function looksUtf8(bytes: Uint8Array): boolean {
  if (bytes.length === 0) return true;
  if (bytes.includes(0)) return false;
  const text = utf8Decode(bytes);
  let replacements = 0;
  for (const char of text) if (char === '\ufffd') replacements++;
  return replacements / Math.max(1, text.length) < 0.01;
}

function jpegSize(bytes: Uint8Array): { width: number; height: number } | null {
  let offset = 2;
  while (offset + 9 < bytes.length) {
    if (bytes[offset] !== 0xff) {
      offset += 1;
      continue;
    }
    const marker = bytes[offset + 1] ?? 0;
    if (marker === 0xd8 || marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) {
      offset += 2;
      continue;
    }
    const size = u16be(bytes, offset + 2);
    if (size < 2) return null;
    const isSof = marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc;
    if (isSof) return { width: u16be(bytes, offset + 7), height: u16be(bytes, offset + 5) };
    offset += 2 + size;
  }
  return null;
}

/** Reads a top-level MP4 box, returning its payload range. */
function mp4Box(bytes: Uint8Array, type: string): { start: number; end: number } | null {
  let offset = 0;
  while (offset + 8 <= bytes.length) {
    const size = u32be(bytes, offset);
    const name = ascii(bytes, offset + 4, 4);
    const end = size === 0 ? bytes.length : offset + size;
    if (end <= offset || end > bytes.length) return null;
    if (name === type) return { start: offset + 8, end };
    offset = end;
  }
  return null;
}

function mp4Duration(bytes: Uint8Array): number | undefined {
  const moov = mp4Box(bytes, 'moov');
  if (moov === null) return undefined;
  const index = indexOfAscii(bytes.subarray(0, moov.end), 'mvhd', moov.start);
  if (index < 0) return undefined;
  const version = bytes[index + 4] ?? 0;
  const base = index + 8;
  const timescaleAt = base + (version === 1 ? 16 : 8);
  const timescale = u32be(bytes, timescaleAt);
  const duration = version === 1 ? u32be(bytes, timescaleAt + 8) * 0x100000000 + u32be(bytes, timescaleAt + 4) : u32be(bytes, timescaleAt + 4);
  if (timescale === 0) return undefined;
  return Math.round((duration / timescale) * 1000);
}

/**
 * Identifies a resource from its first bytes. Unrecognised data is
 * `application/octet-stream` with kind `unknown`, never an optimistic guess.
 */
export function sniffBytes(bytes: Uint8Array): Sniffed {
  if (bytes.length >= 8 && ascii(bytes, 0, 8) === '\x89PNG\r\n\x1a\n') {
    const width = u32be(bytes, 16);
    const height = u32be(bytes, 20);
    return { mime: 'image/png', kind: 'photo', width, height, animated: indexOfAscii(bytes, 'acTL') >= 0 };
  }
  if (bytes.length >= 6 && (ascii(bytes, 0, 6) === 'GIF87a' || ascii(bytes, 0, 6) === 'GIF89a')) {
    return {
      mime: 'image/gif',
      kind: 'photo',
      width: u16le(bytes, 6),
      height: u16le(bytes, 8),
      // The loop extension is the reliable signal; a bare second image is not.
      animated: indexOfAscii(bytes, 'NETSCAPE2.0') >= 0,
      note: 'animation is detected from the loop extension',
    };
  }
  if (bytes.length >= 4 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    const size = jpegSize(bytes);
    return size === null
      ? { mime: 'image/jpeg', kind: 'photo', width: 0, height: 0, note: 'no frame header before the scan data' }
      : { mime: 'image/jpeg', kind: 'photo', ...size };
  }
  if (bytes.length >= 16 && ascii(bytes, 0, 4) === 'RIFF' && ascii(bytes, 8, 4) === 'WEBP') {
    const chunk = ascii(bytes, 12, 4);
    if (chunk === 'VP8X') {
      return { mime: 'image/webp', kind: 'photo', width: 1 + u24le(bytes, 24), height: 1 + u24le(bytes, 27) };
    }
    if (chunk === 'VP8 ' && bytes.length >= 30) {
      return { mime: 'image/webp', kind: 'photo', width: u16le(bytes, 26) & 0x3fff, height: u16le(bytes, 28) & 0x3fff };
    }
    if (chunk === 'VP8L' && bytes.length >= 25) {
      const bits = u32le(bytes, 21);
      return { mime: 'image/webp', kind: 'photo', width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
    }
    return { mime: 'image/webp', kind: 'photo', note: 'dimensions are in a chunk this parser does not read' };
  }
  if (bytes.length >= 12 && ascii(bytes, 4, 4) === 'ftyp') {
    const brand = ascii(bytes, 8, 4);
    if (brand === 'avif' || brand === 'avis') return { mime: 'image/avif', kind: 'photo', note: 'AVIF dimensions are not parsed' };
    if (brand === 'heic' || brand === 'heix' || brand === 'mif1') return { mime: 'image/heic', kind: 'photo', note: 'HEIF dimensions are not parsed' };
    const duration = mp4Duration(bytes);
    return duration === undefined ? { mime: 'video/mp4', kind: 'video', note: 'no moov atom yet (streamed or unfinalised file)' } : { mime: 'video/mp4', kind: 'video', durationMs: duration };
  }
  if (bytes.length >= 4 && bytes[0] === 0x1a && bytes[1] === 0x45 && bytes[2] === 0xdf && bytes[3] === 0xa3) {
    return { mime: 'video/webm', kind: 'video', note: 'WebM duration is not parsed' };
  }
  if (looksUtf8(bytes)) {
    const head = utf8Decode(bytes.subarray(0, 256)).trimStart().toLowerCase();
    if (head.startsWith('<!doctype html') || head.startsWith('<html')) return { mime: 'text/html', kind: 'text' };
    return { mime: 'text/plain', kind: 'text' };
  }
  return { mime: 'application/octet-stream', kind: 'unknown' };
}

/* ------------------------------------------------------------------ limits */

export interface MediaLimits {
  maxBytes?: number;
  /** Width × height ceiling; a decompression-bomb guard for photos. */
  maxPixels?: number;
  /** Smallest acceptable width or height, for an image meant to be seen. */
  minEdge?: number;
}

export const DEFAULT_LIMITS: Readonly<Record<MediaKind, Required<MediaLimits>>> = {
  photo: { maxBytes: 8 * 1024 * 1024, maxPixels: 40_000_000, minEdge: 16 },
  video: { maxBytes: 512 * 1024 * 1024, maxPixels: 40_000_000, minEdge: 1 },
  text: { maxBytes: 4 * 1024 * 1024, maxPixels: 0, minEdge: 0 },
};

/** `image/jpg` is a common alias; parameters are not part of the type. */
export function normaliseMime(value: string): string {
  const base = value.split(';')[0]?.trim().toLowerCase() ?? '';
  return base === 'image/jpg' ? 'image/jpeg' : base;
}

export interface MediaVerdict {
  ok: boolean;
  problems: string[];
  sniffed: Sniffed;
  limits: Required<MediaLimits>;
}

/**
 * Checks the bytes against what was asked for. Every problem is reported, not
 * just the first, because a bad asset usually fails two ways at once.
 */
export function verifyMedia(expected: MediaKind, sniffed: Sniffed, declaredType: string | null, byteLength: number, limits: MediaLimits = {}): MediaVerdict {
  const resolved = { ...DEFAULT_LIMITS[expected], ...limits };
  if (!(resolved.maxBytes > 0)) throw new RangeError('a media byte limit must be positive');
  const problems: string[] = [];
  if (byteLength === 0 && expected !== 'text') problems.push('the response is empty');
  if (byteLength > resolved.maxBytes) problems.push(`${(byteLength / 1024 / 1024).toFixed(1)} MB exceeds the ${(resolved.maxBytes / 1024 / 1024).toFixed(1)} MB limit`);
  if (sniffed.kind !== expected) problems.push(`the bytes are ${sniffed.mime}, not ${expected}`);

  const declared = declaredType === null ? '' : normaliseMime(declaredType);
  // JSON and XML sniff as plain text; that alias is honest. HTML declared as
  // JSON is not, and is caught here.
  const textualAlias = expected === 'text' && sniffed.mime === 'text/plain' && /^application\/(json|xml|ld\+json)$/.test(declared);
  if (declared !== '' && declared !== 'application/octet-stream' && declared !== sniffed.mime && !textualAlias) {
    problems.push(`the server declared ${declared} but the bytes are ${sniffed.mime}`);
  }
  if (expected === 'photo' && sniffed.width !== undefined && sniffed.height !== undefined && sniffed.width > 0 && sniffed.height > 0) {
    if (sniffed.width < resolved.minEdge || sniffed.height < resolved.minEdge) problems.push(`the image is ${sniffed.width}×${sniffed.height}, below the ${resolved.minEdge}px minimum`);
    if (resolved.maxPixels > 0 && sniffed.width * sniffed.height > resolved.maxPixels) problems.push(`the image is ${sniffed.width}×${sniffed.height}, above the pixel budget`);
  }
  return { ok: problems.length === 0, problems, sniffed, limits: resolved };
}

/** Alternative text is part of a photo's contract, not an optional field. */
export function photoAltProblem(alt: string): string | null {
  const trimmed = alt.trim();
  if (trimmed === '') return 'a photo needs alternative text';
  if (trimmed.length > 280) return 'alternative text is longer than 280 characters';
  if (/^(image|photo|picture|screenshot)$/i.test(trimmed)) return 'alternative text describes the medium, not the content';
  return null;
}

/* ------------------------------------------------------------- fetch plans */

export interface MediaPlan {
  url: string;
  kind: MediaKind;
  accept: string;
  maxBytes: number;
  headers: Record<string, string>;
}

export const ACCEPT: Readonly<Record<MediaKind, string>> = {
  photo: 'image/avif,image/webp,image/png,image/jpeg;q=0.9',
  video: 'video/mp4,video/webm;q=0.9',
  text: 'text/html,application/xhtml+xml,text/plain;q=0.9,application/json;q=0.8',
};

export function planMediaRequest(url: string, kind: MediaKind, options: { maxBytes?: number } = {}): MediaPlan {
  const parsed = parseUrl(url);
  if ((parsed.scheme !== 'http' && parsed.scheme !== 'https') || parsed.host === '') throw new Error(`not an http(s) URL: ${url}`);
  if (parsed.username !== '' || parsed.password !== '') throw new Error('a media URL must not contain credentials');
  const maxBytes = options.maxBytes ?? DEFAULT_LIMITS[kind].maxBytes;
  if (!(maxBytes > 0)) throw new RangeError('a media byte limit must be positive');
  return {
    url,
    kind,
    accept: ACCEPT[kind],
    maxBytes,
    headers: { Accept: ACCEPT[kind], 'Accept-Encoding': 'identity' },
  };
}

export interface ByteRange {
  start: number;
  end: number;
}

/**
 * Splits a download into inclusive ranges. The last range is short, and a file
 * that would need more chunks than allowed is refused rather than silently
 * truncated.
 */
export function planRanges(totalBytes: number, chunkBytes: number, maxChunks = 64): ByteRange[] {
  if (!Number.isSafeInteger(totalBytes) || totalBytes <= 0) throw new RangeError('a download needs a positive byte count');
  if (!Number.isSafeInteger(chunkBytes) || chunkBytes <= 0) throw new RangeError('a chunk size must be a positive whole number');
  if (!Number.isInteger(maxChunks) || maxChunks < 1) throw new RangeError('a chunk limit must be a positive whole number');
  const count = Math.ceil(totalBytes / chunkBytes);
  if (count > maxChunks) throw new RangeError(`the download needs ${count} chunks, above the ${maxChunks} allowed`);
  const ranges: ByteRange[] = [];
  for (let start = 0; start < totalBytes; start += chunkBytes) {
    ranges.push({ start, end: Math.min(totalBytes, start + chunkBytes) - 1 });
  }
  return ranges;
}

/* -------------------------------------------------------------------- text */

const ENTITIES: Readonly<Record<string, string>> = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: ' ',
  ndash: '–',
  mdash: '—',
  hellip: '…',
  rsquo: '’',
  lsquo: '‘',
  ldquo: '“',
  rdquo: '”',
};

export function decodeEntities(text: string): string {
  return text.replace(/&(#x?[0-9a-f]+|[a-z]+);/gi, (match, body: string) => {
    if (body.startsWith('#')) {
      const hex = body[1] === 'x' || body[1] === 'X';
      const code = Number.parseInt(body.slice(hex ? 2 : 1), hex ? 16 : 10);
      if (!Number.isFinite(code) || code < 0 || code > 0x10ffff) return match;
      try {
        return String.fromCodePoint(code);
      } catch {
        return match;
      }
    }
    return ENTITIES[body.toLowerCase()] ?? match;
  });
}

/**
 * HTML to plain text. Script, style and template contents are removed before
 * tags are stripped, because stripping first leaves executable copy in the
 * output. Block boundaries become newlines so paragraphs survive.
 */
export function htmlToText(html: string): string {
  const withoutHidden = html
    .replace(/<!--[\s\S]*?-->/g, ' ')
    .replace(/<(script|style|template|noscript)\b[^>]*>[\s\S]*?<\/\1\s*>/gi, ' ')
    .replace(/<(script|style|template|noscript)\b[^>]*\/?>/gi, ' ');
  const withBreaks = withoutHidden.replace(/<\s*(br|\/p|\/div|\/li|\/h[1-6]|\/tr)\s*\/?>/gi, '\n');
  const stripped = withBreaks.replace(/<[^>]+>/g, ' ');
  return decodeEntities(stripped)
    .replace(/\r\n?/g, '\n')
    .replace(/[ \t\f\v]+/g, ' ')
    .replace(/ *\n */g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

export function extractTitle(html: string): string | null {
  const match = /<title\b[^>]*>([\s\S]*?)<\/title\s*>/i.exec(html);
  if (match === null) return null;
  const title = decodeEntities(match[1] ?? '').replace(/\s+/g, ' ').trim();
  return title === '' ? null : title;
}

/** Text decoding, limited to the charsets worth supporting honestly. */
export function decodeText(bytes: Uint8Array, charset = 'utf-8'): string {
  const name = charset.trim().toLowerCase();
  if (name === 'iso-8859-1' || name === 'latin1' || name === 'windows-1252') {
    let out = '';
    for (const byte of bytes) out += String.fromCharCode(byte);
    return out;
  }
  if (name !== 'utf-8' && name !== 'utf8' && name !== 'us-ascii' && name !== 'ascii') {
    throw new Error(`unsupported charset: ${charset}`);
  }
  const start = bytes.length >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf ? 3 : 0;
  return utf8Decode(bytes.subarray(start));
}

/** `text/html; charset=iso-8859-1` → `iso-8859-1`; default utf-8. */
export function charsetFrom(contentType: string | null): string {
  if (contentType === null) return 'utf-8';
  const match = /charset\s*=\s*"?([^";\s]+)"?/i.exec(contentType);
  return match?.[1]?.toLowerCase() ?? 'utf-8';
}
