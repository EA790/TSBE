/**
 * Web UI: analytics, accessibility and error tracking.
 *
 * All three are the honest local version. Analytics never leaves the device and
 * says so; accessibility is computed attributes rather than a claim of being
 * accessible; error tracking keeps a bounded ring of deduplicated failures so a
 * repeating exception does not fill memory.
 */

import { defineWebFeature, eq, throws, truth } from '../core/feature';
import { hash32, hash64, isPlainObject, isSensitiveKey, truncateText, utf8Length } from '../core/_shared';
import { contrastRatio } from '../../ui/core/color';

/* --------------------------------------------------------------- 8 Analytics */

export interface AnalyticsEvent {
  name: string;
  path?: string;
  props?: Record<string, string | number | boolean>;
  at: number;
  sampled: boolean;
}

export interface AnalyticsState {
  sessionId: string;
  buffer: readonly AnalyticsEvent[];
  /** Total events seen, including ones dropped by sampling. */
  seen: number;
  lastPath: string | null;
  lastAt: number;
  flushes: number;
  batchSize: number;
  sampling: number;
}

export const ANALYTICS_DEDUPE_MS = 1000;

/** Query strings are stripped: a path is useful, a search term is not ours to keep. */
export const cleanPath = (path: string): string => {
  const [base] = path.split(/[?#]/);
  return base === undefined || base === '' ? '/' : base;
};

export function createAnalytics(opts: { sessionId: string; batchSize?: number; sampling?: number }): AnalyticsState {
  if (opts.sessionId.trim() === '') throw new Error('analytics needs a session id');
  const batchSize = opts.batchSize ?? 20;
  const sampling = opts.sampling ?? 1;
  if (!Number.isInteger(batchSize) || batchSize < 1) throw new RangeError('a batch size is a positive whole number');
  if (!(sampling > 0 && sampling <= 1)) throw new RangeError('sampling is a fraction above zero');
  return { sessionId: opts.sessionId, buffer: [], seen: 0, lastPath: null, lastAt: -1, flushes: 0, batchSize, sampling };
}

/** Property redaction happens before an event is buffered, not at flush time. */
export function redactProps(props: Record<string, unknown>): Record<string, string | number | boolean> {
  const out: Record<string, string | number | boolean> = {};
  for (const [key, value] of Object.entries(props)) {
    if (isSensitiveKey(key) || /email/i.test(key)) continue;
    if (typeof value === 'string') out[key] = truncateText(value, 200);
    else if (typeof value === 'number' || typeof value === 'boolean') out[key] = value;
  }
  return out;
}

/**
 * Records an event. A pageview repeating the same path within a second is the
 * router firing twice on one navigation, so it is dropped rather than counted;
 * sampling is deterministic from the session and event name, so the same user
 * gets a stable subset rather than a flickering one.
 */
export function track(state: AnalyticsState, event: { name: string; path?: string; props?: Record<string, unknown>; at: number }): AnalyticsState {
  if (event.name.trim() === '') throw new Error('an analytics event needs a name');
  if (!(event.at >= 0)) throw new RangeError('an event time cannot be negative');
  const name = event.name.trim();
  const path = event.path === undefined ? undefined : cleanPath(event.path);

  if (name === 'page_view' && path !== undefined && path === state.lastPath && event.at - state.lastAt < ANALYTICS_DEDUPE_MS) {
    return { ...state, seen: state.seen + 1 };
  }
  // Sampled per event, keyed by the running count: keying by name or minute
  // would make the whole type sampled or none of it, which is not sampling.
  const sampled = state.sampling >= 1 ? true : hash32(`${state.sessionId}:${state.seen}`) / 0x100000000 < state.sampling;
  const entry: AnalyticsEvent = {
    name,
    at: Math.round(event.at),
    sampled,
    ...(path === undefined ? {} : { path }),
    ...(event.props === undefined ? {} : { props: redactProps(event.props) }),
  };
  const buffer = [...state.buffer, entry];
  return {
    ...state,
    buffer,
    seen: state.seen + 1,
    lastPath: name === 'page_view' ? path ?? state.lastPath : state.lastPath,
    lastAt: name === 'page_view' ? event.at : state.lastAt,
  };
}

/**
 * Hands the buffered batch to the caller and clears it. Nothing is sent
 * anywhere: the host decides whether to keep it locally, and `note` says so.
 */
export function flushAnalytics(state: AnalyticsState): { events: readonly AnalyticsEvent[]; state: AnalyticsState } {
  return { events: state.buffer, state: { ...state, buffer: [], flushes: state.flushes + 1 } };
}

export function analyticsDue(state: AnalyticsState): boolean {
  return state.buffer.length >= state.batchSize;
}

export interface AnalyticsSummary {
  total: number;
  sampled: number;
  byName: Record<string, number>;
  topPath: string | null;
}

export function summarise(events: readonly AnalyticsEvent[]): AnalyticsSummary {
  const byName: Record<string, number> = {};
  const paths = new Map<string, number>();
  let sampled = 0;
  for (const event of events) {
    byName[event.name] = (byName[event.name] ?? 0) + 1;
    if (event.sampled) sampled++;
    if (event.path !== undefined) paths.set(event.path, (paths.get(event.path) ?? 0) + 1);
  }
  let topPath: string | null = null;
  let best = 0;
  for (const [path, count] of paths) if (count > best) {
    best = count;
    topPath = path;
  }
  return { total: events.length, sampled, byName, topPath };
}

export const analyticsFeature = defineWebFeature({
  id: 8,
  key: 'analytics',
  name: 'Analytics',
  area: 'ui',
  api: ['createAnalytics', 'track', 'flushAnalytics', 'analyticsDue', 'summarise', 'cleanPath', 'redactProps'],
  boundary: 'pure',
  note: 'Local only by construction: there is no network call in this feature.',
  check(c) {
    let state = createAnalytics({ sessionId: 's1', batchSize: 3 });
    state = track(state, { name: 'page_view', path: '/play?ref=mail#top', at: 0 });
    eq(c, state.buffer.length, 1, 'a pageview is buffered');
    eq(c, state.buffer[0]?.path, '/play', 'the query string and hash are stripped');
    eq(c, cleanPath('/a/b?c=d'), '/a/b', 'path cleaning keeps only the path');
    eq(c, cleanPath('?x=1'), '/', 'a bare query becomes the root');

    state = track(state, { name: 'page_view', path: '/play', at: 200 });
    eq(c, state.buffer.length, 1, 'the same pageview within a second is deduplicated');
    eq(c, state.seen, 2, 'but is still counted as seen');
    state = track(state, { name: 'page_view', path: '/play', at: 1500 });
    eq(c, state.buffer.length, 2, 'a later visit to the same path counts');

    state = track(state, { name: 'choose', props: { password: 'hunter2', realm: 'Macedon', steps: 3, nested: { a: 1 } }, at: 1600 });
    const props = state.buffer[2]?.props ?? {};
    eq(c, props.password, undefined, 'a sensitive property is dropped');
    eq(c, props.realm, 'Macedon', 'an ordinary property is kept');
    eq(c, props.steps, 3, 'numbers are kept');
    eq(c, props.nested, undefined, 'nested objects are not silently stringified');
    eq(c, analyticsDue(state), true, 'a full batch reports itself due');
    eq(c, analyticsDue({ ...state, buffer: [] }), false, 'and an empty one does not');

    const flushed = flushAnalytics(state);
    eq(c, flushed.events.length, 3, 'flushing returns the batch');
    eq(c, flushed.state.buffer.length, 0, 'and clears it');
    eq(c, flushed.state.flushes, 1, 'counting the flush');
    eq(c, flushed.state.seen, 4, 'without losing the seen total, including the deduplicated visit');

    const sampled = Array.from({ length: 50 }).reduce<AnalyticsState>(
      (acc, _, index) => track(acc, { name: 'tick', at: index }),
      createAnalytics({ sessionId: 's2', sampling: 0.5, batchSize: 100 }),
    );
    const summary = summarise(sampled.buffer);
    truth(c, summary.sampled > 0 && summary.sampled < 50, 'sampling keeps a subset, not everything or nothing');
    truth(c, Math.abs(summary.sampled - 25) < 12, 'and roughly the requested fraction');

    const dropped = track(createAnalytics({ sessionId: 's3', sampling: 0.0001 }), { name: 'tick', at: 1 });
    eq(c, dropped.buffer[0]?.sampled, false, 'a low sampling rate marks events unsampled');
    eq(c, createAnalytics({ sessionId: 's4' }).buffer.length, 0, 'a new session starts empty');

    const summarised = summarise([
      { name: 'page_view', path: '/a', at: 1, sampled: true },
      { name: 'page_view', path: '/a', at: 2, sampled: true },
      { name: 'page_view', path: '/b', at: 3, sampled: false },
    ]);
    eq(c, summarised.total, 3, 'a summary counts every event');
    eq(c, summarised.byName.page_view, 3, 'grouping by name');
    eq(c, summarised.topPath, '/a', 'and names the busiest path');
    throws(c, () => createAnalytics({ sessionId: ' ' }), 'an empty session id is rejected');
    throws(c, () => createAnalytics({ sessionId: 's', sampling: 0 }), 'zero sampling is rejected');
    throws(c, () => track(state, { name: '', at: 0 }), 'an unnamed event is rejected');
    throws(c, () => track(state, { name: 'x', at: -1 }), 'a negative time is rejected');
  },
});

/* ---------------------------------------------------------- 9 Accessibility */

export type AriaState =
  | { kind: 'disclosure'; expanded: boolean }
  | { kind: 'tab'; selected: boolean }
  | { kind: 'page'; current: boolean }
  | { kind: 'toggle'; pressed: boolean };

export interface AriaAttributes {
  [name: string]: string;
}

/**
 * ARIA is emitted as attributes rather than sprinkled through markup, so the
 * pair (state, attributes) is testable and a missing `aria-expanded` cannot be
 * forgotten in one branch.
 */
export function ariaAttributes(state: AriaState): AriaAttributes {
  if (state.kind === 'disclosure') return { 'aria-expanded': String(state.expanded) };
  if (state.kind === 'tab') return { 'aria-selected': String(state.selected), role: 'tab' };
  if (state.kind === 'page') return state.current ? { 'aria-current': 'page' } : {};
  return { 'aria-pressed': String(state.pressed), role: 'button' };
}

export interface FocusableItem {
  id: string;
  /** Positive values are taken first, 0 in DOM order, negative skipped. */
  tabIndex: number;
}

/**
 * Tab order follows the platform: explicit positive indices first in ascending
 * order, then everything at 0 in document order, and `-1` is reachable only by
 * script so it is not in the sequence at all.
 */
export function focusOrder(items: readonly FocusableItem[]): string[] {
  const positive = items.filter((item) => item.tabIndex > 0).sort((a, b) => a.tabIndex - b.tabIndex || items.indexOf(a) - items.indexOf(b));
  const zero = items.filter((item) => item.tabIndex === 0);
  return [...positive, ...zero].map((item) => item.id);
}

/** Resolves `aria-labelledby` and reports ids that do not exist. */
export function resolveLabelledBy(ids: readonly string[], labels: Record<string, string>): { text: string; missing: string[] } {
  const missing: string[] = [];
  const parts: string[] = [];
  for (const id of ids) {
    const label = labels[id];
    if (label === undefined) missing.push(id);
    else parts.push(label.trim());
  }
  return { text: parts.filter((part) => part !== '').join(' '), missing };
}

/** Live regions are polite unless the message is an error, which interrupts. */
export function liveRegion(urgency: 'info' | 'error'): { role: 'status' | 'alert'; ariaLive: 'polite' | 'assertive'; atomic: 'true' } {
  return urgency === 'error' ? { role: 'alert', ariaLive: 'assertive', atomic: 'true' } : { role: 'status', ariaLive: 'polite', atomic: 'true' };
}

/** The skip link is the first thing in the tab order, before any chrome. */
export function skipLink(targetId: string): { href: string; text: string; className: string } {
  if (!/^[A-Za-z][\w-]*$/.test(targetId)) throw new Error(`not an element id: ${targetId}`);
  return { href: `#${targetId}`, text: 'Skip to main content', className: 'skip-link' };
}

/** A focus ring must reach 3:1 against what it sits on, not 4.5:1. */
export function focusRing(ring: string, surface: string): { ratio: number; passes: boolean; width: number } {
  const ratio = contrastRatio(ring, surface);
  return { ratio: Number(ratio.toFixed(2)), passes: ratio >= 3, width: 2 };
}

export const accessibilityFeature = defineWebFeature({
  id: 9,
  key: 'web-accessibility',
  name: 'Accessibility: ARIA and keyboard',
  area: 'ui',
  api: ['ariaAttributes', 'focusOrder', 'resolveLabelledBy', 'liveRegion', 'skipLink', 'focusRing'],
  boundary: 'pure',
  note: 'Attributes are computed; the host applies them to elements.',
  check(c) {
    eq(c, ariaAttributes({ kind: 'disclosure', expanded: true })['aria-expanded'], 'true', 'a disclosure reports whether it is open');
    eq(c, ariaAttributes({ kind: 'tab', selected: false })['aria-selected'], 'false', 'a tab reports whether it is selected');
    eq(c, ariaAttributes({ kind: 'tab', selected: false }).role, 'tab', 'and carries its role');
    eq(c, ariaAttributes({ kind: 'page', current: true })['aria-current'], 'page', 'the current page is marked');
    eq(c, Object.keys(ariaAttributes({ kind: 'page', current: false })).length, 0, 'and a non-current page emits nothing');
    eq(c, ariaAttributes({ kind: 'toggle', pressed: true })['aria-pressed'], 'true', 'a toggle reports its pressed state');

    const order = focusOrder([
      { id: 'search', tabIndex: 0 },
      { id: 'main', tabIndex: 0 },
      { id: 'toolbar', tabIndex: 3 },
      { id: 'hidden', tabIndex: -1 },
      { id: 'skip', tabIndex: 1 },
    ]);
    eq(c, order, ['skip', 'toolbar', 'search', 'main'], 'positive indices come first, then DOM order');
    eq(c, order.includes('hidden'), false, 'tabindex -1 is not in the sequence');
    eq(c, focusOrder([]).length, 0, 'nothing focusable is an empty order');
    const equal = focusOrder([
      { id: 'a', tabIndex: 2 },
      { id: 'b', tabIndex: 2 },
    ]);
    eq(c, equal, ['a', 'b'], 'equal positive indices keep document order');

    const labelled = resolveLabelledBy(['title', 'subtitle'], { title: 'Campaign', subtitle: 'Realm of Macedon' });
    eq(c, labelled.text, 'Campaign Realm of Macedon', 'a label joins its parts');
    eq(c, labelled.missing, [], 'with nothing missing');
    eq(c, resolveLabelledBy(['nope'], {}).missing, ['nope'], 'a dangling reference is reported, not ignored');
    eq(c, resolveLabelledBy([], {}).text, '', 'no references is empty text');

    eq(c, liveRegion('error').ariaLive, 'assertive', 'an error interrupts');
    eq(c, liveRegion('info').role, 'status', 'an ordinary update does not');
    eq(c, liveRegion('info').atomic, 'true', 'and the whole region is announced');

    eq(c, skipLink('main').href, '#main', 'the skip link targets the main landmark');
    eq(c, skipLink('main').text.startsWith('Skip'), true, 'and says what it does');
    throws(c, () => skipLink('not an id'), 'an invalid target id is rejected');

    const ring = focusRing('#D4AF37', '#0A1128');
    eq(c, ring.passes, true, 'the gold ring is visible on the dark surface');
    eq(c, ring.width, 2, 'and is two pixels wide');
    truth(c, ring.ratio >= 3, 'meeting the 3:1 requirement for non-text contrast');
    eq(c, focusRing('#0A1128', '#0A1128').passes, false, 'a ring the same colour as its surface fails');
  },
});

/* ---------------------------------------------------------- 10 Error tracking */

export interface CapturedError {
  name: string;
  message: string;
  stack?: string;
}

/**
 * A fingerprint must survive the parts of a message that differ every time:
 * ids, ports, hashes and line numbers. `Failed to load realm 412` and
 * `Failed to load realm 887` are one defect, not two hundred.
 */
export function normaliseMessage(message: string): string {
  return message
    .replace(/0x[0-9a-f]+/gi, '0x?')
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi, '?uuid')
    .replace(/\b\d+(\.\d+)?\b/g, '?n')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 240);
}

export function fingerprint(error: CapturedError): string {
  const name = error.name.trim() === '' ? 'Error' : error.name.trim();
  return hash64(`${name}|${normaliseMessage(error.message)}`);
}

export interface ErrorEntry {
  fingerprint: string;
  error: CapturedError;
  count: number;
  firstAt: number;
  lastAt: number;
  /** Breadcrumbs from the session, oldest first, capped. */
  trail: readonly string[];
}

export interface ErrorLog {
  entries: readonly ErrorEntry[];
  limit: number;
  dropped: number;
}

export const BREADCRUMB_LIMIT = 20;

/**
 * Records into a bounded, deduplicated log. A repeat increments a counter and
 * moves the entry to the front rather than adding a row; when the log is full
 * the oldest entry is dropped, and the drop is counted so a truncation is
 * visible rather than silent.
 */
export function recordError(log: ErrorLog, error: CapturedError, at: number, trail: readonly string[] = []): ErrorLog {
  if (!(at >= 0)) throw new RangeError('an error time cannot be negative');
  const print = fingerprint(error);
  const existing = log.entries.find((entry) => entry.fingerprint === print);
  const trimmedTrail = trail.slice(-BREADCRUMB_LIMIT);
  if (existing !== undefined) {
    const updated: ErrorEntry = { ...existing, count: existing.count + 1, lastAt: at, trail: trimmedTrail };
    return { ...log, entries: [updated, ...log.entries.filter((entry) => entry.fingerprint !== print)] };
  }
  const entry: ErrorEntry = { fingerprint: print, error: { ...error, message: normaliseMessage(error.message) }, count: 1, firstAt: at, lastAt: at, trail: trimmedTrail };
  if (log.entries.length < log.limit) return { ...log, entries: [entry, ...log.entries] };
  return { ...log, entries: [entry, ...log.entries.slice(0, log.limit - 1)], dropped: log.dropped + 1 };
}

export function createErrorLog(limit = 50): ErrorLog {
  if (!Number.isInteger(limit) || limit < 1) throw new RangeError('an error log limit is a positive whole number');
  return { entries: [], limit, dropped: 0 };
}

/**
 * Reporting rule: a fingerprint already sent inside the window is not sent
 * again, so a render loop cannot flood a sink with one failure.
 */
export function shouldReport(log: ErrorLog, print: string, now: number, windowMs = 60_000): boolean {
  const entry = log.entries.find((item) => item.fingerprint === print);
  if (entry === undefined) return true;
  return now - entry.lastAt >= windowMs;
}

/** Redaction is recursive and drops rather than truncates a secret. */
export function redactSecrets(value: unknown, depth = 0): unknown {
  if (depth > 6) return '[depth]';
  if (Array.isArray(value)) return value.map((item) => redactSecrets(item, depth + 1));
  if (!isPlainObject(value)) return value;
  const out: Record<string, unknown> = {};
  for (const [key, item] of Object.entries(value)) {
    if (isSensitiveKey(key)) out[key] = '[redacted]';
    else out[key] = redactSecrets(item, depth + 1);
  }
  return out;
}

/** A capped, serialisable error record; stacks are the expensive part. */
export function formatError(error: CapturedError, maxStackBytes = 2000): { name: string; message: string; stack: string | null } {
  const stack = error.stack === undefined ? null : truncateText(error.stack, maxStackBytes);
  return { name: error.name, message: normaliseMessage(error.message), stack };
}

/**
 * A boundary either replaces the failed subtree with a fallback or rethrows.
 * A programmer error is not recoverable by re-rendering, so it is rethrown.
 */
export function boundaryDecision(error: CapturedError): 'fallback' | 'rethrow' {
  const programmerError = error.name === 'TypeError' || error.name === 'ReferenceError' || error.name === 'SyntaxError';
  return programmerError ? 'rethrow' : 'fallback';
}

/** Console-style line, so a sink can be a file, a buffer or the devtools console. */
export function logLine(error: CapturedError): string {
  return `[tsbe] ${error.name}: ${normaliseMessage(error.message)} (${utf8Length(error.name + error.message)} bytes)`;
}

export const errorTrackingFeature = defineWebFeature({
  id: 10,
  key: 'error-tracking',
  name: 'Error tracking',
  area: 'ui',
  api: ['fingerprint', 'recordError', 'createErrorLog', 'shouldReport', 'redactSecrets', 'formatError', 'boundaryDecision', 'normaliseMessage'],
  boundary: 'pure',
  note: 'Local ring buffer and console line; no external reporting service exists here.',
  check(c) {
    eq(c, normaliseMessage('Failed to load realm 412'), normaliseMessage('Failed to load realm 887'), 'a changing id does not change the message');
    eq(c, normaliseMessage('  spaced   out  '), 'spaced out', 'whitespace is normalised');
    truth(c, normaliseMessage('x'.repeat(400)).length <= 240, 'a message is capped');
    eq(c, fingerprint({ name: 'Error', message: 'boom 1' }), fingerprint({ name: 'Error', message: 'boom 2' }), 'two instances of one defect share a fingerprint');
    truth(c, fingerprint({ name: 'Error', message: 'boom' }) !== fingerprint({ name: 'TypeError', message: 'boom' }), 'a different error type is a different defect');
    truth(c, fingerprint({ name: '', message: 'x' }).length === 16, 'a fingerprint is a fixed-width hash');

    let log = createErrorLog(2);
    log = recordError(log, { name: 'Error', message: 'load failed 1' }, 10, ['open', 'fetch']);
    eq(c, log.entries.length, 1, 'the first error is recorded');
    eq(c, log.entries[0]?.count, 1, 'with a count of one');
    log = recordError(log, { name: 'Error', message: 'load failed 2' }, 20, ['open', 'fetch', 'retry']);
    eq(c, log.entries.length, 1, 'a repeat increments rather than duplicating');
    eq(c, log.entries[0]?.count, 2, 'and the count reflects both');
    eq(c, log.entries[0]?.lastAt, 20, 'the latest time is kept');
    eq(c, log.entries[0]?.firstAt, 10, 'along with the first');
    eq(c, log.entries[0]?.trail.length, 3, 'and the newest trail');
    log = recordError(log, { name: 'TypeError', message: 'x is not a function' }, 30);
    log = recordError(log, { name: 'RangeError', message: 'out of range' }, 40);
    eq(c, log.entries.length, 2, 'the log stays at its limit');
    eq(c, log.dropped, 1, 'and counts what it dropped');
    eq(c, log.entries[0]?.error.name, 'RangeError', 'keeping the newest entry first');
    truth(c, recordError(log, { name: 'E', message: 'y' }, 50, Array.from({ length: 40 }, (_, i) => `crumb ${i}`)).entries[0]!.trail.length <= BREADCRUMB_LIMIT, 'breadcrumbs are capped');

    eq(c, shouldReport(log, 'deadbeefdeadbeef', 100), true, 'a fingerprint never seen is reported');
    eq(c, shouldReport(log, log.entries[0]?.fingerprint ?? '', 100), false, 'one just recorded is not repeated');
    eq(c, shouldReport(log, log.entries[0]?.fingerprint ?? '', 60_100), true, 'but is reported again after the window');

    const redacted = redactSecrets({ user: { name: 'Ada', password: 'hunter2' }, headers: { authorization: 'Bearer x' }, list: [{ token: 't' }] });
    truth(c, JSON.stringify(redacted).includes('hunter2') === false, 'a password is removed');
    truth(c, JSON.stringify(redacted).includes('Bearer x') === false, 'so is an authorization header');
    truth(c, JSON.stringify(redacted).includes('Ada'), 'and an ordinary field survives');
    eq(c, (redacted as { user: { name: string } }).user.name, 'Ada', 'the shape is preserved');

    const formatted = formatError({ name: 'Error', message: 'load 404', stack: 's'.repeat(5000) });
    truth(c, (formatted.stack ?? '').length <= 2000, 'a stack is truncated before it is stored');
    eq(c, formatted.message, 'load ?n', 'the message is normalised in the record');
    eq(c, boundaryDecision({ name: 'TypeError', message: 'bad call' }), 'rethrow', 'a programmer error is not swallowed');
    eq(c, boundaryDecision({ name: 'ChunkLoadError', message: 'network' }), 'fallback', 'a recoverable failure gets a fallback');
    truth(c, logLine({ name: 'Error', message: 'boom 12' }).startsWith('[tsbe] Error: boom'), 'the console line is prefixed and normalised');
    throws(c, () => createErrorLog(0), 'a zero log limit is rejected');
    throws(c, () => recordError(log, { name: 'E', message: 'x' }, -1), 'a negative time is rejected');
  },
});
