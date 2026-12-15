/**
 * Web core: environment configuration.
 *
 * Configuration is read once, validated all at once, and then trusted. Two
 * rules shape the design. First, every problem is reported in a single pass:
 * an operator fixing a deploy should not discover the second typo after the
 * first restart. Second, an error message names the key and never the value,
 * because the value of a misconfigured `SESSION_SECRET` is exactly the thing
 * that must not reach a log line.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import { isPlainObject } from './_shared';
import { parseUrl } from './url';

export type EnvName = 'development' | 'test' | 'staging' | 'production';

export const ENV_NAMES: readonly EnvName[] = ['development', 'test', 'staging', 'production'];

export function assertEnvName(value: string): EnvName {
  if (!(ENV_NAMES as readonly string[]).includes(value)) throw new Error(`not an environment: ${value}`);
  return value as EnvName;
}

/** A production environment is the only one where debug affordances are unsafe. */
export const isProduction = (name: EnvName): boolean => name === 'production';

/* ---------------------------------------------------------------- schema */

export type FieldKind = 'string' | 'number' | 'integer' | 'boolean' | 'url' | 'enum';

export interface EnvField {
  kind: FieldKind;
  /** No value and no default is an error. */
  required?: boolean;
  /** A value that is a credential: never printed, never exported to the client. */
  secret?: boolean;
  default?: string;
  /** For `enum`. */
  values?: readonly string[];
  /** For `number` and `integer`. */
  min?: number;
  max?: number;
  /** For `string`: a pattern the whole value must match. */
  pattern?: RegExp;
  /** Shown by `describeEnv`, never a value. */
  description?: string;
}

export type EnvSpec = Readonly<Record<string, EnvField>>;

const KEY = /^[A-Z][A-Z0-9_]{0,63}$/;

/** Validates the schema itself, so a broken spec fails at import, not at deploy. */
export function defineEnv(spec: EnvSpec): EnvSpec {
  const names = Object.keys(spec);
  if (names.length === 0) throw new Error('an environment spec needs at least one field');
  for (const name of names) {
    if (!KEY.test(name)) throw new Error(`not an environment key: ${name}`);
    const field = spec[name] as EnvField;
    if (!['string', 'number', 'integer', 'boolean', 'url', 'enum'].includes(field.kind)) throw new Error(`${name} has an unknown kind`);
    if (field.kind === 'enum' && (field.values === undefined || field.values.length === 0)) throw new Error(`${name} is an enum with no values`);
    if (field.kind !== 'enum' && field.values !== undefined) throw new Error(`${name} lists values but is not an enum`);
    if (field.kind !== 'number' && field.kind !== 'integer' && (field.min !== undefined || field.max !== undefined)) throw new Error(`${name} has a numeric bound but is not numeric`);
    if (field.min !== undefined && field.max !== undefined && field.min > field.max) throw new Error(`${name} has a min above its max`);
    if (field.default !== undefined) {
      // A default that its own field would reject is a trap; check it now.
      const parsed = parseField(field, field.default, name);
      if (!parsed.ok) throw new Error(`${name} has a default its own rules reject`);
      if (field.required === true && field.secret === true) throw new Error(`${name} is required and secret, so it cannot have a default`);
    }
    if (field.required === true && field.secret === true && field.default !== undefined) throw new Error(`${name} is required and secret, so it cannot have a default`);
  }
  return spec;
}

/* ----------------------------------------------------------------- parse */

export type ConfigValue = string | number | boolean;

interface ParseOk {
  ok: true;
  value: ConfigValue;
}

interface ParseFail {
  ok: false;
  problem: string;
}

/** Parses one raw string; the failure text is about the shape, never the value. */
function parseField(field: EnvField, raw: string, name: string): ParseOk | ParseFail {
  if (field.kind === 'string') {
    if (field.pattern !== undefined && !field.pattern.test(raw)) return { ok: false, problem: 'does not match the required pattern' };
    return { ok: true, value: raw };
  }
  if (field.kind === 'enum') {
    const values = field.values ?? [];
    if (!values.includes(raw)) return { ok: false, problem: `is not one of ${values.join(', ')}` };
    return { ok: true, value: raw };
  }
  if (field.kind === 'boolean') {
    if (raw === 'true' || raw === '1') return { ok: true, value: true };
    if (raw === 'false' || raw === '0') return { ok: true, value: false };
    return { ok: false, problem: 'is not a boolean (true, false, 1 or 0)' };
  }
  if (field.kind === 'url') {
    let url;
    try {
      url = parseUrl(raw);
    } catch {
      return { ok: false, problem: 'is not a URL' };
    }
    if (url.scheme !== 'http' && url.scheme !== 'https') return { ok: false, problem: 'is not an http(s) URL' };
    return { ok: true, value: raw };
  }
  if (!/^-?\d+(\.\d+)?$/.test(raw)) return { ok: false, problem: field.kind === 'integer' ? 'is not a whole number' : 'is not a number' };
  const value = Number(raw);
  if (!Number.isFinite(value)) return { ok: false, problem: 'is not a finite number' };
  if (field.kind === 'integer' && !Number.isInteger(value)) return { ok: false, problem: 'is not a whole number' };
  if (field.min !== undefined && value < field.min) return { ok: false, problem: `is below ${field.min}` };
  if (field.max !== undefined && value > field.max) return { ok: false, problem: `is above ${field.max}` };
  void name;
  return { ok: true, value };
}

export interface EnvError {
  key: string;
  problem: string;
}

export interface EnvRead {
  ok: boolean;
  env: EnvName;
  config: Readonly<Record<string, ConfigValue>>;
  errors: readonly EnvError[];
  /** Names only: a secret's value never appears outside `config`. */
  missingSecrets: readonly string[];
  /** Keys present in the source but absent from the spec, most likely typos. */
  unknown: readonly string[];
}

export interface ReadOptions {
  env: EnvName;
  /** An empty string counts as unset, which is what a shell exports. */
  source: Readonly<Record<string, string | undefined>>;
}

export function readEnv(spec: EnvSpec, options: ReadOptions): EnvRead {
  const env = assertEnvName(options.env);
  const errors: EnvError[] = [];
  const config: Record<string, ConfigValue> = {};
  const missingSecrets: string[] = [];
  const known = new Set(Object.keys(spec));
  const unknown = Object.keys(options.source).filter((key) => !known.has(key) && options.source[key] !== undefined && options.source[key] !== '').sort();

  for (const [name, field] of Object.entries(spec)) {
    const raw = options.source[name];
    // A shell that exports an unset variable produces an empty or blank
    // string; both mean "not configured". A supplied value keeps its bytes.
    const absent = raw === undefined || raw.trim() === '';
    if (absent) {
      if (field.default !== undefined) {
        const parsed = parseField(field, field.default, name);
        if (parsed.ok) config[name] = parsed.value;
        else errors.push({ key: name, problem: parsed.problem });
        continue;
      }
      if (field.required === true) {
        errors.push({ key: name, problem: 'is required and missing' });
        if (field.secret === true) missingSecrets.push(name);
      }
      continue;
    }
    const parsed = parseField(field, raw, name);
    if (parsed.ok) config[name] = parsed.value;
    else errors.push({ key: name, problem: parsed.problem });
  }

  return { ok: errors.length === 0, env, config, errors, missingSecrets, unknown };
}

/** The subset safe to hand to the browser: no secrets, whatever the spec says. */
export function publicConfig(spec: EnvSpec, config: Readonly<Record<string, ConfigValue>>): Record<string, ConfigValue> {
  const out: Record<string, ConfigValue> = {};
  for (const [name, field] of Object.entries(spec)) {
    if (field.secret === true) continue;
    const value = config[name];
    if (value !== undefined) out[name] = value;
  }
  return out;
}

export const secretNames = (spec: EnvSpec): string[] => Object.entries(spec).filter(([, field]) => field.secret === true).map(([name]) => name);

/**
 * A production guard: a debug flag or a localhost endpoint in production is a
 * configuration that looks fine until traffic arrives.
 */
export function productionProblems(spec: EnvSpec, config: Readonly<Record<string, ConfigValue>>, env: EnvName): string[] {
  if (!isProduction(env)) return [];
  const problems: string[] = [];
  for (const [name, field] of Object.entries(spec)) {
    const value = config[name];
    if (value === undefined) continue;
    if (field.kind === 'boolean' && /DEBUG|VERBOSE|DEV/i.test(name) && value === true) problems.push(`${name} is enabled in production`);
    if (field.kind === 'url' && typeof value === 'string') {
      try {
        const url = parseUrl(value);
        if (url.host === 'localhost' || url.host === '127.0.0.1') problems.push(`${name} points at localhost in production`);
        if (url.scheme === 'http') problems.push(`${name} is not https in production`);
      } catch {
        problems.push(`${name} is not a usable URL`);
      }
    }
  }
  return problems;
}

export interface EnvDescription {
  key: string;
  kind: FieldKind;
  required: boolean;
  secret: boolean;
  hasDefault: boolean;
  description: string | null;
}

/** What an operator needs to set, with no values in it. */
export const describeEnv = (spec: EnvSpec): EnvDescription[] =>
  Object.entries(spec).map(([key, field]) => ({
    key,
    kind: field.kind,
    required: field.required === true,
    secret: field.secret === true,
    hasDefault: field.default !== undefined,
    description: field.description ?? null,
  }));

/** Reads a feature flag outside the schema, with a documented default. */
export function readFlag(source: Readonly<Record<string, string | undefined>>, name: string, fallback: boolean): boolean {
  if (!KEY.test(name)) throw new Error(`not a flag name: ${name}`);
  const raw = source[name];
  if (raw === undefined || raw === '') return fallback;
  if (raw === 'true' || raw === '1') return true;
  if (raw === 'false' || raw === '0') return false;
  throw new Error(`${name} is not a boolean`);
}

export const envFeature = defineWebFeature({
  id: 29,
  key: 'environment-manager',
  name: 'Environment manager',
  area: 'core',
  api: ['defineEnv', 'readEnv', 'publicConfig', 'productionProblems', 'describeEnv', 'readFlag', 'secretNames', 'assertEnvName'],
  boundary: 'pure',
  note: 'Reads a plain map; the host decides where it comes from and injects secrets.',
  check(c) {
    const spec = defineEnv({
      API_BASE: { kind: 'url', required: true, description: 'the API origin' },
      APP_NAME: { kind: 'string', required: true, pattern: /^[A-Za-z ]+$/ },
      PAGE_SIZE: { kind: 'integer', default: '20', min: 1, max: 100 },
      DEBUG: { kind: 'boolean', default: 'false' },
      LOG_LEVEL: { kind: 'enum', values: ['debug', 'info', 'warn', 'error'], default: 'info' },
      SESSION_SECRET: { kind: 'string', required: true, secret: true },
    });
    eq(c, Object.keys(spec).length, 6, 'the schema is kept as given');
    eq(c, secretNames(spec), ['SESSION_SECRET'], 'secret keys are listed by name');
    eq(c, describeEnv(spec).find((field) => field.key === 'SESSION_SECRET')?.secret, true, 'the description marks the secret');
    truth(c, JSON.stringify(describeEnv(spec)).includes('hunter2') === false, 'and carries no values at all');

    const good = readEnv(spec, {
      env: 'development',
      source: {
        API_BASE: 'https://api.test',
        APP_NAME: 'Stories of Empires',
        SESSION_SECRET: 'hunter2',
        PAGE_SIZE: '50',
        DEBUG: '1',
        LOG_LEVEL: 'warn',
      },
    });
    eq(c, good.ok, true, 'a complete environment reads');
    eq(c, good.config.API_BASE, 'https://api.test', 'a URL is kept as its string');
    eq(c, good.config.PAGE_SIZE, 50, 'an integer becomes a number');
    eq(c, good.config.DEBUG, true, 'a boolean is parsed');
    eq(c, good.config.LOG_LEVEL, 'warn', 'an enum is validated');
    eq(c, good.errors, [], 'with no errors');
    eq(c, good.unknown, [], 'and no unknown keys');

    const defaults = readEnv(spec, { env: 'test', source: { API_BASE: 'https://api.test', APP_NAME: 'App', SESSION_SECRET: 's' } });
    eq(c, defaults.config.PAGE_SIZE, 20, 'a default fills an absent value');
    eq(c, defaults.config.DEBUG, false, 'including a boolean default');
    eq(c, defaults.config.LOG_LEVEL, 'info', 'and an enum default');

    const missing = readEnv(spec, { env: 'production', source: { APP_NAME: 'App' } });
    eq(c, missing.ok, false, 'an incomplete production environment is not ok');
    eq(c, missing.errors.map((error) => error.key).sort(), ['API_BASE', 'SESSION_SECRET'], 'every missing required key is reported at once');
    eq(c, missing.missingSecrets, ['SESSION_SECRET'], 'the missing secret is named, not valued');

    const broken = readEnv(spec, {
      env: 'development',
      source: {
        API_BASE: 'ftp://api.test',
        APP_NAME: 'App',
        SESSION_SECRET: 'hunter2',
        PAGE_SIZE: '500',
        LOG_LEVEL: 'trace',
      },
    });
    eq(c, broken.ok, false, 'an invalid environment is not ok');
    eq(c, broken.errors.length, 3, 'each bad field is reported');
    eq(c, broken.errors.find((error) => error.key === 'API_BASE')?.problem, 'is not an http(s) URL', 'a non-http URL is refused');
    eq(c, broken.errors.find((error) => error.key === 'PAGE_SIZE')?.problem, 'is above 100', 'a bound is named in the message');
    eq(c, broken.errors.find((error) => error.key === 'LOG_LEVEL')?.problem.includes('debug, info, warn, error'), true, 'an enum lists its allowed values');
    truth(c, JSON.stringify(broken.errors).includes('hunter2') === false, 'no error message contains a secret value');
    truth(c, JSON.stringify({ errors: broken.errors, unknown: broken.unknown, missing: broken.missingSecrets }).includes('hunter2') === false, 'nor the diagnostic summary');
    eq(c, broken.config.SESSION_SECRET, 'hunter2', 'the config itself still holds the value for the host to use');

    const typo = readEnv(spec, { env: 'test', source: { API_BASE: 'https://api.test', APP_NAME: 'App', SESSION_SECRET: 's', API_BASS: 'x' } });
    eq(c, typo.unknown, ['API_BASS'], 'an unknown key is reported as a likely typo');

    const empty = readEnv(spec, { env: 'test', source: { API_BASE: 'https://api.test', APP_NAME: 'App', SESSION_SECRET: '   ' } });
    eq(c, empty.ok, false, 'a whitespace-only value is not a valid secret');

    const config = good.config;
    const client = publicConfig(spec, config);
    eq(c, client.SESSION_SECRET, undefined, 'the client config drops a secret');
    eq(c, client.API_BASE, 'https://api.test', 'and keeps public values');
    truth(c, JSON.stringify(client).includes('hunter2') === false, 'so the secret cannot leak through it');
    eq(c, secretNames(spec).every((name) => client[name] === undefined), true, 'every secret is dropped');

    eq(c, productionProblems(spec, { API_BASE: 'http://api.test', DEBUG: true }, 'production').length, 2, 'an http endpoint and debug flag are both flagged');
    eq(c, productionProblems(spec, { API_BASE: 'http://localhost:3000' }, 'production').length, 2, 'localhost is flagged, and so is http');
    eq(c, productionProblems(spec, { API_BASE: 'https://api.test' }, 'production'), [], 'a clean production config passes');
    eq(c, productionProblems(spec, { API_BASE: 'http://api.test', DEBUG: true }, 'development'), [], 'and development is not held to it');

    eq(c, assertEnvName('staging'), 'staging', 'a known environment is accepted');
    throws(c, () => assertEnvName('prod'), 'an unknown environment is rejected');
    throws(c, () => defineEnv({}), 'an empty spec is rejected');
    throws(c, () => defineEnv({ bad_key: { kind: 'string' } }), 'a lower-case key is rejected');
    throws(c, () => defineEnv({ X: { kind: 'string', default: '1', pattern: /^a$/ } }), 'a default that fails its own pattern is rejected');
    throws(c, () => defineEnv({ X: { kind: 'enum', values: [] } }), 'an enum without values is rejected');
    throws(c, () => defineEnv({ X: { kind: 'integer', min: 10, max: 1 } }), 'a min above its max is rejected');
    eq(c, readFlag({}, 'FEATURE_X', true), true, 'an absent flag takes its fallback');
    eq(c, readFlag({ FEATURE_X: '0' }, 'FEATURE_X', true), false, 'a present flag overrides it');
    throws(c, () => readFlag({ FEATURE_X: 'maybe' }, 'FEATURE_X', false), 'an unparseable flag is rejected');
    throws(c, () => readFlag({}, 'not a flag', false), 'an invalid flag name is rejected');
  },
});

/** True for a plain object of strings, the shape a host's env map has. */
export const isEnvSource = (value: unknown): value is Record<string, string | undefined> => isPlainObject(value);
