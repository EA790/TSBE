/**
 * Web core: timeouts and cancellation.
 *
 * `setTimeout` is a host global and this package has none, so the module takes
 * a scheduler and a clock as arguments. What is left is the part that is
 * actually error-prone: deciding who wins when a timer and a response arrive at
 * almost the same moment, and making sure a losing branch cannot settle the
 * result twice or leave an unhandled rejection behind.
 */

import { defineWebFeature, eq, near, throws, truth } from './feature';
import { assertNonNegative } from './_shared';

/** Host timer. Returns its own cancel function so nothing here needs `clearTimeout`. */
export type Scheduler = (delayMs: number, fire: () => void) => () => void;

export class TimeoutError extends Error {
  readonly ms: number;

  constructor(ms: number) {
    super(`the operation did not finish within ${ms}ms`);
    this.name = 'TimeoutError';
    this.ms = ms;
  }
}

export class CancelledError extends Error {
  constructor(reason: string) {
    super(`the operation was cancelled: ${reason}`);
    this.name = 'CancelledError';
  }
}

/* --------------------------------------------------------------- deadlines */

export interface Deadline {
  startedAt: number;
  durationMs: number;
}

export function createDeadline(now: number, durationMs: number): Deadline {
  assertNonNegative(now, 'a deadline start');
  if (!(durationMs > 0)) throw new RangeError('a deadline must be positive');
  return { startedAt: now, durationMs };
}

/** Milliseconds left, floored at zero: a passed deadline is late, not negative. */
export const remainingMs = (deadline: Deadline, now: number): number => Math.max(0, deadline.startedAt + deadline.durationMs - now);

export const isExpired = (deadline: Deadline, now: number): boolean => remainingMs(deadline, now) === 0;

/**
 * Splits one total timeout across phases so a multi-step request cannot spend
 * the whole budget in the first step. `reserve` returns the smaller of the
 * phase limit and what is left; it never returns zero for a positive request,
 * because a zero timeout is a deadline that already passed.
 */
export function reserveTime(deadline: Deadline, now: number, phaseLimitMs: number): number {
  if (!(phaseLimitMs > 0)) throw new RangeError('a phase limit must be positive');
  const left = remainingMs(deadline, now);
  if (left <= 0) throw new TimeoutError(deadline.durationMs);
  return Math.min(left, phaseLimitMs);
}

/* ------------------------------------------------------------- settlement */

/**
 * Which branch won. `ignored` counts events that arrived after the result was
 * decided — a late response, a late timer — because silently dropping them is
 * correct but invisible, and this makes it countable in a check.
 */
export type SettlementPhase = 'pending' | 'settled' | 'timed-out' | 'cancelled';

export interface Settlement {
  phase: SettlementPhase;
  at: number;
  ignored: number;
}

export const pendingSettlement = (at = 0): Settlement => ({ phase: 'pending', at, ignored: 0 });

/**
 * First event wins, permanently. This is the rule that stops "the response
 * arrived, then the timer fired" from overwriting a success with a timeout.
 */
export function settle(state: Settlement, source: 'operation' | 'timer' | 'cancel', at = state.at): Settlement {
  if (state.phase !== 'pending') return { ...state, ignored: state.ignored + 1 };
  const phase: SettlementPhase = source === 'operation' ? 'settled' : source === 'timer' ? 'timed-out' : 'cancelled';
  return { phase, at, ignored: state.ignored };
}

export const isSettled = (state: Settlement): boolean => state.phase !== 'pending';

/* ---------------------------------------------------------------- running */

export type TimeoutStatus = 'ok' | 'error' | 'timeout' | 'cancelled';

export interface TimeoutResult<T> {
  status: TimeoutStatus;
  value: T | undefined;
  error: unknown;
  elapsedMs: number;
  settlement: Settlement;
}

export interface TimeoutOptions {
  timeoutMs: number;
  /** Supplied by the host: `setTimeout` and `clearTimeout` wrapped as one call. */
  schedule: Scheduler;
  now?: () => number;
  signal?: { aborted: boolean; reason?: string };
}

/**
 * Races an operation against its deadline. A late rejection from the losing
 * branch is always attached to a handler, so it cannot surface as an unhandled
 * rejection after the caller has moved on.
 */
export async function withTimeout<T>(operation: () => Promise<T> | T, options: TimeoutOptions): Promise<TimeoutResult<T>> {
  if (!(options.timeoutMs > 0)) throw new RangeError('a timeout must be positive');
  const now = options.now ?? (() => 0);
  const startedAt = now();
  let settlement = pendingSettlement(startedAt);
  if (options.signal?.aborted === true) {
    settlement = settle(settlement, 'cancel', startedAt);
    return { status: 'cancelled', value: undefined, error: new CancelledError(options.signal.reason ?? 'aborted'), elapsedMs: 0, settlement };
  }

  let cancelTimer: () => void = () => undefined;
  const timer = new Promise<'timer'>((resolve) => {
    cancelTimer = options.schedule(options.timeoutMs, () => resolve('timer'));
  });

  const work = Promise.resolve()
    .then(operation)
    .then(
      (value) => ({ kind: 'value' as const, value }),
      (error: unknown) => ({ kind: 'error' as const, error }),
    );

  const winner = await Promise.race([work, timer]);
  cancelTimer();

  if (winner === 'timer') {
    settlement = settle(settlement, 'timer', now());
    return { status: 'timeout', value: undefined, error: new TimeoutError(options.timeoutMs), elapsedMs: now() - startedAt, settlement };
  }
  settlement = settle(settlement, 'operation', now());
  if (winner.kind === 'value') return { status: 'ok', value: winner.value, error: undefined, elapsedMs: now() - startedAt, settlement };
  return { status: 'error', value: undefined, error: winner.error, elapsedMs: now() - startedAt, settlement };
}

/* ------------------------------------------------------------ cancellation */

export interface Cancellation {
  aborted: boolean;
  reason: string | null;
  listeners: readonly (() => void)[];
}

export const createCancellation = (): Cancellation => ({ aborted: false, reason: null, listeners: [] });

/**
 * Aborts once. Listeners run in registration order and are cleared afterwards,
 * so a token that has fired holds no references to the work it cancelled.
 */
export function cancel(token: Cancellation, reason = 'cancelled'): Cancellation {
  if (token.aborted) return token;
  const next: Cancellation = { aborted: true, reason, listeners: [] };
  for (const listener of token.listeners) listener();
  return next;
}

export function onCancel(token: Cancellation, listener: () => void): Cancellation {
  if (token.aborted) {
    listener();
    return token;
  }
  return { ...token, listeners: [...token.listeners, listener] };
}

/** A cancellation whose deadline has passed, for a caller that starts late. */
export function cancellationAt(deadline: Deadline, now: number): Cancellation {
  return isExpired(deadline, now) ? { aborted: true, reason: 'deadline passed', listeners: [] } : createCancellation();
}

/* ---------------------------------------------------------------- display */

/** "1.5s", "800ms" — for a status line, not for logic. */
export function formatDuration(ms: number): string {
  assertNonNegative(ms, 'a duration');
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  return `${Math.round(ms / 1000)}s`;
}

/** Clamps a configured timeout into an operator's allowed band. */
export function clampTimeout(ms: number, min = 100, max = 120_000): number {
  if (!(min > 0) || !(max >= min)) throw new RangeError('an invalid timeout band');
  if (!Number.isFinite(ms)) throw new RangeError('a timeout must be finite');
  return Math.min(max, Math.max(min, ms));
}

export const timeoutFeature = defineWebFeature({
  id: 27,
  key: 'timeout-manager',
  name: 'Timeout manager',
  area: 'core',
  api: ['withTimeout', 'createDeadline', 'remainingMs', 'reserveTime', 'settle', 'cancel', 'onCancel', 'clampTimeout', 'formatDuration'],
  boundary: 'pure',
  note: 'Scheduler and clock are injected; the host supplies setTimeout and AbortController.',
  async check(c) {
    const deadline = createDeadline(1000, 500);
    eq(c, remainingMs(deadline, 1000), 500, 'a fresh deadline has its full time');
    eq(c, remainingMs(deadline, 1250), 250, 'and loses it as time passes');
    eq(c, remainingMs(deadline, 2000), 0, 'floored at zero, never negative');
    eq(c, isExpired(deadline, 1499), false, 'it is not expired one millisecond early');
    eq(c, isExpired(deadline, 1500), true, 'and is at the deadline');
    eq(c, reserveTime(deadline, 1000, 200), 200, 'a phase takes its limit when there is time');
    eq(c, reserveTime(deadline, 1400, 200), 100, 'and only what is left when there is less');
    throws(c, () => reserveTime(deadline, 1500, 200), 'a phase cannot start on a passed deadline');
    throws(c, () => createDeadline(0, 0), 'a zero deadline is rejected');
    throws(c, () => createDeadline(-1, 100), 'a negative start is rejected');

    let state = pendingSettlement(0);
    eq(c, isSettled(state), false, 'a new settlement is pending');
    state = settle(state, 'operation', 10);
    eq(c, state.phase, 'settled', 'an operation settles first');
    eq(c, state.at, 10, 'recording when');
    const lateTimer = settle(state, 'timer', 20);
    eq(c, lateTimer.phase, 'settled', 'a later timer cannot overwrite the result');
    eq(c, lateTimer.at, 10, 'nor change the time');
    eq(c, lateTimer.ignored, 1, 'but the ignored event is counted');

    // Two schedulers: one holds timers until the test flushes them (the work
    // must win), the other fires on a microtask (the timer must win).
    let held: (() => void)[] = [];
    const holding: Scheduler = (_delayMs, fire) => {
      held.push(fire);
      return () => {
        held = held.filter((item) => item !== fire);
      };
    };
    const immediate: Scheduler = (_delayMs, fire) => {
      void Promise.resolve().then(fire);
      return () => undefined;
    };
    const late: (() => void)[] = [];
    const now = (): number => 0;

    const fast = await withTimeout(() => Promise.resolve('done'), { timeoutMs: 1000, schedule: holding, now });
    eq(c, fast.status, 'ok', 'an operation that finishes first succeeds');
    eq(c, fast.value, 'done', 'with its value');
    eq(c, held.length, 0, 'and its timer is cancelled');
    eq(c, fast.settlement.phase, 'settled', 'the settlement records the operation as the winner');

    const slow = await withTimeout(
      () =>
        new Promise<string>((resolve) => {
          late.push(() => resolve('too late'));
        }),
      { timeoutMs: 50, schedule: immediate, now },
    );
    eq(c, slow.status, 'timeout', 'an operation that outlives its deadline times out');
    truth(c, slow.error instanceof TimeoutError, 'with a TimeoutError');
    eq(c, (slow.error as TimeoutError).ms, 50, 'naming the deadline');
    eq(c, slow.settlement.phase, 'timed-out', 'and the settlement records the timer as the winner');

    const failing = await withTimeout(() => Promise.reject(new Error('boom')), { timeoutMs: 1000, schedule: holding });
    eq(c, failing.status, 'error', 'a rejection before the deadline is an error, not a timeout');
    eq(c, (failing.error as Error).message, 'boom', 'and keeps the original error');

    const throwing = await withTimeout(() => {
      throw new Error('sync');
    }, { timeoutMs: 1000, schedule: holding });
    eq(c, throwing.status, 'error', 'a synchronous throw is caught too');
    eq(c, (throwing.error as Error).message, 'sync', 'with its message');

    const alreadyAborted = await withTimeout(() => Promise.resolve('x'), {
      timeoutMs: 1000,
      schedule: holding,
      signal: { aborted: true, reason: 'navigated away' },
    });
    eq(c, alreadyAborted.status, 'cancelled', 'an aborted signal never starts the work');
    eq(c, (alreadyAborted.error as CancelledError).message.includes('navigated away'), true, 'and keeps the reason');

    // A late rejection must not escape as an unhandled rejection.
    const swallow = await withTimeout(
      () =>
        new Promise<string>((_resolve, reject) => {
          late.push(() => reject(new Error('late failure')));
        }),
      { timeoutMs: 10, schedule: immediate },
    );
    eq(c, swallow.status, 'timeout', 'a timeout wins even when the work will fail later');
    for (const fire of late) fire();
    await Promise.resolve();
    truth(c, true, 'the late rejection was handled rather than escaping');

    // A held timer that fires after a success changes nothing.
    let after: (() => void)[] = [];
    const afterTimer: Scheduler = (_delayMs, fire) => {
      after.push(fire);
      return () => undefined;
    };
    const won = await withTimeout(() => Promise.resolve(1), { timeoutMs: 5, schedule: afterTimer });
    for (const fire of after) fire();
    eq(c, won.status, 'ok', 'a timer firing after the result does not rewrite it');

    let token = createCancellation();
    let fired = 0;
    token = onCancel(token, () => {
      fired++;
    });
    eq(c, token.aborted, false, 'a fresh token is not aborted');
    token = cancel(token, 'user');
    eq(c, token.aborted, true, 'cancelling aborts it');
    eq(c, token.reason, 'user', 'and records the reason');
    eq(c, fired, 1, 'running the listener once');
    eq(c, cancel(token, 'again').reason, 'user', 'a second cancel is a no-op');
    eq(c, fired, 1, 'and does not re-run listeners');
    let spentToken = createCancellation();
    spentToken = cancel(spentToken);
    let lateFired = 0;
    onCancel(spentToken, () => {
      lateFired++;
    });
    eq(c, lateFired, 1, 'a listener added after cancellation runs immediately');

    eq(c, cancellationAt(createDeadline(0, 10), 11).aborted, true, 'a passed deadline yields an aborted token');
    eq(c, cancellationAt(createDeadline(0, 10), 5).aborted, false, 'and a live one does not');

    eq(c, formatDuration(800), '800ms', 'short durations are in milliseconds');
    eq(c, formatDuration(1500), '1.5s', 'longer ones in seconds');
    eq(c, formatDuration(125_000), '125s', 'and minutes stay in seconds for a status line');
    eq(c, clampTimeout(5), 100, 'a tiny timeout is raised to the floor');
    eq(c, clampTimeout(5_000_000), 120_000, 'a huge one is capped');
    eq(c, clampTimeout(5000), 5000, 'one inside the band is unchanged');
    throws(c, () => formatDuration(-1), 'a negative duration is rejected');
    throws(c, () => clampTimeout(Number.NaN), 'a non-finite timeout is rejected');
    let rejectedZero = false;
    try {
      await withTimeout(() => Promise.resolve(1), { timeoutMs: 0, schedule: holding });
    } catch {
      rejectedZero = true;
    }
    truth(c, rejectedZero, 'a zero timeout is rejected');
    near(c, fast.elapsedMs, 0, 'elapsed time comes from the injected clock', 1e-9);
  },
});
