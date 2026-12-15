/**
 * Web core: logging.
 *
 * A log line is JSON, written through a sink the host supplies. Two decisions
 * are worth stating because they are not the obvious ones. Fields are nested
 * under `fields` rather than flattened, so a field called `level` cannot
 * overwrite the level. And redaction happens on the way in, not on the way out:
 * a value that never enters the buffer cannot be printed by a later mistake.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import { isPlainObject, isSensitiveKey, stableJson, truncateText, utf8Length } from './_shared';

export type LogLevel = 'debug' | 'info' | 'warn' | 'error';

export const LEVELS: readonly LogLevel[] = ['debug', 'info', 'warn', 'error'];

const WEIGHT: Record<LogLevel, number> = { debug: 10, info: 20, warn: 30, error: 40 };

export const isLogLevel = (value: string): value is LogLevel => (LEVELS as readonly string[]).includes(value);

/** Whether a message at `level` should be written when the threshold is `threshold`. */
export function shouldLog(threshold: LogLevel, level: LogLevel): boolean {
  if (!isLogLevel(threshold) || !isLogLevel(level)) throw new Error('not a log level');
  return WEIGHT[level] >= WEIGHT[threshold];
}

export interface LogRecord {
  time: number;
  level: LogLevel;
  message: string;
  fields: Record<string, unknown>;
}

/** Where lines go. The host decides: console, a buffer, a socket. */
export interface LogSink {
  write(line: string): void;
}

export interface Logger {
  readonly level: LogLevel;
  child(fields: Record<string, unknown>): Logger;
  debug(message: string, fields?: Record<string, unknown>): void;
  info(message: string, fields?: Record<string, unknown>): void;
  warn(message: string, fields?: Record<string, unknown>): void;
  error(message: string, fields?: Record<string, unknown>): void;
  /** Writes at the given level; used when the level is data, not code. */
  log(level: LogLevel, message: string, fields?: Record<string, unknown>): void;
}

export interface LoggerOptions {
  level?: LogLevel;
  fields?: Record<string, unknown>;
  sink: LogSink;
  now?: () => number;
  /** Per-field string budget; a stack trace should be capped before storage. */
  maxFieldBytes?: number;
}

const MAX_DEPTH = 4;
const MAX_ARRAY = 20;

/**
 * Recursive redaction and truncation. Depth and array limits are part of the
 * contract, not a precaution: a cyclic-ish payload or a thousand-element array
 * turns one log line into a megabyte.
 */
export function redactFields(value: unknown, maxFieldBytes = 500, depth = 0): unknown {
  if (typeof value === 'string') return truncateText(value, maxFieldBytes);
  if (typeof value === 'number' || typeof value === 'boolean' || value === null) return value;
  if (typeof value === 'undefined') return undefined;
  if (depth >= MAX_DEPTH) return '[depth]';
  if (Array.isArray(value)) return value.slice(0, MAX_ARRAY).map((item) => redactFields(item, maxFieldBytes, depth + 1));
  if (value instanceof Error) return errorFields(value, maxFieldBytes);
  if (!isPlainObject(value)) return String(value);
  const out: Record<string, unknown> = {};
  for (const [key, item] of Object.entries(value)) {
    if (isSensitiveKey(key)) {
      out[key] = '[redacted]';
      continue;
    }
    const cleaned = redactFields(item, maxFieldBytes, depth + 1);
    if (cleaned !== undefined) out[key] = cleaned;
  }
  return out;
}

/** An error as fields: name, message and a capped stack, nothing else. */
export function errorFields(error: unknown, maxFieldBytes = 500): Record<string, unknown> {
  if (error instanceof Error) {
    return {
      name: error.name,
      message: truncateText(error.message, maxFieldBytes),
      ...(error.stack === undefined ? {} : { stack: truncateText(error.stack, maxFieldBytes * 4) }),
    };
  }
  return { name: 'NonError', message: truncateText(String(error), maxFieldBytes) };
}

/**
 * A deterministic line: keys sorted, so two runs diff cleanly and a test can
 * compare strings rather than parse and re-serialise.
 */
export function formatRecord(record: LogRecord): string {
  if (record.message.trim() === '') throw new Error('a log message cannot be empty');
  return stableJson({
    time: record.time,
    level: record.level,
    message: record.message,
    fields: record.fields,
  });
}

export function createLogger(options: LoggerOptions): Logger {
  const level = options.level ?? 'info';
  if (!isLogLevel(level)) throw new Error(`not a log level: ${level}`);
  const maxFieldBytes = options.maxFieldBytes ?? 500;
  if (!(maxFieldBytes > 0)) throw new RangeError('a field byte budget must be positive');
  const now = options.now ?? (() => 0);
  const base = redactFields(options.fields ?? {}, maxFieldBytes) as Record<string, unknown>;

  const build = (threshold: LogLevel, fields: Record<string, unknown>): Logger => ({
    level: threshold,
    child(extra) {
      const merged = { ...fields, ...(redactFields(extra, maxFieldBytes) as Record<string, unknown>) };
      return build(threshold, merged);
    },
    debug: (message, extra) => emit(threshold, fields, 'debug', message, extra),
    info: (message, extra) => emit(threshold, fields, 'info', message, extra),
    warn: (message, extra) => emit(threshold, fields, 'warn', message, extra),
    error: (message, extra) => emit(threshold, fields, 'error', message, extra),
    log: (at, message, extra) => emit(threshold, fields, at, message, extra),
  });

  const emit = (threshold: LogLevel, fields: Record<string, unknown>, at: LogLevel, message: string, extra?: Record<string, unknown>): void => {
    if (!shouldLog(threshold, at)) return;
    const merged = extra === undefined ? fields : { ...fields, ...(redactFields(extra, maxFieldBytes) as Record<string, unknown>) };
    // A message can carry a secret by accident too; it gets the same budget.
    const record: LogRecord = { time: now(), level: at, message: truncateText(message, maxFieldBytes), fields: merged };
    options.sink.write(formatRecord(record));
  };

  return build(level, base);
}

/* ------------------------------------------------------------------ sinks */

export interface BufferSink extends LogSink {
  entries(): LogRecord[];
  lines(): string[];
  counts(): Record<LogLevel, number>;
  dropped(): number;
  clear(): void;
}

/**
 * A bounded sink for the browser: the newest `limit` records are kept and the
 * rest are counted as dropped, so a render loop degrades into a number rather
 * than into an out-of-memory tab.
 */
export function createBufferSink(limit = 200): BufferSink {
  if (!Number.isInteger(limit) || limit < 1) throw new RangeError('a buffer limit is a positive whole number');
  let kept: LogRecord[] = [];
  let dropped = 0;
  const tally: Record<LogLevel, number> = { debug: 0, info: 0, warn: 0, error: 0 };
  return {
    write(line) {
      let record: LogRecord;
      try {
        record = JSON.parse(line) as LogRecord;
      } catch {
        throw new Error('a sink was given a line that is not JSON');
      }
      if (!isLogLevel(record.level)) throw new Error('a sink received a record with no level');
      tally[record.level] += 1;
      kept = [...kept, record];
      if (kept.length > limit) {
        dropped += kept.length - limit;
        kept = kept.slice(-limit);
      }
    },
    entries: () => kept,
    lines: () => kept.map(formatRecord),
    counts: () => ({ ...tally }),
    dropped: () => dropped,
    clear: () => {
      kept = [];
      dropped = 0;
    },
  };
}

/** A sink that forwards formatted lines to a function, for a host console. */
export const createFunctionSink = (write: (line: string) => void): LogSink => ({ write });

/** Total bytes of a set of records, for a "how big is my log" answer. */
export const recordsBytes = (records: readonly LogRecord[]): number => records.reduce((total, record) => total + utf8Length(formatRecord(record)), 0);

export const loggingFeature = defineWebFeature({
  id: 30,
  key: 'logging',
  name: 'Logging',
  area: 'core',
  api: ['createLogger', 'createBufferSink', 'redactFields', 'errorFields', 'formatRecord', 'shouldLog', 'createFunctionSink'],
  boundary: 'pure',
  note: 'Lines are JSON written to a host-supplied sink; nothing here chooses console or storage.',
  check(c) {
    eq(c, shouldLog('info', 'warn'), true, 'a warn passes an info threshold');
    eq(c, shouldLog('warn', 'info'), false, 'an info does not pass a warn threshold');
    eq(c, shouldLog('debug', 'debug'), true, 'the threshold level itself passes');
    throws(c, () => shouldLog('trace' as LogLevel, 'info'), 'an unknown threshold is rejected');

    const sink = createBufferSink(10);
    const logger = createLogger({ level: 'info', sink, now: () => 1000, fields: { app: 'empires' } });
    logger.debug('not written', { detail: true });
    eq(c, sink.entries().length, 0, 'a debug line is filtered by the info threshold');
    logger.info('realm opened', { realm: 'Macedon', turn: 2 });
    eq(c, sink.entries().length, 1, 'an info line is written');
    const entry = sink.entries()[0] as LogRecord;
    eq(c, entry.time, 1000, 'the injected clock stamps the line');
    eq(c, entry.level, 'info', 'with its level');
    eq(c, entry.fields.app, 'empires', 'bound fields are included');
    eq(c, entry.fields.realm, 'Macedon', 'and per-line fields');
    eq(c, entry.fields.turn, 2, 'including numbers');
    truth(c, sink.lines()[0]?.startsWith('{"fields":') === true, 'the line is canonical JSON with sorted keys');
    truth(c, sink.lines()[0]?.includes('"level":"info"') === true, 'and carries the level');

    const parsed = JSON.parse(sink.lines()[0] ?? '{}') as { fields: Record<string, unknown> };
    eq(c, parsed.fields.level, undefined, 'a field named level cannot overwrite the record level');
    logger.info('collision', { level: 'fake', message: 'fake' });
    const collision = sink.entries()[1] as LogRecord;
    eq(c, collision.level, 'info', 'the real level survives a colliding field');
    eq(c, collision.message, 'collision', 'and so does the real message');

    logger.warn('slow request', { ms: 900 });
    logger.error('request failed', { error: new Error('boom') });
    eq(c, sink.counts().warn, 1, 'counts are kept per level');
    eq(c, sink.counts().error, 1, 'for errors too');
    const failed = sink.entries()[3] as LogRecord;
    eq(c, (failed.fields.error as { name: string }).name, 'Error', 'an error is serialised as fields');
    eq(c, (failed.fields.error as { message: string }).message, 'boom', 'with its message');

    const child = logger.child({ requestId: 'r-1' });
    child.info('child line');
    const childEntry = sink.entries()[4] as LogRecord;
    eq(c, childEntry.fields.app, 'empires', 'a child keeps its parent bindings');
    eq(c, childEntry.fields.requestId, 'r-1', 'and adds its own');
    const grandchild = child.child({ app: 'other' });
    grandchild.info('grandchild line');
    eq(c, (sink.entries()[5] as LogRecord).fields.app, 'other', 'a nearer binding wins');

    const quiet = createLogger({ level: 'error', sink });
    quiet.info('ignored');
    quiet.error('kept');
    eq(c, quiet.level, 'error', 'a logger reports its threshold');
    eq(c, sink.entries().length, 7, 'only the error from the quiet logger is written');

    const secrets = createBufferSink(5);
    createLogger({ sink: secrets, now: () => 0 }).info('login', {
      user: 'ada',
      password: 'hunter2',
      authorization: 'Bearer abc',
      nested: { sessionToken: 't', visible: 'yes' },
      list: [{ apiKey: 'k' }],
    });
    const secretLine = secrets.lines()[0] ?? '';
    truth(c, secretLine.includes('hunter2') === false, 'a password is redacted');
    truth(c, secretLine.includes('Bearer abc') === false, 'so is an authorization header');
    truth(c, secretLine.includes('"t"') === false, 'and a nested token');
    truth(c, secretLine.includes('ada'), 'while ordinary fields survive');
    truth(c, secretLine.includes('"visible":"yes"'), 'including nested ones');
    truth(c, secretLine.includes('[redacted]'), 'the redaction is visible rather than silent');

    const deep = redactFields({ a: { b: { c: { d: { e: 1 } } } } }) as { a: { b: { c: { d: unknown } } } };
    eq(c, deep.a.b.c.d, '[depth]', 'a too-deep payload is cut at the depth limit');
    eq(c, (redactFields({ list: Array.from({ length: 50 }, (_, index) => index) }) as { list: number[] }).list.length, 20, 'a long array is capped');
    eq(c, (redactFields({ text: 'x'.repeat(2000) }) as { text: string }).text.length <= 501, true, 'a long string is truncated');
    eq(c, redactFields({ ok: undefined, keep: 1 }), { keep: 1 }, 'undefined fields are dropped');

    const ring = createBufferSink(2);
    const writer = createLogger({ sink: ring, now: () => 0 });
    for (let index = 0; index < 5; index++) writer.info(`line ${index}`);
    eq(c, ring.entries().length, 2, 'the ring keeps only its limit');
    eq(c, ring.dropped(), 3, 'and counts what it dropped');
    eq(c, ring.entries()[1]?.message, 'line 4', 'keeping the newest');
    eq(c, ring.counts().info, 5, 'while every written line is still counted');
    ring.clear();
    eq(c, ring.entries().length, 0, 'clearing empties the ring');

    const lines: string[] = [];
    const forwarded = createLogger({ sink: createFunctionSink((line) => lines.push(line)), now: () => 5 });
    forwarded.info('through a function');
    eq(c, lines.length, 1, 'a function sink receives the line');
    truth(c, (lines[0] ?? '').includes('through a function'), 'with its message');
    truth(c, recordsBytes(ring.entries()) >= 0, 'records can be measured in bytes');

    eq(c, errorFields('plain failure'), { name: 'NonError', message: 'plain failure' }, 'a non-error failure is still described');
    eq(c, errorFields(new Error('x')).name, 'Error', 'an error keeps its name');
    throws(c, () => formatRecord({ time: 0, level: 'info', message: '  ', fields: {} }), 'an empty message is rejected');
    throws(c, () => createLogger({ level: 'verbose' as LogLevel, sink }), 'an unknown level is rejected');
    throws(c, () => createBufferSink(0), 'a zero buffer limit is rejected');
    throws(c, () => createBufferSink(1).write('not json'), 'a buffer sink rejects a line that is not JSON');
  },
});
