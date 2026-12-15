/**
 * Web UI: the app shell.
 *
 * Installability, forms and discoverability. The installable-app rules are
 * checked against what a browser actually requires (a start URL, a 192 and a
 * 512 icon, a display mode); the service-worker policy is a pure function of a
 * request so it can be asserted without a worker container.
 */

import { defineWebFeature, eq, throws, truth } from '../core/feature';
import { assertNonNegative, escapeAttribute, escapeHtml, escapeJsonForHtml, escapeXml, truncateText } from '../core/_shared';
import { parseUrl } from '../core/url';

/* ---------------------------------------------------------------- 3 PWA */

export interface ManifestIcon {
  src: string;
  sizes: string;
  type: string;
  purpose?: 'any' | 'maskable';
}

export interface ManifestInput {
  name: string;
  shortName: string;
  startUrl: string;
  themeColor: string;
  backgroundColor: string;
  icons: readonly ManifestIcon[];
  display?: 'standalone' | 'fullscreen' | 'minimal-ui' | 'browser';
  scope?: string;
  lang?: string;
}

export interface Manifest {
  name: string;
  short_name: string;
  start_url: string;
  scope: string;
  display: string;
  theme_color: string;
  background_color: string;
  lang: string;
  icons: ManifestIcon[];
}

const HEX_COLOUR = /^#[0-9a-fA-F]{6}$/;

/**
 * A manifest a browser will actually accept: installability needs a start URL,
 * a name, a display mode and a 192px and a 512px icon. Missing any of those is
 * not a warning — the install prompt simply never appears.
 */
export function buildManifest(input: ManifestInput): Manifest {
  const name = input.name.trim();
  const shortName = input.shortName.trim();
  if (name === '') throw new Error('a manifest needs a name');
  if (shortName === '') throw new Error('a manifest needs a short name');
  if (shortName.length > 12) throw new Error('a manifest short name is capped at 12 characters');
  if (!input.startUrl.startsWith('/')) throw new Error('a start URL must be a same-origin path');
  if (!HEX_COLOUR.test(input.themeColor) || !HEX_COLOUR.test(input.backgroundColor)) throw new Error('manifest colours must be six-digit hex');
  const display = input.display ?? 'standalone';

  const sizes = new Set(input.icons.map((icon) => icon.sizes));
  if (!sizes.has('192x192')) throw new Error('an installable app needs a 192x192 icon');
  if (!sizes.has('512x512')) throw new Error('an installable app needs a 512x512 icon');
  for (const icon of input.icons) {
    if (!/^\d+x\d+$/.test(icon.sizes)) throw new Error(`not an icon size: ${icon.sizes}`);
    if (!/^image\//.test(icon.type)) throw new Error(`not an image type: ${icon.type}`);
  }

  return {
    name,
    short_name: shortName,
    start_url: input.startUrl,
    scope: input.scope ?? '/',
    display,
    theme_color: input.themeColor,
    background_color: input.backgroundColor,
    lang: input.lang ?? 'en',
    icons: input.icons.map((icon) => ({ ...icon })),
  };
}

/** Bump the version and every cached asset is re-fetched once. */
export const cacheName = (version: number): string => {
  if (!Number.isInteger(version) || version < 1) throw new RangeError('a cache version is a positive whole number');
  return `tsbe-v${version}`;
};

export type CacheStrategy = 'precache' | 'cache-first' | 'network-first' | 'network-only' | 'offline';

/**
 * Pathname of an absolute or root-relative URL, without query or hash. The
 * URL parser already splits those correctly, so this delegates rather than
 * re-deriving them with string splits that miss credentials or IPv6 hosts.
 */
export function urlPath(url: string): string {
  let path: string;
  try {
    path = parseUrl(url).path;
  } catch {
    return '/';
  }
  if (path === '') return '/';
  return path.startsWith('/') ? path : `/${path}`;
}

export interface CachePlan {
  version: number;
  precache: readonly string[];
  /** Path served when a navigation fails offline. */
  offlineUrl: string;
}

export interface RequestLike {
  url: string;
  method: string;
  mode: 'navigate' | 'cors' | 'no-cors';
  sameOrigin: boolean;
}

/**
 * How one request is served. A navigation is network-first so a new deploy is
 * picked up, an immutable asset is cache-first, and anything cross-origin is
 * network-only: caching an opaque response makes it unusable and unverifiable.
 */
export function routeRequest(request: RequestLike, plan: CachePlan): CacheStrategy {
  if (request.method.toUpperCase() !== 'GET') return 'network-only';
  if (!request.sameOrigin) return 'network-only';
  if (request.mode === 'navigate') return 'network-first';
  // Compare the pathname, not the whole URL: a full URL never matches a
  // precache entry, which silently sends every asset to the cache-first branch.
  const pathname = urlPath(request.url);
  if (plan.precache.includes(pathname)) return 'cache-first';
  if (pathname.startsWith('/api/')) return 'network-first';
  return 'cache-first';
}

/** A deduplicated precache list, because a duplicate costs a second fetch. */
export function precacheEntries(paths: readonly string[]): string[] {
  const out: string[] = [];
  for (const path of paths) {
    if (!path.startsWith('/')) throw new Error(`a precache entry must be a root path: ${path}`);
    if (!out.includes(path)) out.push(path);
  }
  return out;
}

/** A failed navigation falls back to the offline page rather than the browser error. */
export function offlineFallback(strategy: CacheStrategy, plan: CachePlan): string | null {
  return strategy === 'network-first' ? plan.offlineUrl : null;
}

export const pwaFeature = defineWebFeature({
  id: 3,
  key: 'pwa-support',
  name: 'PWA support',
  area: 'ui',
  api: ['buildManifest', 'cacheName', 'routeRequest', 'urlPath', 'precacheEntries', 'offlineFallback'],
  boundary: 'host-api',
  note: 'Manifest and cache policy are real; registering the worker and Cache Storage is the host.',
  check(c) {
    const icons: ManifestIcon[] = [
      { src: '/icon-192.png', sizes: '192x192', type: 'image/png' },
      { src: '/icon-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' },
    ];
    const manifest = buildManifest({
      name: 'Stories of Empires',
      shortName: 'Empires',
      startUrl: '/play',
      themeColor: '#0A1128',
      backgroundColor: '#0A1128',
      icons,
    });
    eq(c, manifest.display, 'standalone', 'the default display mode is standalone');
    eq(c, manifest.scope, '/', 'the scope defaults to the root');
    truth(c, (JSON.parse(JSON.stringify(manifest)) as Manifest).icons.length === 2, 'the manifest survives a JSON round trip');
    eq(c, manifest.icons[1]?.purpose, 'maskable', 'icon purpose is preserved');
    throws(c, () => buildManifest({ name: '', shortName: 'x', startUrl: '/', themeColor: '#000000', backgroundColor: '#000000', icons }), 'an empty name is rejected');
    throws(c, () => buildManifest({ name: 'N', shortName: 'abcdefghijklmn', startUrl: '/', themeColor: '#000000', backgroundColor: '#000000', icons }), 'an over-long short name is rejected');
    throws(c, () => buildManifest({ name: 'N', shortName: 'N', startUrl: 'https://evil.example', themeColor: '#000000', backgroundColor: '#000000', icons }), 'a cross-origin start URL is rejected');
    throws(c, () => buildManifest({ name: 'N', shortName: 'N', startUrl: '/', themeColor: 'navy', backgroundColor: '#000000', icons }), 'a named colour is rejected');
    throws(
      c,
      () => buildManifest({ name: 'N', shortName: 'N', startUrl: '/', themeColor: '#000000', backgroundColor: '#000000', icons: [icons[0] as ManifestIcon] }),
      'a manifest without a 512px icon is not installable',
    );

    eq(c, cacheName(3), 'tsbe-v3', 'the cache is versioned');
    truth(c, cacheName(4) !== cacheName(3), 'a version bump produces a new cache');
    throws(c, () => cacheName(0), 'a zero cache version is rejected');

    const plan: CachePlan = { version: 2, precache: ['/app.js', '/styles.css'], offlineUrl: '/offline.html' };
    const nav: RequestLike = { url: 'https://x.test/play', method: 'GET', mode: 'navigate', sameOrigin: true };
    eq(c, routeRequest(nav, plan), 'network-first', 'a navigation goes to the network first');
    eq(c, offlineFallback(routeRequest(nav, plan), plan), '/offline.html', 'and falls back to the offline page');
    eq(c, routeRequest({ ...nav, url: 'https://x.test/app.js', mode: 'cors' }, plan), 'cache-first', 'a precached asset is cache-first');
    eq(c, routeRequest({ ...nav, url: 'https://x.test/app.js?v=2', mode: 'cors' }, plan), 'cache-first', 'a query string does not defeat the match');
    eq(c, routeRequest({ ...nav, url: 'https://x.test/api/realms', mode: 'cors' }, plan), 'network-first', 'API calls prefer the network');
    eq(c, routeRequest({ ...nav, method: 'POST' }, plan), 'network-only', 'a write is never served from cache');
    eq(c, routeRequest({ ...nav, sameOrigin: false }, plan), 'network-only', 'a cross-origin request is never cached');
    eq(c, routeRequest({ ...nav, url: 'https://x.test/other.js', mode: 'cors' }, plan), 'cache-first', 'an uncached same-origin asset still uses the cache first');
    eq(c, offlineFallback('cache-first', plan), null, 'a cache-first miss has no offline page');

    eq(c, precacheEntries(['/a.js', '/b.css', '/a.js']), ['/a.js', '/b.css'], 'the precache list is deduplicated');
    throws(c, () => precacheEntries(['a.js']), 'a relative precache entry is rejected');
  },
});

/* ---------------------------------------------------------------- 6 Forms */

export type Rule =
  | { kind: 'required' }
  | { kind: 'minLength'; value: number }
  | { kind: 'maxLength'; value: number }
  | { kind: 'email' }
  | { kind: 'pattern'; value: RegExp; message?: string };

export interface FieldResult {
  ok: boolean;
  message: string;
}

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/;

/**
 * One field, one message. The first failing rule wins, because a form that
 * lists everything wrong with a field at once reads as an accusation.
 */
export function validateField(value: string, rules: readonly Rule[]): FieldResult {
  const text = value.trim();
  for (const rule of rules) {
    if (rule.kind === 'required' && text === '') return { ok: false, message: 'This field is required' };
    if (rule.kind === 'minLength' && text.length > 0 && text.length < rule.value) return { ok: false, message: `Use at least ${rule.value} characters` };
    if (rule.kind === 'maxLength' && text.length > rule.value) return { ok: false, message: `Use at most ${rule.value} characters` };
    if (rule.kind === 'email' && text !== '' && !EMAIL.test(text)) return { ok: false, message: 'Enter an email address like name@example.com' };
    if (rule.kind === 'pattern' && text !== '' && !rule.value.test(text)) {
      return { ok: false, message: rule.message ?? 'This value has the wrong format' };
    }
  }
  return { ok: true, message: '' };
}

export interface FormField {
  id: string;
  value: string;
  rules: readonly Rule[];
}

export interface FormResult {
  valid: boolean;
  errors: Record<string, string>;
  /** The field to focus first, in DOM order. */
  firstError: string | null;
}

export function validateForm(fields: readonly FormField[]): FormResult {
  const errors: Record<string, string> = {};
  let firstError: string | null = null;
  for (const field of fields) {
    const result = validateField(field.value, field.rules);
    if (!result.ok) {
      errors[field.id] = result.message;
      firstError ??= field.id;
    }
  }
  return { valid: firstError === null, errors, firstError };
}

export interface FileCheck {
  ok: boolean;
  reason: 'type' | 'size' | 'empty' | null;
}

/** Client-side file checks; the server still has to repeat them. */
export function checkFile(file: { name: string; size: number; type: string }, opts: { maxBytes: number; types: readonly string[] }): FileCheck {
  assertNonNegative(file.size, 'a file size');
  if (!(opts.maxBytes > 0)) throw new RangeError('a maximum file size must be positive');
  if (file.size === 0) return { ok: false, reason: 'empty' };
  if (file.size > opts.maxBytes) return { ok: false, reason: 'size' };
  const allowed = opts.types.some((type) => type === file.type || (type.endsWith('/*') && file.type.startsWith(type.slice(0, -1))));
  if (!allowed) return { ok: false, reason: 'type' };
  return { ok: true, reason: null };
}

export interface MultipartPart {
  name: string;
  value: string;
  filename?: string;
  contentType?: string;
}

const CRLF = '\r\n';

/**
 * A multipart body. The boundary is validated as a token and every part header
 * is stripped of quotes and CRLF, so a crafted filename cannot add a part.
 */
export function multipart(parts: readonly MultipartPart[], boundary: string): { body: string; contentType: string } {
  if (!/^[0-9a-zA-Z'()+_,\-./:=? ]{1,70}$/.test(boundary) || boundary.endsWith(' ')) throw new Error('not a valid multipart boundary');
  if (parts.length === 0) throw new RangeError('a multipart body needs at least one part');
  const safe = (text: string): string => text.replace(/[\r\n"]/g, '_');
  const chunks: string[] = [];
  for (const part of parts) {
    if (part.name.trim() === '') throw new Error('a multipart part needs a name');
    chunks.push(`--${boundary}${CRLF}`);
    const filename = part.filename === undefined ? '' : `; filename="${safe(part.filename)}"`;
    chunks.push(`Content-Disposition: form-data; name="${safe(part.name)}"${filename}${CRLF}`);
    if (part.contentType !== undefined) chunks.push(`Content-Type: ${safe(part.contentType)}${CRLF}`);
    chunks.push(CRLF, part.value, CRLF);
  }
  chunks.push(`--${boundary}--${CRLF}`);
  return { body: chunks.join(''), contentType: `multipart/form-data; boundary=${boundary}` };
}

export const formsFeature = defineWebFeature({
  id: 6,
  key: 'forms',
  name: 'Forms',
  area: 'ui',
  api: ['validateField', 'validateForm', 'checkFile', 'multipart'],
  boundary: 'pure',
  note: 'Validation and encoding only; the host owns the input elements.',
  check(c) {
    eq(c, validateField('', [{ kind: 'required' }]).ok, false, 'an empty required field fails');
    eq(c, validateField('   ', [{ kind: 'required' }]).message, 'This field is required', 'whitespace does not satisfy required');
    eq(c, validateField('abc', [{ kind: 'minLength', value: 4 }]).ok, false, 'a short value fails');
    eq(c, validateField('abcd', [{ kind: 'minLength', value: 4 }]).ok, true, 'the limit is inclusive');
    eq(c, validateField('', [{ kind: 'minLength', value: 4 }]).ok, true, 'an optional empty field is not short');
    eq(c, validateField('a@b', [{ kind: 'email' }]).ok, false, 'an address without a dot fails');
    eq(c, validateField('a@b.co', [{ kind: 'email' }]).ok, true, 'a normal address passes');
    eq(c, validateField('x@y.io', [{ kind: 'email' }]).message, '', 'a passing field has no message');
    eq(c, validateField('abc', [{ kind: 'pattern', value: /^\d+$/, message: 'Digits only' }]).message, 'Digits only', 'a custom pattern message is used');
    eq(c, validateField('abc', [{ kind: 'pattern', value: /^\d+$/ }]).ok, false, 'a pattern mismatch fails');

    const form = validateForm([
      { id: 'name', value: '', rules: [{ kind: 'required' }] },
      { id: 'email', value: 'nope', rules: [{ kind: 'email' }] },
      { id: 'bio', value: 'hello', rules: [] },
    ]);
    eq(c, form.valid, false, 'a form with errors is invalid');
    eq(c, form.firstError, 'name', 'the first error in DOM order is focused');
    eq(c, form.errors.email, 'Enter an email address like name@example.com', 'each field keeps its own message');
    eq(c, Object.keys(form.errors).length, 2, 'only failing fields appear');
    eq(c, validateForm([{ id: 'a', value: 'x', rules: [{ kind: 'required' }] }]).valid, true, 'a clean form is valid');

    eq(c, checkFile({ name: 'a.png', size: 10, type: 'image/png' }, { maxBytes: 100, types: ['image/*'] }).ok, true, 'an allowed image passes');
    eq(c, checkFile({ name: 'a.png', size: 200, type: 'image/png' }, { maxBytes: 100, types: ['image/*'] }).reason, 'size', 'an oversized file is rejected for size');
    eq(c, checkFile({ name: 'a.exe', size: 10, type: 'application/x-msdownload' }, { maxBytes: 100, types: ['image/*'] }).reason, 'type', 'a disallowed type is rejected');
    eq(c, checkFile({ name: 'a.png', size: 0, type: 'image/png' }, { maxBytes: 100, types: ['image/*'] }).reason, 'empty', 'an empty file is rejected');
    throws(c, () => checkFile({ name: 'a', size: -1, type: 'image/png' }, { maxBytes: 10, types: ['image/*'] }), 'a negative size is rejected');

    const body = multipart(
      [
        { name: 'title', value: 'Realm' },
        { name: 'banner', value: 'bytes', filename: 'banner.png', contentType: 'image/png' },
      ],
      '----tsbe',
    );
    eq(c, body.contentType, 'multipart/form-data; boundary=----tsbe', 'the content type names the boundary');
    // RFC 7578: the delimiter is CRLF + "--" + boundary, so the body opens with
    // two dashes prepended to the boundary value itself.
    truth(c, body.body.startsWith(`------tsbe${CRLF}`), 'the body starts with the dashed boundary');
    truth(c, body.body.endsWith(`------tsbe--${CRLF}`), 'and ends with the closing delimiter');
    eq(c, body.body.split(`------tsbe`).length - 1, 3, 'two parts and a terminating delimiter');
    truth(c, body.body.includes('filename="banner.png"'), 'a file part carries its filename');
    truth(c, body.body.includes('Content-Type: image/png'), 'and its content type');
    const injected = multipart([{ name: 'a', value: 'x', filename: 'bad"\r\nContent-Type: text/html' }], 'b');
    truth(c, !injected.body.includes('\r\nContent-Type: text/html'), 'a filename cannot inject a header');
    throws(c, () => multipart([], 'b'), 'an empty multipart body is rejected');
    throws(c, () => multipart([{ name: 'a', value: 'x' }], 'bad\nboundary'), 'a boundary with a line break is rejected');
    throws(c, () => multipart([{ name: ' ', value: 'x' }], 'b'), 'a part without a name is rejected');
  },
});

/* ------------------------------------------------------------------ 7 SEO */

export interface PageMeta {
  title: string;
  description: string;
  canonical: string;
  siteName: string;
  image?: string;
  type?: 'website' | 'article';
  locale?: string;
}

export const TITLE_LIMIT = 60;
export const DESCRIPTION_LIMIT = 160;

const requireAbsolute = (url: string, name: string): string => {
  if (!/^https?:\/\/[^\s]+$/.test(url)) throw new Error(`${name} must be an absolute http(s) URL`);
  return url;
};

/**
 * Meta tags. Titles and descriptions are truncated rather than rejected —
 * search engines truncate them anyway, so the page should decide where. The
 * title keeps the brand at the end, which is the part worth losing first.
 */
export function metaTags(meta: PageMeta): string[] {
  const title = truncateText(meta.title.trim(), TITLE_LIMIT);
  const description = truncateText(meta.description.trim(), DESCRIPTION_LIMIT);
  if (title === '') throw new Error('a page needs a title');
  if (description === '') throw new Error('a page needs a description');
  requireAbsolute(meta.canonical, 'a canonical URL');
  const tags = [
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width, initial-scale=1">',
    `<title>${escapeHtml(title)}</title>`,
    `<meta name="description" content="${escapeAttribute(description)}">`,
    `<link rel="canonical" href="${escapeAttribute(meta.canonical)}">`,
  ];
  if (meta.image !== undefined) tags.push(`<meta name="twitter:image" content="${escapeAttribute(requireAbsolute(meta.image, 'an image URL'))}">`);
  return tags;
}

export function openGraph(meta: PageMeta): string[] {
  const tags = [
    `<meta property="og:title" content="${escapeAttribute(truncateText(meta.title.trim(), TITLE_LIMIT))}">`,
    `<meta property="og:description" content="${escapeAttribute(truncateText(meta.description.trim(), DESCRIPTION_LIMIT))}">`,
    `<meta property="og:type" content="${meta.type ?? 'website'}">`,
    `<meta property="og:url" content="${escapeAttribute(requireAbsolute(meta.canonical, 'a canonical URL'))}">`,
    `<meta property="og:site_name" content="${escapeAttribute(meta.siteName)}">`,
    `<meta property="og:locale" content="${escapeAttribute(meta.locale ?? 'en_GB')}">`,
    `<meta name="twitter:card" content="${meta.image === undefined ? 'summary' : 'summary_large_image'}">`,
  ];
  if (meta.image !== undefined) tags.push(`<meta property="og:image" content="${escapeAttribute(requireAbsolute(meta.image, 'an image URL'))}">`);
  return tags;
}

/** JSON-LD must not be able to close its own script element. */
export function jsonLd(data: Record<string, unknown>): string {
  const json = JSON.stringify(data);
  if (json === undefined) throw new Error('JSON-LD needs an object');
  return `<script type="application/ld+json">${escapeJsonForHtml(json)}</script>`;
}

export interface SitemapEntry {
  loc: string;
  lastmod?: string;
  changefreq?: 'always' | 'daily' | 'weekly' | 'monthly' | 'yearly' | 'never';
  priority?: number;
}

/**
 * A sitemap in the order search engines prefer: stable, deduplicated, and with
 * priorities that stay within 0–1. A duplicate loc is dropped because two
 * entries for one URL is a content-management bug, not a ranking signal.
 */
export function sitemap(entries: readonly SitemapEntry[]): string {
  if (entries.length === 0) throw new RangeError('a sitemap needs at least one URL');
  const seen = new Set<string>();
  const rows = [...entries]
    .sort((a, b) => (a.loc < b.loc ? -1 : a.loc > b.loc ? 1 : 0))
    .filter((entry) => {
      requireAbsolute(entry.loc, 'a sitemap URL');
      if (seen.has(entry.loc)) return false;
      seen.add(entry.loc);
      return true;
    })
    .map((entry) => {
      if (entry.lastmod !== undefined && !/^\d{4}-\d{2}-\d{2}(T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2}))?$/.test(entry.lastmod)) {
        throw new Error(`not an ISO date: ${entry.lastmod}`);
      }
      if (entry.priority !== undefined && !(entry.priority >= 0 && entry.priority <= 1)) throw new RangeError('a sitemap priority is between 0 and 1');
      const parts = [`<loc>${escapeXml(entry.loc)}</loc>`];
      if (entry.lastmod !== undefined) parts.push(`<lastmod>${entry.lastmod}</lastmod>`);
      if (entry.changefreq !== undefined) parts.push(`<changefreq>${entry.changefreq}</changefreq>`);
      if (entry.priority !== undefined) parts.push(`<priority>${entry.priority.toFixed(1)}</priority>`);
      return `  <url>${parts.join('')}</url>`;
    });
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${rows.join('\n')}\n</urlset>`;
}

export const seoFeature = defineWebFeature({
  id: 7,
  key: 'seo',
  name: 'SEO',
  area: 'ui',
  api: ['metaTags', 'openGraph', 'jsonLd', 'sitemap', 'TITLE_LIMIT', 'DESCRIPTION_LIMIT'],
  boundary: 'pure',
  note: 'Returns tag strings; the host renders them into <head>.',
  check(c) {
    const meta: PageMeta = {
      title: 'Stories of Empires',
      description: 'Play a real figure through a whole life, one choice at a time.',
      canonical: 'https://empires.example/',
      siteName: 'Stories of Empires',
      image: 'https://empires.example/card.png',
    };
    const tags = metaTags(meta);
    truth(c, tags.some((tag) => tag.startsWith('<title>')), 'a title tag is emitted');
    truth(c, tags.some((tag) => tag.includes('name="description"')), 'and a description');
    truth(c, tags.some((tag) => tag.includes('rel="canonical"')), 'and a canonical link');
    truth(c, tags.some((tag) => tag.includes('width=device-width')), 'the viewport tag is present for mobile');
    eq(c, metaTags({ ...meta, title: 'x'.repeat(200) }).some((tag) => tag.includes('\u2026')), true, 'an over-long title is truncated, not rejected');

    const og = openGraph(meta);
    truth(c, og.some((tag) => tag.includes('og:title')), 'Open Graph carries the title');
    truth(c, og.some((tag) => tag.includes('og:image')), 'and the image when present');
    truth(c, og.some((tag) => tag.includes('summary_large_image')), 'a large card is chosen when there is an image');
    truth(c, openGraph({ ...meta, image: undefined }).some((tag) => tag.includes('content="summary"')), 'and a small one when there is not');
    truth(c, og.every((tag) => tag.includes('property="og:') || tag.includes('name="twitter:')), 'every tag is a meta element');

    const escaped = openGraph({ ...meta, title: 'A "quoted" & titled page' });
    truth(c, escaped[0]?.includes('&quot;quoted&quot;') === true, 'quotes are escaped in attributes');
    truth(c, escaped[0]?.includes('&amp;') === true, 'so is an ampersand');
    throws(c, () => metaTags({ ...meta, canonical: '/relative' }), 'a relative canonical is rejected');
    throws(c, () => metaTags({ ...meta, title: '   ' }), 'an empty title is rejected');
    throws(c, () => openGraph({ ...meta, image: 'javascript:alert(1)' }), 'a non-http image is rejected');

    const ld = jsonLd({ '@context': 'https://schema.org', name: 'Stories of Empires', x: '</script><script>alert(1)</script>' });
    truth(c, ld.startsWith('<script type="application/ld+json">'), 'JSON-LD is wrapped in its script type');
    truth(c, !ld.includes('</script><script>'), 'and cannot close its own element');
    truth(c, ld.includes('\\u003c'), 'the angle bracket is escaped');
    truth(c, ld.endsWith('</script>'), 'with exactly one closing tag');

    const map = sitemap([
      { loc: 'https://empires.example/b', lastmod: '2026-01-02', priority: 0.5 },
      { loc: 'https://empires.example/a', changefreq: 'monthly', priority: 0.9 },
      { loc: 'https://empires.example/a' },
      { loc: 'https://empires.example/c?x=1&y=2' },
    ]);
    truth(c, map.startsWith('<?xml'), 'a sitemap starts with an XML declaration');
    truth(c, map.includes('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'), 'and the sitemap namespace');
    eq(c, map.split('<url>').length - 1, 3, 'duplicate URLs are dropped');
    truth(c, map.indexOf('/a<') < map.indexOf('/b<'), 'entries are sorted by URL');
    truth(c, map.includes('<priority>0.9</priority>'), 'a priority is fixed to one decimal place');
    truth(c, map.includes('&amp;y=2'), 'query ampersands are escaped');
    throws(c, () => sitemap([]), 'an empty sitemap is rejected');
    throws(c, () => sitemap([{ loc: '/relative' }]), 'a relative sitemap URL is rejected');
    throws(c, () => sitemap([{ loc: 'https://x.test/a', lastmod: '2 January 2026' }]), 'a non-ISO date is rejected');
    throws(c, () => sitemap([{ loc: 'https://x.test/a', priority: 2 }]), 'a priority above one is rejected');
  },
});
