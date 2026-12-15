/**
 * Skills registry.
 *
 * The installed skills are a directory tree, which is easy to install and easy
 * to let drift: a pruned skill stays in the lock file, a new one never reaches
 * the index, and a heavy skill is read into context on every turn. This module
 * reads the tree once and turns it into data, so `run-skills.ts` can check the
 * three things that actually go wrong.
 *
 * Heavy skills (over 1 MB, e.g. anatomy with its A4 PDFs) are marked rather than
 * hidden: `open` prints their path and trigger line, and their body is read only
 * with `--full`, which is the lazy load.
 */

import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export interface InstalledSkill {
  name: string;
  /** Source repository as `owner/repo`, from skills-lock.json. */
  source: string;
  /** Path to SKILL.md relative to the project root. */
  path: string;
  /** First sentence of the SKILL.md description, for the index. */
  summary: string;
  /** Full description, used by `open`. */
  description: string;
  bytes: number;
  heavy: boolean;
}

/** Over this, the skill is loaded on demand rather than up front. */
export const HEAVY_BYTES = 1_000_000;

export const PROJECT_ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
export const SKILLS_DIR = join(PROJECT_ROOT, '.agents', 'skills');
export const LOCK_PATH = join(PROJECT_ROOT, 'skills-lock.json');
export const INDEX_PATH = join(PROJECT_ROOT, '_engine', 'TSBE', 'SKILL.md');

export const GITHUB: Readonly<Record<string, string>> = {
  'LemonFace0309/charles-skills': 'https://github.com/LemonFace0309/charles-skills',
  'cloudflare/security-audit-skill': 'https://github.com/cloudflare/security-audit-skill',
  'wheresryan22/anatomy': 'https://github.com/wheresryan22/anatomy',
  'mattpocock/skills': 'https://github.com/mattpocock/skills',
  'Nutlope/hallmark': 'https://github.com/Nutlope/hallmark',
  'pbakaus/impeccable': 'https://github.com/pbakaus/impeccable',
  'DietrichGebert/ponytail': 'https://github.com/DietrichGebert/ponytail',
  'affaan-m/ECC': 'https://github.com/affaan-m/ECC',
};

export const repoUrl = (source: string): string => GITHUB[source] ?? `https://github.com/${source}`;

interface LockEntry {
  source?: string;
  skillPath?: string;
}

export function readLock(): Record<string, LockEntry> {
  if (!existsSync(LOCK_PATH)) throw new Error('skills-lock.json is missing');
  const parsed = JSON.parse(readFileSync(LOCK_PATH, 'utf8')) as { skills?: Record<string, LockEntry> };
  return parsed.skills ?? {};
}

const FENCE = /^---\r?\n([\s\S]*?)\r?\n---/;

/** Minimal frontmatter read: name and description, with quotes stripped. */
export function readFrontmatter(text: string): { name: string | null; description: string } {
  const match = FENCE.exec(text);
  if (!match || !match[1]) return { name: null, description: '' };
  const block = match[1];
  const name = /^name:\s*(.+)$/m.exec(block)?.[1]?.trim().replace(/^["']|["']$/g, '') ?? null;
  const raw = /^description:\s*([\s\S]*?)(?=\n[a-zA-Z][\w-]*:|\n?$)/m.exec(block)?.[1]?.trim() ?? '';
  const description = raw.replace(/^["']|["']$/g, '').replace(/\s+/g, ' ').trim();
  return { name, description };
}

const firstSentence = (text: string): string => {
  const cut = text.split(/(?<=\.)\s/)[0] ?? text;
  return cut.length > 180 ? `${cut.slice(0, 177).trimEnd()}…` : cut;
};

const dirBytes = (dir: string): number => {
  let total = 0;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) total += dirBytes(full);
    else if (entry.isFile()) total += statSync(full).size;
  }
  return total;
};

/** Every installed skill, sorted by source then name. */
export function installedSkills(): InstalledSkill[] {
  if (!existsSync(SKILLS_DIR)) throw new Error(`no skills directory at ${SKILLS_DIR}`);
  const lock = readLock();
  const skills: InstalledSkill[] = [];
  for (const entry of readdirSync(SKILLS_DIR, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const file = join(SKILLS_DIR, entry.name, 'SKILL.md');
    if (!existsSync(file)) continue;
    const text = readFileSync(file, 'utf8');
    const { name, description } = readFrontmatter(text);
    const source = lock[entry.name]?.source ?? 'unknown';
    const bytes = dirBytes(join(SKILLS_DIR, entry.name));
    skills.push({
      name: name ?? entry.name,
      source,
      path: `.agents/skills/${entry.name}/SKILL.md`,
      summary: firstSentence(description),
      description,
      bytes,
      heavy: bytes >= HEAVY_BYTES,
    });
  }
  return skills.sort((a, b) => a.source.localeCompare(b.source) || a.name.localeCompare(b.name));
}

/** Skills grouped by their source repository, in install order. */
export function bySource(skills: readonly InstalledSkill[]): { source: string; url: string; skills: InstalledSkill[] }[] {
  const order = ['LemonFace0309/charles-skills', 'cloudflare/security-audit-skill', 'wheresryan22/anatomy', 'mattpocock/skills', 'Nutlope/hallmark', 'pbakaus/impeccable', 'DietrichGebert/ponytail', 'affaan-m/ECC'];
  const groups = new Map<string, InstalledSkill[]>();
  for (const skill of skills) {
    const list = groups.get(skill.source) ?? [];
    list.push(skill);
    groups.set(skill.source, list);
  }
  const rank = (source: string): number => {
    const at = order.indexOf(source);
    return at === -1 ? order.length : at;
  };
  return [...groups.entries()]
    .sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
    .map(([source, list]) => ({ source, url: repoUrl(source), skills: [...list].sort((a, b) => a.name.localeCompare(b.name)) }));
}

/**
 * The capabilities the brief says must never be pruned, each mapped to the
 * installed skills that provide it. A category with no skill fails the check.
 */
export const ESSENTIAL: Readonly<Record<string, readonly string[]>> = {
  typescript: ['typescript-patterns'],
  react: ['react-patterns', 'react-performance'],
  motion: ['motion-foundations', 'motion-patterns', 'motion-advanced'],
  'design system': ['design-system', 'impeccable', 'charles-design-principles'],
  security: ['security-review', 'security-audit'],
  testing: ['e2e-testing', 'tdd'],
};

export const kb = (bytes: number): string => (bytes >= 1_000_000 ? `${(bytes / 1_000_000).toFixed(1)} MB` : `${Math.round(bytes / 1024)} kB`);
