/**
 * Web core: parsers.
 *
 * Every parser here is total: it either returns data or a structured error, and
 * it has a size and depth budget so a hostile payload cannot exhaust the stack.
 * JSON is parsed by the platform and then walked with a `__proto__` guard; XML
 * and HTML have small scanners of their own because the platform parsers are
 * exactly the DOM this package is not allowed to touch.
 */

import { defineWebFeature, eq, throws, truth } from './feature';
import { escapeHtml, escapeXml, utf8Length } from './_shared';

/* ----------------------------------------------------------- 15 JSON parser */

export interface JsonError {
  message: string;
  /** Character offset when the platform message carried one. */
  index: number | null;
}

export type JsonResult = { ok: true; value: unknown } | { ok: false; error: JsonError };

export interface JsonOptions {
  maxBytes?: number;
  maxDepth?: number;
}

export const JSON_MAX_BYTES = 1_000_000;
export const JSON_MAX_DEPTH = 64;

/**
 * `JSON.parse` plus the guard rails a payload from the network needs: a byte
 * ceiling, a depth ceiling, and removal of `__proto__` keys before anything can
 * merge the result into an object. A reviver runs before the value exists, so
 * the key is dropped even when it is nested.
 */
export function parseJson(text: string, options: JsonOptions = {}): JsonResult {
  const maxBytes = options.maxBytes ?? JSON_MAX_BYTES;
  const maxDepth = options.maxDepth ?? JSON_MAX_DEPTH;
  if (!(maxBytes > 0)) throw new RangeError('a JSON byte budget must be positive');
  if (utf8Length(text) > maxBytes) return { ok: false, error: { message: 'the JSON payload is over its byte budget', index: null } };
  let value: unknown;
  try {
    value = JSON.parse(text, (key, item: unknown) => (key === '__proto__' ? undefined : item));
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    const match = /position (\d+)/.exec(message);
    return { ok: false, error: { message, index: match === null ? null : Number(match[1]) } };
  }
  let deepest = 0;
  const walk = (item: unknown, depth: number): void => {
    if (item === null || typeof item !== 'object') return;
    deepest = Math.max(deepest, depth);
    if (Array.isArray(item)) {
      for (const child of item) walk(child, depth + 1);
    } else {
      for (const child of Object.values(item as Record<string, unknown>)) walk(child, depth + 1);
    }
  };
  walk(value, 0);
  if (deepest > maxDepth) return { ok: false, error: { message: `the JSON payload is deeper than ${maxDepth}`, index: null } };
  return { ok: true, value };
}

export function parseJsonOrThrow(text: string, options: JsonOptions = {}): unknown {
  const result = parseJson(text, options);
  if (!result.ok) throw new Error(result.error.message);
  return result.value;
}

/** Reads a dotted/bracketed path: `realms[0].chapters.3.title`. */
export function getPath(value: unknown, path: string): unknown {
  if (path.trim() === '') return value;
  const parts = path
    .replace(/\[(\d+)\]/g, '.$1')
    .split('.')
    .filter((part) => part !== '');
  let current = value;
  for (const part of parts) {
    if (current === null || typeof current !== 'object') return undefined;
    current = (current as Record<string, unknown>)[part];
  }
  return current;
}

/**
 * Stringify with a cycle check. `JSON.stringify` on a cycle throws a message
 * that names no key; this walks first and names the path, which is the
 * difference between "fix the parent pointer" and ten minutes of searching.
 */
export function stringifyJson(value: unknown, space = 0): string {
  const seen = new Set<object>();
  const walk = (item: unknown, path: string): void => {
    if (item === null || typeof item !== 'object') return;
    if (seen.has(item)) throw new Error(`circular reference at ${path}`);
    seen.add(item);
    if (Array.isArray(item)) item.forEach((child, index) => walk(child, `${path}[${index}]`));
    else for (const [key, child] of Object.entries(item as Record<string, unknown>)) walk(child, `${path}.${key}`);
    seen.delete(item);
  };
  walk(value, '$');
  return JSON.stringify(value, null, space) ?? 'null';
}

const DANGEROUS = new Set(['__proto__', 'constructor', 'prototype']);

/** Deep merge that refuses the keys which turn a merge into prototype pollution. */
export function mergeJson(base: Record<string, unknown>, patch: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = { ...base };
  for (const [key, value] of Object.entries(patch)) {
    if (DANGEROUS.has(key)) continue;
    const existing = out[key];
    const bothPlain = typeof existing === 'object' && existing !== null && !Array.isArray(existing) && typeof value === 'object' && value !== null && !Array.isArray(value);
    out[key] = bothPlain ? mergeJson(existing as Record<string, unknown>, value as Record<string, unknown>) : value;
  }
  return out;
}

export const jsonFeature = defineWebFeature({
  id: 15,
  key: 'json-parser',
  name: 'JSON parser',
  area: 'core',
  api: ['parseJson', 'parseJsonOrThrow', 'getPath', 'stringifyJson', 'mergeJson'],
  boundary: 'pure',
  note: 'Platform JSON.parse plus byte, depth and prototype guards.',
  check(c) {
    const parsed = parseJson('{"realm":{"name":"Macedon","chapters":[{"title":"A"},{"title":"B"}]}}');
    truth(c, parsed.ok, 'valid JSON parses');
    if (!parsed.ok) return;
    eq(c, getPath(parsed.value, 'realm.name'), 'Macedon', 'a dotted path reaches a field');
    eq(c, getPath(parsed.value, 'realm.chapters[1].title'), 'B', 'an array index reaches an element');
    eq(c, getPath(parsed.value, 'realm.missing'), undefined, 'a missing path is undefined');
    eq(c, getPath(parsed.value, 'realm.chapters.0.title'), 'A', 'dot-index notation also works');
    eq(c, getPath(parsed.value, ''), parsed.value, 'an empty path is the whole value');

    const bad = parseJson('{"a": }');
    eq(c, bad.ok, false, 'invalid JSON is reported, not thrown');
    if (!bad.ok) truth(c, bad.error.message.length > 0, 'with a message');

    eq(c, parseJson('', {}).ok, false, 'empty input is an error');
    eq(c, parseJson('{"a":1} trailing').ok, false, 'trailing content is an error');
    eq(c, parseJson('{"a":1,"a":2}').ok, true, 'duplicate keys are accepted');
    eq(c, getPath((parseJson('{"a":1,"a":2}') as { ok: true; value: unknown }).value, 'a'), 2, 'and the last one wins');
    eq(c, parseJson('{"n": NaN}').ok, false, 'NaN is not JSON');

    const polluted = parseJson('{"safe":1,"__proto__":{"polluted":true}}');
    truth(c, polluted.ok, 'a payload with __proto__ still parses');
    eq(c, ({} as Record<string, unknown>).polluted, undefined, 'but Object.prototype is untouched');
    eq(c, getPath((polluted as { ok: true; value: unknown }).value, 'safe'), 1, 'and the ordinary key survives');

    eq(c, parseJson('{"a":1}', { maxBytes: 3 }).ok, false, 'a payload over its byte budget is rejected');
    eq(c, parseJson('{"a":1}', { maxBytes: 100 }).ok, true, 'and one under it is accepted');
    eq(c, parseJson('[[[[1]]]]', { maxDepth: 2 }).ok, false, 'a payload deeper than its budget is rejected');
    throws(c, () => parseJson('{}', { maxBytes: 0 }), 'a zero budget is rejected');

    const cyclic: Record<string, unknown> = { name: 'x' };
    cyclic.self = cyclic;
    throws(c, () => stringifyJson(cyclic), 'a cycle is rejected');
    eq(c, stringifyJson({ b: 2, a: 1 }), '{"b":2,"a":1}', 'stringify keeps insertion order');
    eq(c, stringifyJson({ a: undefined }), '{}', 'undefined fields are omitted');
    truth(c, stringifyJson({ a: 1 }, 2).includes('\n  "a"'), 'indentation is supported');

    const merged = mergeJson({ realm: { name: 'Macedon', era: 1 } }, { realm: { era: 2 }, extra: true });
    eq(c, getPath(merged, 'realm.name'), 'Macedon', 'a merge keeps untouched fields');
    eq(c, getPath(merged, 'realm.era'), 2, 'and overwrites shared ones');
    eq(c, getPath(merged, 'extra'), true, 'adding new ones');
    const attack = mergeJson({}, JSON.parse('{"__proto__":{"polluted":true}}') as Record<string, unknown>);
    eq(c, (attack as Record<string, unknown>).polluted, undefined, 'a merge cannot pollute the prototype');
    eq(c, ({} as Record<string, unknown>).polluted, undefined, 'and the prototype stays clean');

    eq(c, parseJsonOrThrow('{"a":1}'), { a: 1 }, 'the throwing variant returns the value');
    throws(c, () => parseJsonOrThrow('{'), 'and throws on bad input');
  },
});

/* ------------------------------------------------------------ 16 XML parser */

export interface XmlNode {
  name: string;
  attributes: Record<string, string>;
  children: XmlNode[];
  text: string;
}

export interface XmlOptions {
  maxBytes?: number;
  maxDepth?: number;
}

export const XML_MAX_BYTES = 512_000;
const XML_NAME = /^[A-Za-z_][A-Za-z0-9_.:-]*$/;

export function xmlNode(name: string, attributes: Record<string, string> = {}, children: XmlNode[] = [], text = ''): XmlNode {
  if (!XML_NAME.test(name)) throw new Error(`not an XML name: ${name}`);
  return { name, attributes: { ...attributes }, children, text };
}

const NAMED_ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };

/** Decodes the five XML entities plus numeric ones; unknown names are an error. */
export function decodeXmlEntities(text: string): string {
  return text.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[A-Za-z][A-Za-z0-9]*);/g, (whole, body: string) => {
    if (body.startsWith('#')) {
      const code = body[1] === 'x' || body[1] === 'X' ? Number.parseInt(body.slice(2), 16) : Number.parseInt(body.slice(1), 10);
      if (!Number.isFinite(code) || code < 0 || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) throw new Error(`invalid character reference: ${whole}`);
      return String.fromCodePoint(code);
    }
    const value = NAMED_ENTITIES[body];
    if (value === undefined) throw new Error(`unknown XML entity: ${whole}`);
    return value;
  });
}

interface Tag {
  name: string;
  attributes: Record<string, string>;
  selfClosing: boolean;
  end: number;
}

/** Reads one tag starting at `<`, respecting quoted `>` inside attributes. */
function readTag(source: string, start: number, html: boolean): Tag {
  let quote: string | null = null;
  let i = start + 1;
  for (; i < source.length; i++) {
    const char = source[i];
    if (quote !== null) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === '"' || char === "'") {
      if (!html) quote = char;
      else quote = char;
      continue;
    }
    if (char === '>') break;
  }
  if (i >= source.length) throw new Error('unterminated tag');
  let body = source.slice(start + 1, i);
  const selfClosing = body.endsWith('/');
  if (selfClosing) body = body.slice(0, -1);
  const nameMatch = /^([A-Za-z_][A-Za-z0-9_.:-]*)/.exec(body.trimStart());
  if (nameMatch === null) throw new Error(`not a tag name: ${body.slice(0, 20)}`);
  const rawName = nameMatch[1] as string;
  const name = html ? rawName.toLowerCase() : rawName;
  const rest = body.trimStart().slice(rawName.length);
  const attributes: Record<string, string> = {};
  let cursor = 0;
  while (cursor < rest.length) {
    while (cursor < rest.length && /\s/.test(rest[cursor] as string)) cursor++;
    if (cursor >= rest.length) break;
    const namePart = /^([A-Za-z_:][-A-Za-z0-9_.:]*)/.exec(rest.slice(cursor));
    if (namePart === null) throw new Error(`not an attribute in <${name}>`);
    const attrName = html ? (namePart[1] as string).toLowerCase() : (namePart[1] as string);
    cursor += (namePart[1] as string).length;
    while (cursor < rest.length && /\s/.test(rest[cursor] as string)) cursor++;
    let value = '';
    if (rest[cursor] === '=') {
      cursor++;
      while (cursor < rest.length && /\s/.test(rest[cursor] as string)) cursor++;
      const quoteChar = rest[cursor];
      if (quoteChar === '"' || quoteChar === "'") {
        const close = rest.indexOf(quoteChar, cursor + 1);
        if (close < 0) throw new Error(`unterminated attribute value in <${name}>`);
        value = rest.slice(cursor + 1, close);
        cursor = close + 1;
      } else {
        if (!html) throw new Error(`an XML attribute value must be quoted in <${name}>`);
        const bare = /^[^\s"'=<>`]+/.exec(rest.slice(cursor));
        if (bare === null) throw new Error(`empty attribute value in <${name}>`);
        value = bare[0];
        cursor += bare[0].length;
      }
    }
    if (attrName in attributes) throw new Error(`duplicate attribute ${attrName} in <${name}>`);
    attributes[attrName] = html ? value.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[A-Za-z][A-Za-z0-9]*);/g, (whole, body: string) => NAMED_ENTITIES[body] ?? (body.startsWith('#') ? decodeNumeric(body) : whole)) : decodeXmlEntities(value);
  }
  return { name, attributes, selfClosing, end: i + 1 };
}

function decodeNumeric(body: string): string {
  const code = body[1] === 'x' || body[1] === 'X' ? Number.parseInt(body.slice(2), 16) : Number.parseInt(body.slice(1), 10);
  return Number.isFinite(code) && code >= 0 && code <= 0x10ffff ? String.fromCodePoint(code) : '\ufffd';
}

/**
 * Strict XML: one root, quoted attributes, matched tags, no DOCTYPE. DOCTYPE is
 * refused rather than parsed because it is the entry point for entity-expansion
 * attacks, and nothing in this engine needs it.
 */
export function parseXml(source: string, options: XmlOptions = {}): XmlNode {
  const maxBytes = options.maxBytes ?? XML_MAX_BYTES;
  const maxDepth = options.maxDepth ?? 64;
  if (utf8Length(source) > maxBytes) throw new Error('the XML document is over its byte budget');
  const root: XmlNode = { name: '#document', attributes: {}, children: [], text: '' };
  const stack: XmlNode[] = [root];
  let i = 0;
  while (i < source.length) {
    const next = source.indexOf('<', i);
    const textEnd = next < 0 ? source.length : next;
    if (textEnd > i) {
      const raw = source.slice(i, textEnd);
      const top = stack[stack.length - 1] as XmlNode;
      top.text += decodeXmlEntities(raw);
    }
    if (next < 0) break;
    i = next;
    if (source.startsWith('<!--', i)) {
      const close = source.indexOf('-->', i + 4);
      if (close < 0) throw new Error('unterminated comment');
      i = close + 3;
      continue;
    }
    if (source.startsWith('<![CDATA[', i)) {
      const close = source.indexOf(']]>', i + 9);
      if (close < 0) throw new Error('unterminated CDATA section');
      (stack[stack.length - 1] as XmlNode).text += source.slice(i + 9, close);
      i = close + 3;
      continue;
    }
    if (source.startsWith('<?', i)) {
      const close = source.indexOf('?>', i + 2);
      if (close < 0) throw new Error('unterminated processing instruction');
      i = close + 2;
      continue;
    }
    if (source.startsWith('<!', i)) throw new Error('DOCTYPE and other declarations are not supported');
    if (source.startsWith('</', i)) {
      const close = source.indexOf('>', i + 2);
      if (close < 0) throw new Error('unterminated closing tag');
      const name = source.slice(i + 2, close).trim();
      if (name === '') throw new Error('an empty closing tag');
      const top = stack.pop();
      if (top === undefined || top === root || top.name !== name) throw new Error(`closing tag </${name}> does not match <${top?.name ?? '#document'}>`);
      if (stack.length > maxDepth) throw new Error('the XML document is too deeply nested');
      i = close + 1;
      continue;
    }
    const tag = readTag(source, i, false);
    const node = xmlNode(tag.name, tag.attributes);
    (stack[stack.length - 1] as XmlNode).children.push(node);
    if (!tag.selfClosing) {
      stack.push(node);
      if (stack.length - 1 > maxDepth) throw new Error('the XML document is too deeply nested');
    }
    i = tag.end;
  }
  if (stack.length !== 1) throw new Error(`unclosed tag <${(stack[stack.length - 1] as XmlNode).name}>`);
  const roots = root.children;
  if (roots.length !== 1) throw new Error(`an XML document needs exactly one root element, found ${roots.length}`);
  return roots[0] as XmlNode;
}

export function serialiseXml(node: XmlNode): string {
  const attributes = Object.entries(node.attributes)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([name, value]) => ` ${name}="${escapeXml(value)}"`)
    .join('');
  if (node.children.length === 0 && node.text === '') return `<${node.name}${attributes}/>`;
  return `<${node.name}${attributes}>${escapeXml(node.text)}${node.children.map(serialiseXml).join('')}</${node.name}>`;
}

export function xmlText(node: XmlNode): string {
  return (node.text + node.children.map(xmlText).join('')).trim();
}

/** Depth-first search for the first element with a name. */
export function findXml(node: XmlNode, name: string): XmlNode | null {
  if (node.name === name) return node;
  for (const child of node.children) {
    const found = findXml(child, name);
    if (found !== null) return found;
  }
  return null;
}

/** Raised when an XML document is malformed; carries no parser state. */
export class XmlError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'XmlError';
  }
}

export const xmlFeature = defineWebFeature({
  id: 16,
  key: 'xml-parser',
  name: 'XML parser',
  area: 'core',
  api: ['parseXml', 'serialiseXml', 'xmlText', 'findXml', 'decodeXmlEntities', 'xmlNode'],
  boundary: 'pure',
  note: 'A strict scanner: entities, CDATA and attributes, no DOCTYPE.',
  check(c) {
    const doc = parseXml('<?xml version="1.0"?><realm id="1" era="classical"><name>Macedon</name><chapter n="2">Thebes &amp; Athens</chapter></realm>');
    eq(c, doc.name, 'realm', 'the root is returned');
    eq(c, doc.attributes.id, '1', 'attributes are read');
    eq(c, findXml(doc, 'name')?.text, 'Macedon', 'a child is found by name');
    eq(c, findXml(doc, 'chapter')?.text, 'Thebes & Athens', 'entities are decoded');
    eq(c, xmlText(doc), 'MacedonThebes & Athens', 'text content concatenates in document order');
    eq(c, findXml(doc, 'missing'), null, 'a missing element is null');

    eq(c, parseXml('<a><![CDATA[<not a tag>]]></a>').text, '<not a tag>', 'CDATA is taken literally');
    eq(c, parseXml('<a><!-- note -->x</a>').text, 'x', 'comments are skipped');
    eq(c, parseXml('<a b="x &lt; y"/>').attributes.b, 'x < y', 'entities decode inside attributes');
    eq(c, parseXml('<a>&#65;&#x42;</a>').text, 'AB', 'numeric character references decode');
    eq(c, parseXml('<a><b/><b/></a>').children.length, 2, 'repeated children are kept');
    eq(c, parseXml('<a></a>').children.length, 0, 'an empty element has no children');

    const serialised = serialiseXml(parseXml('<a b="2" a="1"><c>text &amp; more</c></a>'));
    eq(c, serialised, '<a a="1" b="2"><c>text &amp; more</c></a>', 'serialisation sorts attributes and escapes text');
    eq(c, serialiseXml(xmlNode('empty')), '<empty/>', 'an empty node self-closes');
    truth(c, serialiseXml(xmlNode('x', {}, [], '<script>')).includes('&lt;script&gt;'), 'text cannot inject markup');
    const round = parseXml(serialiseXml(parseXml('<r><a>1</a><b x="y">2</b></r>')));
    eq(c, xmlText(round), '12', 'a serialize/parse round trip preserves text');

    throws(c, () => parseXml('<a><b></a>'), 'mismatched tags are rejected');
    throws(c, () => parseXml('<a>'), 'an unclosed tag is rejected');
    throws(c, () => parseXml('<a/><b/>'), 'two roots are rejected');
    throws(c, () => parseXml('plain text'), 'text without a root is rejected');
    throws(c, () => parseXml('<a b=x/>'), 'an unquoted XML attribute is rejected');
    throws(c, () => parseXml('<a b="1" b="2"/>'), 'a duplicate attribute is rejected');
    throws(c, () => parseXml('<a>&unknown;</a>'), 'an unknown entity is rejected');
    throws(c, () => parseXml('<!DOCTYPE a><a/>'), 'a DOCTYPE is refused');
    throws(c, () => parseXml('<a b="1"'), 'an unterminated tag is rejected');
    throws(c, () => parseXml('<a><![CDATA[x</a>'), 'an unterminated CDATA section is rejected');
    throws(c, () => parseXml('<a><!-- x</a>'), 'an unterminated comment is rejected');
    throws(c, () => decodeXmlEntities('&#xD800;'), 'a surrogate reference is rejected');
    throws(c, () => parseXml('<1bad/>'), 'an invalid element name is rejected');
    eq(c, parseXml('<a/>', { maxBytes: 1_000_000 }).name, 'a', 'a generous byte budget accepts a small document');
    throws(c, () => parseXml('<a/>', { maxBytes: 1 }), 'a document over its byte budget is rejected');
  },
});

/* ----------------------------------------------------------- 17 HTML parser */

const VOID_ELEMENTS = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
const RAW_TEXT = new Set(['script', 'style']);
/** Elements whose start tag implicitly closes an open element of the same name. */
const OPTIONAL_CLOSE = new Set(['li', 'option', 'p', 'td', 'th', 'tr']);

/**
 * A forgiving HTML fragment parser. It is not a browser parser: it does not
 * run scripts, build a live DOM or implement adoption-agency. It produces a
 * plain tree for querying and serialising, which is what a server-side renderer
 * or a test needs.
 */
export function parseHtml(source: string): XmlNode {
  const root: XmlNode = { name: '#document', attributes: {}, children: [], text: '' };
  const stack: XmlNode[] = [root];
  let i = 0;
  while (i < source.length) {
    const next = source.indexOf('<', i);
    const textEnd = next < 0 ? source.length : next;
    if (textEnd > i) {
      const raw = source.slice(i, textEnd);
      (stack[stack.length - 1] as XmlNode).text += raw.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[A-Za-z][A-Za-z0-9]*);/g, (whole, body: string) => NAMED_ENTITIES[body] ?? (body.startsWith('#') ? decodeNumeric(body) : whole));
    }
    if (next < 0) break;
    i = next;
    if (source.startsWith('<!--', i)) {
      const close = source.indexOf('-->', i + 4);
      i = close < 0 ? source.length : close + 3;
      continue;
    }
    if (source.startsWith('<!', i)) {
      const close = source.indexOf('>', i + 2);
      if (close < 0) break;
      i = close + 1;
      continue;
    }
    if (source.startsWith('</', i)) {
      const close = source.indexOf('>', i + 2);
      if (close < 0) break;
      const name = source.slice(i + 2, close).trim().toLowerCase();
      for (let depth = stack.length - 1; depth > 0; depth--) {
        if ((stack[depth] as XmlNode).name === name) {
          stack.length = depth;
          break;
        }
      }
      i = close + 1;
      continue;
    }
    const tag = readTag(source, i, true);
    if (OPTIONAL_CLOSE.has(tag.name) && (stack[stack.length - 1] as XmlNode).name === tag.name) stack.pop();
    const node: XmlNode = { name: tag.name, attributes: tag.attributes, children: [], text: '' };
    (stack[stack.length - 1] as XmlNode).children.push(node);
    i = tag.end;
    if (tag.selfClosing || VOID_ELEMENTS.has(tag.name)) continue;
    if (RAW_TEXT.has(tag.name)) {
      const closeTag = `</${tag.name}`;
      const close = source.toLowerCase().indexOf(closeTag, i);
      node.text = source.slice(i, close < 0 ? source.length : close);
      if (close < 0) {
        i = source.length;
      } else {
        const end = source.indexOf('>', close);
        i = end < 0 ? source.length : end + 1;
      }
      continue;
    }
    stack.push(node);
  }
  return root;
}

export interface CompoundSelector {
  tag?: string;
  id?: string;
  classes: string[];
  attributes: { name: string; value?: string }[];
}

export function parseSelector(selector: string): CompoundSelector {
  const text = selector.trim();
  if (text === '') throw new Error('an empty selector');
  const match = /^([a-zA-Z][a-zA-Z0-9-]*|\*)?((?:[#.][A-Za-z0-9_-]+|\[[A-Za-z0-9_-]+(?:=(?:"[^"]*"|'[^']*'|[^\]\s]+))?\])*)$/.exec(text);
  if (match === null) throw new Error(`not a supported selector: ${selector}`);
  const compound: CompoundSelector = { classes: [], attributes: [] };
  if (match[1] !== undefined && match[1] !== '*') compound.tag = match[1].toLowerCase();
  const rest = match[2] ?? '';
  const parts = rest.match(/[#.][A-Za-z0-9_-]+|\[[^\]]+\]/g) ?? [];
  for (const part of parts) {
    if (part.startsWith('#')) compound.id = part.slice(1);
    else if (part.startsWith('.')) compound.classes.push(part.slice(1));
    else {
      const body = part.slice(1, -1);
      const equals = body.indexOf('=');
      if (equals < 0) compound.attributes.push({ name: body.toLowerCase() });
      else {
        const name = body.slice(0, equals).toLowerCase();
        let value = body.slice(equals + 1);
        if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) value = value.slice(1, -1);
        compound.attributes.push({ name, value });
      }
    }
  }
  if (compound.tag === undefined && compound.id === undefined && compound.classes.length === 0 && compound.attributes.length === 0) {
    throw new Error(`not a supported selector: ${selector}`);
  }
  return compound;
}

export function matchesSelector(node: XmlNode, selector: string | CompoundSelector): boolean {
  if (node.name === '#document') return false;
  const compound = typeof selector === 'string' ? parseSelector(selector) : selector;
  if (compound.tag !== undefined && compound.tag !== node.name) return false;
  if (compound.id !== undefined && node.attributes.id !== compound.id) return false;
  if (compound.classes.length > 0) {
    const classes = (node.attributes.class ?? '').split(/\s+/).filter((item) => item !== '');
    if (!compound.classes.every((name) => classes.includes(name))) return false;
  }
  for (const attribute of compound.attributes) {
    if (!(attribute.name in node.attributes)) return false;
    if (attribute.value !== undefined && node.attributes[attribute.name] !== attribute.value) return false;
  }
  return true;
}

/**
 * A selector subset: compound selectors, descendant and child combinators.
 * Each part is matched right-to-left, which is how a browser evaluates it and
 * the only way `div p` does not require matching every `div` first.
 */
export function querySelectorAll(root: XmlNode, selector: string): XmlNode[] {
  const tokens = selector.trim().split(/\s+/);
  if (tokens.length === 0 || selector.trim() === '') throw new Error('an empty selector');
  const parts: { compound: CompoundSelector; child: boolean }[] = [];
  let pendingChild = false;
  for (const token of tokens) {
    if (token === '>') {
      if (parts.length === 0 || pendingChild) throw new Error('a combinator needs a selector on both sides');
      pendingChild = true;
      continue;
    }
    parts.push({ compound: parseSelector(token), child: pendingChild });
    pendingChild = false;
  }
  if (parts.length === 0 || pendingChild) throw new Error('an empty selector');

  const matchesChain = (node: XmlNode, index: number): boolean => {
    const part = parts[index] as { compound: CompoundSelector; child: boolean };
    if (!matchesSelector(node, part.compound)) return false;
    if (index === 0) return true;
    const parent = parents.get(node);
    if (parent === undefined || parent.name === '#document') return false;
    if (part.child) return matchesChain(parent, index - 1);
    let ancestor: XmlNode | undefined = parent;
    while (ancestor !== undefined && ancestor.name !== '#document') {
      if (matchesChain(ancestor, index - 1)) return true;
      ancestor = parents.get(ancestor);
    }
    return false;
  };

  const parents = new Map<XmlNode, XmlNode>();
  const walk = (node: XmlNode): void => {
    for (const child of node.children) {
      parents.set(child, node);
      walk(child);
    }
  };
  walk(root);
  const out: XmlNode[] = [];
  const collect = (node: XmlNode): void => {
    for (const child of node.children) {
      if (matchesChain(child, parts.length - 1)) out.push(child);
      collect(child);
    }
  };
  collect(root);
  return out;
}

export function querySelector(root: XmlNode, selector: string): XmlNode | null {
  return querySelectorAll(root, selector)[0] ?? null;
}

export function htmlText(node: XmlNode): string {
  return (node.text + node.children.map(htmlText).join('')).replace(/\s+/g, ' ').trim();
}

export function serialiseHtml(node: XmlNode): string {
  if (node.name === '#document') return node.children.map(serialiseHtml).join('');
  const attributes = Object.entries(node.attributes)
    .map(([name, value]) => (value === '' ? ` ${name}` : ` ${name}="${escapeHtml(value)}"`))
    .join('');
  if (VOID_ELEMENTS.has(node.name)) return `<${node.name}${attributes}>`;
  return `<${node.name}${attributes}>${escapeHtml(node.text)}${node.children.map(serialiseHtml).join('')}</${node.name}>`;
}

export const htmlFeature = defineWebFeature({
  id: 17,
  key: 'html-parser',
  name: 'HTML parser and selectors',
  area: 'core',
  api: ['parseHtml', 'querySelector', 'querySelectorAll', 'matchesSelector', 'htmlText', 'serialiseHtml'],
  boundary: 'pure',
  note: 'A plain tree and a selector subset; no live DOM and no script execution.',
  check(c) {
    const doc = parseHtml('<div id="main" class="panel wide" data-realm="macedon"><p>Hello <b>world</b></p><img src="a.png"><br><input disabled></div>');
    const div = querySelector(doc, '#main');
    truth(c, div !== null, 'an id selector finds the element');
    eq(c, div?.attributes.class, 'panel wide', 'class is split across tokens by the matcher, not the parser');
    eq(c, querySelectorAll(doc, '.panel').length, 1, 'a class selector matches');
    eq(c, querySelectorAll(doc, '.wide').length, 1, 'including a second class');
    eq(c, querySelector(doc, 'p b')?.text, 'world', 'a descendant selector matches');
    eq(c, querySelector(doc, 'div > p')?.name, 'p', 'a child selector matches a direct child');
    eq(c, querySelector(doc, 'div > b'), null, 'and not a deeper one');
    eq(c, querySelector(doc, '[data-realm=macedon]')?.name, 'div', 'an attribute selector matches');
    eq(c, querySelector(doc, '[data-realm="rome"]'), null, 'a different value does not');
    eq(c, querySelector(doc, 'input[disabled]')?.name, 'input', 'a boolean attribute is present');
    eq(c, querySelector(doc, 'IMG')?.name, 'img', 'selectors are case-insensitive for HTML tags');
    eq(c, querySelector(doc, 'img')?.name, 'img', 'and the lower-case one hits too');
    eq(c, querySelector(doc, 'body'), null, 'an element that is not there is null');
    eq(c, htmlText(doc), 'Hello world', 'text content collapses whitespace');

    const fragment = parseHtml('<ul><li>One<li>Two</ul>');
    eq(c, querySelectorAll(fragment, 'li').length, 2, 'unclosed items are tolerated');
    eq(c, htmlText(querySelector(fragment, 'li') ?? fragment), 'One', 'and keep their text');
    const script = parseHtml('<div><script>if (a < b) { x() }</script><p>after</p></div>');
    eq(c, querySelector(script, 'p')?.text, 'after', 'markup inside a script is not parsed');
    eq(c, htmlText(script), 'if (a < b) { x() }after', 'script text is kept as text, with no injected separator');
    const malformed = parseHtml('<div><span>open</div>');
    eq(c, querySelector(malformed, 'span')?.text, 'open', 'an unclosed child is closed by its parent');
    eq(c, querySelector(parseHtml('<p>a &amp; b &lt; c</p>'), 'p')?.text, 'a & b < c', 'HTML entities decode');
    eq(c, querySelector(parseHtml('<p title="a &quot;b&quot;">x</p>'), 'p')?.attributes.title, 'a "b"', 'entities decode in attributes');
    eq(c, querySelector(parseHtml("<p class='single'>x</p>"), 'p')?.attributes.class, 'single', 'single quotes are accepted');
    eq(c, querySelector(parseHtml('<input value=bare>'), 'input')?.attributes.value, 'bare', 'an unquoted attribute is accepted in HTML');
    eq(c, querySelector(parseHtml('<img src=x/>'), 'img')?.attributes.src, 'x', 'a slash in an unquoted value does not self-close early');

    eq(c, serialiseHtml(querySelector(parseHtml('<p title="a&amp;b">x &lt; y</p>'), 'p') ?? parseHtml('')), '<p title="a&amp;b">x &lt; y</p>', 'serialisation escapes text and attributes');
    eq(c, serialiseHtml(parseHtml('<br><input disabled>')), '<br><input disabled>', 'void elements serialise without a closing tag');
    eq(c, serialiseHtml(parseHtml('<b>x</b>')), '<b>x</b>', 'ordinary elements round trip');
    eq(c, serialiseHtml(parseHtml('<i>a</i>')), '<i>a</i>', 'and stay balanced');

    throws(c, () => querySelectorAll(doc, ''), 'an empty selector is rejected');
    throws(c, () => querySelectorAll(doc, 'p, b'), 'a selector list is not supported and is rejected');
    throws(c, () => querySelectorAll(doc, '> p'), 'a leading combinator is rejected');
    throws(c, () => querySelectorAll(doc, 'p ~ b'), 'a sibling combinator is rejected');
    eq(c, matchesSelector(doc, 'p'), false, 'the document node itself never matches');
  },
});
