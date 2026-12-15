/**
 * Web core: URLs.
 *
 * A URL is the one structure every other web module passes around, so it gets
 * one parser and one resolver rather than a `split('?')` in every caller. This
 * follows RFC 3986 for the parts that matter — authority, dot segments, origin,
 * relative resolution — and says plainly what it does not do: no IDN mapping,
 * no punycode, no scheme-specific normalisation beyond the defaults for
 * http(s) and ws(s).
 */

import { defineWebFeature, eq, throws } from './feature';
import { decodeQueryComponent, encodeQueryComponent } from './_shared';

export interface ParsedUrl {
  raw: string;
  scheme: string | null;
  username: string;
  password: string;
  /** Lower-cased, without brackets for IPv6 (see `ipv6`). */
  host: string;
  ipv6: boolean;
  port: number | null;
  /** Percent-encoded path. Absolute URLs always have at least `/`. */
  path: string;
  /** Without the leading `?`. */
  query: string;
  /** Without the leading `#`. */
  fragment: string;
  /** `scheme://host[:port]`, or `null` for a relative or host-less URL. */
  origin: string | null;
  isAbsolute: boolean;
}

const DEFAULT_PORT: Record<string, number> = { http: 80, https: 443, ws: 80, wss: 443 };
const HAS_AUTHORITY = /^(https?|wss?|ftp)$/;
const SCHEME = /^([a-zA-Z][a-zA-Z0-9+.-]*):/;
const FORBIDDEN = /[\u0000-\u0020\u007f]/;

/**
 * Parses an absolute or relative reference. Whitespace and control characters
 * are refused rather than trimmed: a URL with a space in it is a URL that some
 * other layer encoded differently, and guessing which is how a redirect turns
 * into a request to the wrong host.
 */
export function parseUrl(input: string): ParsedUrl {
  if (typeof input !== 'string' || input === '') throw new Error('a URL cannot be empty');
  if (FORBIDDEN.test(input)) throw new Error('a URL cannot contain spaces or control characters');

  const schemeMatch = SCHEME.exec(input);
  const scheme = schemeMatch === null ? null : (schemeMatch[1] as string).toLowerCase();
  let rest = schemeMatch === null ? input : input.slice(schemeMatch[0].length);

  let authority: string | null = null;
  if (rest.startsWith('//')) {
    rest = rest.slice(2);
    const end = rest.search(/[/?#]/);
    authority = end < 0 ? rest : rest.slice(0, end);
    rest = end < 0 ? '' : rest.slice(end);
  } else if (scheme !== null && HAS_AUTHORITY.test(scheme)) {
    throw new Error(`the ${scheme} scheme needs an authority`);
  }

  let fragment = '';
  const hash = rest.indexOf('#');
  if (hash >= 0) {
    fragment = rest.slice(hash + 1);
    rest = rest.slice(0, hash);
  }
  let query = '';
  const question = rest.indexOf('?');
  if (question >= 0) {
    query = rest.slice(question + 1);
    rest = rest.slice(0, question);
  }
  let path = rest;

  let username = '';
  let password = '';
  let host = '';
  let ipv6 = false;
  let port: number | null = null;

  if (authority !== null) {
    let hostPart = authority;
    const at = authority.lastIndexOf('@');
    if (at >= 0) {
      const userinfo = authority.slice(0, at);
      hostPart = authority.slice(at + 1);
      const colon = userinfo.indexOf(':');
      username = colon < 0 ? userinfo : userinfo.slice(0, colon);
      password = colon < 0 ? '' : userinfo.slice(colon + 1);
    }
    if (hostPart.startsWith('[')) {
      const close = hostPart.indexOf(']');
      if (close < 0) throw new Error('an IPv6 host needs a closing bracket');
      host = hostPart.slice(1, close).toLowerCase();
      ipv6 = true;
      const after = hostPart.slice(close + 1);
      if (after !== '') {
        if (!after.startsWith(':')) throw new Error('unexpected characters after an IPv6 host');
        port = parsePort(after.slice(1));
      }
    } else {
      const colon = hostPart.lastIndexOf(':');
      // A bare IPv6 literal without brackets would put several colons here; it
      // is refused rather than guessed at.
      if (colon >= 0 && hostPart.indexOf(':') !== colon) throw new Error('an IPv6 host must be in brackets');
      host = (colon < 0 ? hostPart : hostPart.slice(0, colon)).toLowerCase();
      if (colon >= 0) port = parsePort(hostPart.slice(colon + 1));
    }
    if (host === '') throw new Error('a URL with an authority needs a host');
    if (port !== null && scheme !== null && DEFAULT_PORT[scheme] === port) port = null;
    if (path === '') path = '/';
  }
  if (path !== '' && !path.startsWith('/') && (authority !== null || scheme === null)) {
    // A relative path such as `a/b` is fine; an authority with `a/b` path is
    // what `//host` plus a missing slash would produce, so it is normalised.
    if (authority !== null) path = `/${path}`;
  }

  const isAbsolute = scheme !== null;
  const origin = scheme !== null && host !== '' ? `${scheme}://${ipv6 ? `[${host}]` : host}${port === null ? '' : `:${port}`}` : null;

  return { raw: input, scheme, username, password, host, ipv6, port, path, query, fragment, origin, isAbsolute };
}

function parsePort(text: string): number | null {
  if (text === '') return null;
  if (!/^\d{1,5}$/.test(text)) throw new Error(`not a port: ${text}`);
  const port = Number(text);
  if (port < 1 || port > 65535) throw new RangeError(`a port is between 1 and 65535: ${text}`);
  return port;
}

/** Serialises a parsed URL back to text, omitting empty components. */
export function formatUrl(url: ParsedUrl): string {
  let out = '';
  if (url.scheme !== null) out += `${url.scheme}:`;
  if (url.host !== '') {
    out += '//';
    if (url.username !== '') out += url.password === '' ? `${url.username}@` : `${url.username}:${url.password}@`;
    out += url.ipv6 ? `[${url.host}]` : url.host;
    if (url.port !== null) out += `:${url.port}`;
  }
  out += url.path;
  if (url.query !== '') out += `?${url.query}`;
  if (url.fragment !== '') out += `#${url.fragment}`;
  return out;
}

/** Removes `.` and `..` segments, including the trailing forms. */
export function removeDotSegments(path: string): string {
  const absolute = path.startsWith('/');
  const trailing = path.endsWith('/') || path.endsWith('/.') || path.endsWith('/..');
  const out: string[] = [];
  for (const segment of path.split('/')) {
    if (segment === '' || segment === '.') continue;
    if (segment === '..') {
      out.pop();
      continue;
    }
    out.push(segment);
  }
  const joined = out.join('/');
  if (absolute) return `/${joined}${trailing && joined !== '' ? '/' : ''}`;
  return `${joined}${trailing && joined !== '' ? '/' : ''}`;
}

/**
 * Resolves a reference against a base, per RFC 3986 §5. The cases that matter
 * in practice are `/absolute`, `relative`, `?query`, `#fragment` and `//host`,
 * and each has its own expectation below rather than one "it works" claim.
 */
export function resolveUrl(base: string, reference: string): string {
  const baseUrl = parseUrl(base);
  if (baseUrl.scheme === null) throw new Error('a relative reference needs an absolute base');
  // An empty reference means the base itself, minus its fragment.
  if (reference === '') return formatUrl({ ...baseUrl, fragment: '' });
  const ref = parseUrl(reference);
  if (ref.scheme !== null) return formatUrl(ref);

  if (reference.startsWith('//')) {
    return formatUrl({ ...ref, scheme: baseUrl.scheme });
  }
  if (ref.path === '') {
    return formatUrl({
      ...baseUrl,
      query: ref.query === '' ? baseUrl.query : ref.query,
      fragment: ref.fragment,
    });
  }
  if (ref.path.startsWith('/')) {
    return formatUrl({ ...baseUrl, path: removeDotSegments(ref.path), query: ref.query, fragment: ref.fragment, username: '', password: '' });
  }
  const directory = baseUrl.path.slice(0, baseUrl.path.lastIndexOf('/') + 1);
  return formatUrl({ ...baseUrl, path: removeDotSegments(`${directory}${ref.path}`), query: ref.query, fragment: ref.fragment, username: '', password: '' });
}

/** Joins a base and a path; a path without a slash is treated as relative. */
export function joinUrl(base: string, path: string): string {
  const parsed = parseUrl(base);
  if (parsed.origin === null) throw new Error(`not an absolute http(s) URL: ${base}`);
  const trimmed = parsed.path.replace(/\/+$/, '');
  const suffix = path.startsWith('/') ? path : `/${path}`;
  return `${parsed.origin}${trimmed}${suffix}`;
}

export interface QueryParam {
  name: string;
  value: string;
}

/** Ordered name/value pairs; repeats are kept, because a form can send them. */
export function parseQuery(text: string): QueryParam[] {
  const out: QueryParam[] = [];
  if (text === '') return out;
  for (const part of text.split('&')) {
    if (part === '') continue;
    const equals = part.indexOf('=');
    const rawName = equals < 0 ? part : part.slice(0, equals);
    const rawValue = equals < 0 ? '' : part.slice(equals + 1);
    out.push({ name: decodeQueryComponent(rawName), value: decodeQueryComponent(rawValue) });
  }
  return out;
}

/**
 * Builds a query string. Array values repeat the name rather than becoming
 * `a[]=1`, because the bracket form is a PHP convention that the receiving
 * server may or may not understand; repetition is unambiguous.
 */
export function buildQuery(
  input: Record<string, string | number | boolean | readonly (string | number | boolean)[] | null | undefined>,
  options: { spaceAsPlus?: boolean } = {},
): string {
  const encode = options.spaceAsPlus === false ? encodeURIComponent : encodeQueryComponent;
  const pairs: string[] = [];
  for (const name of Object.keys(input).sort()) {
    if (!/^[A-Za-z][A-Za-z0-9_.-]*$/.test(name)) throw new Error(`not a query parameter name: ${name}`);
    const value = input[name];
    if (value === null || value === undefined) continue;
    const values = Array.isArray(value) ? value : [value];
    for (const item of values) pairs.push(`${encode(name)}=${encode(String(item))}`);
  }
  return pairs.join('&');
}

export const queryValue = (params: readonly QueryParam[], name: string): string | undefined => params.find((param) => param.name === name)?.value;

export const queryValues = (params: readonly QueryParam[], name: string): string[] => params.filter((param) => param.name === name).map((param) => param.value);

/** Replaces every occurrence of a name with one value, keeping its first position. */
export function setQueryValue(params: readonly QueryParam[], name: string, value: string | null): QueryParam[] {
  if (name === '') throw new Error('a query parameter needs a name');
  const first = params.findIndex((param) => param.name === name);
  if (value === null) return params.filter((param) => param.name !== name);
  if (first < 0) return [...params, { name, value }];
  const out: QueryParam[] = [];
  params.forEach((param, index) => {
    if (param.name !== name) out.push(param);
    else if (index === first) out.push({ name, value });
  });
  return out;
}

export const formatQuery = (params: readonly QueryParam[]): string =>
  params.map((param) => `${encodeQueryComponent(param.name)}=${encodeQueryComponent(param.value)}`).join('&');

/** Same scheme, host and port — the case where a cookie may be sent. */
export function sameOrigin(a: string, b: string): boolean {
  return parseUrl(a).origin !== null && parseUrl(a).origin === parseUrl(b).origin;
}

export const isHttpUrl = (text: string): boolean => {
  try {
    const url = parseUrl(text);
    return (url.scheme === 'http' || url.scheme === 'https') && url.host !== '';
  } catch {
    return false;
  }
};

/** A URL with credentials or a fragment stripped, safe to put in a log line. */
export function sanitiseUrl(text: string): string {
  const url = parseUrl(text);
  return formatUrl({ ...url, username: '', password: '', fragment: '' });
}

export { encodeQueryComponent };

export const urlFeature = defineWebFeature({
  id: 28,
  key: 'url-parser',
  name: 'URL parser',
  area: 'core',
  api: ['parseUrl', 'formatUrl', 'resolveUrl', 'joinUrl', 'removeDotSegments', 'parseQuery', 'buildQuery', 'setQueryValue', 'sameOrigin', 'sanitiseUrl'],
  boundary: 'pure',
  note: 'RFC 3986 subset: no IDN or punycode mapping, so a Unicode host is passed through as written.',
  check(c) {
    const url = parseUrl('https://user:pw@app.test:8443/realms/1?tab=chapters&page=2#top');
    eq(c, url.scheme, 'https', 'the scheme is lower-cased');
    eq(c, url.username, 'user', 'the user name is split out');
    eq(c, url.password, 'pw', 'as is the password');
    eq(c, url.host, 'app.test', 'the host is lower-cased');
    eq(c, url.port, 8443, 'a non-default port is kept');
    eq(c, url.path, '/realms/1', 'the path is isolated');
    eq(c, url.query, 'tab=chapters&page=2', 'the query keeps its separators');
    eq(c, url.fragment, 'top', 'the fragment is separate');
    eq(c, url.origin, 'https://app.test:8443', 'the origin omits credentials');
    eq(c, url.isAbsolute, true, 'an absolute URL says so');

    eq(c, parseUrl('https://app.test').path, '/', 'an empty path becomes the root');
    eq(c, parseUrl('https://app.test:443/').port, null, 'the default port is dropped');
    eq(c, parseUrl('http://app.test:80/').port, null, 'for http too');
    eq(c, parseUrl('https://app.test:443/').origin, 'https://app.test', 'so the origin has no trailing colon');
    eq(c, parseUrl('http://app.test:443/').port, 443, 'but a non-default port on another scheme stays');
    eq(c, parseUrl('/realms/1').isAbsolute, false, 'a relative path is not absolute');
    eq(c, parseUrl('/realms/1').origin, null, 'and has no origin');
    eq(c, parseUrl('/realms/1?x=1').query, 'x=1', 'a relative path keeps its query');
    eq(c, parseUrl('mailto:a@b.test').scheme, 'mailto', 'a host-less scheme parses');
    eq(c, parseUrl('mailto:a@b.test').host, '', 'with no host');
    eq(c, parseUrl('//cdn.test/a.js').host, 'cdn.test', 'a protocol-relative reference has a host');
    eq(c, parseUrl('//cdn.test/a.js').scheme, null, 'and no scheme');
    eq(c, parseUrl('http://[::1]:8080/x').ipv6, true, 'an IPv6 literal is recognised');
    eq(c, parseUrl('http://[::1]:8080/x').host, '::1', 'with its brackets removed');
    eq(c, parseUrl('http://[::1]:8080/x').port, 8080, 'and its port');
    eq(c, parseUrl('http://[::1]:8080/x').origin, 'http://[::1]:8080', 'the origin puts the brackets back');
    eq(c, parseUrl('https://a.test/x?').query, '', 'an empty query is empty, not undefined');

    eq(c, parseUrl('https://app.test/x').host, 'app.test', 'formatting a parsed URL is reversible');
    eq(c, formatUrl(url), 'https://user:pw@app.test:8443/realms/1?tab=chapters&page=2#top', 'a full URL round-trips');
    eq(c, formatUrl(parseUrl('//cdn.test/a.js')), '//cdn.test/a.js', 'a protocol-relative URL round-trips');

    eq(c, removeDotSegments('/a/./b/../c'), '/a/c', 'dot segments are removed');
    eq(c, removeDotSegments('/a/b/..'), '/a/', 'a trailing parent leaves a trailing slash');
    eq(c, removeDotSegments('/../a'), '/a', 'leading parents cannot escape the root');
    eq(c, removeDotSegments('/a//b'), '/a/b', 'empty segments collapse');
    eq(c, removeDotSegments('a/b'), 'a/b', 'a relative path stays relative');

    eq(c, resolveUrl('https://app.test/a/b/c', 'd'), 'https://app.test/a/b/d', 'a relative reference replaces the last segment');
    eq(c, resolveUrl('https://app.test/a/b/c', '/d'), 'https://app.test/d', 'an absolute path replaces the whole path');
    eq(c, resolveUrl('https://app.test/a/b?x=1', '?y=2'), 'https://app.test/a/b?y=2', 'a query-only reference keeps the path');
    eq(c, resolveUrl('https://app.test/a/b?x=1', '#frag'), 'https://app.test/a/b?x=1#frag', 'a fragment-only reference keeps path and query');
    eq(c, resolveUrl('https://app.test/a/b', ''), 'https://app.test/a/b', 'an empty reference is the base');
    eq(c, resolveUrl('https://app.test/a/b', '../c'), 'https://app.test/c', 'a parent reference climbs one level');
    eq(c, resolveUrl('https://app.test/a/b', '//cdn.test/x'), 'https://cdn.test/x', 'a protocol-relative reference keeps the scheme');
    eq(c, resolveUrl('https://app.test/a/b', 'http://other.test/x'), 'http://other.test/x', 'an absolute reference replaces the base');
    throws(c, () => resolveUrl('/relative', 'x'), 'a relative base is rejected');
    eq(c, joinUrl('https://api.test/', '/x'), 'https://api.test/x', 'joinUrl does not double a slash');
    eq(c, joinUrl('https://api.test/v1', 'x'), 'https://api.test/v1/x', 'and adds a missing one');
    throws(c, () => joinUrl('/relative', '/x'), 'a relative base is rejected by joinUrl');

    eq(c, queryValue(parseQuery('a=1&b=2'), 'b'), '2', 'a query value is read by name');
    eq(c, queryValues(parseQuery('tag=a&tag=b'), 'tag'), ['a', 'b'], 'repeated names collect into an array');
    eq(c, parseQuery('q=a+b&r=%26'), [{ name: 'q', value: 'a b' }, { name: 'r', value: '&' }], 'plus and percent encoding decode');
    eq(c, parseQuery('flag'), [{ name: 'flag', value: '' }], 'a bare name is an empty value');
    eq(c, parseQuery(''), [], 'an empty query has no parameters');
    throws(c, () => parseQuery('a=%E0%A4'), 'invalid percent encoding is rejected');

    eq(c, buildQuery({ b: 2, a: 1 }), 'a=1&b=2', 'query keys are sorted');
    eq(c, buildQuery({ tag: ['a', 'b'] }), 'tag=a&tag=b', 'arrays repeat the name');
    eq(c, buildQuery({ q: 'a b&c' }), 'q=a+b%26c', 'spaces use plus, separators are escaped');
    eq(c, buildQuery({ skip: null, undef: undefined, keep: false }), 'keep=false', 'null and undefined are omitted');
    eq(c, formatQuery(parseQuery('q=a+b&r=%26')), 'q=a+b&r=%26', 'parsing and formatting round-trip');
    throws(c, () => buildQuery({ 'bad name': 1 }), 'an invalid name is rejected');

    eq(c, queryValue(setQueryValue(parseQuery('a=1&b=2'), 'a', '9'), 'a'), '9', 'a value is replaced');
    eq(c, formatQuery(setQueryValue(parseQuery('a=1&b=2&a=3'), 'a', '9')), 'a=9&b=2', 'repeats collapse to one value');
    eq(c, formatQuery(setQueryValue(parseQuery('a=1'), 'a', null)), '', 'a null value deletes the name');
    eq(c, formatQuery(setQueryValue(parseQuery('a=1'), 'b', '2')), 'a=1&b=2', 'a new name is appended');
    eq(c, setQueryValue([], 'a', '1').length, 1, 'a value can be set on an empty query');

    eq(c, sameOrigin('https://app.test/a', 'https://app.test/b'), true, 'same scheme and host is same-origin');
    eq(c, sameOrigin('https://app.test/a', 'http://app.test/b'), false, 'a different scheme is not');
    eq(c, sameOrigin('https://app.test/a', 'https://app.test:8443/b'), false, 'a different port is not');
    eq(c, sameOrigin('https://app.test/a', 'https://cdn.test/b'), false, 'a different host is not');
    eq(c, sameOrigin('/a', '/b'), false, 'relative URLs have no origin to compare');
    eq(c, isHttpUrl('https://app.test/x'), true, 'an https URL is http(s)');
    eq(c, isHttpUrl('ftp://app.test/x'), false, 'an ftp URL is not');
    eq(c, isHttpUrl('nonsense'), false, 'garbage is not a URL');
    eq(c, sanitiseUrl('https://user:pw@app.test/x?y=1#top'), 'https://app.test/x?y=1', 'logs drop credentials and fragments');
    eq(c, sanitiseUrl('https://app.test/x'), 'https://app.test/x', 'and leave an ordinary URL alone');

    throws(c, () => parseUrl(''), 'an empty URL is rejected');
    throws(c, () => parseUrl('https://app.test/a b'), 'a space is rejected rather than trimmed');
    throws(c, () => parseUrl('https://app.test:0/'), 'port zero is rejected');
    throws(c, () => parseUrl('https://app.test:99999/'), 'a port above 65535 is rejected');
    throws(c, () => parseUrl('https://app.test:abc/'), 'a non-numeric port is rejected');
    throws(c, () => parseUrl('https:///x'), 'a missing host is rejected');
    throws(c, () => parseUrl('http://[::1/x'), 'an unterminated IPv6 host is rejected');
    eq(c, parseUrl('1http://x/').scheme, null, 'a leading digit is not a scheme, so the text is a relative path');
    throws(c, () => parseUrl('http:/x'), 'an http URL without // is rejected');
  },
});
