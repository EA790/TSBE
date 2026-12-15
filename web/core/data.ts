/**
 * Web core: data over the wire.
 *
 * A cache with an explicit fresh/stale/miss decision, a gzip container that is
 * verified byte for byte, and the two body encodings a browser form actually
 * produces. The gzip payload uses stored DEFLATE blocks: the container, header,
 * CRC and size are real, and the decoder refuses anything it cannot verify.
 */

import { defineWebFeature, eq, near, throws, truth } from './feature';
import type { HeaderEntry } from './_shared';
import { crc32, decodeQueryComponent, encodeQueryComponent, headerValue, isPlainObject, normaliseHeaders, utf8Decode, utf8Encode } from './_shared';
import { getPath, parseJson, stringifyJson } from './parsers';

/* --------------------------------------------------------------- 22 Caching */

export type CacheState = 'fresh' | 'stale' | 'miss';

export interface CacheEntry<T> {
  key: string;
  value: T;
  storedAt: number;
  /** When the entry stops being fresh. */
  expiresAt: number;
  /** When it stops being usable even for a revalidation. */
  staleUntil: number;
  etag: string | null;
  tags: readonly string[];
}

export interface CacheLookup<T> {
  state: CacheState;
  entry: CacheEntry<T> | null;
  /** Milliseconds since the entry was stored. */
  ageMs: number;
}

export interface CacheOptions {
  maxEntries?: number;
  defaultTtlMs?: number;
  defaultStaleMs?: number;
  now?: () => number;
}

export interface WebCache {
  get<T>(key: string): CacheLookup<T>;
  set<T>(key: string, value: T, options?: { ttlMs?: number; staleMs?: number; etag?: string; tags?: readonly string[] }): void;
  delete(key: string): boolean;
  clear(): void;
  invalidateTag(tag: string): number;
  keys(): string[];
  readonly size: number;
}

const CACHE_KEY = /^[A-Za-z0-9_.:/?=&-]{1,500}$/;

export function createCache(options: CacheOptions = {}): WebCache {
  const maxEntries = options.maxEntries ?? 100;
  const defaultTtlMs = options.defaultTtlMs ?? 60_000;
  const defaultStaleMs = options.defaultStaleMs ?? 0;
  if (!Number.isInteger(maxEntries) || maxEntries < 1) throw new RangeError('a cache size is a positive whole number');
  if (!(defaultTtlMs > 0)) throw new RangeError('a cache ttl must be positive');
  if (!(defaultStaleMs >= 0)) throw new RangeError('a cache stale window cannot be negative');
  const now = options.now ?? (() => 0);
  const entries = new Map<string, CacheEntry<unknown>>();

  const requireKey = (key: string): string => {
    if (!CACHE_KEY.test(key)) throw new Error(`not a cache key: ${key}`);
    return key;
  };

  return {
    get<T>(key: string): CacheLookup<T> {
      const found = entries.get(requireKey(key));
      if (found === undefined) return { state: 'miss', entry: null, ageMs: 0 };
      const at = now();
      const ageMs = Math.max(0, at - found.storedAt);
      if (at >= found.staleUntil) {
        entries.delete(found.key);
        return { state: 'miss', entry: null, ageMs };
      }
      // Reading is a use: move to the end so eviction takes the least recently
      // read entry, not the least recently written one.
      entries.delete(found.key);
      entries.set(found.key, found);
      return { state: at < found.expiresAt ? 'fresh' : 'stale', entry: found as CacheEntry<T>, ageMs };
    },
    set<T>(key: string, value: T, setOptions: { ttlMs?: number; staleMs?: number; etag?: string; tags?: readonly string[] } = {}): void {
      const physical = requireKey(key);
      const ttlMs = setOptions.ttlMs ?? defaultTtlMs;
      const staleMs = setOptions.staleMs ?? defaultStaleMs;
      if (!(ttlMs > 0)) throw new RangeError('a cache ttl must be positive');
      if (!(staleMs >= 0)) throw new RangeError('a cache stale window cannot be negative');
      if (setOptions.etag !== undefined && setOptions.etag.trim() === '') throw new Error('an etag cannot be blank');
      const at = now();
      entries.delete(physical);
      entries.set(physical, {
        key: physical,
        value,
        storedAt: at,
        expiresAt: at + ttlMs,
        staleUntil: at + ttlMs + staleMs,
        etag: setOptions.etag ?? null,
        tags: [...(setOptions.tags ?? [])],
      });
      while (entries.size > maxEntries) {
        const oldest = entries.keys().next();
        if (oldest.done === true) break;
        entries.delete(oldest.value);
      }
    },
    delete: (key) => entries.delete(key),
    clear: () => {
      entries.clear();
    },
    invalidateTag(tag) {
      let removed = 0;
      for (const [key, entry] of entries) {
        if (entry.tags.includes(tag)) {
          entries.delete(key);
          removed++;
        }
      }
      return removed;
    },
    keys: () => [...entries.keys()],
    get size() {
      return entries.size;
    },
  };
}

/** What a caller should do with a lookup: use it, revalidate it, or fetch. */
export function cacheDecision(lookup: CacheLookup<unknown>, allowStale = false): 'use' | 'revalidate' | 'fetch' {
  if (lookup.state === 'fresh') return 'use';
  if (lookup.state === 'stale') return allowStale ? 'revalidate' : 'fetch';
  return 'fetch';
}

const CACHEABLE_STATUS = new Set([200, 203, 204, 206, 300, 301, 308, 404, 410]);

/** Whether a response may be stored at all, before any freshness question. */
export function responseCacheable(input: { method: string; status: number; headers: readonly HeaderEntry[]; shared?: boolean }): boolean {
  const method = input.method.toUpperCase();
  if (method !== 'GET' && method !== 'HEAD') return false;
  if (!CACHEABLE_STATUS.has(input.status)) return false;
  const cacheControl = (headerValue(input.headers, 'cache-control') ?? '').toLowerCase();
  if (/(^|,)\s*no-store\s*(,|$)/.test(cacheControl)) return false;
  if (input.shared === true && /(^|,)\s*private\s*(,|$)/.test(cacheControl)) return false;
  return true;
}

/** Freshness in milliseconds from `s-maxage` (shared) or `max-age`. */
export function freshnessLifetime(headers: readonly HeaderEntry[], shared = false): number {
  const cacheControl = headerValue(headers, 'cache-control') ?? '';
  const pick = (name: string): number | null => {
    const match = new RegExp(`(?:^|,)\\s*${name}\\s*=\\s*(\\d+)`, 'i').exec(cacheControl);
    return match === null ? null : Number(match[1]);
  };
  const seconds = (shared ? pick('s-maxage') : null) ?? pick('max-age');
  return seconds === null ? 0 : seconds * 1000;
}

/** A portable snapshot of a cache, and the inverse. Values must be JSON. */
export function serialiseCache(cache: WebCache): string {
  const rows = cache.keys().map((key) => {
    const lookup = cache.get<unknown>(key);
    const entry = lookup.entry;
    if (entry === null) return null;
    return { key: entry.key, value: entry.value, storedAt: entry.storedAt, expiresAt: entry.expiresAt, staleUntil: entry.staleUntil, etag: entry.etag, tags: entry.tags };
  });
  return JSON.stringify({ version: 1, entries: rows.filter((row) => row !== null) });
}

export function hydrateCache(snapshot: string, now = 0): WebCache {
  const parsed = parseJson(snapshot);
  if (!parsed.ok) throw new Error(`a cache snapshot is not JSON: ${parsed.error.message}`);
  const record = parsed.value as { version?: unknown; entries?: unknown };
  if (record.version !== 1 || !Array.isArray(record.entries)) throw new Error('not a cache snapshot');
  const cache = createCache({ now: () => now, maxEntries: Math.max(1, record.entries.length) });
  for (const row of record.entries) {
    if (!isPlainObject(row) || typeof row.key !== 'string' || typeof row.storedAt !== 'number') throw new Error('a cache entry is malformed');
    if (typeof row.expiresAt !== 'number' || typeof row.staleUntil !== 'number') throw new Error('a cache entry has no lifetime');
    const ttlMs = Math.max(1, row.expiresAt - row.storedAt);
    const staleMs = Math.max(0, row.staleUntil - row.expiresAt);
    cache.set(row.key, row.value, { ttlMs, staleMs, ...(typeof row.etag === 'string' ? { etag: row.etag } : {}), ...(Array.isArray(row.tags) ? { tags: row.tags as string[] } : {}) });
  }
  return cache;
}

export const cacheFeature = defineWebFeature({
  id: 22,
  key: 'caching',
  name: 'Caching',
  area: 'core',
  api: ['createCache', 'cacheDecision', 'responseCacheable', 'freshnessLifetime', 'serialiseCache', 'hydrateCache'],
  boundary: 'pure',
  note: 'Memory cache plus a JSON snapshot; the host persists the snapshot if it wants persistence.',
  check(c) {
    let clock = 0;
    const cache = createCache({ maxEntries: 2, defaultTtlMs: 1000, defaultStaleMs: 500, now: () => clock });
    eq(c, cache.get('missing').state, 'miss', 'an absent key is a miss');
    cache.set('realm', { name: 'Macedon' }, { tags: ['realm'], etag: 'W/"1"' });
    const fresh = cache.get<{ name: string }>('realm');
    eq(c, fresh.state, 'fresh', 'a new entry is fresh');
    eq(c, fresh.entry?.value.name, 'Macedon', 'and carries its value');
    eq(c, fresh.entry?.etag, 'W/"1"', 'with its etag');
    eq(c, cacheDecision(fresh), 'use', 'a fresh entry is used');
    clock = 999;
    eq(c, cache.get('realm').state, 'fresh', 'right up to the ttl');
    clock = 1000;
    const stale = cache.get('realm');
    eq(c, stale.state, 'stale', 'past the ttl an entry is stale');
    eq(c, cacheDecision(stale), 'fetch', 'and fetched when stale is not allowed');
    eq(c, cacheDecision(stale, true), 'revalidate', 'or revalidated when it is');
    clock = 1500;
    eq(c, cache.get('realm').state, 'miss', 'past the stale window it is gone');
    eq(c, cache.keys(), [], 'and removed from the cache');

    cache.set('a', 1);
    cache.set('b', 2);
    eq(c, cache.size, 2, 'the cache fills to its size');
    cache.get('a');
    cache.set('c', 3);
    eq(c, cache.keys(), ['a', 'c'], 'the least recently read entry is evicted');
    eq(c, cache.get('b').state, 'miss', 'the evicted entry misses');

    const tagged = createCache({ maxEntries: 10, now: () => clock });
    tagged.set('tagged-1', 1, { tags: ['realm'] });
    tagged.set('tagged-2', 2, { tags: ['realm', 'extra'] });
    tagged.set('keep', 3);
    eq(c, tagged.invalidateTag('realm'), 2, 'invalidating a tag removes every matching entry');
    eq(c, tagged.get('keep').state, 'fresh', 'and leaves unrelated entries');
    eq(c, tagged.invalidateTag('nope'), 0, 'an unknown tag removes nothing');
    eq(c, tagged.delete('keep'), true, 'deleting an entry reports success');
    eq(c, tagged.delete('keep'), false, 'and a second delete reports false');

    const headers = normaliseHeaders({ 'Cache-Control': 'public, max-age=60, s-maxage=120' });
    eq(c, freshnessLifetime(headers), 60_000, 'max-age is read');
    eq(c, freshnessLifetime(headers, true), 120_000, 's-maxage wins for a shared cache');
    eq(c, freshnessLifetime(normaliseHeaders({ 'Cache-Control': 'no-cache' })), 0, 'no-cache has no freshness');
    eq(c, responseCacheable({ method: 'GET', status: 200, headers }), true, 'a 200 GET is cacheable');
    eq(c, responseCacheable({ method: 'POST', status: 200, headers }), false, 'a POST is not');
    eq(c, responseCacheable({ method: 'GET', status: 500, headers }), false, 'an error is not');
    eq(c, responseCacheable({ method: 'GET', status: 200, headers: normaliseHeaders({ 'Cache-Control': 'no-store' }) }), false, 'no-store forbids caching');
    eq(c, responseCacheable({ method: 'GET', status: 200, headers: normaliseHeaders({ 'Cache-Control': 'private' }), shared: true }), false, 'private forbids a shared cache');
    eq(c, responseCacheable({ method: 'GET', status: 200, headers: normaliseHeaders({ 'Cache-Control': 'private' }) }), true, 'but not a private one');
    eq(c, responseCacheable({ method: 'HEAD', status: 204, headers: [] }), true, 'a 204 HEAD is cacheable');

    const snapshot = serialiseCache(cache);
    const restored = hydrateCache(snapshot, 0);
    eq(c, restored.keys().sort(), cache.keys().sort(), 'a snapshot restores the keys');
    eq(c, restored.get('a').state, 'fresh', 'and the values are readable');
    eq(c, restored.get('c').entry?.value, 3, 'including their payload');
    eq(c, hydrateCache(serialiseCache(createCache({ now: () => 10 })), 10).size, 0, 'an empty cache round-trips');
    throws(c, () => hydrateCache('not json'), 'a non-JSON snapshot is rejected');
    throws(c, () => hydrateCache('{"version":2,"entries":[]}'), 'a wrong snapshot version is rejected');
    throws(c, () => cache.set('bad key!', 1), 'an invalid cache key is rejected');
    throws(c, () => cache.set('x', 1, { ttlMs: 0 }), 'a zero ttl is rejected');
  },
});

/* ----------------------------------------------------------- 23 Compression */

const GZIP_MAGIC = [0x1f, 0x8b] as const;
const GZIP_OS_UNKNOWN = 0xff;

const pushLe16 = (out: number[], value: number): void => {
  out.push(value & 0xff, (value >>> 8) & 0xff);
};
const pushLe32 = (out: number[], value: number): void => {
  out.push(value & 0xff, (value >>> 8) & 0xff, (value >>> 16) & 0xff, (value >>> 24) & 0xff);
};

/**
 * A gzip container around stored DEFLATE blocks. Stored blocks are uncompressed
 * by definition, so this buys framing (a correct header, CRC and size) rather
 * than ratio; a Huffman deflate encoder is not part of this phase, and the note
 * says so rather than pretending otherwise.
 */
export function gzipEncode(input: Uint8Array): Uint8Array {
  const out: number[] = [...GZIP_MAGIC, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, GZIP_OS_UNKNOWN];
  if (input.length === 0) {
    out.push(0x01);
    pushLe16(out, 0);
    pushLe16(out, 0xffff);
  } else {
    let offset = 0;
    while (offset < input.length) {
      const length = Math.min(0xffff, input.length - offset);
      const last = offset + length >= input.length;
      out.push(last ? 0x01 : 0x00);
      pushLe16(out, length);
      pushLe16(out, ~length & 0xffff);
      for (let i = 0; i < length; i++) out.push(input[offset + i] as number);
      offset += length;
    }
  }
  pushLe32(out, crc32(input));
  pushLe32(out, input.length >>> 0);
  return Uint8Array.from(out);
}

const readLe32 = (bytes: Uint8Array, offset: number): number =>
  ((bytes[offset] as number) | ((bytes[offset + 1] as number) << 8) | ((bytes[offset + 2] as number) << 16) | ((bytes[offset + 3] as number) << 24)) >>> 0;

/**
 * The inverse, strict about every field: magic, method, flags, block lengths,
 * the CRC and the size. A single flipped byte fails the CRC rather than
 * returning plausible garbage.
 */
export function gzipDecode(input: Uint8Array): Uint8Array {
  if (input.length < 18) throw new Error('a gzip stream is too short');
  if (input[0] !== GZIP_MAGIC[0] || input[1] !== GZIP_MAGIC[1]) throw new Error('not a gzip stream');
  if (input[2] !== 0x08) throw new Error('not a DEFLATE gzip stream');
  if (input[3] !== 0x00) throw new Error('gzip flags beyond the stored-block encoder are not supported');
  const out: number[] = [];
  let offset = 10;
  let final = false;
  while (!final) {
    if (offset + 5 > input.length) throw new Error('a gzip block header is truncated');
    const header = input[offset] as number;
    offset++;
    final = (header & 1) === 1;
    const type = (header >>> 1) & 0x03;
    if (type !== 0) throw new Error('only stored DEFLATE blocks can be decoded here');
    const length = (input[offset] as number) | ((input[offset + 1] as number) << 8);
    const inverse = (input[offset + 2] as number) | ((input[offset + 3] as number) << 8);
    offset += 4;
    if ((length ^ 0xffff) !== inverse) throw new Error('a gzip block length does not match its inverse');
    if (offset + length > input.length) throw new Error('a gzip block is truncated');
    for (let i = 0; i < length; i++) out.push(input[offset + i] as number);
    offset += length;
  }
  if (offset + 8 > input.length) throw new Error('a gzip trailer is truncated');
  const expectedCrc = readLe32(input, offset);
  const expectedSize = readLe32(input, offset + 4);
  const bytes = Uint8Array.from(out);
  if (expectedSize !== bytes.length) throw new Error(`a gzip stream declares ${expectedSize} bytes but holds ${bytes.length}`);
  if (expectedCrc !== crc32(bytes)) throw new Error('a gzip stream failed its CRC check');
  return bytes;
}

export const gzipText = (text: string): Uint8Array => gzipEncode(utf8Encode(text));
export const gunzipText = (bytes: Uint8Array): string => utf8Decode(gzipDecode(bytes));

export type ContentEncoding = 'br' | 'gzip' | 'identity';

/**
 * Content negotiation. Brotli is preferred at equal quality because it is
 * smaller; `q=0` is a refusal; `*` supplies the default for unlisted codings.
 * Identity is the fallback and is always acceptable unless explicitly refused.
 */
export function negotiateEncoding(header: string | null | undefined): ContentEncoding {
  if (header === null || header === undefined || header.trim() === '') return 'identity';
  const quality = new Map<string, number>();
  let wildcard: number | null = null;
  for (const chunk of header.split(',')) {
    const [rawName, ...params] = chunk.trim().split(';');
    const name = (rawName ?? '').trim().toLowerCase();
    if (name === '') continue;
    let q = 1;
    for (const param of params) {
      const match = /^\s*q\s*=\s*([0-9.]+)\s*$/i.exec(param);
      if (match !== null) {
        q = Number(match[1]);
        if (!Number.isFinite(q) || q < 0 || q > 1) throw new RangeError(`not a quality value: ${match[1] ?? ''}`);
      }
    }
    if (name === '*') wildcard = q;
    else quality.set(name, q);
  }
  const br = quality.get('br') ?? wildcard ?? 0;
  const gzip = quality.get('gzip') ?? wildcard ?? 0;
  if (br > 0 && br >= gzip) return 'br';
  if (gzip > 0) return 'gzip';
  return 'identity';
}

export const contentEncodingHeader = (encoding: ContentEncoding): Record<string, string> =>
  encoding === 'identity' ? { Vary: 'Accept-Encoding' } : { 'Content-Encoding': encoding, Vary: 'Accept-Encoding' };

/** Output bytes per input byte; 1 means no change. */
export function compressionRatio(inputBytes: number, outputBytes: number): number {
  if (!(inputBytes >= 0) || !(outputBytes >= 0)) throw new RangeError('a byte count cannot be negative');
  return inputBytes === 0 ? 1 : outputBytes / inputBytes;
}

export const compressionFeature = defineWebFeature({
  id: 23,
  key: 'compression',
  name: 'Compression: gzip framing',
  area: 'core',
  api: ['gzipEncode', 'gzipDecode', 'gzipText', 'gunzipText', 'negotiateEncoding', 'contentEncodingHeader', 'compressionRatio'],
  boundary: 'pure',
  note: 'The gzip container, CRC and size are real; DEFLATE stored blocks give framing, not ratio. Brotli is negotiated, encoded by the host.',
  check(c) {
    const text = 'Stories of Empires — a realm, a choice, a life.';
    const compressed = gzipText(text);
    eq(c, compressed[0], 0x1f, 'a gzip stream starts with its magic byte');
    eq(c, compressed[1], 0x8b, 'and the second');
    eq(c, compressed[2], 0x08, 'the method is DEFLATE');
    eq(c, compressed[3], 0x00, 'no optional header flags');
    eq(c, gunzipText(compressed), text, 'text round-trips including non-ASCII');
    truth(c, compressed.length > utf8Encode(text).length, 'stored blocks add framing overhead rather than saving bytes');

    const empty = gzipEncode(new Uint8Array());
    eq(c, gzipDecode(empty).length, 0, 'an empty payload round-trips');
    eq(c, empty.length, 23, 'and is still a complete 23-byte gzip stream');

    const large = Uint8Array.from({ length: 200_000 }, (_, index) => index % 251);
    const packed = gzipEncode(large);
    eq(c, gzipDecode(packed).length, large.length, 'a payload over 64 KiB spans multiple blocks');
    eq(c, gzipDecode(packed)[199_999], large[199_999], 'and the last byte survives');
    truth(c, packed.length > large.length, 'with a block header per 64 KiB');

    const corrupted = Uint8Array.from(compressed);
    corrupted[corrupted.length - 8] = (corrupted[corrupted.length - 8] as number) ^ 0xff;
    throws(c, () => gzipDecode(corrupted), 'a corrupted CRC is detected');
    const truncated = compressed.slice(0, compressed.length - 4);
    throws(c, () => gzipDecode(truncated), 'a truncated trailer is detected');
    const wrongMagic = Uint8Array.from(compressed);
    wrongMagic[0] = 0x00;
    throws(c, () => gzipDecode(wrongMagic), 'a wrong magic number is detected');
    const wrongLength = Uint8Array.from(compressed);
    wrongLength[wrongLength.length - 1] = (wrongLength[wrongLength.length - 1] as number) ^ 0x01;
    throws(c, () => gzipDecode(wrongLength), 'a wrong size is detected');
    throws(c, () => gzipDecode(Uint8Array.from([0x1f, 0x8b])), 'a short stream is detected');
    throws(c, () => gzipDecode(Uint8Array.from([...GZIP_MAGIC, 0x08, 0x08, 0, 0, 0, 0, 0, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0])), 'an unsupported gzip flag is rejected');

    eq(c, negotiateEncoding('gzip, deflate, br'), 'br', 'brotli is preferred');
    eq(c, negotiateEncoding('gzip'), 'gzip', 'gzip is chosen when it is the only option');
    eq(c, negotiateEncoding(''), 'identity', 'no header means identity');
    eq(c, negotiateEncoding(undefined), 'identity', 'and so does a missing header');
    eq(c, negotiateEncoding('br;q=0, gzip;q=1'), 'gzip', 'q=0 refuses brotli');
    eq(c, negotiateEncoding('gzip;q=0.4, br;q=0.9'), 'br', 'the higher quality wins');
    eq(c, negotiateEncoding('gzip;q=0.9, br;q=0.4'), 'gzip', 'in either direction');
    eq(c, negotiateEncoding('br;q=0, gzip;q=0'), 'identity', 'refusing both leaves identity');
    eq(c, negotiateEncoding('*'), 'br', 'a wildcard accepts the best coding');
    eq(c, negotiateEncoding('deflate'), 'identity', 'an unsupported coding is not offered');
    eq(c, negotiateEncoding('*;q=0'), 'identity', 'a refusing wildcard leaves identity');
    throws(c, () => negotiateEncoding('gzip;q=2'), 'a quality above one is rejected');
    eq(c, contentEncodingHeader('gzip')['Content-Encoding'], 'gzip', 'the encoding header names the coding');
    eq(c, contentEncodingHeader('gzip').Vary, 'Accept-Encoding', 'and varies by negotiation');
    eq(c, contentEncodingHeader('identity')['Content-Encoding'], undefined, 'identity sets no encoding header');
    near(c, compressionRatio(100, 40), 0.4, 'the ratio is output over input', 1e-9);
    eq(c, compressionRatio(0, 0), 1, 'an empty payload has ratio one');
    throws(c, () => compressionRatio(-1, 0), 'a negative byte count is rejected');
  },
});

/* --------------------------------------------------------- 24 Serialization */

type FormValue = unknown;

function flattenForm(prefix: string, value: FormValue, out: [string, string][]): void {
  if (value === null || value === undefined) return;
  if (Array.isArray(value)) {
    for (const item of value) flattenForm(prefix, item, out);
    return;
  }
  if (isPlainObject(value)) {
    for (const [key, item] of Object.entries(value)) {
      if (key === '__proto__' || key === 'constructor' || key === 'prototype') throw new Error(`not a form field name: ${key}`);
      flattenForm(prefix === '' ? key : `${prefix}[${key}]`, item, out);
    }
    return;
  }
  if (prefix === '') throw new Error('a form needs named fields');
  out.push([prefix, String(value)]);
}

/** URL-encoded form body with bracket notation for nested objects. */
export function encodeForm(data: Record<string, unknown>): string {
  const pairs: [string, string][] = [];
  flattenForm('', data, pairs);
  return pairs.map(([key, value]) => `${encodeQueryComponent(key)}=${encodeQueryComponent(value)}`).join('&');
}

/** Parses a form body, rebuilding bracket paths and repeated keys into arrays. */
export function decodeForm(text: string): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (text === '') return out;
  for (const pair of text.split('&')) {
    if (pair === '') continue;
    const equals = pair.indexOf('=');
    const rawKey = equals < 0 ? pair : pair.slice(0, equals);
    const rawValue = equals < 0 ? '' : pair.slice(equals + 1);
    const key = decodeQueryComponent(rawKey);
    const value = decodeQueryComponent(rawValue);
    const segments = key.replace(/\]/g, '').split('[');
    if (segments.some((segment) => segment === '__proto__' || segment === 'constructor' || segment === 'prototype')) throw new Error('a form field cannot address the prototype');
    const assign = (target: Record<string, unknown>, index: number): void => {
      const segment = segments[index] as string;
      if (segment === '') throw new Error('a form field has an empty path segment');
      if (index === segments.length - 1) {
        const existing = target[segment];
        if (existing === undefined) target[segment] = value;
        else if (Array.isArray(existing)) existing.push(value);
        else target[segment] = [existing, value];
        return;
      }
      const next = target[segment];
      if (!isPlainObject(next)) {
        if (next !== undefined) throw new Error('a form path conflicts with an existing value');
        target[segment] = {};
      }
      assign(target[segment] as Record<string, unknown>, index + 1);
    };
    assign(out, 0);
  }
  return out;
}

export interface ParsedContentType {
  type: string;
  charset: string | null;
  boundary: string | null;
}

export function parseContentType(header: string): ParsedContentType {
  const [rawType, ...params] = header.split(';').map((part) => part.trim());
  const type = (rawType ?? '').toLowerCase();
  if (!/^[a-z0-9!#$&^_.+-]+\/[a-z0-9!#$&^_.+-]+$/.test(type)) throw new Error(`not a content type: ${header}`);
  let charset: string | null = null;
  let boundary: string | null = null;
  for (const param of params) {
    const equals = param.indexOf('=');
    if (equals < 0) continue;
    const name = param.slice(0, equals).trim().toLowerCase();
    let value = param.slice(equals + 1).trim();
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) value = value.slice(1, -1);
    if (name === 'charset') charset = value.toLowerCase();
    if (name === 'boundary') boundary = value;
  }
  return { type, charset, boundary };
}

/** Serialises a body according to its content type; JSON is the default. */
export function serialiseBody(payload: unknown, contentType = 'application/json'): string {
  const type = parseContentType(contentType).type;
  if (type === 'application/json' || type.endsWith('+json')) return stringifyJson(payload);
  if (type === 'application/x-www-form-urlencoded') {
    const record = isPlainObject(payload) ? payload : null;
    if (record === null) throw new Error('a form body must be an object');
    return encodeForm(record);
  }
  if (type === 'text/plain') {
    if (typeof payload !== 'string') throw new Error('a text body must be a string');
    return payload;
  }
  throw new Error(`cannot serialise ${type} here`);
}

export function deserialiseBody(text: string, contentType = 'application/json'): unknown {
  const type = parseContentType(contentType).type;
  if (type === 'application/json' || type.endsWith('+json')) {
    const parsed = parseJson(text);
    if (!parsed.ok) throw new Error(`the JSON body is invalid: ${parsed.error.message}`);
    return parsed.value;
  }
  if (type === 'application/x-www-form-urlencoded') return decodeForm(text);
  if (type === 'text/plain') return text;
  throw new Error(`cannot deserialise ${type} here`);
}

export const serializationFeature = defineWebFeature({
  id: 24,
  key: 'serialization',
  name: 'Serialization',
  area: 'core',
  api: ['encodeForm', 'decodeForm', 'parseContentType', 'serialiseBody', 'deserialiseBody'],
  boundary: 'pure',
  note: 'JSON and URL-encoded bodies; multipart is in the forms feature.',
  check(c) {
    eq(c, encodeForm({ name: 'Ada Lovelace', era: 1 }), 'name=Ada+Lovelace&era=1', 'a form encodes spaces as plus');
    eq(c, encodeForm({ tag: ['a', 'b'] }), 'tag=a&tag=b', 'arrays become repeated keys');
    eq(c, encodeForm({ realm: { name: 'Macedon', chapters: 4 } }), 'realm%5Bname%5D=Macedon&realm%5Bchapters%5D=4', 'nested objects use bracket notation');
    eq(c, encodeForm({ skip: null, undef: undefined, keep: true }), 'keep=true', 'null and undefined are omitted');
    eq(c, encodeForm({ q: 'a&b=c' }), 'q=a%26b%3Dc', 'separators are escaped');
    eq(c, encodeForm({}), '', 'an empty object is an empty body');
    throws(c, () => encodeForm({ ['__proto__']: { x: 1 } }), 'a prototype field is rejected');

    const decoded = decodeForm('name=Ada+Lovelace&era=1&tag=a&tag=b&realm%5Bname%5D=Macedon');
    eq(c, decoded.name, 'Ada Lovelace', 'plus decodes to a space');
    eq(c, getPath(decoded, 'tag'), ['a', 'b'], 'repeated keys decode to an array');
    eq(c, getPath(decoded, 'realm.name'), 'Macedon', 'a bracket path rebuilds an object');
    eq(c, decodeForm('q=a%26b'), { q: 'a&b' }, 'percent encoding decodes');
    eq(c, decodeForm('x=%E2%82%AC'), { x: '€' }, 'non-ASCII decodes');
    eq(c, decodeForm('flag'), { flag: '' }, 'a key without a value is an empty string');
    eq(c, decodeForm(''), {}, 'an empty body is an empty object');
    eq(c, decodeForm(encodeForm({ realm: { name: 'Rome' }, tags: ['x', 'y'] })), { realm: { name: 'Rome' }, tags: ['x', 'y'] }, 'encode and decode round-trip, including repeated keys');
    throws(c, () => decodeForm('a=%E0%A4'), 'invalid percent encoding is rejected');
    throws(c, () => decodeForm('__proto__[x]=1'), 'a prototype path is rejected');

    const type = parseContentType('Application/JSON; charset=UTF-8; boundary="abc"');
    eq(c, type.type, 'application/json', 'a content type is lower-cased');
    eq(c, type.charset, 'utf-8', 'the charset is read');
    eq(c, type.boundary, 'abc', 'a quoted boundary is unquoted');
    eq(c, parseContentType('text/plain').charset, null, 'a missing charset is null');
    throws(c, () => parseContentType('not-a-type'), 'an invalid content type is rejected');

    eq(c, serialiseBody({ a: 1 }), '{"a":1}', 'JSON is the default serialisation');
    eq(c, serialiseBody({ a: 1 }, 'application/vnd.api+json'), '{"a":1}', 'a +json type is JSON');
    eq(c, serialiseBody({ a: 'b c' }, 'application/x-www-form-urlencoded'), 'a=b+c', 'a form type encodes a form');
    eq(c, serialiseBody('hello', 'text/plain'), 'hello', 'text is passed through');
    eq(c, deserialiseBody('{"a":1}'), { a: 1 }, 'a JSON body decodes');
    eq(c, deserialiseBody('a=b', 'application/x-www-form-urlencoded'), { a: 'b' }, 'a form body decodes');
    eq(c, deserialiseBody('hello', 'text/plain; charset=utf-8'), 'hello', 'a text body decodes');
    eq(c, deserialiseBody(serialiseBody({ x: [1, 2] })), { x: [1, 2] }, 'a JSON body round-trips');
    throws(c, () => serialiseBody('x', 'image/png'), 'an unsupported type cannot be serialised');
    throws(c, () => deserialiseBody('{', 'application/json'), 'invalid JSON is rejected with its message');
    throws(c, () => serialiseBody('not an object', 'application/x-www-form-urlencoded'), 'a form body must be an object');
  },
});
