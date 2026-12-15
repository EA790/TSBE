/**
 * TSBE feature contract.
 *
 * Every module in `games/` declares exactly one feature: its metadata, its
 * public API surface, and a deterministic self-check. The lab and the headless
 * runner execute the checks, so "implemented" is a measured state rather than a
 * claim. Nothing here touches the DOM, the clock or the filesystem.
 */

export type FeatureGroup = 'core' | 'systems' | 'narrative' | 'ui' | 'battle' | 'world' | '3d';

export interface Feature {
  /** Stable number from the phase-1 feature list (1..70). */
  id: number;
  /** Short machine key, e.g. `physics`. */
  key: string;
  name: string;
  group: FeatureGroup;
  /** Public methods, listed in the lab so the surface is visible. */
  api: readonly string[];
  check(c: Check): void | Promise<void>;
}

export type Check = (label: string, pass: boolean) => void;

export interface CheckResult {
  id: number;
  key: string;
  name: string;
  group: FeatureGroup;
  api: readonly string[];
  /** Number of assertions the feature ran, whether they passed or not. */
  checks: number;
  ok: boolean;
  failures: string[];
}

function fmt(value: unknown): string {
  if (typeof value === 'number') return Number.isInteger(value) ? String(value) : value.toFixed(4);
  if (typeof value === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(fmt).join(',')}]`;
  if (value && typeof value === 'object') return JSON.stringify(value);
  return String(value);
}

/** Exact comparison; objects are compared structurally by JSON form. */
export function eq<T>(c: Check, actual: T, expected: T, label: string): void {
  const same =
    actual === expected ||
    (typeof actual === 'object' &&
      actual !== null &&
      JSON.stringify(actual) === JSON.stringify(expected));
  c(`${label}: got ${fmt(actual)}, want ${fmt(expected)}`, same);
}

/** Numeric comparison within `eps`. */
export function near(
  c: Check,
  actual: number,
  expected: number,
  label: string,
  eps = 1e-6,
): void {
  c(`${label}: ${fmt(actual)} not within ${eps} of ${fmt(expected)}`, Math.abs(actual - expected) <= eps);
}

export function truth(c: Check, value: boolean, label: string): void {
  c(label, value === true);
}

export function throws(c: Check, fn: () => unknown, label: string): void {
  let threw = false;
  try {
    fn();
  } catch {
    threw = true;
  }
  c(`${label}: expected a throw`, threw);
}

/** Runs a feature's checks, converting a throw or rejection into a failure. */
export async function runFeature(feature: Feature): Promise<CheckResult> {
  const failures: string[] = [];
  let checks = 0;
  const c: Check = (label, pass) => {
    checks += 1;
    if (!pass) failures.push(label);
  };
  try {
    await feature.check(c);
  } catch (err) {
    failures.push(`threw: ${err instanceof Error ? err.message : String(err)}`);
  }
  return {
    id: feature.id,
    key: feature.key,
    name: feature.name,
    group: feature.group,
    api: feature.api,
    checks,
    ok: failures.length === 0,
    failures,
  };
}
