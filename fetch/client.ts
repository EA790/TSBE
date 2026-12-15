/**
 * Fetch: the client that ties a plan, a cache and a transport together.
 *
 * The transport is injected. That is what keeps this testable in Bun and honest
 * about the host boundary: the browser supplies `fetch`, a Worker supplies its
 * own, and a check supplies a function with a scripted answer. The client owns
 * the decisions that are easy to get wrong — conditional requests, `304`,
 * byte and type limits, and whether a response may be stored at all.
 */

import { conditionalHeaders, parseCacheControl, ttlFrom } from './cache';
import type { CachedResource, ResourceCache } from './cache';
import { sniffBytes, verifyMedia } from './media';
import type { MediaPlan, Sniffed } from './media';

export interface TransportRequest {
  url: string;
  method: 'GET' | 'HEAD';
  headers: Record<string, string>;
}

export interface TransportResponse {
  status: number;
  headers: Record<string, string>;
  body: Uint8Array;
}

export type Transport = (request: TransportRequest) => Promise<TransportResponse>;

export type FetchSource = 'network' | 'cache' | 'revalidated' | 'none';
export type FetchErrorKind = 'network' | 'http' | 'too-large' | 'wrong-type' | 'invalid' | null;

export interface FetchOutcome {
  ok: boolean;
  source: FetchSource;
  status: number | null;
  body: Uint8Array | null;
  headers: Record<string, string>;
  checksum: string | null;
  bytes: number;
  error: string | null;
  errorKind: FetchErrorKind;
  sniffed: Sniffed | null;
}

export interface FetchOptions {
  /** TTL used when the response has no max-age. Zero disables storage. */
  cacheTtlMs?: number;
  /** Offline behaviour: serve a stale copy instead of failing. */
  allowStale?: boolean;
}

/** FNV-1a over bytes, as eight hex characters: cheap cache identity, not crypto. */
export function checksum32(bytes: Uint8Array): string {
  let hash = 0x811c9dc5;
  for (const byte of bytes) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, '0');
}

const header = (headers: Readonly<Record<string, string>>, name: string): string | null => {
  const wanted = name.toLowerCase();
  for (const [key, value] of Object.entries(headers)) if (key.toLowerCase() === wanted) return value;
  return null;
};

const fromEntry = (source: FetchSource, entry: CachedResource, status: number): FetchOutcome => ({
  ok: true,
  source,
  status,
  body: entry.body,
  headers: { ...entry.headers },
  checksum: checksum32(entry.body),
  bytes: entry.body.byteLength,
  error: null,
  errorKind: null,
  sniffed: sniffBytes(entry.body),
});

const failure = (kind: Exclude<FetchErrorKind, null>, status: number | null, message: string, sniffed: Sniffed | null = null): FetchOutcome => ({
  ok: false,
  source: 'none',
  status,
  body: null,
  headers: {},
  checksum: null,
  bytes: 0,
  error: message,
  errorKind: kind,
  sniffed,
});

/**
 * One resource, from cache or network.
 *
 * A `304` without a cached copy is an error rather than an empty success: it
 * means the request was conditional for a resource this client does not have,
 * and returning nothing would hide that.
 */
export async function fetchMedia(transport: Transport, cache: ResourceCache, plan: MediaPlan, options: FetchOptions = {}): Promise<FetchOutcome> {
  if (!(plan.maxBytes > 0)) throw new RangeError('a fetch limit must be positive');
  const found = cache.lookup(plan.url, plan.accept);
  if (found.state === 'fresh' && found.entry !== null) return fromEntry('cache', found.entry, 200);
  if (found.state === 'stale' && options.allowStale === true && found.entry !== null) return fromEntry('cache', found.entry, 200);

  let response: TransportResponse;
  try {
    response = await transport({
      url: plan.url,
      method: 'GET',
      headers: { ...plan.headers, ...conditionalHeaders(found.entry) },
    });
  } catch (error) {
    return failure('network', null, `the request failed: ${error instanceof Error ? error.message.slice(0, 200) : 'unknown error'}`);
  }

  if (response.status === 304) {
    if (found.entry === null) return failure('invalid', 304, 'a 304 arrived without a cached copy');
    const ttl = ttlFrom(response.headers, options.cacheTtlMs ?? 0);
    if (ttl === null) {
      cache.remove(plan.url, plan.accept);
      return fromEntry('revalidated', found.entry, 304);
    }
    const refreshed = cache.refresh(plan.url, plan.accept, response.headers, ttl) ?? found.entry;
    return fromEntry('revalidated', refreshed, 304);
  }

  if (response.status < 200 || response.status >= 300) {
    return failure('http', response.status, `HTTP ${response.status}`);
  }

  const declaredLength = header(response.headers, 'content-length');
  if (declaredLength !== null && /^\d+$/.test(declaredLength)) {
    const length = Number(declaredLength);
    if (length > plan.maxBytes) {
      return failure('too-large', response.status, `the response declares ${length} bytes, above the ${plan.maxBytes} limit`);
    }
  }
  if (response.body.byteLength > plan.maxBytes) {
    return failure('too-large', response.status, `the response is ${response.body.byteLength} bytes, above the ${plan.maxBytes} limit`);
  }

  const sniffed = sniffBytes(response.body);
  const verdict = verifyMedia(plan.kind, sniffed, header(response.headers, 'content-type'), response.body.byteLength);
  if (!verdict.ok) return failure('wrong-type', response.status, verdict.problems.join('; '), sniffed);

  const ttl = ttlFrom(response.headers, options.cacheTtlMs ?? 0);
  if (ttl !== null && ttl > 0) {
    cache.store(plan.url, plan.accept, { body: response.body, headers: response.headers, ttlMs: ttl });
  }

  return {
    ok: true,
    source: 'network',
    status: response.status,
    body: response.body,
    headers: { ...response.headers },
    checksum: checksum32(response.body),
    bytes: response.body.byteLength,
    error: null,
    errorKind: null,
    sniffed,
  };
}

/* ---------------------------------------------------------------- browser */

/**
 * The minimal shape of a `fetch` response. Declared locally so this package
 * needs no DOM types; the real `fetch` is structurally compatible.
 */
export interface FetchLikeResponse {
  status: number;
  headers: { forEach(callback: (value: string, name: string) => void): void };
  arrayBuffer(): Promise<ArrayBuffer>;
}

export type FetchLike = (url: string, init: { method: string; headers: Record<string, string> }) => Promise<FetchLikeResponse>;

/**
 * Adapts a `fetch` implementation. `credentials: 'omit'` is deliberate: a
 * story asset from a third party must not carry the app's cookies.
 */
export function browserTransport(fetchImpl: FetchLike): Transport {
  return async (request) => {
    const response = await fetchImpl(request.url, { method: request.method, headers: request.headers });
    const headers: Record<string, string> = {};
    response.headers.forEach((value, name) => {
      headers[name.toLowerCase()] = value;
    });
    const buffer = await response.arrayBuffer();
    return { status: response.status, headers, body: new Uint8Array(buffer) };
  };
}

/** A transport that always refuses, for a host with no network. */
export const offlineTransport: Transport = async () => {
  throw new Error('this host has no network transport');
};

export { parseCacheControl };
