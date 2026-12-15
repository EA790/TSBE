/**
 * Fetch: the resource cache.
 *
 * Media is large and rarely changes, so the cache is the default path and the
 * network is the exception. It is a bounded LRU with a freshness window:
 *
 * - `fresh`    — serve without asking anyone;
 * - `stale`    — revalidate with `If-None-Match`, or serve stale if allowed;
 * - `expired`  — fetch again and drop the copy.
 *
 * `max-age`, `no-store`, `no-cache` and `immutable` are honoured from the
 * response. Nothing here depends on a clock; `now` is injected, so a check can
 * cross a TTL boundary without sleeping.
 */

export type Freshness = 'fresh' | 'stale' | 'expired';

export interface CachedResource {
  url: string;
  accept: string;
  body: Uint8Array;
  headers: Record<string, string>;
  storedAt: number;
  expiresAt: number;
  lastUsed: number;
  etag: string | null;
  lastModified: string | null;
  hits: number;
}

export interface CacheOptions {
  /** Total body bytes kept. */
  maxBytes?: number;
  maxEntries?: number;
  /** Used when a response has no `max-age`. Zero means “do not store”. */
  defaultTtlMs?: number;
  /** How long a stale copy may still be revalidated. */
  staleWindowMs?: number;
  now?: () => number;
}

export interface CacheLookup {
  state: 'miss' | Freshness;
  entry: CachedResource | null;
}

export interface CacheStoreInput {
  body: Uint8Array;
  headers: Record<string, string>;
  ttlMs?: number;
}

export interface CacheStats {
  entries: number;
  bytes: number;
  hits: number;
  misses: number;
  stale: number;
  stores: number;
  evictions: number;
}

export interface ResourceCache {
  lookup(url: string, accept: string): CacheLookup;
  store(url: string, accept: string, input: CacheStoreInput): CachedResource;
  /** Updates a 304: new expiry and validators, same body. */
  refresh(url: string, accept: string, headers: Record<string, string>, ttlMs: number): CachedResource | null;
  remove(url: string, accept: string): boolean;
  clear(): void;
  stats(): CacheStats;
}

const header = (headers: Readonly<Record<string, string>>, name: string): string | null => {
  const wanted = name.toLowerCase();
  for (const [key, value] of Object.entries(headers)) if (key.toLowerCase() === wanted) return value;
  return null;
};

export const cacheKey = (url: string, accept: string): string => `${accept}\n${url}`;

export interface CacheControl {
  /** Null when the header gave no max-age. */
  ttlMs: number | null;
  noStore: boolean;
  noCache: boolean;
  immutable: boolean;
  /** Seconds from the header, for a caller that wants to log it. */
  maxAgeSeconds: number | null;
}

export function parseCacheControl(headers: Readonly<Record<string, string>>): CacheControl {
  const value = (header(headers, 'cache-control') ?? '').toLowerCase();
  const maxAge = /(?:^|,)\s*max-age\s*=\s*(\d+)/.exec(value);
  const maxAgeSeconds = maxAge === null ? null : Number(maxAge[1]);
  const ttlMs = maxAgeSeconds === null ? null : Math.min(maxAgeSeconds, 365 * 24 * 3600) * 1000;
  return {
    ttlMs,
    noStore: /(?:^|,)\s*no-store\s*(?:,|$)/.test(value),
    noCache: /(?:^|,)\s*no-cache\s*(?:,|$)/.test(value),
    immutable: /(?:^|,)\s*immutable\s*(?:,|$)/.test(value),
    maxAgeSeconds,
  };
}

export function createResourceCache(options: CacheOptions = {}): ResourceCache {
  const maxBytes = options.maxBytes ?? 64 * 1024 * 1024;
  const maxEntries = options.maxEntries ?? 200;
  const defaultTtlMs = options.defaultTtlMs ?? 0;
  const staleWindowMs = options.staleWindowMs ?? 5 * 60 * 1000;
  const now = options.now ?? (() => 0);
  if (!(maxBytes > 0)) throw new RangeError('a cache byte budget must be positive');
  if (!Number.isInteger(maxEntries) || maxEntries < 1) throw new RangeError('a cache entry budget must be a positive whole number');
  if (!(defaultTtlMs >= 0) || !(staleWindowMs >= 0)) throw new RangeError('cache durations cannot be negative');

  const entries = new Map<string, CachedResource>();
  const tally = { hits: 0, misses: 0, stale: 0, stores: 0, evictions: 0 };

  const totalBytes = (): number => {
    let total = 0;
    for (const entry of entries.values()) total += entry.body.byteLength;
    return total;
  };

  const severity = (entry: CachedResource, at: number): Freshness => {
    if (at <= entry.expiresAt) return 'fresh';
    if (at <= entry.expiresAt + staleWindowMs) return 'stale';
    return 'expired';
  };

  const evict = (): void => {
    while (entries.size > maxEntries || totalBytes() > maxBytes) {
      let oldest: CachedResource | null = null;
      for (const entry of entries.values()) if (oldest === null || entry.lastUsed < oldest.lastUsed) oldest = entry;
      if (oldest === null) return;
      entries.delete(cacheKey(oldest.url, oldest.accept));
      tally.evictions += 1;
    }
  };

  return {
    lookup(url, accept) {
      const entry = entries.get(cacheKey(url, accept));
      if (entry === undefined) {
        tally.misses += 1;
        return { state: 'miss', entry: null };
      }
      const at = now();
      entry.lastUsed = at;
      entry.hits += 1;
      tally.hits += 1;
      const state = severity(entry, at);
      if (state === 'stale') tally.stale += 1;
      return { state, entry };
    },
    store(url, accept, input) {
      if (input.body.byteLength > maxBytes) throw new RangeError('a resource is larger than the whole cache budget');
      const at = now();
      const ttl = input.ttlMs ?? defaultTtlMs;
      if (!(ttl >= 0)) throw new RangeError('a cache TTL cannot be negative');
      const existing = entries.get(cacheKey(url, accept));
      if (existing !== undefined) entries.delete(cacheKey(url, accept));
      const entry: CachedResource = {
        url,
        accept,
        body: input.body,
        headers: { ...input.headers },
        storedAt: at,
        expiresAt: at + ttl,
        lastUsed: at,
        etag: header(input.headers, 'etag'),
        lastModified: header(input.headers, 'last-modified'),
        hits: 0,
      };
      entries.set(cacheKey(url, accept), entry);
      tally.stores += 1;
      evict();
      return entry;
    },
    refresh(url, accept, headers, ttlMs) {
      const entry = entries.get(cacheKey(url, accept));
      if (entry === undefined) return null;
      const at = now();
      entry.headers = { ...entry.headers, ...headers };
      entry.storedAt = at;
      entry.expiresAt = at + Math.max(0, ttlMs);
      entry.lastUsed = at;
      entry.etag = header(entry.headers, 'etag');
      entry.lastModified = header(entry.headers, 'last-modified');
      return entry;
    },
    remove(url, accept) {
      return entries.delete(cacheKey(url, accept));
    },
    clear() {
      entries.clear();
    },
    stats() {
      return { entries: entries.size, bytes: totalBytes(), ...tally };
    },
  };
}

/** Conditional headers for a revalidation request. */
export function conditionalHeaders(entry: CachedResource | null): Record<string, string> {
  if (entry === null) return {};
  const headers: Record<string, string> = {};
  if (entry.etag !== null) headers['If-None-Match'] = entry.etag;
  if (entry.lastModified !== null) headers['If-Modified-Since'] = entry.lastModified;
  return headers;
}

/** A TTL for storing a response, or null when it must not be stored. */
export function ttlFrom(headers: Readonly<Record<string, string>>, fallbackMs: number): number | null {
  const control = parseCacheControl(headers);
  if (control.noStore) return null;
  if (control.noCache) return 0;
  return control.ttlMs ?? fallbackMs;
}
