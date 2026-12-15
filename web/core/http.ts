/**
 * Web core: the network family — HTTP requests, socket reconnection, a REST
 * builder and a GraphQL client.
 *
 * `types: []` means no `fetch` and no `WebSocket` exist here, and that is the
 * point: what is testable is the policy around the call, not the call. So these
 * modules build and validate requests, decide whether a failure may be retried,
 * and reduce a socket's events. The host performs the I/O.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import type { HeaderEntry } from './_shared';
import { headerValue, hash64, mergeHeaders, normaliseHeaders } from './_shared';
import type { BackoffPolicy } from './retry';
import { backoffDelay, DEFAULT_BACKOFF } from './retry';
import { buildQuery, joinUrl } from './url';

/* --------------------------------------------------------- 11 HTTP client */

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE' | 'HEAD' | 'OPTIONS';

/** Methods that may be repeated without changing the outcome beyond the first. */
const IDEMPOTENT: readonly HttpMethod[] = ['GET', 'HEAD', 'PUT', 'DELETE', 'OPTIONS'];

export interface HttpRequest {
  method: HttpMethod;
  url: string;
  headers: HeaderEntry[];
  body: string | null;
  timeoutMs: number;
  /** A caller-chosen key that makes a POST safe to retry. */
  idempotencyKey?: string;
  /** Attempts after the first. */
  retries: number;
}

export interface HttpOptions {
  headers?: Record<string, string>;
  body?: string;
  timeoutMs?: number;
  retries?: number;
  idempotencyKey?: string;
}

const ABSOLUTE_HTTP = /^https?:\/\/[^\s/]+(\/[^\s]*)?$/i;
export const DEFAULT_TIMEOUT_MS = 15_000;
export const MAX_RETRIES = 5;

/**
 * A request the host can hand to `fetch`. A body on GET or HEAD is rejected
 * rather than silently dropped: the platform either ignores it or throws, and
 * both are worse than a build-time error.
 */
const METHODS: readonly HttpMethod[] = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];

export function httpRequest(method: string, url: string, options: HttpOptions = {}): HttpRequest {
  if (!ABSOLUTE_HTTP.test(url)) throw new Error(`not an absolute http(s) URL: ${url}`);
  const upper = method.toUpperCase() as HttpMethod;
  if (!METHODS.includes(upper)) throw new Error(`not an HTTP method: ${method}`);
  const body = options.body ?? null;
  if (body !== null && (upper === 'GET' || upper === 'HEAD')) throw new Error(`${upper} cannot carry a request body`);
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  if (!(timeoutMs > 0)) throw new RangeError('a request timeout must be positive');
  const retries = options.retries ?? 0;
  if (!Number.isInteger(retries) || retries < 0 || retries > MAX_RETRIES) throw new RangeError(`retries must be a whole number between 0 and ${MAX_RETRIES}`);
  if (options.idempotencyKey !== undefined && options.idempotencyKey.trim() === '') throw new Error('an idempotency key cannot be blank');

  return {
    method: upper,
    url,
    headers: normaliseHeaders(options.headers),
    body,
    timeoutMs,
    retries,
    ...(options.idempotencyKey === undefined ? {} : { idempotencyKey: options.idempotencyKey }),
  };
}

export const isIdempotent = (request: HttpRequest): boolean =>
  IDEMPOTENT.includes(request.method) || request.idempotencyKey !== undefined;

export type HttpOutcome = { kind: 'status'; status: number } | { kind: 'network' } | { kind: 'timeout' };

export type StatusClass = 'informational' | 'success' | 'redirect' | 'client' | 'server';

export function classifyStatus(status: number): StatusClass {
  if (!Number.isInteger(status) || status < 100 || status > 599) throw new RangeError(`not an HTTP status: ${status}`);
  if (status < 200) return 'informational';
  if (status < 300) return 'success';
  if (status < 400) return 'redirect';
  if (status < 500) return 'client';
  return 'server';
}

/** Statuses that describe a transient condition rather than a bad request. */
const TRANSIENT = new Set([408, 425, 429, 500, 502, 503, 504]);

/**
 * Whether the host may send the request again. A non-idempotent POST is never
 * retried without an idempotency key, even on a 503 — the server may have
 * applied it before the connection dropped.
 */
export function retryable(request: HttpRequest, outcome: HttpOutcome): boolean {
  if (!isIdempotent(request)) return false;
  if (outcome.kind === 'network' || outcome.kind === 'timeout') return true;
  return TRANSIENT.has(outcome.status);
}

/** `Retry-After` is either delta-seconds or an HTTP date; both are accepted. */
export function retryAfterMs(headers: readonly HeaderEntry[], now: number): number | null {
  const value = headerValue(headers, 'retry-after');
  if (value === undefined) return null;
  const seconds = Number(value.trim());
  if (Number.isFinite(seconds)) return Math.max(0, Math.round(seconds * 1000));
  const date = Date.parse(value);
  if (Number.isNaN(date)) return null;
  return Math.max(0, date - now);
}

/** Stable identity for a request, used to deduplicate in-flight work. */
export const requestFingerprint = (request: HttpRequest): string =>
  hash64(`${request.method}\u0000${request.url}\u0000${request.body ?? ''}`);

export const httpClientFeature = defineWebFeature({
  id: 11,
  key: 'http-client',
  name: 'HTTP client',
  area: 'core',
  api: ['httpRequest', 'isIdempotent', 'retryable', 'classifyStatus', 'retryAfterMs', 'requestFingerprint'],
  boundary: 'host-api',
  note: 'Request building and retry policy are real; the host performs fetch and owns the connection.',
  check(c) {
    const get = httpRequest('GET', 'https://api.test/realms/1', { headers: { Accept: 'application/json' }, timeoutMs: 5000 });
    eq(c, get.method, 'GET', 'the method is normalised');
    eq(c, get.timeoutMs, 5000, 'the timeout is kept');
    eq(c, headerValue(get.headers, 'accept'), 'application/json', 'headers are stored case-insensitively');
    eq(c, get.body, null, 'a GET has no body');
    eq(c, get.retries, 0, 'retries default to zero');

    const post = httpRequest('post', 'https://api.test/realms', { body: '{"name":"Macedon"}', headers: { 'Content-Type': 'application/json' } });
    eq(c, post.method, 'POST', 'a lower-case method is upper-cased');
    eq(c, post.body, '{"name":"Macedon"}', 'the body is kept verbatim');
    eq(c, isIdempotent(post), false, 'a plain POST is not idempotent');
    eq(c, isIdempotent(httpRequest('POST', 'https://api.test/x', { idempotencyKey: 'k1' })), true, 'an idempotency key makes a POST retryable');
    eq(c, isIdempotent(get), true, 'GET is idempotent');
    eq(c, isIdempotent(httpRequest('DELETE', 'https://api.test/x')), true, 'DELETE is idempotent');

    eq(c, retryable(get, { kind: 'network' }), true, 'a dropped idempotent request may be retried');
    eq(c, retryable(post, { kind: 'network' }), false, 'a dropped POST may not, without a key');
    eq(c, retryable(post, { kind: 'status', status: 503 }), false, 'nor on a retryable status');
    eq(c, retryable(httpRequest('POST', 'https://api.test/x', { idempotencyKey: 'k' }), { kind: 'status', status: 503 }), true, 'with a key it may');
    eq(c, retryable(get, { kind: 'status', status: 503 }), true, '503 is transient');
    eq(c, retryable(get, { kind: 'status', status: 429 }), true, 'as is 429');
    eq(c, retryable(get, { kind: 'status', status: 404 }), false, 'a 404 is not');
    eq(c, retryable(get, { kind: 'status', status: 501 }), false, 'nor is 501');
    eq(c, retryable(get, { kind: 'status', status: 400 }), false, 'nor a bad request');

    eq(c, classifyStatus(204), 'success', '204 is success');
    eq(c, classifyStatus(304), 'redirect', '304 is a redirect class');
    eq(c, classifyStatus(418), 'client', '418 is a client error');
    eq(c, classifyStatus(503), 'server', '503 is a server error');
    eq(c, classifyStatus(101), 'informational', '101 is informational');
    throws(c, () => classifyStatus(99), 'a status below 100 is rejected');
    throws(c, () => classifyStatus(600), 'and one above 599');

    eq(c, retryAfterMs(normaliseHeaders({ 'Retry-After': '3' }), 1000), 3000, 'Retry-After seconds become milliseconds');
    eq(c, retryAfterMs(normaliseHeaders({ 'Retry-After': '0' }), 1000), 0, 'zero seconds is accepted');
    eq(c, retryAfterMs(normaliseHeaders({ 'Retry-After': 'Wed, 21 Oct 2015 07:28:00 GMT' }), Date.parse('2015-10-21T07:27:00Z')), 60_000, 'an HTTP date is converted from now');
    eq(c, retryAfterMs(normaliseHeaders({}), 0), null, 'a missing header has no delay');
    eq(c, retryAfterMs(normaliseHeaders({ 'Retry-After': 'soon' }), 0), null, 'an unparseable value has no delay');

    eq(c, requestFingerprint(get), requestFingerprint(httpRequest('GET', 'https://api.test/realms/1')), 'the same request has the same fingerprint');
    truth(c, requestFingerprint(post) !== requestFingerprint(httpRequest('POST', 'https://api.test/realms', { body: '{"name":"Rome"}' })), 'a different body is a different request');
    truth(c, requestFingerprint(get).length === 16, 'a fingerprint is a fixed-width hash');

    throws(c, () => httpRequest('GET', 'not-a-url'), 'a relative URL is rejected');
    throws(c, () => httpRequest('GET', 'ftp://api.test/x'), 'a non-http scheme is rejected');
    throws(c, () => httpRequest('GET', 'https://api.test/x', { body: 'x' }), 'a GET body is rejected');
    throws(c, () => httpRequest('HEAD', 'https://api.test/x', { body: 'x' }), 'so is a HEAD body');
    throws(c, () => httpRequest('GET', 'https://api.test/x', { timeoutMs: 0 }), 'a zero timeout is rejected');
    throws(c, () => httpRequest('GET', 'https://api.test/x', { retries: 9 }), 'too many retries are rejected');
    throws(c, () => httpRequest('GET', 'https://api.test/x', { idempotencyKey: ' ' }), 'a blank idempotency key is rejected');

    const merged = mergeHeaders(get.headers, { accept: 'text/html', 'X-Trace': 'abc' });
    eq(c, headerValue(merged, 'accept'), 'text/html', 'an override replaces a header case-insensitively');
    eq(c, headerValue(merged, 'x-trace'), 'abc', 'and a new header is added');
    eq(c, merged.length, 2, 'without duplicating the overridden one');
  },
});

/* ------------------------------------------------------------ 12 WebSockets */

export type SocketPhase = 'idle' | 'connecting' | 'open' | 'waiting' | 'closed';

export interface SocketState {
  phase: SocketPhase;
  /** Failed attempts since the last successful open. */
  attempts: number;
  maxAttempts: number;
  /** Outgoing messages queued while the socket is not open. */
  queue: readonly string[];
  sent: number;
  received: number;
  lastCode: number | null;
  nextAt: number | null;
  policy: BackoffPolicy;
  queueLimit: number;
  closedByUser: boolean;
}

export const SOCKET_QUEUE_LIMIT = 50;

export function createSocket(options: { maxAttempts?: number; policy?: BackoffPolicy; queueLimit?: number } = {}): SocketState {
  const maxAttempts = options.maxAttempts ?? 6;
  if (!Number.isInteger(maxAttempts) || maxAttempts < 1) throw new RangeError('a socket needs at least one attempt');
  return {
    phase: 'idle',
    attempts: 0,
    maxAttempts,
    queue: [],
    sent: 0,
    received: 0,
    lastCode: null,
    nextAt: null,
    policy: options.policy ?? DEFAULT_BACKOFF,
    queueLimit: options.queueLimit ?? SOCKET_QUEUE_LIMIT,
    closedByUser: false,
  };
}

/** Close codes that mean "do not come back": normal, policy, auth, gone. */
const TERMINAL_CODES = new Set([1000, 1003, 1008, 4401, 4403, 4404]);

export type SocketEvent =
  | { type: 'open'; now: number }
  | { type: 'opened'; now: number }
  | { type: 'failed'; now: number }
  | { type: 'closed'; code: number; now: number }
  | { type: 'tick'; now: number }
  | { type: 'send'; data: string }
  | { type: 'receive' }
  | { type: 'shutdown' };

/**
 * The reconnect state machine. `open` starts an attempt, `opened` resets the
 * counter, a close schedules a retry unless the code is terminal, and `tick`
 * starts the next attempt once its delay has elapsed. Messages sent while the
 * socket is down are queued, bounded, and delivered on open.
 */
export function socketEvent(state: SocketState, event: SocketEvent): SocketState {
  switch (event.type) {
    case 'open':
    case 'tick': {
      if (state.phase === 'open' || state.phase === 'connecting') return state;
      if (event.type === 'tick' && (state.phase !== 'waiting' || state.nextAt === null || event.now < state.nextAt)) return state;
      if (state.phase === 'closed' || state.closedByUser) return state;
      return { ...state, phase: 'connecting', nextAt: null };
    }
    case 'opened':
      return { ...state, phase: 'open', attempts: 0, nextAt: null, lastCode: null };
    case 'failed': {
      if (state.closedByUser) return state;
      const attempts = state.attempts + 1;
      if (attempts >= state.maxAttempts) return { ...state, phase: 'closed', attempts, nextAt: null };
      // Jitter is derived from the attempt and a stable hash so the machine is
      // deterministic; a real host can pass its own unit to `backoffDelay`.
      const unit = (attempts * 2654435761) % 1000 / 1000;
      return { ...state, phase: 'waiting', attempts, nextAt: event.now + backoffDelay(state.policy, attempts, unit) };
    }
    case 'closed': {
      if (event.code < 1000 || event.code > 4999) throw new RangeError(`not a close code: ${event.code}`);
      const terminal = TERMINAL_CODES.has(event.code);
      if (state.closedByUser || terminal) return { ...state, phase: 'closed', lastCode: event.code, nextAt: null };
      const attempts = state.attempts + 1;
      if (attempts >= state.maxAttempts) return { ...state, phase: 'closed', attempts, lastCode: event.code, nextAt: null };
      const unit = (attempts * 2246822519) % 1000 / 1000;
      return { ...state, phase: 'waiting', attempts, lastCode: event.code, nextAt: event.now + backoffDelay(state.policy, attempts, unit) };
    }
    case 'send': {
      if (state.phase === 'open') return { ...state, sent: state.sent + 1 };
      if (state.phase === 'closed') throw new Error('the socket is closed');
      if (state.queue.length >= state.queueLimit) throw new Error('the outgoing queue is full');
      return { ...state, queue: [...state.queue, event.data] };
    }
    case 'receive':
      return state.phase === 'open' ? { ...state, received: state.received + 1 } : state;
    case 'shutdown':
      return { ...state, phase: 'closed', closedByUser: true, nextAt: null };
  }
}

/** Messages to hand to the socket transport after it opens, then cleared. */
export function takeQueue(state: SocketState): { messages: readonly string[]; state: SocketState } {
  return state.phase === 'open' ? { messages: state.queue, state: { ...state, queue: [] } } : { messages: [], state };
}

export const websocketFeature = defineWebFeature({
  id: 12,
  key: 'websockets',
  name: 'WebSockets with reconnect',
  area: 'core',
  api: ['createSocket', 'socketEvent', 'backoffDelay', 'takeQueue', 'DEFAULT_BACKOFF'],
  boundary: 'host-api',
  note: 'The reconnect and queueing state machine is real; the host owns the socket transport.',
  check(c) {
    eq(c, backoffDelay(DEFAULT_BACKOFF, 1, 0.5), 375, 'the first retry is jittered within half to full base');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 2, 0.5), 750, 'the window doubles each attempt');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 3, 0.5), 1500, 'and keeps doubling');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 20, 0.5), 22_500, 'the window is capped before jitter');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 3, 0), 1000, 'half jitter is the floor');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 3, 0.999), 1999, 'and the full delay the ceiling');
    truth(c, backoffDelay(DEFAULT_BACKOFF, 4, 0.25) < backoffDelay(DEFAULT_BACKOFF, 4, 0.75), 'more jitter means more delay');
    throws(c, () => backoffDelay(DEFAULT_BACKOFF, 0), 'attempt zero is rejected');
    throws(c, () => backoffDelay(DEFAULT_BACKOFF, 1, 1), 'a unit of one is rejected');

    let socket = createSocket({ maxAttempts: 3 });
    eq(c, socket.phase, 'idle', 'a new socket is idle');
    socket = socketEvent(socket, { type: 'open', now: 0 });
    eq(c, socket.phase, 'connecting', 'opening starts a connection');
    socket = socketEvent(socket, { type: 'send', data: 'hello' });
    eq(c, socket.queue, ['hello'], 'a message sent before open is queued');
    socket = socketEvent(socket, { type: 'opened', now: 10 });
    eq(c, socket.phase, 'open', 'the socket opens');
    eq(c, socket.attempts, 0, 'a successful open clears the attempt count');
    const flushed = takeQueue(socket);
    eq(c, flushed.messages, ['hello'], 'queued messages are delivered on open');
    eq(c, flushed.state.queue, [], 'and the queue is cleared');
    socket = socketEvent(flushed.state, { type: 'send', data: 'now' });
    eq(c, socket.sent, 1, 'a message sent while open goes straight out');
    eq(c, socket.queue, [], 'and is not queued');
    eq(c, socketEvent(socket, { type: 'receive' }).received, 1, 'received frames are counted');

    socket = socketEvent(socket, { type: 'closed', code: 1006, now: 100 });
    eq(c, socket.phase, 'waiting', 'an abnormal close waits before reconnecting');
    truth(c, (socket.nextAt ?? 0) > 100, 'and schedules the next attempt');
    socket = socketEvent(socket, { type: 'tick', now: 101 });
    eq(c, socket.phase, 'waiting', 'a tick before the delay does nothing');
    socket = socketEvent(socket, { type: 'tick', now: socket.nextAt ?? 0 });
    eq(c, socket.phase, 'connecting', 'a tick at the deadline starts a new attempt');
    socket = socketEvent(socket, { type: 'opened', now: 200 });
    eq(c, socket.attempts, 0, 'and a success resets the count');

    let failing = createSocket({ maxAttempts: 2 });
    failing = socketEvent(failing, { type: 'open', now: 0 });
    failing = socketEvent(failing, { type: 'failed', now: 0 });
    eq(c, failing.phase, 'waiting', 'a failed attempt waits');
    eq(c, failing.attempts, 1, 'and counts');
    failing = socketEvent(failing, { type: 'failed', now: 1 });
    eq(c, failing.phase, 'closed', 'the last permitted failure closes the socket');
    eq(c, failing.attempts, 2, 'with the count at its limit');

    const normal = socketEvent(socketEvent(createSocket(), { type: 'open', now: 0 }), { type: 'opened', now: 1 });
    eq(c, socketEvent(normal, { type: 'closed', code: 1000, now: 2 }).phase, 'closed', 'a normal close does not reconnect');
    const policyClose = socketEvent(socketEvent(createSocket(), { type: 'open', now: 0 }), { type: 'opened', now: 1 });
    eq(c, socketEvent(policyClose, { type: 'closed', code: 1008, now: 2 }).phase, 'closed', 'a policy violation does not reconnect');
    eq(c, socketEvent(normal, { type: 'shutdown' }).closedByUser, true, 'a user shutdown is recorded');

    const oneQueued = socketEvent(createSocket({ queueLimit: 2 }), { type: 'send', data: 'a' });
    const fullQueue = socketEvent(oneQueued, { type: 'send', data: 'b' });
    eq(c, fullQueue.queue.length, 2, 'the queue accepts up to its limit');
    throws(c, () => socketEvent(fullQueue, { type: 'send', data: 'c' }), 'and then refuses more');
    throws(c, () => socketEvent(socketEvent(createSocket(), { type: 'shutdown' }), { type: 'send', data: 'x' }), 'sending on a closed socket throws');
    throws(c, () => socketEvent(createSocket(), { type: 'closed', code: 7, now: 0 }), 'an impossible close code is rejected');
  },
});

/* --------------------------------------------------------------- 13 REST */

export interface RestOptions {
  method?: HttpMethod;
  params?: Record<string, string | number>;
  query?: Record<string, string | number | boolean | readonly (string | number)[] | null | undefined>;
  body?: unknown;
  headers?: Record<string, string>;
  timeoutMs?: number;
  retries?: number;
  idempotencyKey?: string;
}

/** Validates a template such as `/realms/:id/chapters/:chapter` and lists its names. */
export function pathParams(template: string): string[] {
  if (!template.startsWith('/')) throw new Error('a REST path starts with a slash');
  const names: string[] = [];
  for (const segment of template.split('/')) {
    if (!segment.startsWith(':')) continue;
    const name = segment.slice(1);
    if (!/^[A-Za-z][A-Za-z0-9_]*$/.test(name)) throw new Error(`not a path parameter: ${name}`);
    if (names.includes(name)) throw new Error(`duplicate path parameter: ${name}`);
    names.push(name);
  }
  return names;
}

/**
 * Substitutes path parameters. Every declared parameter must be supplied and no
 * undeclared one may be: a typo that silently leaves `:id` in the URL produces
 * a 404 much later, which is a bad way to learn about it.
 */
export function fillPath(template: string, params: Record<string, string | number> = {}): string {
  const names = pathParams(template);
  const supplied = Object.keys(params);
  for (const name of names) {
    if (!(name in params)) throw new Error(`missing path parameter: ${name}`);
  }
  for (const name of supplied) {
    if (!names.includes(name)) throw new Error(`unknown path parameter: ${name}`);
  }
  return template
    .split('/')
    .map((segment) => (segment.startsWith(':') ? encodeURIComponent(String(params[segment.slice(1)])) : segment))
    .join('/');
}

/**
 * Sorted, repeated-key query string. Sorting makes the output stable, so two
 * callers building the same query produce the same URL and the same cache key.
 */
/** The REST query string is the URL module's builder; APIs keep %20 over +. */
export function queryString(query: RestOptions['query'] = {}): string {
  return buildQuery(query ?? {}, { spaceAsPlus: false });
}

export function restRequest(baseUrl: string, template: string, options: RestOptions = {}): HttpRequest {
  const method = options.method ?? 'GET';
  const path = fillPath(template, options.params);
  const query = queryString(options.query);
  const url = `${joinUrl(baseUrl, path)}${query === '' ? '' : `?${query}`}`;
  const headers = { ...(options.headers ?? {}) };
  let body: string | undefined;
  if (options.body !== undefined) {
    body = JSON.stringify(options.body);
    if (!('Content-Type' in headers) && !('content-type' in headers)) headers['Content-Type'] = 'application/json';
  }
  return httpRequest(method, url, {
    headers,
    ...(body === undefined ? {} : { body }),
    ...(options.timeoutMs === undefined ? {} : { timeoutMs: options.timeoutMs }),
    ...(options.retries === undefined ? {} : { retries: options.retries }),
    ...(options.idempotencyKey === undefined ? {} : { idempotencyKey: options.idempotencyKey }),
  });
}

export const restFeature = defineWebFeature({
  id: 13,
  key: 'rest-client',
  name: 'REST API client',
  area: 'core',
  api: ['restRequest', 'fillPath', 'pathParams', 'queryString', 'joinUrl'],
  boundary: 'pure',
  note: 'Builds a validated HttpRequest; the host sends it.',
  check(c) {
    const realm = restRequest('https://api.test/v1/', '/realms/:id', { params: { id: 42 }, query: { include: 'chapters', page: 2 } });
    eq(c, realm.url, 'https://api.test/v1/realms/42?include=chapters&page=2', 'a base, path and sorted query are joined');
    eq(c, realm.method, 'GET', 'GET is the default method');

    eq(c, fillPath('/realms/:id', { id: 'a b' }), '/realms/a%20b', 'a path parameter is encoded');
    eq(c, fillPath('/a/:x/b/:y', { x: 1, y: 2 }), '/a/1/b/2', 'every parameter is substituted');
    eq(c, fillPath('/static', {}), '/static', 'a template without parameters is unchanged');
    throws(c, () => fillPath('/realms/:id', {}), 'a missing parameter is rejected');
    throws(c, () => fillPath('/realms/:id', { id: 1, other: 2 }), 'an unknown parameter is rejected');
    throws(c, () => pathParams('realms/:id'), 'a path without a leading slash is rejected');
    throws(c, () => pathParams('/a/:1bad'), 'an invalid parameter name is rejected');
    throws(c, () => pathParams('/a/:id/:id'), 'a duplicate parameter is rejected');

    eq(c, queryString({ b: 2, a: 1 }), 'a=1&b=2', 'query keys are sorted');
    eq(c, queryString({ tag: ['a', 'b'] }), 'tag=a&tag=b', 'an array becomes repeated keys');
    eq(c, queryString({ q: 'a b&c' }), 'q=a%20b%26c', 'values are encoded');
    eq(c, queryString({ skip: null, undef: undefined, keep: 1 }), 'keep=1', 'null and undefined are omitted');
    eq(c, queryString({}), '', 'an empty query is empty');
    throws(c, () => queryString({ 'bad key': 1 }), 'a query name with a space is rejected');

    const created = restRequest('https://api.test', '/realms', { method: 'POST', body: { name: 'Macedon', chapters: 4 } });
    eq(c, created.method, 'POST', 'the method is passed through');
    eq(c, created.body, '{"name":"Macedon","chapters":4}', 'the body is serialised as JSON');
    eq(c, headerValue(created.headers, 'content-type'), 'application/json', 'and labelled as JSON');
    eq(
      c,
      headerValue(restRequest('https://api.test', '/x', { method: 'POST', body: {}, headers: { 'content-type': 'application/vnd.api+json' } }).headers, 'content-type'),
      'application/vnd.api+json',
      'a caller content type is not overwritten',
    );
    eq(c, restRequest('https://api.test', '/realms/1', { method: 'DELETE' }).body, null, 'DELETE without a body has none');
    eq(c, joinUrl('https://api.test/', '/x'), 'https://api.test/x', 'a trailing slash is not doubled');
    eq(c, joinUrl('https://api.test/v1', 'x'), 'https://api.test/v1/x', 'a missing slash is added');
    throws(c, () => joinUrl('/relative', '/x'), 'a relative base is rejected');
    throws(c, () => restRequest('https://api.test', '/x/:id', { params: {} }), 'a missing path parameter is rejected before sending');
  },
});

/* ------------------------------------------------------------- 14 GraphQL */

export interface GraphqlOptions {
  variables?: Record<string, unknown>;
  operationName?: string;
  headers?: Record<string, string>;
  timeoutMs?: number;
}

const OPERATION = /\b(query|mutation|subscription)\b/;

/** The operation keyword, or `null` for a shorthand `{ ... }` query. */
export function operationKind(query: string): 'query' | 'mutation' | 'subscription' | null {
  const match = OPERATION.exec(query.replace(/#[^\n]*/g, ''));
  return match === null ? null : (match[1] as 'query' | 'mutation' | 'subscription');
}

/**
 * Structural validation only: balanced braces and parentheses, a non-empty
 * selection, and at most one operation. This is not a GraphQL parse — the
 * server owns that — but it catches the template bug that would otherwise be a
 * 400 with no useful message.
 */
export function validateGraphql(query: string): { ok: boolean; errors: string[] } {
  const errors: string[] = [];
  const text = query.replace(/#[^\n]*/g, '');
  let braces = 0;
  let parens = 0;
  let inString = false;
  for (let i = 0; i < text.length; i++) {
    const char = text[i];
    if (char === '"' && text[i - 1] !== '\\') inString = !inString;
    if (inString) continue;
    if (char === '{') braces++;
    if (char === '}') braces--;
    if (char === '(') parens++;
    if (char === ')') parens--;
    if (braces < 0 || parens < 0) break;
  }
  if (inString) errors.push('unterminated string');
  if (braces !== 0) errors.push('unbalanced braces');
  if (parens !== 0) errors.push('unbalanced parentheses');
  if (!/\{[\s\S]*\S[\s\S]*\}/.test(text)) errors.push('no selection set');
  const operations = text.match(/\b(query|mutation|subscription)\b/g) ?? [];
  if (operations.length > 1) errors.push('more than one operation');
  return { ok: errors.length === 0, errors };
}

/**
 * A GraphQL request is always a POST with a JSON envelope. A mutation sent as
 * a GET is a tooling mistake that some servers will happily execute, so the
 * builder never offers one.
 */
export function graphqlRequest(endpoint: string, query: string, options: GraphqlOptions = {}): HttpRequest {
  const validation = validateGraphql(query);
  if (!validation.ok) throw new Error(`invalid GraphQL: ${validation.errors.join(', ')}`);
  const envelope: Record<string, unknown> = { query };
  if (options.variables !== undefined) envelope.variables = options.variables;
  if (options.operationName !== undefined) envelope.operationName = options.operationName;
  return httpRequest('POST', endpoint, {
    ...options,
    headers: { 'Content-Type': 'application/json', ...(options.headers ?? {}) },
    body: JSON.stringify(envelope),
  });
}

export interface GraphqlError {
  message: string;
  path?: readonly (string | number)[];
}

export interface GraphqlResult {
  data: unknown;
  errors: GraphqlError[];
  /** True when there is data as well as errors: GraphQL permits partial success. */
  partial: boolean;
}

export function parseGraphqlResponse(body: unknown): GraphqlResult {
  if (typeof body !== 'object' || body === null || Array.isArray(body)) throw new Error('a GraphQL response is an object');
  const record = body as Record<string, unknown>;
  if (!('data' in record) && !('errors' in record)) throw new Error('a GraphQL response needs data or errors');
  const rawErrors = record.errors;
  if (rawErrors !== undefined && !Array.isArray(rawErrors)) throw new Error('GraphQL errors must be an array');
  const errors: GraphqlError[] = (rawErrors ?? []).map((item: unknown) => {
    if (typeof item !== 'object' || item === null) throw new Error('a GraphQL error must be an object');
    const error = item as Record<string, unknown>;
    if (typeof error.message !== 'string') throw new Error('a GraphQL error needs a message');
    const path = Array.isArray(error.path) ? (error.path as (string | number)[]) : undefined;
    return { message: error.message, ...(path === undefined ? {} : { path }) };
  });
  const data = record.data ?? null;
  return { data, errors, partial: data !== null && errors.length > 0 };
}

/** The first fatal message, for a status line; partial errors stay in the result. */
export function graphqlMessage(result: GraphqlResult): string | null {
  return result.errors[0]?.message ?? null;
}

export const graphqlFeature = defineWebFeature({
  id: 14,
  key: 'graphql-client',
  name: 'GraphQL client',
  area: 'core',
  api: ['graphqlRequest', 'validateGraphql', 'operationKind', 'parseGraphqlResponse', 'graphqlMessage'],
  boundary: 'pure',
  note: 'Builds a validated POST body and reads the envelope; the host sends it.',
  check(c) {
    const query = 'query Realm($id: ID!) { realm(id: $id) { name chapters { title } } }';
    eq(c, operationKind(query), 'query', 'a query is recognised');
    eq(c, operationKind('mutation Save { save { id } }'), 'mutation', 'a mutation is recognised');
    eq(c, operationKind('{ realm { name } }'), null, 'a shorthand selection has no keyword');
    eq(c, operationKind('# query in a comment\nmutation X { y }'), 'mutation', 'a comment does not change the operation');

    const request = graphqlRequest('https://api.test/graphql', query, { variables: { id: 'r1' }, operationName: 'Realm' });
    eq(c, request.method, 'POST', 'GraphQL is always a POST');
    eq(c, headerValue(request.headers, 'content-type'), 'application/json', 'and JSON');
    const body = JSON.parse(request.body ?? '{}') as Record<string, unknown>;
    eq(c, body.query, query, 'the query is carried verbatim');
    eq(c, body.variables, { id: 'r1' }, 'variables are serialised');
    eq(c, body.operationName, 'Realm', 'the operation name is included');
    eq(c, Object.keys(body).length, 3, 'with no extra envelope fields');

    eq(c, validateGraphql(query).ok, true, 'a balanced query validates');
    eq(c, validateGraphql('{ a').ok, false, 'an unclosed selection fails');
    eq(c, validateGraphql('{ a } }').ok, false, 'an extra closing brace fails');
    eq(c, validateGraphql('query Q { a(b: 1 }').ok, false, 'an unclosed argument list fails');
    eq(c, validateGraphql('query Q').ok, false, 'a query without a selection fails');
    eq(c, validateGraphql('query A { a } query B { b }').errors.includes('more than one operation'), true, 'two operations are reported');
    throws(c, () => graphqlRequest('https://api.test/graphql', '{ a'), 'an invalid query is not sent');

    const success = parseGraphqlResponse({ data: { realm: { name: 'Macedon' } } });
    eq(c, success.errors, [], 'a clean response has no errors');
    eq(c, success.partial, false, 'and is not partial');
    eq(c, (success.data as { realm: { name: string } }).realm.name, 'Macedon', 'the data is returned as-is');

    const failing = parseGraphqlResponse({ data: { realm: null } , errors: [{ message: 'not found', path: ['realm'] }] });
    eq(c, failing.errors[0]?.message, 'not found', 'an error message is parsed');
    eq(c, failing.errors[0]?.path, ['realm'], 'with its path');
    eq(c, failing.partial, true, 'data plus errors is a partial success');
    eq(c, graphqlMessage(failing), 'not found', 'the first message is available for a status line');
    eq(c, parseGraphqlResponse({ data: null, errors: [{ message: 'boom' }] }).partial, false, 'null data is not partial');

    throws(c, () => parseGraphqlResponse([]), 'an array is not a GraphQL response');
    throws(c, () => parseGraphqlResponse({}), 'a response needs data or errors');
    throws(c, () => parseGraphqlResponse({ errors: 'bad' }), 'errors must be an array');
    throws(c, () => parseGraphqlResponse({ errors: [{ path: [] }] }), 'an error needs a message');
  },
});
