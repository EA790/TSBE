/**
 * Web core: security and throttling.
 *
 * CORS is a decision plus headers, CSP is a policy serialiser, and rate limits
 * are token buckets and sliding windows. All three are pure functions of input,
 * which is what lets them be checked without a server or a clock.
 */

import { defineWebFeature, eq, near, throws, truth } from './feature';

/* --------------------------------------------------------- 21 Security */

export interface CorsOptions {
  /** Exact origins, or `*` for any. */
  origins: readonly string[] | '*';
  methods?: readonly string[];
  headers?: readonly string[];
  expose?: readonly string[];
  credentials?: boolean;
  maxAgeSeconds?: number;
}

const ORIGIN = /^https?:\/\/[a-z0-9.-]+(:\d{1,5})?$/i;

export function validateCors(options: CorsOptions): CorsOptions {
  if (options.origins !== '*') {
    if (options.origins.length === 0) throw new Error('a CORS policy needs at least one origin');
    for (const origin of options.origins) {
      if (!ORIGIN.test(origin)) throw new Error(`not an origin: ${origin}`);
    }
  }
  if (options.origins === '*' && options.credentials === true) throw new Error('a wildcard origin cannot allow credentials');
  if (options.maxAgeSeconds !== undefined && !(options.maxAgeSeconds >= 0)) throw new RangeError('a preflight max age cannot be negative');
  return options;
}

/**
 * CORS headers for one request. A disallowed origin gets no `Allow-Origin` at
 * all: returning the request's origin anyway is the mistake that turns a
 * same-origin policy into decoration.
 */
export function corsHeaders(origin: string | null, options: CorsOptions): Record<string, string> {
  const policy = validateCors(options);
  if (origin === null) return {};
  const allowed = policy.origins === '*' || policy.origins.includes(origin);
  if (!allowed) return {};
  const headers: Record<string, string> = {};
  if (policy.origins === '*') headers['Access-Control-Allow-Origin'] = '*';
  else {
    headers['Access-Control-Allow-Origin'] = origin;
    headers.Vary = 'Origin';
  }
  if (policy.credentials === true) headers['Access-Control-Allow-Credentials'] = 'true';
  if (policy.expose !== undefined && policy.expose.length > 0) headers['Access-Control-Expose-Headers'] = policy.expose.join(', ');
  return headers;
}

/** Preflight response headers, or a throw when the request asks for too much. */
export function preflightHeaders(
  origin: string,
  request: { method: string; headers?: readonly string[] },
  options: CorsOptions,
): Record<string, string> {
  const policy = validateCors(options);
  const base = corsHeaders(origin, policy);
  if (base['Access-Control-Allow-Origin'] === undefined) throw new Error(`origin ${origin} is not allowed`);
  const methods = (policy.methods ?? ['GET', 'POST']).map((method) => method.toUpperCase());
  const method = request.method.toUpperCase();
  if (!methods.includes(method)) throw new Error(`method ${method} is not allowed`);
  const allowedHeaders = (policy.headers ?? []).map((header) => header.toLowerCase());
  const asked = (request.headers ?? []).map((header) => header.toLowerCase());
  const denied = asked.filter((header) => !allowedHeaders.includes(header) && header !== 'accept' && header !== 'content-type');
  if (denied.length > 0) throw new Error(`headers not allowed: ${denied.join(', ')}`);
  return {
    ...base,
    'Access-Control-Allow-Methods': methods.join(', '),
    'Access-Control-Allow-Headers': allowedHeaders.join(', '),
    ...(policy.maxAgeSeconds === undefined ? {} : { 'Access-Control-Max-Age': String(policy.maxAgeSeconds) }),
  };
}

export type CspDirective =
  | 'default-src'
  | 'script-src'
  | 'style-src'
  | 'img-src'
  | 'font-src'
  | 'connect-src'
  | 'media-src'
  | 'object-src'
  | 'base-uri'
  | 'form-action'
  | 'frame-ancestors'
  | 'upgrade-insecure-requests'
  | 'report-uri';

export type CspPolicy = Partial<Record<CspDirective, readonly string[]>>;

const DIRECTIVE = /^[a-z][a-z-]*$/;
const SOURCE = /^(?:'[a-z-]+'|https?:\/\/[^\s;]+|\*|data:|blob:|self)$|^'nonce-[A-Za-z0-9+/=]+'$/;

/**
 * Serialises a CSP. The rules that matter are enforced rather than documented:
 * `'none'` must be alone, a source cannot contain `;` or whitespace, and using
 * a nonce alongside `'unsafe-inline'` is flagged because browsers ignore the
 * inline permission when a nonce is present, so half the policy silently does
 * nothing.
 */
export function buildCsp(policy: CspPolicy, options: { reportOnly?: boolean; reportTo?: string } = {}): string {
  const names = Object.keys(policy) as CspDirective[];
  if (names.length === 0) throw new Error('a CSP needs at least one directive');
  if (policy['default-src'] === undefined) throw new Error('a CSP needs default-src as its fallback');
  const parts: string[] = [];
  for (const name of names) {
    if (!DIRECTIVE.test(name)) throw new Error(`not a CSP directive: ${name}`);
    const sources = policy[name];
    if (sources === undefined) continue;
    if (sources.length === 0) throw new Error(`directive ${name} needs at least one source`);
    if (sources.includes("'none'") && sources.length > 1) throw new Error("'none' must be the only source in a directive");
    for (const source of sources) {
      if (/[;\s]/.test(source)) throw new Error(`source ${source} would break the policy`);
      if (!SOURCE.test(source) && !/^https?:\/\/[^\s;]+$/.test(source)) throw new Error(`not a CSP source: ${source}`);
    }
    if (name === 'script-src' && sources.some((source) => source.startsWith("'nonce-")) && sources.includes("'unsafe-inline'")) {
      throw new Error('a nonce and unsafe-inline cannot both apply to scripts');
    }
    parts.push(`${name} ${sources.join(' ')}`);
  }
  if (options.reportTo !== undefined) {
    if (/[;\s]/.test(options.reportTo)) throw new Error('a report URI cannot contain a space or semicolon');
    parts.push(`report-uri ${options.reportTo}`);
  }
  if (options.reportOnly === true && policy['report-uri'] === undefined && options.reportTo === undefined) throw new Error('a report-only policy needs somewhere to report');
  return parts.join('; ');
}

export const cspHeaderName = (reportOnly = false): string => (reportOnly ? 'Content-Security-Policy-Report-Only' : 'Content-Security-Policy');

export function parseCsp(header: string): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const part of header.split(';')) {
    const text = part.trim();
    if (text === '') continue;
    const [name, ...sources] = text.split(/\s+/);
    if (name === undefined || !DIRECTIVE.test(name)) throw new Error(`not a CSP directive: ${name ?? ''}`);
    out[name] = sources;
  }
  return out;
}

/** Source lists merge as a union, which is the only safe way to combine policies. */
export function mergeCsp(base: CspPolicy, extra: CspPolicy): CspPolicy {
  const out: CspPolicy = { ...base };
  for (const [name, sources] of Object.entries(extra) as [CspDirective, readonly string[]][]) {
    const existing = out[name] ?? [];
    out[name] = [...new Set([...existing, ...sources])];
  }
  return out;
}

/** Baseline response headers that do not depend on the page's policy. */
export function securityHeaders(options: { https?: boolean; preload?: boolean } = {}): Record<string, string> {
  const headers: Record<string, string> = {
    'X-Content-Type-Options': 'nosniff',
    'Referrer-Policy': 'strict-origin-when-cross-origin',
    'X-Frame-Options': 'DENY',
    'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
  };
  if (options.https === true) {
    headers['Strict-Transport-Security'] = `max-age=${options.preload === true ? 63_072_000 : 31_536_000}${options.preload === true ? '; includeSubDomains; preload' : ''}`;
  }
  return headers;
}

export const securityFeature = defineWebFeature({
  id: 21,
  key: 'web-security',
  name: 'Security: CORS and CSP',
  area: 'core',
  api: ['corsHeaders', 'preflightHeaders', 'buildCsp', 'parseCsp', 'mergeCsp', 'securityHeaders', 'cspHeaderName'],
  boundary: 'pure',
  note: 'Header policy only; the host attaches the headers and the browser enforces them.',
  check(c) {
    const policy: CorsOptions = { origins: ['https://app.test'], methods: ['GET', 'POST'], headers: ['X-Trace'], credentials: true };
    const allowed = corsHeaders('https://app.test', policy);
    eq(c, allowed['Access-Control-Allow-Origin'], 'https://app.test', 'an allowed origin is echoed');
    eq(c, allowed.Vary, 'Origin', 'and the response varies by origin');
    eq(c, allowed['Access-Control-Allow-Credentials'], 'true', 'credentials are allowed when configured');
    eq(c, corsHeaders('https://evil.test', policy)['Access-Control-Allow-Origin'], undefined, 'a foreign origin gets no allow header');
    eq(c, corsHeaders(null, policy), {}, 'a request without an origin gets no CORS headers');
    eq(c, corsHeaders('https://app.test', { origins: '*' })['Access-Control-Allow-Origin'], '*', 'a wildcard allows any origin');
    eq(c, corsHeaders('https://app.test', { origins: '*' }).Vary, undefined, 'a wildcard does not vary by origin');
    throws(c, () => corsHeaders('https://app.test', { origins: '*', credentials: true }), 'a wildcard with credentials is rejected');
    throws(c, () => corsHeaders('https://app.test', { origins: ['not an origin'] }), 'an invalid allowed origin is rejected');

    const preflight = preflightHeaders('https://app.test', { method: 'POST', headers: ['x-trace', 'content-type'] }, policy);
    eq(c, preflight['Access-Control-Allow-Methods'], 'GET, POST', 'the allowed methods are listed');
    eq(c, preflight['Access-Control-Allow-Headers'], 'x-trace', 'the allowed headers are lower-cased');
    throws(c, () => preflightHeaders('https://evil.test', { method: 'GET' }, policy), 'a foreign preflight is refused');
    throws(c, () => preflightHeaders('https://app.test', { method: 'DELETE' }, policy), 'a disallowed method is refused');
    throws(c, () => preflightHeaders('https://app.test', { method: 'GET', headers: ['x-evil'] }, policy), 'a disallowed header is refused');

    const csp = buildCsp({
      'default-src': ["'self'"],
      'script-src': ["'self'", "'nonce-abc123'"],
      'style-src': ["'self'", "'unsafe-inline'"],
      'img-src': ['https://cdn.test'],
      'object-src': ["'none'"],
      'frame-ancestors': ["'none'"],
    });
    truth(c, csp.startsWith('default-src'), 'the policy starts with the fallback');
    truth(c, csp.includes("script-src 'self' 'nonce-abc123'"), 'a nonce is emitted');
    truth(c, csp.includes("object-src 'none'"), 'none is a valid single source');
    eq(c, cspHeaderName(), 'Content-Security-Policy', 'the enforcing header name');
    eq(c, cspHeaderName(true), 'Content-Security-Policy-Report-Only', 'and the reporting one');
    eq(c, parseCsp(csp)['script-src'], ["'self'", "'nonce-abc123'"], 'a policy round-trips through the parser');
    eq(c, parseCsp("default-src 'self'; img-src *")['img-src'], ['*'], 'parsing handles a wildcard');

    const merged = mergeCsp({ 'default-src': ["'self'"], 'img-src': ['https://a.test'] }, { 'img-src': ['https://b.test', 'https://a.test'] });
    eq(c, merged['img-src'], ['https://a.test', 'https://b.test'], 'merging unions sources without duplicates');
    eq(c, merged['default-src'], ["'self'"], 'and keeps directives only one side defines');

    throws(c, () => buildCsp({ 'img-src': ["'self'"] }), 'a policy without default-src is rejected');
    throws(c, () => buildCsp({ 'default-src': [] }), 'an empty directive is rejected');
    throws(c, () => buildCsp({ 'default-src': ["'self'"], 'object-src': ["'none'", 'https://x.test'] }), 'none cannot be combined with a source');
    throws(c, () => buildCsp({ 'default-src': ["'self'"], 'script-src': ["'self'", "'unsafe-inline'", "'nonce-abc'"] }), 'a nonce with unsafe-inline is rejected');
    throws(c, () => buildCsp({ 'default-src': ['https://x.test; script-src *'] }), 'a source cannot break out of the policy');
    throws(c, () => buildCsp({ 'default-src': ["'self'"], 'script-src': ['not a source'] }), 'an unsupported source is rejected');
    throws(c, () => buildCsp({ 'default-src': ["'self'"] }, { reportOnly: true }), 'a report-only policy needs a report URI');
    truth(c, buildCsp({ 'default-src': ["'self'"] }, { reportOnly: true, reportTo: '/csp' }).endsWith('report-uri /csp'), 'a report URI is appended');
    throws(c, () => parseCsp('Bad-Directive x; default-src'), 'an invalid directive name is rejected in parsing');

    const headers = securityHeaders({ https: true });
    eq(c, headers['X-Content-Type-Options'], 'nosniff', 'MIME sniffing is disabled');
    eq(c, headers['X-Frame-Options'], 'DENY', 'framing is denied');
    truth(c, (headers['Strict-Transport-Security'] ?? '').includes('max-age=31536000'), 'HSTS is set over https');
    eq(c, securityHeaders()['Strict-Transport-Security'], undefined, 'and not over http');
    truth(c, (securityHeaders({ https: true, preload: true })['Strict-Transport-Security'] ?? '').includes('preload'), 'preload is opt-in');
    truth(c, (headers['Permissions-Policy'] ?? '').includes('camera=()'), 'powerful features are disabled by default');
  },
});

/* ------------------------------------------------------ 25 Rate limiting */

export interface BucketOptions {
  /** Maximum burst. */
  capacity: number;
  /** Sustained rate, tokens per second. */
  refillPerSecond: number;
}

export interface Bucket {
  capacity: number;
  refillPerSecond: number;
  tokens: number;
  updatedAt: number;
}

export function createBucket(options: BucketOptions, now = 0): Bucket {
  if (!(options.capacity > 0)) throw new RangeError('a bucket capacity must be positive');
  if (!(options.refillPerSecond > 0)) throw new RangeError('a refill rate must be positive');
  if (!(now >= 0)) throw new RangeError('a bucket time cannot be negative');
  return { capacity: options.capacity, refillPerSecond: options.refillPerSecond, tokens: options.capacity, updatedAt: now };
}

export interface BucketResult {
  allowed: boolean;
  bucket: Bucket;
  remaining: number;
  retryAfterMs: number;
}

/**
 * Takes `cost` tokens, refilling for the elapsed time first. The bucket is
 * capped, so an idle client does not bank more than one burst, and a refused
 * take leaves the balance untouched rather than going negative.
 */
export function consume(bucket: Bucket, cost = 1, now = bucket.updatedAt): BucketResult {
  if (!(cost > 0)) throw new RangeError('a token cost must be positive');
  if (!(now >= bucket.updatedAt)) throw new RangeError('a bucket cannot move backwards');
  const refilled = Math.min(bucket.capacity, bucket.tokens + (now - bucket.updatedAt) / 1000 * bucket.refillPerSecond);
  if (refilled >= cost) {
    const tokens = refilled - cost;
    return { allowed: true, bucket: { ...bucket, tokens, updatedAt: now }, remaining: tokens, retryAfterMs: 0 };
  }
  const missing = cost - refilled;
  return {
    allowed: false,
    bucket: { ...bucket, tokens: refilled, updatedAt: now },
    remaining: refilled,
    retryAfterMs: Math.ceil((missing / bucket.refillPerSecond) * 1000),
  };
}

export interface WindowResult {
  allowed: boolean;
  events: number[];
  remaining: number;
  retryAfterMs: number;
}

/** A sliding window over request timestamps, for a strict "N per window" rule. */
export function slidingWindow(events: readonly number[], now: number, windowMs: number, limit: number): WindowResult {
  if (!(windowMs > 0)) throw new RangeError('a window must be positive');
  if (!Number.isInteger(limit) || limit < 1) throw new RangeError('a window limit is a positive whole number');
  const live = events.filter((at) => at <= now && now - at < windowMs).sort((a, b) => a - b);
  if (live.length < limit) return { allowed: true, events: [...live, now], remaining: limit - live.length - 1, retryAfterMs: 0 };
  const oldest = live[0] as number;
  return { allowed: false, events: live, remaining: 0, retryAfterMs: Math.max(0, windowMs - (now - oldest)) };
}

export interface RateLimitHeaders {
  limit: number;
  remaining: number;
  resetMs: number;
}

export function rateLimitHeaders(headers: RateLimitHeaders): Record<string, string> {
  if (!Number.isInteger(headers.limit) || headers.limit < 1) throw new RangeError('a limit header needs a positive limit');
  if (headers.remaining < 0 || headers.remaining > headers.limit) throw new RangeError('remaining must be within the limit');
  if (!(headers.resetMs >= 0)) throw new RangeError('a reset cannot be negative');
  return {
    'RateLimit-Limit': String(headers.limit),
    'RateLimit-Remaining': String(headers.remaining),
    'RateLimit-Reset': String(Math.ceil(headers.resetMs / 1000)),
  };
}

export const rateLimitFeature = defineWebFeature({
  id: 25,
  key: 'rate-limiting',
  name: 'Rate limiting',
  area: 'core',
  api: ['createBucket', 'consume', 'slidingWindow', 'rateLimitHeaders'],
  boundary: 'pure',
  note: 'In-process token bucket and window; a multi-instance limit belongs in shared storage.',
  check(c) {
    let bucket = createBucket({ capacity: 3, refillPerSecond: 1 }, 0);
    eq(c, bucket.tokens, 3, 'a bucket starts full');
    for (let i = 0; i < 3; i++) {
      const result = consume(bucket, 1, 0);
      eq(c, result.allowed, true, `request ${i + 1} is allowed`);
      bucket = result.bucket;
    }
    const refused = consume(bucket, 1, 0);
    eq(c, refused.allowed, false, 'the burst is limited');
    eq(c, refused.remaining, 0, 'with nothing left');
    eq(c, refused.retryAfterMs, 1000, 'and a retry after the refill time');
    eq(c, refused.bucket.tokens, 0, 'a refused take does not go negative');
    bucket = refused.bucket;

    const refilled = consume(bucket, 1, 500);
    eq(c, refilled.allowed, false, 'half a second is not enough for a full token');
    near(c, refilled.bucket.tokens, 0.5, 'but the balance refills fractionally', 1e-9);
    const later = consume(refilled.bucket, 1, 1000);
    eq(c, later.allowed, true, 'a full second refills one token');
    near(c, later.bucket.tokens, 0, 'with nothing left over', 1e-9);

    const idle = consume(createBucket({ capacity: 2, refillPerSecond: 1 }, 0), 1, 100_000);
    near(c, idle.bucket.tokens, 1, 'a long idle only banks the capacity', 1e-9);
    eq(c, consume(createBucket({ capacity: 2, refillPerSecond: 1 }, 0), 3, 0).allowed, false, 'a cost above capacity can never pass');
    throws(c, () => consume(bucket, 0, 0), 'a zero cost is rejected');
    throws(c, () => consume(bucket, 1, -1), 'a negative time is rejected');
    throws(c, () => createBucket({ capacity: 0, refillPerSecond: 1 }), 'a zero capacity is rejected');
    throws(c, () => createBucket({ capacity: 1, refillPerSecond: 0 }), 'a zero refill rate is rejected');

    const first = slidingWindow([], 1000, 60_000, 2);
    eq(c, first.allowed, true, 'the first window request passes');
    eq(c, first.remaining, 1, 'with one left');
    const second = slidingWindow(first.events, 2000, 60_000, 2);
    eq(c, second.allowed, true, 'the second passes');
    const third = slidingWindow(second.events, 3000, 60_000, 2);
    eq(c, third.allowed, false, 'the third is refused');
    eq(c, third.retryAfterMs, 58_000, 'until the oldest request leaves the window');
    eq(c, slidingWindow(second.events, 61_000, 60_000, 2).allowed, true, 'and then it passes again');
    eq(c, slidingWindow([1, 2, 3], 10, 60_000, 5).events.length, 4, 'a passing event is recorded');
    eq(c, slidingWindow([1, 2, 3], 10, 60_000, 5).events[3], 10, 'with the current time at the end');
    throws(c, () => slidingWindow([], 0, 0, 1), 'a zero window is rejected');
    throws(c, () => slidingWindow([], 0, 1000, 0), 'a zero limit is rejected');

    const headers = rateLimitHeaders({ limit: 10, remaining: 4, resetMs: 2500 });
    eq(c, headers['RateLimit-Limit'], '10', 'the limit is exposed');
    eq(c, headers['RateLimit-Remaining'], '4', 'as is the remainder');
    eq(c, headers['RateLimit-Reset'], '3', 'and the reset in rounded-up seconds');
    throws(c, () => rateLimitHeaders({ limit: 10, remaining: 11, resetMs: 0 }), 'a remainder above the limit is rejected');
  },
});
