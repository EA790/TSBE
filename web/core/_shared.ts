/**
 * Web: shared primitives.
 *
 * These exist because several features need the same escape, byte or hash
 * behaviour and must agree on it. Duplicating an HTML escaper is how one
 * feature ends up escaping `'` and another not, and the difference only shows
 * up in a string that is interpolated twice.
 *
 * No `TextEncoder`, no `crypto`, no `Buffer`: `types: []` rules them out, and a
 * dependency on whichever global happened to exist is exactly what makes a
 * parser untestable. UTF-8 and FNV-1a are implemented here instead.
 */

/* -------------------------------------------------------------- assertions */

export function assertFinite(value: number, name: string): number {
  if (!Number.isFinite(value)) throw new RangeError(`${name} must be a finite number`);
  return value;
}

export function assertPositive(value: number, name: string): number {
  assertFinite(value, name);
  if (!(value > 0)) throw new RangeError(`${name} must be positive`);
  return value;
}

export function assertNonNegative(value: number, name: string): number {
  assertFinite(value, name);
  if (value < 0) throw new RangeError(`${name} cannot be negative`);
  return value;
}

export function assertInteger(value: number, name: string): number {
  if (!Number.isInteger(value)) throw new RangeError(`${name} must be a whole number`);
  return value;
}

export const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/* ------------------------------------------------------------------ escapes */

const HTML_ESCAPES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

export const escapeHtml = (text: string): string => text.replace(/[&<>"']/g, (char) => HTML_ESCAPES[char] ?? char);

const XML_ESCAPES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&apos;',
};

export const escapeXml = (text: string): string => text.replace(/[&<>"']/g, (char) => XML_ESCAPES[char] ?? char);

/** Attribute values are escaped for double quotes and control characters removed. */
export function escapeAttribute(value: string): string {
  return escapeHtml(value).replace(/[\u0000-\u001F\u007F]/g, '');
}

/**
 * Decodes one query or form component. `+` is a space in both encodings, which
 * is why one function serves the URL parser and the form serializer instead of
 * each having its own near-identical wrapper around `decodeURIComponent`.
 */
export function decodeQueryComponent(text: string): string {
  try {
    return decodeURIComponent(text.replace(/\+/g, ' '));
  } catch {
    throw new Error('a query or form component has invalid percent encoding');
  }
}

/** Encodes one query or form component, using `+` for a space. */
export const encodeQueryComponent = (text: string): string => encodeURIComponent(text).replace(/%20/g, '+');

/**
 * Field names whose values are credentials. One list for analytics, error
 * redaction and logging, because three lists drift and the one that forgets
 * `authorization` is the one that writes it to a file.
 */
export const SENSITIVE_KEY = /pass(word)?|secret|token|authorization|cookie|api[-_]?key|credential/i;

export const isSensitiveKey = (name: string): boolean => SENSITIVE_KEY.test(name);

/** JSON embedded in HTML must not be able to close its own script tag. */
export const escapeJsonForHtml = (json: string): string => json.replace(/</g, '\\u003c').replace(/>/g, '\\u003e').replace(/\u2028/g, '\\u2028').replace(/\u2029/g, '\\u2029');

/* --------------------------------------------------------------------- utf8 */

/** Encodes a string to UTF-8 bytes, replacing lone surrogates with U+FFFD. */
export function utf8Encode(text: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < text.length; i++) {
    let code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff) {
      const low = text.charCodeAt(i + 1);
      if (low >= 0xdc00 && low <= 0xdfff) {
        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
        i++;
      } else {
        code = 0xfffd;
      }
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      code = 0xfffd;
    }
    if (code < 0x80) out.push(code);
    else if (code < 0x800) out.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
    else if (code < 0x10000) out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
    else out.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 0x3f), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
  }
  return Uint8Array.from(out);
}

/** Decodes UTF-8 bytes; malformed sequences become U+FFFD rather than throwing. */
export function utf8Decode(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; ) {
    const first = bytes[i] as number;
    const need = first < 0x80 ? 0 : first >= 0xf0 ? 3 : first >= 0xe0 ? 2 : first >= 0xc0 ? 1 : -1;
    if (need < 0) {
      out += '\ufffd';
      i++;
      continue;
    }
    if (i + need >= bytes.length + (need === 0 ? 1 : 0)) {
      out += '\ufffd';
      break;
    }
    let code = need === 0 ? first : first & (0x7f >> need);
    let valid = true;
    for (let k = 1; k <= need; k++) {
      const next = bytes[i + k] as number;
      if ((next & 0xc0) !== 0x80) {
        valid = false;
        break;
      }
      code = (code << 6) | (next & 0x3f);
    }
    if (!valid) {
      out += '\ufffd';
      i++;
      continue;
    }
    out += String.fromCodePoint(code);
    i += need + 1;
  }
  return out;
}

/** UTF-8 byte length without allocating the array. */
export function utf8Length(text: string): number {
  let bytes = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff) bytes += 4;
    else if (code >= 0xdc00 && code <= 0xdfff) bytes += 0;
    else bytes += 3;
  }
  return bytes;
}

/* -------------------------------------------------------------------- crc32 */

let crcTable: Uint32Array | null = null;

function table(): Uint32Array {
  if (crcTable !== null) return crcTable;
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) === 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  crcTable = t;
  return t;
}

/** CRC-32 as used by gzip and PNG. */
export function crc32(bytes: Uint8Array): number {
  const t = table();
  let crc = 0xffffffff;
  for (const byte of bytes) crc = (crc >>> 8) ^ (t[(crc ^ byte) & 0xff] as number);
  return (crc ^ 0xffffffff) >>> 0;
}

/* --------------------------------------------------------------------- hash */

/** FNV-1a, 32-bit. Stable across runs and platforms, unlike anything involving `Math.random`. */
export function hash32(text: string): number {
  let hash = 0x811c9dc5;
  for (const byte of utf8Encode(text)) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash >>> 0;
}

/** Two FNV lanes with different offsets, concatenated, for cache keys and IDs. */
export function hash64(text: string): string {
  const a = hash32(text);
  const b = hash32(`${text}\u0000salt`);
  return a.toString(16).padStart(8, '0') + b.toString(16).padStart(8, '0');
}

/** Deterministic unit interval from a string: [0, 1). Used for sampling and jitter. */
export const unitFrom = (text: string): number => hash32(text) / 0x100000000;

/* ------------------------------------------------------------------- base64 */

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

/** Standard base64 with optional url-safe alphabet and no padding. */
export function base64Encode(bytes: Uint8Array, urlSafe = false): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    const a = bytes[i] as number;
    const b = bytes[i + 1];
    const c = bytes[i + 2];
    out += B64[a >> 2];
    out += B64[((a & 3) << 4) | ((b ?? 0) >> 4)];
    out += b === undefined ? '' : B64[((b & 15) << 2) | ((c ?? 0) >> 6)];
    out += c === undefined ? '' : B64[c & 63];
  }
  const padded = out + '='.repeat((4 - (out.length % 4)) % 4);
  return urlSafe ? padded.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '') : padded;
}

export function base64Decode(text: string): Uint8Array {
  const clean = text.replace(/[^A-Za-z0-9+/_-]/g, '').replace(/-/g, '+').replace(/_/g, '/');
  const out: number[] = [];
  let buffer = 0;
  let bits = 0;
  for (const char of clean) {
    const value = B64.indexOf(char);
    if (value < 0) continue;
    buffer = (buffer << 6) | value;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((buffer >> bits) & 0xff);
    }
  }
  return Uint8Array.from(out);
}

/* ------------------------------------------------------------------ headers */

export interface HeaderEntry {
  /** Lower-case, for lookups. */
  name: string;
  /** The spelling to send, taken from the first writer. */
  display: string;
  value: string;
}

/**
 * Header bag with case-insensitive lookup. HTTP header names are not
 * case-sensitive, so `ETag` and `etag` are one header; the first spelling wins
 * so a response keeps its origin's casing.
 */
export function normaliseHeaders(input: Record<string, string> = {}): HeaderEntry[] {
  const out: HeaderEntry[] = [];
  for (const [name, value] of Object.entries(input)) {
    const key = name.toLowerCase();
    if (key === '' || /[^\t\x20-\x7e]/.test(name)) throw new Error(`invalid header name: ${JSON.stringify(name)}`);
    if (/[\r\n]/.test(value)) throw new Error(`header ${name} contains a line break`);
    const existing = out.find((entry) => entry.name === key);
    if (existing) existing.value = value.trim();
    else out.push({ name: key, display: name, value: value.trim() });
  }
  return out;
}

export function headerValue(headers: readonly HeaderEntry[], name: string): string | undefined {
  return headers.find((entry) => entry.name === name.toLowerCase())?.value;
}

/** Applies an override set on top of a base set, merging case-insensitively. */
export function mergeHeaders(base: readonly HeaderEntry[], overrides: Record<string, string>): HeaderEntry[] {
  const out = base.map((entry) => ({ ...entry }));
  for (const entry of normaliseHeaders(overrides)) {
    const existing = out.find((item) => item.name === entry.name);
    if (existing) existing.value = entry.value;
    else out.push(entry);
  }
  return out;
}

export const headersToRecord = (headers: readonly HeaderEntry[]): Record<string, string> =>
  Object.fromEntries(headers.map((entry) => [entry.display, entry.value]));

/* ------------------------------------------------------------------- misc */

/** Deterministic object serialisation: keys sorted, so output can be compared. */
export function stableJson(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? 'null';
  if (Array.isArray(value)) return `[${value.map(stableJson).join(',')}]`;
  const entries = Object.entries(value as Record<string, unknown>)
    .filter(([, item]) => item !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return `{${entries.map(([key, item]) => `${JSON.stringify(key)}:${stableJson(item)}`).join(',')}}`;
}

/** Truncates to a byte budget without splitting a surrogate pair. */
export function truncateText(text: string, maxBytes: number): string {
  if (!(maxBytes >= 0)) throw new RangeError('a byte budget cannot be negative');
  if (utf8Length(text) <= maxBytes) return text;
  let bytes = 0;
  let out = '';
  for (const char of text) {
    const size = utf8Length(char);
    if (bytes + size > maxBytes - 1) break;
    bytes += size;
    out += char;
  }
  return `${out}\u2026`;
}
