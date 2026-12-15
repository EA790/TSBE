/**
 * Fetch: the Limrun adapter.
 *
 * Limrun is a hosted runtime, so the key must reach exactly one place: an
 * `Authorization` header on a request to Limrun's API origin. This module owns
 * that rule. The key is read from `.env.local`, refused over plain http (except
 * localhost, for a local proxy), never placed in a URL or a body, and scrubbed
 * from anything that could be logged.
 *
 * The endpoint paths are configurable because an API version is not a constant
 * this repository controls. The defaults below are the adapter's current
 * convention, not a claim about every Limrun account; set `LIMRUN_SESSIONS_PATH`
 * when the account's documentation says otherwise.
 */

import { parseUrl } from '../web/core/url';
import type { ParsedEnv } from './env';
import { envValue } from './env';

export interface LimrunPaths {
  sessions: string;
}

export interface LimrunConfig {
  apiKey: string;
  baseUrl: string;
  timeoutMs: number;
  paths: LimrunPaths;
}

export const LIMRUN_DEFAULT_BASE = 'https://api.limrun.com';
export const LIMRUN_DEFAULT_TIMEOUT_MS = 15_000;
const DEFAULT_SESSIONS_PATH = '/v1/sessions';
const PATH = /^\/[A-Za-z0-9._~\-/]*$/;
const SESSION_ID = /^[A-Za-z0-9_-]{1,64}$/;

export interface LimrunOverrides {
  baseUrl?: string;
  timeoutMs?: number;
  sessionsPath?: string;
}

/**
 * Builds a config from an environment map. The key is required; everything else
 * has a documented default. An http base is accepted only for localhost, where
 * a developer proxy may terminate TLS.
 */
export function limrunConfig(source: ParsedEnv, overrides: LimrunOverrides = {}): LimrunConfig {
  const apiKey = envValue(source, 'LIM_API_KEY');
  if (apiKey === null) throw new Error('LIM_API_KEY is not set in .env.local');
  if (apiKey.length < 8) throw new Error('LIM_API_KEY is too short to be a key');
  if (/\s/.test(apiKey)) throw new Error('LIM_API_KEY contains whitespace');

  const rawBase = overrides.baseUrl ?? envValue(source, 'LIM_API_URL') ?? LIMRUN_DEFAULT_BASE;
  const parsed = parseUrl(rawBase);
  if (parsed.origin === null || (parsed.scheme !== 'https' && parsed.scheme !== 'http')) throw new Error('LIM_API_URL must be an http(s) origin');
  if (parsed.scheme === 'http' && parsed.host !== 'localhost' && parsed.host !== '127.0.0.1') {
    throw new Error('LIM_API_URL must use https unless it points at localhost');
  }
  if (parsed.username !== '' || parsed.password !== '') throw new Error('LIM_API_URL must not contain credentials');
  if (parsed.path !== '/' || parsed.query !== '' || parsed.fragment !== '') throw new Error('LIM_API_URL must be an origin with no path');

  const timeoutRaw = overrides.timeoutMs ?? Number(envValue(source, 'LIMRUN_TIMEOUT_MS') ?? LIMRUN_DEFAULT_TIMEOUT_MS);
  if (!Number.isFinite(timeoutRaw)) throw new Error('LIMRUN_TIMEOUT_MS must be a number');
  const timeoutMs = Math.min(120_000, Math.max(1_000, Math.round(timeoutRaw)));

  const sessions = normalisePath(overrides.sessionsPath ?? envValue(source, 'LIMRUN_SESSIONS_PATH') ?? DEFAULT_SESSIONS_PATH, 'LIMRUN_SESSIONS_PATH');
  return { apiKey, baseUrl: parsed.origin, timeoutMs, paths: { sessions } };
}

export function normalisePath(path: string, name = 'path'): string {
  if (!PATH.test(path) || path.includes('//') || path.includes('..')) throw new Error(`${name} is not a safe API path`);
  return path.startsWith('/') ? path : `/${path}`;
}

/** Joins the origin and a path; the key never appears here. */
export function limrunUrl(config: LimrunConfig, path: string): string {
  return `${config.baseUrl}${normalisePath(path)}`;
}

export function limrunHeaders(config: LimrunConfig, extra: Record<string, string> = {}): Record<string, string> {
  return {
    Accept: 'application/json',
    'User-Agent': 'TSBE/LimrunAdapter',
    ...extra,
    Authorization: `Bearer ${config.apiKey}`,
  };
}

/** Safe to print: the credentials are replaced, not shortened. */
export function redactHeaders(headers: Readonly<Record<string, string>>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [name, value] of Object.entries(headers)) {
    out[name] = /authorization|cookie|token|key|secret/i.test(name) ? '[redacted]' : value;
  }
  return out;
}

export interface LimrunRequest {
  url: string;
  method: 'GET' | 'POST' | 'DELETE';
  headers: Record<string, string>;
  body: string | null;
  timeoutMs: number;
}

export interface SessionInput {
  appId: string;
  region?: string;
  label?: string;
}

/** A create-session request. The body is metadata only; the key stays a header. */
export function sessionRequest(config: LimrunConfig, input: SessionInput): LimrunRequest {
  if (!/^[A-Za-z0-9._-]{3,128}$/.test(input.appId)) throw new Error('a session needs a valid app id');
  const body: Record<string, unknown> = { appId: input.appId };
  if (input.region !== undefined) {
    if (!/^[a-z0-9-]{2,32}$/.test(input.region)) throw new Error('not a session region');
    body.region = input.region;
  }
  if (input.label !== undefined) {
    if (input.label.length === 0 || input.label.length > 80) throw new Error('a session label is 1 to 80 characters');
    body.label = input.label;
  }
  return {
    url: limrunUrl(config, config.paths.sessions),
    method: 'POST',
    headers: limrunHeaders(config, { 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
    timeoutMs: config.timeoutMs,
  };
}

export function sessionStatusRequest(config: LimrunConfig, sessionId: string): LimrunRequest {
  if (!SESSION_ID.test(sessionId)) throw new Error('not a session id');
  return {
    url: limrunUrl(config, `${config.paths.sessions}/${sessionId}`),
    method: 'GET',
    headers: limrunHeaders(config),
    body: null,
    timeoutMs: config.timeoutMs,
  };
}

export function sessionStopRequest(config: LimrunConfig, sessionId: string): LimrunRequest {
  if (!SESSION_ID.test(sessionId)) throw new Error('not a session id');
  return {
    url: limrunUrl(config, `${config.paths.sessions}/${sessionId}`),
    method: 'DELETE',
    headers: limrunHeaders(config),
    body: null,
    timeoutMs: config.timeoutMs,
  };
}

/** Removes the key and any bearer token from text that might be shown. */
export function scrubLimrun(text: string, config: Pick<LimrunConfig, 'apiKey'>): string {
  return text
    .split(config.apiKey)
    .join('[redacted]')
    .replace(/Bearer\s+[A-Za-z0-9._~+/=-]+/gi, 'Bearer [redacted]');
}

export interface LimrunErrorInfo {
  status: number;
  message: string;
  retryable: boolean;
  retryAfterMs: number | null;
}

/**
 * Turns a response into an error without echoing the body verbatim: an API that
 * reflects the request can reflect a header. Only a short, scrubbed message is
 * kept.
 */
export function limrunError(config: LimrunConfig, status: number, body: string, retryAfter: string | null = null): LimrunErrorInfo {
  if (!Number.isInteger(status) || status < 100 || status > 599) throw new Error('not an HTTP status');
  const retryAfterSeconds = retryAfter === null ? Number.NaN : Number(retryAfter.trim());
  const retryAfterMs = Number.isFinite(retryAfterSeconds) && retryAfterSeconds >= 0 ? Math.round(retryAfterSeconds * 1000) : null;
  const detail = scrubLimrun(body.replace(/\s+/g, ' ').slice(0, 160), config);
  const message = status === 401 || status === 403
    ? `Limrun rejected the request (${status}); check LIM_API_KEY and its scopes`
    : `Limrun request failed (${status})${detail === '' ? '' : `: ${detail}`}`;
  return {
    status,
    message,
    retryable: status === 408 || status === 429 || status >= 500,
    retryAfterMs,
  };
}

/** A status line for an operator: no key, no bearer token. */
export const describeLimrun = (config: LimrunConfig): string =>
  `Limrun ${config.baseUrl}${config.paths.sessions} timeout ${config.timeoutMs}ms key ${config.apiKey.length} chars`;
