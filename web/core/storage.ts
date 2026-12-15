/**
 * Web core: persistence.
 *
 * Local storage is a string map with a quota, a namespace and an expiry; the
 * browser's `localStorage` and IndexedDB are host APIs, so the models here are
 * deterministic and the host supplies the backing map. The session and cookie
 * managers are the same idea: state that can be asserted without a browser.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import { utf8Length } from './_shared';

/* --------------------------------------------------------- 18 Storage */

export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
  key(index: number): string | null;
  readonly length: number;
}

/** A Map-backed store with the same contract as `localStorage`. */
export function createMemoryStore(initial: Record<string, string> = {}): KeyValueStore {
  const map = new Map<string, string>(Object.entries(initial));
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
    key: (index) => [...map.keys()][index] ?? null,
    get length() {
      return map.size;
    },
  };
}

export class StorageQuotaError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'StorageQuotaError';
  }
}

interface Envelope {
  version: number;
  expiresAt: number | null;
  value: unknown;
}

export interface StorageOptions {
  /** Prefix that separates one feature's keys from another's. */
  namespace: string;
  /** A bump makes every earlier entry unreadable, which is a migration. */
  version?: number;
  /** Total bytes of serialised values this namespace may hold. */
  quotaBytes?: number;
  /** Clock injection, so expiry is checked without waiting. */
  now?: () => number;
}

export interface StorageGet<T> {
  found: boolean;
  value: T | undefined;
  expired: boolean;
  corrupted: boolean;
}

export interface WebStorage {
  get<T>(key: string): StorageGet<T>;
  set(key: string, value: unknown, options?: { ttlMs?: number }): void;
  remove(key: string): void;
  keys(): string[];
  usageBytes(): number;
  clear(): void;
  /** The backend key, exposed so a test can simulate corruption. */
  physicalKey(key: string): string;
}

const STORAGE_KEY = /^[A-Za-z0-9_.:-]{1,120}$/;

export function createStorage(store: KeyValueStore, options: StorageOptions): WebStorage {
  if (!/^[a-z0-9-]{1,32}$/.test(options.namespace)) throw new Error(`not a storage namespace: ${options.namespace}`);
  const version = options.version ?? 1;
  if (!Number.isInteger(version) || version < 1) throw new RangeError('a storage version is a positive whole number');
  const quotaBytes = options.quotaBytes ?? 1_000_000;
  if (!(quotaBytes > 0)) throw new RangeError('a storage quota must be positive');
  const now = options.now ?? (() => 0);
  const prefix = `tsbe:${options.namespace}:v${version}:`;

  const physicalKey = (key: string): string => {
    if (!STORAGE_KEY.test(key)) throw new Error(`not a storage key: ${key}`);
    return `${prefix}${key}`;
  };

  const entries = (): string[] => {
    const out: string[] = [];
    for (let index = 0; index < store.length; index++) {
      const key = store.key(index);
      if (key !== null && key.startsWith(prefix)) out.push(key);
    }
    return out;
  };

  const usageBytes = (): number => {
    let total = 0;
    for (const key of entries()) total += utf8Length(key) + utf8Length(store.getItem(key) ?? '');
    return total;
  };

  return {
    physicalKey,
    usageBytes,
    keys: () => entries().map((key) => key.slice(prefix.length)),
    get<T>(key: string): StorageGet<T> {
      const raw = store.getItem(physicalKey(key));
      if (raw === null) return { found: false, value: undefined, expired: false, corrupted: false };
      let envelope: Envelope;
      try {
        envelope = JSON.parse(raw) as Envelope;
      } catch {
        return { found: false, value: undefined, expired: false, corrupted: true };
      }
      if (typeof envelope !== 'object' || envelope === null || envelope.version !== version) {
        store.removeItem(physicalKey(key));
        return { found: false, value: undefined, expired: false, corrupted: false };
      }
      if (envelope.expiresAt !== null && now() >= envelope.expiresAt) {
        store.removeItem(physicalKey(key));
        return { found: false, value: undefined, expired: true, corrupted: false };
      }
      return { found: true, value: envelope.value as T, expired: false, corrupted: false };
    },
    set(key: string, value: unknown, setOptions: { ttlMs?: number } = {}): void {
      const ttlMs = setOptions.ttlMs;
      if (ttlMs !== undefined && !(ttlMs > 0)) throw new RangeError('a storage ttl must be positive');
      const envelope: Envelope = { version, expiresAt: ttlMs === undefined ? null : now() + ttlMs, value };
      const text = JSON.stringify(envelope);
      if (text === undefined) throw new Error('a storage value must be serialisable');
      const target = physicalKey(key);
      const previous = store.getItem(target);
      const before = usageBytes() - (previous === null ? 0 : utf8Length(target) + utf8Length(previous));
      if (before + utf8Length(target) + utf8Length(text) > quotaBytes) throw new StorageQuotaError(`the ${options.namespace} store is over its quota`);
      store.setItem(target, text);
    },
    remove(key: string): void {
      store.removeItem(physicalKey(key));
    },
    clear(): void {
      for (const key of entries()) store.removeItem(key);
    },
  };
}

export interface IndexedModel {
  put(key: string, value: Record<string, unknown>): void;
  get(key: string): Record<string, unknown> | null;
  getAll(): Record<string, unknown>[];
  remove(key: string): boolean;
  /** Records whose `index` field equals `value`, in insertion order. */
  where(index: string, value: unknown): Record<string, unknown>[];
  readonly size: number;
}

/**
 * The part of an object store that is worth testing: keyed upsert, an index
 * lookup and ordered reads. The host maps this onto IndexedDB's async API; the
 * semantics (last write wins, insertion order for reads) stay this model's.
 */
export function createIndexedModel(keyField = 'id'): IndexedModel {
  if (!/^[A-Za-z][A-Za-z0-9_]*$/.test(keyField)) throw new Error(`not a key field: ${keyField}`);
  const records = new Map<string, Record<string, unknown>>();
  return {
    put(key, value) {
      if (key === '') throw new Error('an index key cannot be empty');
      if (value[keyField] !== key) throw new Error(`the record ${keyField} does not match the key`);
      records.set(key, { ...value });
    },
    get: (key) => {
      const found = records.get(key);
      return found === undefined ? null : { ...found };
    },
    getAll: () => [...records.values()].map((value) => ({ ...value })),
    remove: (key) => records.delete(key),
    where(index, value) {
      if (index === keyField) return records.has(String(value)) ? [{ ...(records.get(String(value)) as Record<string, unknown>) }] : [];
      return [...records.values()].filter((record) => record[index] === value).map((record) => ({ ...record }));
    },
    get size() {
      return records.size;
    },
  };
}

export const storageFeature = defineWebFeature({
  id: 18,
  key: 'storage',
  name: 'Storage: local and indexed',
  area: 'core',
  api: ['createStorage', 'createMemoryStore', 'createIndexedModel', 'StorageQuotaError'],
  boundary: 'host-api',
  note: 'Key, TTL, quota and index semantics are real; the host backs them with localStorage or IndexedDB.',
  check(c) {
    let clock = 1000;
    const backend = createMemoryStore();
    const storage = createStorage(backend, { namespace: 'realm', quotaBytes: 500, now: () => clock });
    storage.set('save', { realm: 'Macedon', turn: 4 });
    const loaded = storage.get<{ realm: string; turn: number }>('save');
    truth(c, loaded.found, 'a stored object is found');
    eq(c, loaded.value, { realm: 'Macedon', turn: 4 }, 'and round-trips structurally');
    eq(c, storage.get('missing').found, false, 'a missing key is not found');
    eq(c, storage.keys(), ['save'], 'only namespaced keys are listed');
    eq(c, storage.physicalKey('save'), 'tsbe:realm:v1:save', 'the physical key carries namespace and version');
    truth(c, storage.usageBytes() > 0, 'usage is counted');
    storage.remove('save');
    eq(c, storage.get('save').found, false, 'a removed key is gone');

    const other = createStorage(backend, { namespace: 'settings' });
    storage.set('shared', 'realm value');
    other.set('shared', 'settings value');
    eq(c, storage.get('shared').value, 'realm value', 'two namespaces do not collide');
    eq(c, other.get('shared').value, 'settings value', 'and each sees its own value');

    storage.set('temp', 'x', { ttlMs: 100 });
    clock = 1099;
    eq(c, storage.get('temp').found, true, 'a value inside its ttl is found');
    clock = 1100;
    const expired = storage.get('temp');
    eq(c, expired.found, false, 'a value at its deadline is not');
    eq(c, expired.expired, true, 'and says it expired rather than vanished');
    eq(c, backend.getItem(storage.physicalKey('temp')), null, 'and is removed from the backend');

    const corruptedStore = createMemoryStore();
    const corrupt = createStorage(corruptedStore, { namespace: 'bad' });
    corruptedStore.setItem(corrupt.physicalKey('x'), '{not json');
    const corruptRead = corrupt.get('x');
    eq(c, corruptRead.corrupted, true, 'a corrupt entry is reported, not thrown');
    eq(c, corruptRead.found, false, 'and is not returned');

    throws(c, () => storage.set('big', 'x'.repeat(600)), 'a value over the quota is rejected');
    eq(c, storage.get('big').found, false, 'and is not partially written');
    throws(c, () => storage.set('temp2', 'x', { ttlMs: 0 }), 'a zero ttl is rejected');
    throws(c, () => storage.physicalKey('bad key'), 'a key with a space is rejected');
    throws(c, () => createStorage(backend, { namespace: 'Bad Namespace' }), 'an invalid namespace is rejected');
    throws(c, () => createStorage(backend, { namespace: 'v', version: 0 }), 'a zero version is rejected');

    const v1 = createStorage(backend, { namespace: 'migrated', version: 1 });
    v1.set('state', 'old');
    const v2 = createStorage(backend, { namespace: 'migrated', version: 2 });
    eq(c, v2.get('state').found, false, 'a version bump hides earlier entries');
    v2.set('state', 'new');
    eq(c, v2.get('state').value, 'new', 'and writes under the new version');
    eq(c, v1.get('state').value, 'old', 'without destroying the old version');

    const model = createIndexedModel('id');
    model.put('r1', { id: 'r1', era: 'classical', name: 'Macedon' });
    model.put('r2', { id: 'r2', era: 'classical', name: 'Rome' });
    model.put('r3', { id: 'r3', era: 'medieval', name: 'Byzantium' });
    eq(c, model.get('r1')?.name, 'Macedon', 'a record is fetched by key');
    eq(c, model.getAll().length, 3, 'all records are read');
    eq(c, model.getAll()[0]?.id, 'r1', 'in insertion order');
    eq(c, model.where('era', 'classical').length, 2, 'an index lookup finds every match');
    eq(c, model.where('id', 'r2')[0]?.name, 'Rome', 'the key field is itself an index');
    eq(c, model.remove('r1'), true, 'removing a record reports success');
    eq(c, model.remove('r1'), false, 'and a second removal reports false');
    eq(c, model.size, 2, 'the size follows the removals');
    const copy = model.get('r2');
    if (copy !== null) copy.name = 'Changed';
    eq(c, model.get('r2')?.name, 'Rome', 'a fetched record is a copy, not the store');
    throws(c, () => model.put('r4', { id: 'other' }), 'a mismatched key is rejected');
    throws(c, () => model.put('r5', { id: '' }), 'an empty key is rejected');
  },
});

/* ---------------------------------------------------------- 19 Sessions */

export interface SessionUser {
  id: string;
  name: string;
  roles: readonly string[];
}

export interface Session {
  phase: 'anonymous' | 'authenticated' | 'expired';
  user: SessionUser | null;
  /** The credential is kept in the model but never in `sessionSummary`. */
  token: string | null;
  issuedAt: number;
  expiresAt: number;
  lastSeenAt: number;
  /** Inactivity limit; the session dies even if the token has time left. */
  idleMs: number;
}

export const ANONYMOUS_SESSION: Session = {
  phase: 'anonymous',
  user: null,
  token: null,
  issuedAt: 0,
  expiresAt: 0,
  lastSeenAt: 0,
  idleMs: 30 * 60_000,
};

export interface LoginOptions {
  user: SessionUser;
  token: string;
  now: number;
  ttlMs?: number;
  idleMs?: number;
}

export function login(options: LoginOptions): Session {
  if (options.user.id.trim() === '') throw new Error('a session user needs an id');
  if (options.token.trim() === '') throw new Error('a session needs a token');
  if (!(options.now >= 0)) throw new RangeError('a session time cannot be negative');
  const ttlMs = options.ttlMs ?? 60 * 60_000;
  const idleMs = options.idleMs ?? 30 * 60_000;
  if (!(ttlMs > 0)) throw new RangeError('a session ttl must be positive');
  if (!(idleMs > 0)) throw new RangeError('a session idle limit must be positive');
  return {
    phase: 'authenticated',
    user: { ...options.user, roles: [...options.user.roles] },
    token: options.token,
    issuedAt: options.now,
    expiresAt: options.now + ttlMs,
    lastSeenAt: options.now,
    idleMs,
  };
}

/**
 * Applies the clock. Expiry is absolute (token lifetime) or idle (no activity),
 * whichever comes first; both are checked here so no caller has to remember
 * that there are two.
 */
export function sessionAt(session: Session, now: number): Session {
  if (!(now >= 0)) throw new RangeError('a session time cannot be negative');
  if (session.phase !== 'authenticated') return session;
  const expired = now >= session.expiresAt || now - session.lastSeenAt >= session.idleMs;
  if (expired) return { ...session, phase: 'expired', token: null };
  return now === session.lastSeenAt ? session : { ...session, lastSeenAt: now };
}

export function sessionValid(session: Session, now: number): boolean {
  return sessionAt(session, now).phase === 'authenticated';
}

export function logout(): Session {
  return { ...ANONYMOUS_SESSION };
}

export function refresh(session: Session, token: string, now: number, ttlMs = 60 * 60_000): Session {
  const current = sessionAt(session, now);
  if (current.phase !== 'authenticated' || current.user === null) throw new Error('only an active session can be refreshed');
  if (token.trim() === '') throw new Error('a refreshed token cannot be blank');
  if (!(ttlMs > 0)) throw new RangeError('a session ttl must be positive');
  return { ...current, token, issuedAt: now, expiresAt: now + ttlMs, lastSeenAt: now };
}

export class AuthorizationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AuthorizationError';
  }
}

export function requireRole(session: Session, role: string, now: number): SessionUser {
  const current = sessionAt(session, now);
  if (current.phase !== 'authenticated' || current.user === null) throw new AuthorizationError('not signed in');
  if (!current.user.roles.includes(role)) throw new AuthorizationError(`the ${role} role is required`);
  return current.user;
}

export interface SessionSummary {
  phase: Session['phase'];
  userId: string | null;
  name: string | null;
  roles: readonly string[];
  /** Never the token itself, only whether one exists. */
  authenticated: boolean;
}

export function sessionSummary(session: Session): SessionSummary {
  return {
    phase: session.phase,
    userId: session.user?.id ?? null,
    name: session.user?.name ?? null,
    roles: session.user?.roles ?? [],
    authenticated: session.phase === 'authenticated' && session.token !== null,
  };
}

/** The payload worth persisting; the token is deliberately excluded. */
export function sessionSnapshot(session: Session): { userId: string; name: string; roles: string[]; lastSeenAt: number } | null {
  if (session.user === null) return null;
  return { userId: session.user.id, name: session.user.name, roles: [...session.user.roles], lastSeenAt: session.lastSeenAt };
}

export const sessionFeature = defineWebFeature({
  id: 19,
  key: 'session-manager',
  name: 'Session manager',
  area: 'core',
  api: ['login', 'logout', 'sessionAt', 'sessionValid', 'refresh', 'requireRole', 'sessionSummary', 'sessionSnapshot'],
  boundary: 'pure',
  note: 'Local state machine only; exchanging credentials is the host.',
  check(c) {
    const user: SessionUser = { id: 'u1', name: 'Ada', roles: ['player', 'editor'] };
    const session = login({ user, token: 'secret-token', now: 1000, ttlMs: 10_000, idleMs: 5000 });
    eq(c, session.phase, 'authenticated', 'login authenticates');
    eq(c, session.token, 'secret-token', 'the token is held');
    eq(c, session.expiresAt, 11_000, 'the absolute expiry is issued plus ttl');
    eq(c, sessionValid(session, 1000), true, 'the session is valid at login');
    eq(c, sessionValid(session, 5999), true, 'and inside the idle window');
    eq(c, sessionValid(session, 6000), false, 'and not at the idle deadline');
    eq(c, sessionAt(session, 6000).phase, 'expired', 'when it expires');
    eq(c, sessionAt(session, 6000).token, null, 'the token is dropped');
    const longIdle = login({ user, token: 't', now: 1000, ttlMs: 10_000, idleMs: 60_000 });
    eq(c, sessionValid(longIdle, 10_999), true, 'an active session survives to its absolute deadline');
    eq(c, sessionValid(longIdle, 11_000), false, 'and not past it');

    const stepped = sessionAt(session, 3000);
    eq(c, stepped.lastSeenAt, 3000, 'activity moves the idle clock');
    eq(c, sessionValid(stepped, 7500), true, 'so the session lives past the original idle window');
    eq(c, sessionValid(stepped, 8000), false, 'but not forever');

    const summary = sessionSummary(session);
    eq(c, summary.authenticated, true, 'the summary says the session is authenticated');
    eq(c, summary.roles, ['player', 'editor'], 'and lists roles');
    truth(c, JSON.stringify(summary).includes('secret-token') === false, 'but never contains the token');
    eq(c, sessionSnapshot(session)?.userId, 'u1', 'a snapshot keeps the user');
    truth(c, JSON.stringify(sessionSnapshot(session)).includes('secret-token') === false, 'and not the token');

    eq(c, requireRole(session, 'editor', 1000).name, 'Ada', 'a held role is allowed');
    throws(c, () => requireRole(session, 'admin', 1000), 'a missing role is refused');
    throws(c, () => requireRole(sessionAt(session, 20_000), 'editor', 20_000), 'an expired session is refused');
    throws(c, () => requireRole(ANONYMOUS_SESSION, 'editor', 0), 'an anonymous session is refused');

    const refreshed = refresh(session, 'new-token', 2000, 20_000);
    eq(c, refreshed.token, 'new-token', 'refresh rotates the token');
    eq(c, refreshed.expiresAt, 22_000, 'and extends the absolute expiry');
    throws(c, () => refresh(sessionAt(session, 20_000), 'x', 20_000), 'an expired session cannot be refreshed');
    throws(c, () => refresh(session, ' ', 2000), 'a blank refresh token is rejected');

    const out = logout();
    eq(c, out.phase, 'anonymous', 'logout is anonymous');
    eq(c, out.user, null, 'with no user');
    eq(c, out.token, null, 'and no token');
    eq(c, sessionValid(out, 0), false, 'and is never valid');

    eq(c, sessionAt(ANONYMOUS_SESSION, 10).phase, 'anonymous', 'stepping an anonymous session changes nothing');
    throws(c, () => login({ user: { id: ' ', name: 'x', roles: [] }, token: 't', now: 0 }), 'a blank user id is rejected');
    throws(c, () => login({ user, token: ' ', now: 0 }), 'a blank token is rejected');
    throws(c, () => login({ user, token: 't', now: 0, ttlMs: 0 }), 'a zero ttl is rejected');
    throws(c, () => sessionAt(session, -1), 'a negative time is rejected');
  },
});

/* ----------------------------------------------------------- 20 Cookies */

export interface CookieOptions {
  path?: string;
  domain?: string;
  /** Milliseconds from now; negative deletes. */
  maxAgeMs?: number;
  /** Absolute expiry in milliseconds since the epoch. */
  expiresAt?: number;
  secure?: boolean;
  httpOnly?: boolean;
  sameSite?: 'Strict' | 'Lax' | 'None';
  partitioned?: boolean;
}

export interface CookieRecord {
  name: string;
  value: string;
  domain: string;
  path: string;
  expiresAt: number | null;
  secure: boolean;
  httpOnly: boolean;
  sameSite: 'Strict' | 'Lax' | 'None';
}

export type CookieJar = Readonly<Record<string, CookieRecord>>;

const COOKIE_NAME = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const COOKIE_VALUE = /^[\x21\x23-\x2B\x2D-\x3A\x3C-\x5B\x5D-\x7E]*$/;

/** Default path is the directory of the request path, per RFC 6265. */
export function defaultPath(requestPath: string): string {
  const path = requestPath.split(/[?#]/)[0] ?? '/';
  if (!path.startsWith('/')) return '/';
  const last = path.lastIndexOf('/');
  return last <= 0 ? '/' : path.slice(0, last);
}

export function serialiseCookie(name: string, value: string, options: CookieOptions = {}): string {
  if (!COOKIE_NAME.test(name)) throw new Error(`not a cookie name: ${name}`);
  if (!COOKIE_VALUE.test(value)) throw new Error('a cookie value contains a control or separator character');
  const path = options.path ?? '/';
  if (!path.startsWith('/')) throw new Error('a cookie path must start with a slash');
  const sameSite = options.sameSite ?? 'Lax';
  if (sameSite === 'None' && options.secure !== true) throw new Error('SameSite=None requires Secure');
  if (name.startsWith('__Host-')) {
    if (options.secure !== true) throw new Error('a __Host- cookie must be Secure');
    if (path !== '/') throw new Error('a __Host- cookie must use Path=/');
    if (options.domain !== undefined) throw new Error('a __Host- cookie must not set Domain');
  }
  if (name.startsWith('__Secure-') && options.secure !== true) throw new Error('a __Secure- cookie must be Secure');

  const parts = [`${name}=${value}`];
  if (options.domain !== undefined) {
    if (!/^\.?[a-z0-9.-]+$/i.test(options.domain)) throw new Error(`not a cookie domain: ${options.domain}`);
    parts.push(`Domain=${options.domain}`);
  }
  parts.push(`Path=${path}`);
  if (options.maxAgeMs !== undefined) {
    const seconds = Math.trunc(options.maxAgeMs / 1000);
    parts.push(`Max-Age=${seconds}`);
  }
  if (options.expiresAt !== undefined) parts.push(`Expires=${new Date(options.expiresAt).toUTCString()}`);
  parts.push(`SameSite=${sameSite}`);
  if (options.secure === true) parts.push('Secure');
  if (options.httpOnly === true) parts.push('HttpOnly');
  if (options.partitioned === true) parts.push('Partitioned');
  return parts.join('; ');
}

/** Last duplicate wins, matching how a browser resolves a repeated name. */
export function parseCookieHeader(header: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const chunk of header.split(';')) {
    const text = chunk.trim();
    if (text === '') continue;
    const equals = text.indexOf('=');
    if (equals <= 0) continue;
    const name = text.slice(0, equals).trim();
    const value = text.slice(equals + 1).trim();
    if (!COOKIE_NAME.test(name)) continue;
    out[name] = value;
  }
  return out;
}

function domainMatches(record: CookieRecord, host: string): boolean {
  if (record.domain === '') return true;
  const domain = record.domain.replace(/^\./, '');
  return host === domain || host.endsWith(`.${domain}`);
}

function pathMatches(record: CookieRecord, requestPath: string): boolean {
  if (record.path === '/') return true;
  if (requestPath === record.path) return true;
  return requestPath.startsWith(record.path.endsWith('/') ? record.path : `${record.path}/`);
}

/**
 * Applies a `Set-Cookie` header to a jar. A record whose key already exists is
 * replaced wholesale rather than merged: attributes are not cumulative across
 * a re-issue, and merging them is how a cookie keeps a stale Domain.
 */
export function applySetCookie(jar: CookieJar, header: string, request: { host: string; path: string; secure: boolean }, now: number): CookieJar {
  const [pair, ...attributes] = header.split(';').map((part) => part.trim());
  const equals = (pair ?? '').indexOf('=');
  if (equals <= 0) throw new Error('a Set-Cookie header needs a name=value pair');
  const name = (pair as string).slice(0, equals).trim();
  const value = (pair as string).slice(equals + 1).trim();
  if (!COOKIE_NAME.test(name)) throw new Error(`not a cookie name: ${name}`);
  if (!COOKIE_VALUE.test(value)) throw new Error('a cookie value contains a control or separator character');

  let domain = '';
  let path = defaultPath(request.path);
  let expiresAt: number | null = null;
  let secure = false;
  let httpOnly = false;
  let sameSite: CookieRecord['sameSite'] = 'Lax';
  let deleted = false;

  for (const attribute of attributes) {
    const split = attribute.indexOf('=');
    const key = (split < 0 ? attribute : attribute.slice(0, split)).toLowerCase();
    const attributeValue = split < 0 ? '' : attribute.slice(split + 1).trim();
    if (key === 'domain') domain = attributeValue.toLowerCase();
    else if (key === 'path') path = attributeValue === '' ? '/' : attributeValue;
    else if (key === 'max-age') {
      const seconds = Number(attributeValue);
      if (!Number.isFinite(seconds)) throw new Error('Max-Age must be a number');
      if (seconds <= 0) deleted = true;
      else expiresAt = now + seconds * 1000;
    } else if (key === 'expires') {
      const time = Date.parse(attributeValue);
      if (!Number.isNaN(time)) {
        if (time <= now) deleted = true;
        else expiresAt = time;
      }
    } else if (key === 'secure') secure = true;
    else if (key === 'httponly') httpOnly = true;
    else if (key === 'samesite') {
      const normalised = attributeValue.toLowerCase();
      if (normalised !== 'strict' && normalised !== 'lax' && normalised !== 'none') throw new Error(`not a SameSite value: ${attributeValue}`);
      sameSite = (normalised[0]?.toUpperCase() + normalised.slice(1)) as CookieRecord['sameSite'];
    }
  }
  if (path !== '/' && !path.startsWith('/')) throw new Error('a cookie path must start with a slash');
  if (name.startsWith('__Host-') && (secure !== true || path !== '/' || domain !== '')) throw new Error('a __Host- cookie must be Secure, Path=/ and host-only');
  if (name.startsWith('__Secure-') && !secure) throw new Error('a __Secure- cookie must be Secure');
  if (sameSite === 'None' && !secure) throw new Error('SameSite=None requires Secure');
  if (domain !== '' && !domainMatches({ domain, name, value, path, expiresAt, secure, httpOnly, sameSite }, request.host)) {
    throw new Error(`the cookie domain ${domain} does not match ${request.host}`);
  }

  const key = `${domain === '' ? request.host : domain}|${path}|${name}`;
  const next: Record<string, CookieRecord> = { ...jar };
  if (deleted) delete next[key];
  else next[key] = { name, value, domain, path, expiresAt, secure, httpOnly, sameSite };
  return next;
}

/** The Cookie header for one request: matching domain, path, scheme, unexpired. */
export function cookieHeader(jar: CookieJar, request: { host: string; path: string; secure: boolean }, now: number): string {
  const pairs: string[] = [];
  for (const record of Object.values(jar)) {
    if (record.expiresAt !== null && now >= record.expiresAt) continue;
    if (!domainMatches(record, request.host)) continue;
    if (!pathMatches(record, request.path)) continue;
    if (record.secure && !request.secure) continue;
    pairs.push(`${record.name}=${record.value}`);
  }
  return pairs.join('; ');
}

export function deleteCookie(jar: CookieJar, name: string, request: { host: string; path: string; secure: boolean }, now: number): CookieJar {
  return applySetCookie(jar, `${name}=; Max-Age=0; Path=${defaultPath(request.path)}`, request, now);
}

export const cookieFeature = defineWebFeature({
  id: 20,
  key: 'cookie-manager',
  name: 'Cookie manager',
  area: 'core',
  api: ['serialiseCookie', 'parseCookieHeader', 'applySetCookie', 'cookieHeader', 'deleteCookie', 'defaultPath'],
  boundary: 'pure',
  note: 'Serialisation, scoping and the __Host-/SameSite rules; the host sets real cookies.',
  check(c) {
    eq(c, serialiseCookie('theme', 'dark'), 'theme=dark; Path=/; SameSite=Lax', 'a plain cookie gets a path and Lax');
    eq(c, serialiseCookie('a', 'b', { secure: true, httpOnly: true, sameSite: 'Strict' }), 'a=b; Path=/; SameSite=Strict; Secure; HttpOnly', 'flags are emitted in order');
    truth(c, serialiseCookie('a', 'b', { maxAgeMs: 60_000 }).includes('Max-Age=60'), 'a max age is in seconds');
    truth(c, serialiseCookie('a', 'b', { expiresAt: Date.UTC(2026, 0, 2) }).includes('Expires=Fri, 02 Jan 2026 00:00:00 GMT'), 'an expiry is an HTTP date');
    eq(c, serialiseCookie('a', 'b', { domain: '.example.test' }), 'a=b; Domain=.example.test; Path=/; SameSite=Lax', 'a domain is included');

    throws(c, () => serialiseCookie('bad name', 'x'), 'an invalid name is rejected');
    throws(c, () => serialiseCookie('a', 'x;y'), 'a value with a separator is rejected');
    throws(c, () => serialiseCookie('a', 'x\ny'), 'a value with a newline is rejected');
    throws(c, () => serialiseCookie('a', 'b', { sameSite: 'None' }), 'SameSite=None without Secure is rejected');
    throws(c, () => serialiseCookie('__Host-a', 'b'), 'a __Host- cookie must be Secure');
    throws(c, () => serialiseCookie('__Host-a', 'b', { secure: true, path: '/app' }), 'a __Host- cookie must use Path=/');
    throws(c, () => serialiseCookie('__Host-a', 'b', { secure: true, domain: '.example.test' }), 'a __Host- cookie must be host-only');
    throws(c, () => serialiseCookie('__Secure-a', 'b'), 'a __Secure- cookie must be Secure');
    throws(c, () => serialiseCookie('a', 'b', { path: 'app' }), 'a relative path is rejected');
    eq(c, serialiseCookie('__Host-a', 'b', { secure: true }), '__Host-a=b; Path=/; SameSite=Lax; Secure', 'a valid __Host- cookie is accepted');

    eq(c, parseCookieHeader('a=1; b=2'), { a: '1', b: '2' }, 'a cookie header is split');
    eq(c, parseCookieHeader('a=1; a=2'), { a: '2' }, 'a duplicate name keeps the last value');
    eq(c, parseCookieHeader('  a = 1 ; broken ; =x'), { a: '1' }, 'malformed chunks are ignored');
    eq(c, parseCookieHeader(''), {}, 'an empty header has no cookies');
    eq(c, parseCookieHeader('token=a=b'), { token: 'a=b' }, 'an equals sign in the value is kept');

    const request = { host: 'app.test', path: '/play/realm', secure: true };
    let jar = applySetCookie({}, 'session=abc123; Path=/; HttpOnly; Secure; SameSite=Lax', request, 0);
    eq(c, cookieHeader(jar, request, 0), 'session=abc123', 'a stored cookie is sent');
    eq(c, cookieHeader(jar, { ...request, secure: false }, 0), '', 'a Secure cookie is not sent over http');
    eq(c, cookieHeader(jar, { ...request, path: '/other' }, 0), 'session=abc123', 'a root-path cookie is sent everywhere');

    jar = applySetCookie(jar, 'scoped=1; Path=/play', request, 0);
    eq(c, cookieHeader(jar, { ...request, path: '/play/realm' }, 0), 'session=abc123; scoped=1', 'a scoped cookie matches its subtree');
    eq(c, cookieHeader(jar, { ...request, path: '/playing' }, 0), 'session=abc123', 'but not a path that merely shares a prefix');
    eq(c, defaultPath('/play/realm/1'), '/play/realm', 'the default path is the request directory');
    eq(c, defaultPath('/play'), '/', 'a top-level path defaults to the root');

    const replacing = applySetCookie(jar, 'scoped=2; Path=/play', request, 10);
    eq(c, cookieHeader(replacing, { ...request, path: '/play/x' }, 10), 'session=abc123; scoped=2', 're-issuing a cookie replaces it');
    eq(c, Object.keys(replacing).filter((key) => key.endsWith('|scoped')).length, 1, 'without leaving a duplicate record');

    const expired = applySetCookie(jar, 'session=x; Max-Age=0; Path=/', request, 0);
    eq(c, cookieHeader(expired, request, 0), 'scoped=1', 'Max-Age=0 deletes the cookie');
    const deleted = deleteCookie(jar, 'scoped', { ...request, path: '/play/x' }, 0);
    eq(c, cookieHeader(deleted, { ...request, path: '/play/x' }, 0), 'session=abc123', 'deleteCookie removes a scoped cookie');

    const shortLived = applySetCookie({}, 'flash=1; Max-Age=2; Path=/', request, 1000);
    eq(c, cookieHeader(shortLived, request, 2999), 'flash=1', 'a cookie is sent before its max age');
    eq(c, cookieHeader(shortLived, request, 3000), '', 'and not at its deadline');

    throws(c, () => applySetCookie({}, 'bad', request, 0), 'a pair without a name is rejected');
    throws(c, () => applySetCookie({}, 'a=1; SameSite=None', request, 0), 'a SameSite=None header without Secure is rejected');
    throws(c, () => applySetCookie({}, 'a=1; Domain=.elsewhere.test', request, 0), 'a foreign domain is rejected');
    throws(c, () => applySetCookie({}, '__Host-a=1; Path=/app; Secure', request, 0), 'an invalid __Host- header is rejected');
    throws(c, () => applySetCookie({}, 'a=1; SameSite=Sometimes', request, 0), 'an invalid SameSite value is rejected');
    throws(c, () => applySetCookie({}, 'a=1; Max-Age=soon', request, 0), 'a non-numeric Max-Age is rejected');
  },
});
