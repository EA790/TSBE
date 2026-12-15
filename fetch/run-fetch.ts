/**
 * Fetch gate.
 *
 * Every check here drives the real exports with bytes and a scripted transport:
 * container headers built by hand, a cache whose clock is advanced rather than
 * slept through, and a transport that returns `304`, `500` or a lying
 * `Content-Length` on demand. The `.env.local` check proves the key is present
 * without ever printing it.
 *
 *   bun run run-fetch.ts check
 *   bun run run-fetch.ts env
 *   bun run run-fetch.ts limrun
 */

import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describeEnvKeys, envValue, parseEnvFile, readEnvFile, requireEnvValue } from './env';
import {
  describeLimrun,
  limrunConfig,
  limrunError,
  limrunHeaders,
  limrunUrl,
  redactHeaders,
  scrubLimrun,
  sessionRequest,
  sessionStatusRequest,
  sessionStopRequest,
} from './limrun';
import {
  charsetFrom,
  decodeEntities,
  decodeText,
  extractTitle,
  htmlToText,
  normaliseMime,
  photoAltProblem,
  planMediaRequest,
  planRanges,
  sniffBytes,
  verifyMedia,
} from './media';
import { cacheKey, conditionalHeaders, createResourceCache, parseCacheControl, ttlFrom } from './cache';
import { browserTransport, checksum32, fetchMedia, offlineTransport } from './client';
import type { FetchLike, Transport } from './client';

/* ------------------------------------------------------------------ harness */

let checks = 0;
const failures: string[] = [];

function check(label: string, fn: () => void): void {
  checks += 1;
  try {
    fn();
  } catch (error) {
    failures.push(`${label}: ${error instanceof Error ? error.message : String(error)}`);
  }
}

async function checkAsync(label: string, fn: () => Promise<void>): Promise<void> {
  checks += 1;
  try {
    await fn();
  } catch (error) {
    failures.push(`${label}: ${error instanceof Error ? error.message : String(error)}`);
  }
}

function eq<T>(actual: T, expected: T, label: string): void {
  if (!Object.is(actual, expected)) throw new Error(`${label}: got ${JSON.stringify(actual)}, want ${JSON.stringify(expected)}`);
}

function deep(actual: unknown, expected: unknown, label: string): void {
  const a = JSON.stringify(actual);
  const b = JSON.stringify(expected);
  if (a !== b) throw new Error(`${label}: got ${a}, want ${b}`);
}

function ok(value: unknown, label: string): void {
  if (!value) throw new Error(label);
}

function throws(fn: () => unknown, label: string, match?: string): void {
  try {
    fn();
  } catch (error) {
    if (match !== undefined && !(error instanceof Error && error.message.includes(match))) {
      throw new Error(`${label}: wrong message (${error instanceof Error ? error.message : String(error)})`);
    }
    return;
  }
  throw new Error(`${label}: expected a throw`);
}

// The repository root, where .env.local lives.
const root = fileURLToPath(new URL('../', import.meta.url));

/* ----------------------------------------------------------------- fixtures */

const putU32 = (bytes: Uint8Array, offset: number, value: number): void => {
  bytes[offset] = (value >>> 24) & 0xff;
  bytes[offset + 1] = (value >>> 16) & 0xff;
  bytes[offset + 2] = (value >>> 8) & 0xff;
  bytes[offset + 3] = value & 0xff;
};

const putU16 = (bytes: Uint8Array, offset: number, value: number): void => {
  bytes[offset] = (value >>> 8) & 0xff;
  bytes[offset + 1] = value & 0xff;
};

const putAscii = (bytes: Uint8Array, offset: number, text: string): void => {
  for (let index = 0; index < text.length; index++) bytes[offset + index] = text.charCodeAt(index);
};

const png = (width: number, height: number, animated = false): Uint8Array => {
  const bytes = new Uint8Array(animated ? 45 : 33);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  putAscii(bytes, 12, 'IHDR');
  putU32(bytes, 16, width);
  putU32(bytes, 20, height);
  if (animated) putAscii(bytes, 30, 'acTL');
  return bytes;
};

const gif = (width: number, height: number, loop = false): Uint8Array => {
  const bytes = new Uint8Array(loop ? 40 : 14);
  putAscii(bytes, 0, 'GIF89a');
  bytes[6] = width & 0xff;
  bytes[7] = width >>> 8;
  bytes[8] = height & 0xff;
  bytes[9] = height >>> 8;
  if (loop) putAscii(bytes, 20, 'NETSCAPE2.0');
  return bytes;
};

const jpeg = (width: number, height: number): Uint8Array => {
  const bytes = new Uint8Array(24);
  bytes.set([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08], 0);
  putU16(bytes, 7, height);
  putU16(bytes, 9, width);
  return bytes;
};

const webp = (width: number, height: number): Uint8Array => {
  const bytes = new Uint8Array(32);
  putAscii(bytes, 0, 'RIFF');
  putAscii(bytes, 8, 'WEBP');
  putAscii(bytes, 12, 'VP8X');
  const w = width - 1;
  const h = height - 1;
  bytes[24] = w & 0xff;
  bytes[25] = (w >>> 8) & 0xff;
  bytes[26] = (w >>> 16) & 0xff;
  bytes[27] = h & 0xff;
  bytes[28] = (h >>> 8) & 0xff;
  bytes[29] = (h >>> 16) & 0xff;
  return bytes;
};

const mp4 = (durationMs: number, timescale = 1000): Uint8Array => {
  const ftyp = new Uint8Array(16);
  putU32(ftyp, 0, 16);
  putAscii(ftyp, 4, 'ftyp');
  putAscii(ftyp, 8, 'isom');
  const mvhd = new Uint8Array(32);
  putU32(mvhd, 0, 32);
  putAscii(mvhd, 4, 'mvhd');
  putU32(mvhd, 20, timescale);
  putU32(mvhd, 24, (durationMs / 1000) * timescale);
  const moov = new Uint8Array(8 + mvhd.length);
  putU32(moov, 0, moov.length);
  putAscii(moov, 4, 'moov');
  moov.set(mvhd, 8);
  const bytes = new Uint8Array(ftyp.length + moov.length);
  bytes.set(ftyp, 0);
  bytes.set(moov, ftyp.length);
  return bytes;
};

const encode = (text: string): Uint8Array => new TextEncoder().encode(text);

const HTML = '<!doctype html><html><head><title> A &amp; B </title><style>.x{color:red}</style></head><body><p>Hello<br>world</p><script>alert(1)</script></body></html>';

/* --------------------------------------------------------------------- env */

check('env parsing', () => {
  const parsed = parseEnvFile(
    [
      '# comment',
      '',
      'PLAIN=value',
      'export EXPORTED=two',
      'QUOTED="a b"',
      'SINGLE=\'literal $HOME\'',
      'COMMENTED=value # trailing',
      'HASHED=a#b',
      'ESCAPED="line\\nnext"',
      'EMPTY=',
      'DUP=one',
      'DUP=two',
    ].join('\n'),
  );
  eq(parsed.problems.length, 0, 'a clean file has no problems');
  eq(envValue(parsed, 'PLAIN'), 'value', 'a plain value');
  eq(envValue(parsed, 'EXPORTED'), 'two', 'export is accepted');
  eq(envValue(parsed, 'QUOTED'), 'a b', 'quotes preserve a space');
  eq(envValue(parsed, 'SINGLE'), 'literal $HOME', 'single quotes are literal');
  eq(envValue(parsed, 'COMMENTED'), 'value', 'a spaced hash starts a comment');
  eq(envValue(parsed, 'HASHED'), 'a#b', 'an unspaced hash is part of the value');
  eq(envValue(parsed, 'ESCAPED'), 'line\nnext', 'escapes decode in double quotes');
  eq(envValue(parsed, 'EMPTY'), null, 'an empty value counts as unset');
  eq(envValue(parsed, 'DUP'), 'two', 'the last duplicate wins');
  deep(parsed.duplicates, ['DUP'], 'a duplicate is reported');
  eq(envValue(parsed, 'MISSING'), null, 'a missing key is null');
  throws(() => requireEnvValue(parsed, 'MISSING'), 'a required key throws', 'MISSING');
});

check('env problems do not leak values', () => {
  const parsed = parseEnvFile(['JUST_A_WORD', 'bad key=secret-value', 'UNTERMINATED="secret-value', 'TRAILING="secret-value" after', 'GOOD=secret-value'].join('\n'));
  eq(parsed.problems.length, 4, 'each malformed line is reported');
  eq(parsed.problems.every((problem) => problem.problem.length > 0), true, 'each problem has a message');
  ok(!JSON.stringify(parsed.problems).includes('secret-value'), 'no problem message contains a value');
  eq(envValue(parsed, 'GOOD'), 'secret-value', 'a valid line after a bad one still parses');

  const source = parseEnvFile('LIM_API_KEY=super-secret-key-value\nPUBLIC=visible\n');
  const described = describeEnvKeys(source).join('\n');
  ok(described.includes('LIM_API_KEY: configured'), 'the key is described as configured');
  ok(!described.includes('super-secret-key-value'), 'its value is not in the description');
  ok(described.includes('PUBLIC: configured (7 chars)'), 'only a length is shown');
});

check('workspace environment', () => {
  const path = join(root, '.env.local');
  ok(existsSync(path), '.env.local exists in the workspace');
  const parsed = readEnvFile(path);
  ok(parsed.exists, 'it reads as present');
  const key = envValue(parsed, 'LIM_API_KEY');
  if (key === null) throw new Error('LIM_API_KEY is configured');
  ok(!JSON.stringify(describeEnvKeys(parsed)).includes(key), 'the diagnostic never includes the key');
});

/* ------------------------------------------------------------------ limrun */

check('limrun configuration', () => {
  const source = parseEnvFile('LIM_API_KEY=lim_test_1234567890\n');
  const config = limrunConfig(source);
  eq(config.baseUrl, 'https://api.limrun.com', 'the default origin is https');
  eq(config.paths.sessions, '/v1/sessions', 'the default sessions path');
  eq(config.timeoutMs, 15_000, 'the default timeout');
  const overridden = limrunConfig(parseEnvFile('LIM_API_KEY=lim_test_1234567890\nLIM_API_URL=http://localhost:8787\nLIMRUN_TIMEOUT_MS=999999\nLIMRUN_SESSIONS_PATH=/v2/runs\n'));
  eq(overridden.baseUrl, 'http://localhost:8787', 'localhost may use http for a local proxy');
  eq(overridden.timeoutMs, 120_000, 'the timeout is clamped');
  eq(overridden.paths.sessions, '/v2/runs', 'the path is configurable');
  throws(() => limrunConfig(parseEnvFile('')), 'a missing key is refused', 'LIM_API_KEY');
  throws(() => limrunConfig(parseEnvFile('LIM_API_KEY=short\n')), 'a short key is refused');
  throws(() => limrunConfig(parseEnvFile('LIM_API_KEY=lim_test_1234567890\nLIM_API_URL=http://api.example.com\n')), 'remote http is refused', 'https');
  throws(() => limrunConfig(parseEnvFile('LIM_API_KEY=lim_test_1234567890\nLIM_API_URL=https://user:pass@api.example.com\n')), 'credentials are refused');
  throws(() => limrunConfig(parseEnvFile('LIM_API_KEY=lim_test_1234567890\nLIMRUN_SESSIONS_PATH=../secrets\n')), 'a traversal path is refused');
});

check('limrun requests keep the key in one place', () => {
  const source = parseEnvFile('LIM_API_KEY=lim_test_1234567890\n');
  const config = limrunConfig(source);
  const keys = limrunHeaders(config);
  eq(keys.Authorization, 'Bearer lim_test_1234567890', 'the key is an authorization header');
  const visible = redactHeaders(keys);
  eq(visible.Authorization, '[redacted]', 'a printed header hides it');
  ok(!JSON.stringify(visible).includes('lim_test_1234567890'), 'and the key is nowhere in the printed form');

  const request = sessionRequest(config, { appId: 'com.empireledger.game', region: 'eu-west-1', label: 'review' });
  eq(request.method, 'POST', 'a session is created with POST');
  eq(request.url, 'https://api.limrun.com/v1/sessions', 'the URL has no key');
  ok(!request.url.includes(config.apiKey), 'the key never enters a URL');
  ok(!(request.body ?? '').includes(config.apiKey), 'the key never enters a body');
  eq(request.headers['Content-Type'], 'application/json', 'the body is JSON');
  ok(JSON.parse(request.body ?? '{}').appId === 'com.empireledger.game', 'the body carries the app id');
  const status = sessionStatusRequest(config, 'sess_123');
  eq(status.method, 'GET', 'a status is read');
  eq(status.url, 'https://api.limrun.com/v1/sessions/sess_123', 'from the session path');
  eq(sessionStopRequest(config, 'sess_123').method, 'DELETE', 'a session is stopped with DELETE');
  eq(limrunUrl(config, '/v1/sessions'), 'https://api.limrun.com/v1/sessions', 'a path joins the origin');
  throws(() => sessionRequest(config, { appId: 'x' }), 'a short app id is refused');
  throws(() => sessionRequest(config, { appId: 'com.x.y', region: 'EU West' }), 'a bad region is refused');
  throws(() => sessionStatusRequest(config, '../secret'), 'a bad session id is refused');

  const name = describeLimrun(config);
  ok(name.includes('api.limrun.com'), 'the description names the origin');
  ok(!name.includes(config.apiKey), 'and does not contain the key');
});

check('limrun errors are scrubbed', () => {
  const config = limrunConfig(parseEnvFile('LIM_API_KEY=lim_test_1234567890\n'));
  const unauthorized = limrunError(config, 401, 'token lim_test_1234567890 is invalid');
  ok(unauthorized.message.includes('401'), 'the status is named');
  ok(unauthorized.message.includes('LIM_API_KEY'), 'the fix is named');
  ok(!unauthorized.message.includes('lim_test_1234567890'), 'the key is not echoed');
  const limited = limrunError(config, 429, 'slow down', '2');
  eq(limited.retryable, true, '429 is retryable');
  eq(limited.retryAfterMs, 2000, 'Retry-After is parsed');
  eq(limrunError(config, 500, '').retryable, true, '5xx is retryable');
  eq(limrunError(config, 400, '').retryable, false, '400 is not');
  eq(scrubLimrun('Bearer abc.def and lim_test_1234567890', config), 'Bearer [redacted] and [redacted]', 'both forms are scrubbed');
  throws(() => limrunError(config, 99, ''), 'an invalid status is refused');
});

/* ------------------------------------------------------------------- media */

check('image sniffing', () => {
  const image = sniffBytes(png(640, 480));
  eq(image.mime, 'image/png', 'PNG is recognised');
  eq(image.kind, 'photo', 'as a photo');
  eq(image.width, 640, 'width comes from IHDR');
  eq(image.height, 480, 'height comes from IHDR');
  eq(image.animated, false, 'a still PNG is not animated');
  eq(sniffBytes(png(2, 2, true)).animated, true, 'an acTL chunk marks an animated PNG');
  eq(sniffBytes(gif(120, 80)).mime, 'image/gif', 'GIF is recognised');
  eq(sniffBytes(gif(120, 80)).width, 120, 'GIF width is little-endian');
  eq(sniffBytes(gif(120, 80, true)).animated, true, 'the loop extension marks animation');
  eq(sniffBytes(jpeg(1920, 1080)).width, 1920, 'JPEG dimensions come from the SOF marker');
  eq(sniffBytes(jpeg(1920, 1080)).height, 1080, 'including height');
  eq(sniffBytes(webp(800, 600)).width, 800, 'WebP VP8X width');
  eq(sniffBytes(webp(800, 600)).height, 600, 'WebP VP8X height');
  eq(sniffBytes(encode(HTML)).mime, 'text/html', 'HTML is text');
  eq(sniffBytes(encode('{"a":1}')).mime, 'text/plain', 'JSON bytes are textual');
  eq(sniffBytes(new Uint8Array([0, 1, 2, 3, 255, 0])).kind, 'unknown', 'binary is not guessed as text');
  eq(sniffBytes(new Uint8Array()).kind, 'text', 'an empty body is empty text, caught by verification');
});

check('media verification', () => {
  const good = verifyMedia('photo', sniffBytes(png(640, 480)), 'image/png', 1000);
  eq(good.ok, true, 'a matching PNG passes');
  deep(good.problems, [], 'with no problems');
  const mismatch = verifyMedia('photo', sniffBytes(encode(HTML)), 'image/png', 1000);
  eq(mismatch.ok, false, 'HTML labelled as an image fails');
  ok(mismatch.problems.some((problem) => problem.includes('not photo')), 'the kind mismatch is named');
  ok(mismatch.problems.some((problem) => problem.includes('declared image/png')), 'the type lie is named');
  const wrongType = verifyMedia('video', sniffBytes(png(64, 64)), null, 100);
  ok(!wrongType.ok && wrongType.problems[0]?.includes('not video'), 'a photo is not a video');
  const huge = verifyMedia('photo', sniffBytes(png(10_000, 10_000)), 'image/png', 2 * 1024 * 1024);
  ok(!huge.ok && huge.problems.some((problem) => problem.includes('pixel budget')), 'a pixel bomb is refused');
  const tiny = verifyMedia('photo', sniffBytes(png(4, 4)), 'image/png', 100);
  ok(!tiny.ok && tiny.problems.some((problem) => problem.includes('minimum')), 'a 4px image is refused');
  const big = verifyMedia('photo', sniffBytes(png(64, 64)), 'image/png', 9 * 1024 * 1024);
  ok(!big.ok && big.problems.some((problem) => problem.includes('MB limit')), 'a byte overrun is refused');
  const empty = verifyMedia('text', sniffBytes(new Uint8Array()), 'text/plain', 0);
  ok(empty.ok, 'an empty text body is not a type error here');
  eq(verifyMedia('text', sniffBytes(encode(HTML)), 'text/html', 100).ok, true, 'HTML as text passes');
  eq(verifyMedia('text', sniffBytes(encode(HTML)), 'application/json', 100).ok, false, 'HTML declared as JSON fails');
  eq(normaliseMime('image/jpg; q=1'), 'image/jpeg', 'the jpg alias is normalised');
  eq(photoAltProblem(''), 'a photo needs alternative text', 'empty alt is refused');
  eq(photoAltProblem('image'), 'alternative text describes the medium, not the content', 'a medium word is refused');
  eq(photoAltProblem('The throne room at dusk'), null, 'a real description passes');
  ok(photoAltProblem('x'.repeat(300)) !== null, 'overlong alt is refused');
});

check('media plans and ranges', () => {
  const plan = planMediaRequest('https://cdn.test/photo.png', 'photo');
  eq(plan.kind, 'photo', 'the kind is kept');
  ok(plan.accept.includes('image/avif') && plan.accept.includes('image/webp'), 'modern formats are preferred');
  eq(plan.headers['Accept-Encoding'], 'identity', 'compression is not requested for bytes we must sniff');
  eq(planMediaRequest('https://cdn.test/v.mp4', 'video', { maxBytes: 1000 }).maxBytes, 1000, 'a limit can be lowered');
  throws(() => planMediaRequest('ftp://cdn.test/x.png', 'photo'), 'ftp is refused');
  throws(() => planMediaRequest('https://user:pw@cdn.test/x.png', 'photo'), 'credentials are refused');
  throws(() => planMediaRequest('https://cdn.test/x.png', 'photo', { maxBytes: 0 }), 'a zero limit is refused');
  deep(planRanges(10, 4), [{ start: 0, end: 3 }, { start: 4, end: 7 }, { start: 8, end: 9 }], 'ranges cover the file with a short tail');
  eq(planRanges(10, 10).length, 1, 'an exact chunk is one range');
  throws(() => planRanges(0, 4), 'an empty download is refused');
  throws(() => planRanges(10, 0), 'a zero chunk is refused');
  throws(() => planRanges(100, 10, 5), 'too many chunks are refused', 'chunks');
});

check('video sniffing', () => {
  const video = sniffBytes(mp4(5000));
  eq(video.mime, 'video/mp4', 'MP4 is recognised');
  eq(video.kind, 'video', 'as a video');
  eq(video.durationMs, 5000, 'duration comes from mvhd');
  eq(sniffBytes(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0, 0, 0, 0])).mime, 'video/webm', 'WebM is recognised by its EBML header');
  eq(verifyMedia('video', video, 'video/mp4', 1000).ok, true, 'the video passes with a matching type');
});

check('text extraction', () => {
  eq(extractTitle(HTML), 'A & B', 'the title is decoded');
  eq(extractTitle('<p>none</p>'), null, 'a page without a title has none');
  const text = htmlToText(HTML);
  ok(text.includes('Hello\nworld'), 'a line break becomes a newline');
  ok(!text.includes('alert(1)'), 'script contents are removed');
  ok(!text.includes('color:red'), 'style contents are removed');
  eq(decodeEntities('&amp;&lt;&gt;&quot;&#39;&#x41;&nbsp;'), '&<>"\'A ', 'named and numeric entities decode');
  eq(htmlToText('<p>a</p><p>b</p>'), 'a\nb', 'paragraphs separate');
  eq(decodeText(new Uint8Array([0xef, 0xbb, 0xbf, 0x41])), 'A', 'a UTF-8 BOM is stripped');
  eq(decodeText(new Uint8Array([0xe9]), 'iso-8859-1'), 'é', 'latin-1 decodes');
  throws(() => decodeText(new Uint8Array([0x41]), 'shift_jis'), 'an unsupported charset is refused');
  eq(charsetFrom('text/html; charset="ISO-8859-1"'), 'iso-8859-1', 'charset is lower-cased');
  eq(charsetFrom(null), 'utf-8', 'the default charset is utf-8');
});

/* ------------------------------------------------------------------- cache */

check('cache freshness', () => {
  let clock = 0;
  const cache = createResourceCache({ now: () => clock, staleWindowMs: 5000, maxBytes: 1000 });
  eq(cache.lookup('https://x.test/a', 'image/png').state, 'miss', 'an empty cache misses');
  cache.store('https://x.test/a', 'image/png', { body: new Uint8Array(10), headers: { ETag: '"v1"', 'Last-Modified': 'yesterday' }, ttlMs: 1000 });
  clock = 500;
  eq(cache.lookup('https://x.test/a', 'image/png').state, 'fresh', 'inside the TTL it is fresh');
  clock = 1001;
  eq(cache.lookup('https://x.test/a', 'image/png').state, 'stale', 'after the TTL it is stale but revalidatable');
  clock = 7000;
  eq(cache.lookup('https://x.test/a', 'image/png').state, 'expired', 'after the stale window it is expired');
  const stats = cache.stats();
  eq(stats.misses, 1, 'the miss is counted');
  eq(stats.hits, 3, 'each lookup on a present entry is a hit');
  eq(stats.stale, 1, 'one was stale');
  eq(stats.bytes, 10, 'the byte count is exact');
  eq(cacheKey('u', 'a') === cacheKey('u', 'b'), false, 'the accept header is part of the key');
});

check('cache validators and control', () => {
  let clock = 0;
  const cache = createResourceCache({ now: () => clock });
  const entry = cache.store('https://x.test/a', 'text/html', { body: encode('hi'), headers: { etag: '"abc"', 'last-modified': 'Mon' }, ttlMs: 100 });
  deep(conditionalHeaders(entry), { 'If-None-Match': '"abc"', 'If-Modified-Since': 'Mon' }, 'both validators are sent');
  deep(conditionalHeaders(null), {}, 'no entry sends no validators');
  clock = 200;
  const refreshed = cache.refresh('https://x.test/a', 'text/html', { etag: '"def"' }, 100);
  eq(refreshed?.etag, '"def"', 'a 304 can replace the validator');
  eq(refreshed?.expiresAt, 300, 'and extend the expiry');
  eq(cache.refresh('https://x.test/none', 'text/html', {}, 100), null, 'refreshing an absent entry returns null');

  const control = parseCacheControl({ 'Cache-Control': 'public, max-age=60, immutable' });
  eq(control.ttlMs, 60_000, 'max-age becomes milliseconds');
  eq(control.immutable, true, 'immutable is read');
  eq(parseCacheControl({ 'cache-control': 'no-store' }).noStore, true, 'no-store is read case-insensitively');
  eq(parseCacheControl({ 'cache-control': 'no-cache' }).noCache, true, 'no-cache is read');
  eq(parseCacheControl({}).ttlMs, null, 'an absent header has no TTL');
  eq(ttlFrom({ 'cache-control': 'no-store' }, 100), null, 'no-store forbids storage');
  eq(ttlFrom({ 'cache-control': 'max-age=10' }, 999), 10_000, 'an explicit max-age wins');
  eq(ttlFrom({}, 50), 50, 'otherwise the fallback is used');
});

check('cache eviction', () => {
  let clock = 0;
  const cache = createResourceCache({ now: () => clock, maxBytes: 10, maxEntries: 2 });
  cache.store('a', 'x', { body: new Uint8Array(6), headers: {}, ttlMs: 100 });
  clock = 1;
  cache.store('b', 'x', { body: new Uint8Array(6), headers: {}, ttlMs: 100 });
  clock = 2;
  const stats = cache.stats();
  eq(stats.entries, 1, 'the byte budget evicts until it fits');
  eq(stats.bytes, 6, 'and the total is within budget');
  eq(cache.lookup('a', 'x').state, 'miss', 'the least recently used entry went first');
  eq(cache.lookup('b', 'x').state, 'fresh', 'the newer entry stayed');
  eq(stats.evictions, 1, 'the eviction is counted');
  eq(cache.store('small', 'x', { body: new Uint8Array(4), headers: {} }).body.byteLength, 4, 'a body that fits the remaining budget is accepted');
  const bigger = createResourceCache({ maxBytes: 5 });
  throws(() => bigger.store('a', 'x', { body: new Uint8Array(6), headers: {} }), 'a body above the whole budget is refused');
  bigger.clear();
  eq(bigger.stats().entries, 0, 'clear empties the cache');
});

/* ------------------------------------------------------------------ client */

const fakeTransport = (responses: (params: { headers: Record<string, string>; call: number }) => { status: number; headers?: Record<string, string>; body?: Uint8Array }): { transport: Transport; calls: () => number; seen: Record<string, string>[] } => {
  let calls = 0;
  const seen: Record<string, string>[] = [];
  const transport: Transport = async (request) => {
    calls += 1;
    seen.push({ ...request.headers });
    const answer = responses({ headers: request.headers, call: calls });
    return { status: answer.status, headers: answer.headers ?? {}, body: answer.body ?? new Uint8Array() };
  };
  return { transport, calls: () => calls, seen };
};

await checkAsync('client: network then cache', async () => {
  let clock = 0;
  const cache = createResourceCache({ now: () => clock });
  const image = png(640, 480);
  const fake = fakeTransport(() => ({ status: 200, headers: { 'content-type': 'image/png', etag: '"v1"', 'cache-control': 'max-age=60' }, body: image }));
  const plan = planMediaRequest('https://cdn.test/a.png', 'photo');
  const first = await fetchMedia(fake.transport, cache, plan, { cacheTtlMs: 60_000 });
  eq(first.ok, true, 'the first request succeeds');
  eq(first.source, 'network', 'from the network');
  eq(first.bytes, image.byteLength, 'with the byte count');
  eq(first.checksum, checksum32(image), 'and a stable checksum');
  eq(first.sniffed?.width, 640, 'the sniffed width is reported');
  eq(fake.calls(), 1, 'the transport was called once');

  clock = 30_000;
  const second = await fetchMedia(fake.transport, cache, plan, { cacheTtlMs: 60_000 });
  eq(second.ok, true, 'a second request succeeds');
  eq(second.source, 'cache', 'from the cache');
  eq(fake.calls(), 1, 'without calling the transport');
  eq(second.checksum, first.checksum, 'the cached checksum matches');
});

await checkAsync('client: revalidation', async () => {
  let clock = 0;
  const cache = createResourceCache({ now: () => clock });
  const image = png(100, 100);
  let calls = 0;
  const transport: Transport = async (request) => {
    calls += 1;
    if (calls === 1) return { status: 200, headers: { 'content-type': 'image/png', etag: '"v1"', 'cache-control': 'max-age=10' }, body: image };
    ok(request.headers['If-None-Match'] === '"v1"', 'the second request is conditional');
    return { status: 304, headers: { 'content-type': 'image/png', etag: '"v1"', 'cache-control': 'max-age=10' }, body: new Uint8Array() };
  };
  const plan = planMediaRequest('https://cdn.test/a.png', 'photo');
  await fetchMedia(transport, cache, plan, { cacheTtlMs: 10_000 });
  clock = 10_001;
  const revalidated = await fetchMedia(transport, cache, plan, { cacheTtlMs: 10_000 });
  eq(revalidated.ok, true, 'a 304 reuses the copy');
  eq(revalidated.source, 'revalidated', 'and says so');
  eq(revalidated.bytes, image.byteLength, 'with the original body');
  eq(cache.lookup(plan.url, plan.accept).state, 'fresh', 'and the expiry moved forward');
});

await checkAsync('client: limits and errors', async () => {
  const cache = createResourceCache({ now: () => 0 });
  const plan = planMediaRequest('https://cdn.test/a.png', 'photo', { maxBytes: 20 });
  const declared = fakeTransport(() => ({ status: 200, headers: { 'content-type': 'image/png', 'content-length': '999' } }));
  const tooBig = await fetchMedia(declared.transport, cache, plan);
  eq(tooBig.ok, false, 'a declared oversize is refused');
  eq(tooBig.errorKind, 'too-large', 'with a size reason');

  const body = fakeTransport(() => ({ status: 200, headers: { 'content-type': 'image/png' }, body: png(64, 64) }));
  const bodyBig = await fetchMedia(body.transport, cache, plan);
  eq(bodyBig.errorKind, 'too-large', 'a body over the limit is refused even without a content-length');

  const lying = fakeTransport(() => ({ status: 200, headers: { 'content-type': 'image/png' }, body: encode(HTML) }));
  const wrong = await fetchMedia(lying.transport, cache, planMediaRequest('https://cdn.test/a.png', 'photo', { maxBytes: 10_000 }));
  eq(wrong.ok, false, 'a type lie fails');
  eq(wrong.errorKind, 'wrong-type', 'with a type reason');
  ok((wrong.error ?? '').includes('not photo'), 'and a readable message');

  const missing = fakeTransport(() => ({ status: 500, headers: {} }));
  const server = await fetchMedia(missing.transport, cache, plan);
  eq(server.errorKind, 'http', 'a 500 is an HTTP error');
  eq(server.status, 500, 'with its status');

  const throwing: Transport = async () => {
    throw new Error('offline');
  };
  const network = await fetchMedia(throwing, cache, plan);
  eq(network.errorKind, 'network', 'a transport throw is a network error');
  ok((network.error ?? '').includes('offline'), 'with the cause');

  const orphan = fakeTransport(() => ({ status: 304 }));
  const invalid = await fetchMedia(orphan.transport, cache, plan);
  eq(invalid.errorKind, 'invalid', 'a 304 without a cache entry is invalid');

  const offline = await fetchMedia(offlineTransport, cache, plan);
  eq(offline.errorKind, 'network', 'the offline transport fails cleanly');
});

await checkAsync('client: storage rules', async () => {
  let calls = 0;
  const cache = createResourceCache({ now: () => 0 });
  const transport: Transport = async () => {
    calls += 1;
    return { status: 200, headers: { 'content-type': 'text/plain', 'cache-control': 'no-store' }, body: encode('hello') };
  };
  const plan = planMediaRequest('https://cdn.test/a.txt', 'text');
  await fetchMedia(transport, cache, plan, { cacheTtlMs: 60_000 });
  await fetchMedia(transport, cache, plan, { cacheTtlMs: 60_000 });
  eq(calls, 2, 'no-store is fetched every time');
  eq(cache.stats().entries, 0, 'and never stored');

  let clock = 0;
  const staleCache = createResourceCache({ now: () => clock, staleWindowMs: 60_000 });
  const staleTransport = fakeTransport(() => ({ status: 200, headers: { 'content-type': 'image/png', 'cache-control': 'max-age=10' }, body: png(32, 32) }));
  const stalePlan = planMediaRequest('https://cdn.test/b.png', 'photo');
  await fetchMedia(staleTransport.transport, staleCache, stalePlan, { cacheTtlMs: 10_000 });
  clock = 11_000;
  const offlineRead = await fetchMedia(staleTransport.transport, staleCache, stalePlan, { allowStale: true });
  eq(offlineRead.source, 'cache', 'allowStale serves the stale copy');
  eq(staleTransport.calls(), 1, 'without a request');
});

await checkAsync('client: browser adapter', async () => {
  const response = {
    status: 200,
    headers: { forEach: (callback: (value: string, name: string) => void) => callback('image/png', 'Content-Type') },
    arrayBuffer: async () => new Uint8Array(10).buffer as ArrayBuffer,
  };
  let seenUrl = '';
  const fetchLike: FetchLike = async (url, init) => {
    seenUrl = url;
    ok(init.method === 'GET', 'the adapter uses GET');
    return response;
  };
  const transport = browserTransport(fetchLike);
  const out = await transport({ url: 'https://cdn.test/x.png', method: 'GET', headers: {} });
  eq(seenUrl, 'https://cdn.test/x.png', 'the adapter passes the URL');
  eq(out.status, 200, 'and the status');
  eq(out.headers['content-type'], 'image/png', 'lower-casing header names');
  eq(out.body.byteLength, 10, 'and returning bytes');
});

/* ----------------------------------------------------------------- commands */

const [command = 'check'] = process.argv.slice(2);

if (command === 'check') {
  for (const failure of failures) console.error(`FAIL ${failure}`);
  console.log(`\n${checks} fetch checks, ${failures.length} failing`);
  process.exit(failures.length === 0 ? 0 : 1);
} else if (command === 'env') {
  const parsed = readEnvFile(join(root, '.env.local'));
  console.log(parsed.exists ? `${parsed.path}: ${parsed.entries.length} entries` : `${parsed.path}: missing`);
  for (const line of describeEnvKeys(parsed)) console.log(`  ${line}`);
  for (const problem of parsed.problems) console.log(`  line ${problem.line}: ${problem.problem}`);
  for (const duplicate of parsed.duplicates) console.log(`  duplicate: ${duplicate}`);
} else if (command === 'limrun') {
  const parsed = readEnvFile(join(root, '.env.local'));
  try {
    console.log(describeLimrun(limrunConfig(parsed)));
  } catch (error) {
    console.log(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
} else {
  console.error(`unknown command: ${command}`);
  console.error('usage: bun run run-fetch.ts [check|env|limrun]');
  process.exit(2);
}
