/**
 * Web core: retry and backoff.
 *
 * The policy is a value, the decision is a function, and the runner takes its
 * clock, its sleep and its jitter as arguments. That is what makes "retried
 * three times, waiting 400 ms then 900 ms" an assertion rather than a hope, and
 * it keeps a test from spending twelve seconds asleep.
 *
 * Backoff lives here rather than in the HTTP client because the socket also
 * needs it, and two copies of a jitter formula drift the moment one of them is
 * tuned. `http.ts` imports from this module; nothing here imports it back.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import { hash32 } from './_shared';

/* ---------------------------------------------------------------- policy */

export interface BackoffPolicy {
  /** Delay before the first retry. */
  baseMs: number;
  /** Ceiling for any computed delay. */
  maxMs: number;
  /** Multiplier per attempt; 2 is exponential, 1 is constant. */
  factor: number;
}

export const DEFAULT_BACKOFF: BackoffPolicy = { baseMs: 500, maxMs: 30_000, factor: 2 };

/**
 * How much of the window to randomise. Full jitter spreads every client across
 * the whole delay; equal jitter keeps half the delay fixed; none is useful only
 * for a single client that must not race anything.
 */
export type Jitter = 'full' | 'equal' | 'none';

export interface RetryBudget {
  /** Total attempts, including the first. */
  maxAttempts: number;
  /** Give up once this much wall time has passed, even with attempts left. */
  maxElapsedMs?: number;
  /** A server-supplied delay is honoured up to this ceiling. */
  maxDelayMs?: number;
}

export const DEFAULT_BUDGET: RetryBudget = { maxAttempts: 4, maxElapsedMs: 30_000, maxDelayMs: 60_000 };

/**
 * Delay before `attempt` (1-based, counting the first failure as attempt 1).
 * `unit` is a caller-supplied sample in [0, 1) so the result is reproducible.
 */
export function backoffDelay(policy: BackoffPolicy, attempt: number, unit = 0.5, jitter: Jitter = 'full'): number {
  if (!Number.isInteger(attempt) || attempt < 1) throw new RangeError('a backoff attempt is a positive whole number');
  if (!(policy.baseMs > 0)) throw new RangeError('a backoff base must be positive');
  if (!(policy.maxMs >= policy.baseMs)) throw new RangeError('a backoff ceiling cannot be below its base');
  if (!(policy.factor >= 1)) throw new RangeError('a backoff factor cannot be below one');
  if (!(unit >= 0 && unit < 1)) throw new RangeError('a jitter unit is in [0, 1)');
  const window = Math.min(policy.maxMs, policy.baseMs * Math.pow(policy.factor, attempt - 1));
  if (jitter === 'none') return Math.round(window);
  if (jitter === 'equal') return Math.round(window / 2 + (window / 2) * unit);
  return Math.round(window * (0.5 + unit / 2));
}

/** Deterministic unit sample per attempt, so a run is reproducible by default. */
export const jitterUnit = (attempt: number, seed = 'retry'): number => hash32(`${seed}:${attempt}`) / 0x100000000;

/* --------------------------------------------------------------- decision */

export type RetryStop = 'attempts' | 'elapsed' | 'permanent' | 'aborted';

export interface RetryAttempt {
  /** Failures so far, so the next attempt number is `failures + 1`. */
  failures: number;
  startedAt: number;
  /** When the next attempt may start, if one is already scheduled. */
  nextAt: number | null;
}

export type RetryDecision =
  | { retry: true; attempt: number; delayMs: number; at: number; fromRetryAfter: boolean }
  | { retry: false; reason: RetryStop; at: number };

export interface RetryContext {
  now: number;
  /** False for a failure the server will repeat, such as a 400. */
  retryable: boolean;
  /** Delay the server asked for, in milliseconds. */
  retryAfterMs?: number | null;
  policy?: BackoffPolicy;
  budget?: RetryBudget;
  jitter?: Jitter;
  /** Forces every jitter sample, for a check or a deterministic host. */
  unit?: number;
  aborted?: boolean;
}

export const newAttempt = (startedAt = 0): RetryAttempt => ({ failures: 0, startedAt, nextAt: null });

/**
 * Decides whether to try again. Order matters: an abort beats a permanent
 * error, a permanent error beats the budget, and the budget beats a scheduled
 * retry. A server's `Retry-After` replaces the computed wait but is still
 * clamped, because a hostile or mistaken header should not park a client for
 * a year.
 */
export function planRetry(attempt: RetryAttempt, context: RetryContext): RetryDecision {
  if (!(context.now >= 0)) throw new RangeError('a retry time cannot be negative');
  if (context.aborted === true) return { retry: false, reason: 'aborted', at: context.now };
  if (!context.retryable) return { retry: false, reason: 'permanent', at: context.now };
  const policy = context.policy ?? DEFAULT_BACKOFF;
  const budget = context.budget ?? DEFAULT_BUDGET;
  if (!Number.isInteger(budget.maxAttempts) || budget.maxAttempts < 1) throw new RangeError('a retry budget needs at least one attempt');
  const failures = attempt.failures + 1;
  if (failures >= budget.maxAttempts) return { retry: false, reason: 'attempts', at: context.now };
  const maxElapsed = budget.maxElapsedMs;
  if (maxElapsed !== undefined) {
    if (!(maxElapsed >= 0)) throw new RangeError('a retry time budget cannot be negative');
    const elapsed = context.now - attempt.startedAt;
    const computed = backoffDelay(policy, failures, context.unit ?? jitterUnit(failures), context.jitter ?? 'full');
    if (elapsed + computed > maxElapsed) return { retry: false, reason: 'elapsed', at: context.now };
  }
  const cap = budget.maxDelayMs ?? 60_000;
  const computed = backoffDelay(policy, failures, context.unit ?? jitterUnit(failures), context.jitter ?? 'full');
  const asked = context.retryAfterMs;
  const fromRetryAfter = typeof asked === 'number' && Number.isFinite(asked);
  const delayMs = fromRetryAfter ? Math.min(cap, Math.max(0, Math.round(asked))) : computed;
  return { retry: true, attempt: failures + 1, delayMs, at: context.now + delayMs, fromRetryAfter };
}

/** Applies a decision to the attempt record; a stop leaves it untouched. */
export function applyDecision(attempt: RetryAttempt, decision: RetryDecision): RetryAttempt {
  if (!decision.retry) return attempt;
  return { failures: attempt.failures + 1, startedAt: attempt.startedAt, nextAt: decision.at };
}

/* ----------------------------------------------------------------- runner */

export interface RetryRun<T> {
  ok: boolean;
  value: T | undefined;
  error: unknown;
  /** Attempts actually made, including the first. */
  attempts: number;
  /** Total time spent, from the injected clock. */
  elapsedMs: number;
  stop: RetryStop | null;
  /** Every delay the runner waited, in order. */
  waits: number[];
}

export interface RetryRunOptions<T> {
  operation: (attempt: number) => Promise<T> | T;
  /** Decides whether this particular failure is worth another attempt. */
  retryable: (error: unknown) => boolean;
  /** Delay the server asked for, if the failure carried one. */
  retryAfterMs?: (error: unknown) => number | null;
  policy?: BackoffPolicy;
  budget?: RetryBudget;
  jitter?: Jitter;
  now?: () => number;
  /** Injected so a check does not sleep; the host passes a real timer. */
  sleep?: (delayMs: number) => Promise<void>;
  onRetry?: (info: { attempt: number; delayMs: number; error: unknown }) => void;
  signal?: { aborted: boolean };
}

/**
 * Runs an operation with retries. A rejection that arrives after the budget is
 * spent, or after an abort, is returned rather than thrown: the caller asked
 * for a result, and a result includes the final failure.
 */
export async function runWithRetry<T>(options: RetryRunOptions<T>): Promise<RetryRun<T>> {
  const now = options.now ?? (() => 0);
  const sleep = options.sleep ?? (async () => undefined);
  const clock = { startedAt: now() };
  let attempt = newAttempt(clock.startedAt);
  const waits: number[] = [];
  let lastError: unknown;

  for (let round = 0; ; round++) {
    try {
      const value = await options.operation(round + 1);
      return { ok: true, value, error: undefined, attempts: round + 1, elapsedMs: now() - clock.startedAt, stop: null, waits };
    } catch (error) {
      lastError = error;
      const decision = planRetry(attempt, {
        now: now(),
        retryable: options.retryable(error),
        retryAfterMs: options.retryAfterMs?.(error) ?? null,
        ...(options.policy === undefined ? {} : { policy: options.policy }),
        ...(options.budget === undefined ? {} : { budget: options.budget }),
        ...(options.jitter === undefined ? {} : { jitter: options.jitter }),
        aborted: options.signal?.aborted === true,
      });
      if (!decision.retry) {
        return { ok: false, value: undefined, error: lastError, attempts: round + 1, elapsedMs: now() - clock.startedAt, stop: decision.reason, waits };
      }
      attempt = applyDecision(attempt, decision);
      waits.push(decision.delayMs);
      options.onRetry?.({ attempt: decision.attempt, delayMs: decision.delayMs, error });
      // The fake clock is advanced by the test's `now`; a real host's sleep
      // resolves after the timer, so both agree on elapsed time.
      await sleep(decision.delayMs);
      if (options.signal?.aborted === true) {
        return { ok: false, value: undefined, error: lastError, attempts: round + 1, elapsedMs: now() - clock.startedAt, stop: 'aborted', waits };
      }
    }
  }
}

/** Total attempts a budget allows, for an operator message. */
export const attemptBudget = (budget: RetryBudget = DEFAULT_BUDGET): number => budget.maxAttempts;

export const retryFeature = defineWebFeature({
  id: 26,
  key: 'retry-backoff',
  name: 'Retry logic: exponential backoff',
  area: 'core',
  api: ['planRetry', 'runWithRetry', 'backoffDelay', 'applyDecision', 'newAttempt', 'DEFAULT_BACKOFF', 'DEFAULT_BUDGET', 'jitterUnit'],
  boundary: 'pure',
  note: 'Clock, sleep and jitter are injected; the host supplies a real timer.',
  async check(c) {
    eq(c, backoffDelay(DEFAULT_BACKOFF, 1, 0.5), 375, 'the first delay is jittered around the base');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 2, 0.5), 750, 'and doubles');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 3, 0.5, 'none'), 2000, 'no jitter gives the exact exponential value');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 3, 0.5, 'equal'), 1500, 'equal jitter keeps half the window');
    eq(c, backoffDelay(DEFAULT_BACKOFF, 30, 0.5, 'none'), 30_000, 'the ceiling holds');
    eq(c, backoffDelay({ baseMs: 100, maxMs: 1000, factor: 1 }, 5, 0.5, 'none'), 100, 'a factor of one is constant');
    truth(c, jitterUnit(1) >= 0 && jitterUnit(1) < 1, 'the default jitter sample is a unit interval');
    eq(c, jitterUnit(4), jitterUnit(4), 'and is stable for one attempt');
    throws(c, () => backoffDelay(DEFAULT_BACKOFF, 0), 'attempt zero is rejected');
    throws(c, () => backoffDelay({ baseMs: 100, maxMs: 50, factor: 2 }, 1), 'a ceiling below the base is rejected');
    throws(c, () => backoffDelay(DEFAULT_BACKOFF, 1, 1), 'a unit of one is rejected');

    const first = planRetry(newAttempt(0), { now: 0, retryable: true, unit: 0.5 });
    eq(c, first.retry, true, 'a retryable failure is retried');
    if (first.retry) {
      eq(c, first.attempt, 2, 'as attempt two');
      eq(c, first.delayMs, 375, 'after the computed delay');
      eq(c, first.at, 375, 'at the computed time');
      eq(c, first.fromRetryAfter, false, 'not from a header');
    }
    const permanent = planRetry(newAttempt(0), { now: 0, retryable: false });
    eq(c, permanent.retry, false, 'a permanent failure is not retried');
    if (!permanent.retry) eq(c, permanent.reason, 'permanent', 'and says why');

    const asks = planRetry(newAttempt(0), { now: 0, retryable: true, retryAfterMs: 1200, unit: 0.5 });
    truth(c, asks.retry && asks.delayMs === 1200, 'a Retry-After delay replaces the computed one');
    truth(c, asks.retry && asks.fromRetryAfter, 'and is marked as such');
    const huge = planRetry(newAttempt(0), { now: 0, retryable: true, retryAfterMs: 5_000_000 });
    truth(c, huge.retry && huge.delayMs === 60_000, 'a hostile Retry-After is clamped');
    const zero = planRetry(newAttempt(0), { now: 0, retryable: true, retryAfterMs: -5 });
    truth(c, zero.retry && zero.delayMs === 0, 'a negative Retry-After becomes an immediate retry');

    const spent = planRetry(newAttempt(0), { now: 0, retryable: true, budget: { maxAttempts: 2 } });
    eq(c, spent.retry, true, 'the first failure still has one attempt left in a budget of two');
    const last = planRetry({ failures: 1, startedAt: 0, nextAt: null }, { now: 0, retryable: true, budget: { maxAttempts: 2 } });
    eq(c, last.retry, false, 'the second failure exhausts it');
    if (!last.retry) eq(c, last.reason, 'attempts', 'with an attempt reason');

    const slow = planRetry(newAttempt(0), { now: 29_900, retryable: true, budget: { maxAttempts: 5, maxElapsedMs: 30_000 } });
    eq(c, slow.retry, false, 'a retry that would pass the time budget is refused');
    if (!slow.retry) eq(c, slow.reason, 'elapsed', 'with an elapsed reason');
    eq(c, planRetry(newAttempt(0), { now: 0, retryable: true, aborted: true }).retry, false, 'an abort stops immediately');
    const aborted = planRetry(newAttempt(0), { now: 0, retryable: true, aborted: true });
    if (!aborted.retry) eq(c, aborted.reason, 'aborted', 'with an abort reason');

    const applied = applyDecision(newAttempt(0), { retry: true, attempt: 2, delayMs: 100, at: 100, fromRetryAfter: false });
    eq(c, applied.failures, 1, 'a retry records the failure');
    eq(c, applied.startedAt, 0, 'and keeps the start time');
    eq(c, applied.nextAt, 100, 'and the scheduled time');
    eq(c, applyDecision(applied, { retry: false, reason: 'attempts', at: 200 }).failures, 1, 'a stop does not record another failure');
    throws(c, () => planRetry(newAttempt(0), { now: 0, retryable: true, budget: { maxAttempts: 0 } }), 'a zero-attempt budget is rejected');

    // A clock that advances only when the runner "sleeps".
    let clock = 0;
    const sleep = async (delayMs: number): Promise<void> => {
      clock += delayMs;
    };
    let calls = 0;
    const succeeded = await runWithRetry<string>({
      operation: () => {
        calls++;
        if (calls < 3) throw new Error(`fail ${calls}`);
        return Promise.resolve('ok');
      },
      retryable: () => true,
      now: () => clock,
      sleep,
    });
    eq(c, succeeded.ok, true, 'a runner returns once the operation succeeds');
    eq(c, succeeded.value, 'ok', 'with its value');
    eq(c, succeeded.attempts, 3, 'after three attempts');
    eq(c, succeeded.waits.length, 2, 'with two waits');
    eq(c, succeeded.elapsedMs, (succeeded.waits[0] ?? 0) + (succeeded.waits[1] ?? 0), 'and the elapsed time matching the waits');

    const stopped = await runWithRetry<string>({
      operation: () => Promise.reject(new Error('down')),
      retryable: () => true,
      now: () => clock,
      sleep,
      budget: { maxAttempts: 3 },
    });
    eq(c, stopped.ok, false, 'a permanent outage ends the run');
    eq(c, stopped.attempts, 3, 'after exactly the budgeted attempts');
    eq(c, stopped.stop, 'attempts', 'with an attempt stop reason');
    eq(c, stopped.waits.length, 2, 'and one fewer wait than attempts');

    const refused = await runWithRetry<string>({
      operation: () => Promise.reject(new Error('400')),
      retryable: () => false,
      now: () => clock,
      sleep,
    });
    eq(c, refused.attempts, 1, 'a permanent failure is attempted once');
    eq(c, refused.stop, 'permanent', 'and stops on the classification');

    const header = await runWithRetry<string>({
      operation: () => Promise.reject(new Error('429')),
      retryable: () => true,
      retryAfterMs: () => 250,
      now: () => clock,
      sleep,
      budget: { maxAttempts: 2 },
    });
    eq(c, header.waits, [250], 'a Retry-After delay is the one waited');
    eq(c, header.elapsedMs, 250, 'and is counted in elapsed time');

    const seen: number[] = [];
    await runWithRetry<string>({
      operation: () => Promise.reject(new Error('x')),
      retryable: () => true,
      now: () => clock,
      sleep,
      budget: { maxAttempts: 2 },
      onRetry: (info) => seen.push(info.attempt),
    });
    eq(c, seen, [2], 'the retry callback names the next attempt');

    const aborting = { aborted: true };
    const abortedRun = await runWithRetry<string>({
      operation: () => Promise.reject(new Error('x')),
      retryable: () => true,
      now: () => clock,
      sleep,
      signal: aborting,
    });
    eq(c, abortedRun.stop, 'aborted', 'an aborted signal stops a run');
  },
});
