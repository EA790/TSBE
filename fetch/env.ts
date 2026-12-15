/**
 * Fetch: `.env.local` parsing.
 *
 * The file holds the Limrun key, so two rules are absolute: a parse error names
 * the line and the key, never the value, and nothing here can print a value by
 * accident. Parsing is pure; only `readEnvFile` touches the filesystem, and the
 * build tooling is the only caller.
 *
 * Supported syntax is deliberately small: `KEY=value`, optional `export`,
 * single or double quotes, `#` comments, and the escapes dotenv files actually
 * use. A line that is not understood is reported rather than skipped silently.
 */

import { readFileSync } from 'node:fs';

export interface EnvEntry {
  key: string;
  value: string;
  line: number;
}

export interface EnvProblem {
  line: number;
  /** Never contains a value. */
  problem: string;
}

export interface ParsedEnv {
  entries: EnvEntry[];
  problems: EnvProblem[];
  /** Keys that appeared more than once; the last one wins. */
  duplicates: string[];
}

const KEY = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** Decodes the escapes a double-quoted dotenv value may contain. */
function decodeDouble(text: string): string {
  return text.replace(/\\(n|r|t|\\|"|\$)/g, (_match, escape: string) => {
    if (escape === 'n') return '\n';
    if (escape === 'r') return '\r';
    if (escape === 't') return '\t';
    return escape;
  });
}

export function parseEnvFile(text: string): ParsedEnv {
  const entries: EnvEntry[] = [];
  const problems: EnvProblem[] = [];
  const seen = new Set<string>();
  const duplicates = new Set<string>();

  text.split(/\r?\n/).forEach((raw, index) => {
    const line = index + 1;
    let work = raw.trim();
    if (work === '' || work.startsWith('#')) return;
    if (work.startsWith('export ')) work = work.slice('export '.length).trimStart();

    const equals = work.indexOf('=');
    if (equals < 0) {
      problems.push({ line, problem: 'not a KEY=value assignment' });
      return;
    }
    const key = work.slice(0, equals).trim();
    if (!KEY.test(key)) {
      problems.push({ line, problem: `not a valid key: ${key.slice(0, 40)}` });
      return;
    }

    let rest = work.slice(equals + 1).trimStart();
    let value: string;
    if (rest.startsWith('"') || rest.startsWith("'")) {
      const quote = rest[0] as '"' | "'";
      let end = -1;
      for (let cursor = 1; cursor < rest.length; cursor++) {
        if (quote === '"' && rest[cursor] === '\\') {
          cursor += 1;
          continue;
        }
        if (rest[cursor] === quote) {
          end = cursor;
          break;
        }
      }
      if (end < 0) {
        problems.push({ line, problem: `${key} has an unterminated quoted value` });
        return;
      }
      const inner = rest.slice(1, end);
      value = quote === '"' ? decodeDouble(inner) : inner;
      const after = rest.slice(end + 1).trim();
      if (after !== '' && !after.startsWith('#')) {
        problems.push({ line, problem: `${key} has text after its closing quote` });
      }
    } else {
      // An unquoted `#` only starts a comment after whitespace; `a#b` is a value.
      const comment = rest.search(/\s#/);
      if (comment >= 0) rest = rest.slice(0, comment);
      value = rest.trim();
    }

    if (seen.has(key)) duplicates.add(key);
    seen.add(key);
    entries.push({ key, value, line });
  });

  return { entries, problems, duplicates: [...duplicates].sort() };
}

/** Last value wins, matching dotenv and shell semantics. */
export function envValue(parsed: ParsedEnv, key: string): string | null {
  for (let index = parsed.entries.length - 1; index >= 0; index--) {
    const entry = parsed.entries[index];
    if (entry?.key === key) return entry.value === '' ? null : entry.value;
  }
  return null;
}

/** Throws a message that names the key and the file, never a value. */
export function requireEnvValue(parsed: ParsedEnv, key: string, file = '.env.local'): string {
  const value = envValue(parsed, key);
  if (value === null) throw new Error(`${key} is not set in ${file}`);
  return value;
}

export interface EnvFileResult extends ParsedEnv {
  path: string;
  exists: boolean;
}

/** Node-only: reads a file, treating absence as an empty environment. */
export function readEnvFile(path: string): EnvFileResult {
  try {
    return { ...parseEnvFile(readFileSync(path, 'utf8')), path, exists: true };
  } catch (error) {
    const code = (error as { code?: string }).code;
    if (code === 'ENOENT') return { entries: [], problems: [], duplicates: [], path, exists: false };
    throw error;
  }
}

/** A diagnostic line: key names and lengths, never values. */
export const describeEnvKeys = (parsed: ParsedEnv): string[] =>
  [...new Set(parsed.entries.map((entry) => entry.key))]
    .sort()
    .map((key) => {
      const value = envValue(parsed, key);
      return `${key}: ${value === null ? 'unset' : `configured (${value.length} chars)`}`;
    });
