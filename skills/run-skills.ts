/**
 * Skills gate and lazy loader.
 *
 *   bun run run-skills.ts check          # verify the index matches the tree
 *   bun run run-skills.ts generate       # rewrite SKILL.md from the tree
 *   bun run run-skills.ts list           # names, source, size, heavy flag
 *   bun run run-skills.ts open anatomy   # trigger line + path, body only with --full
 *
 * The check exists because the index is generated: a skill added later is
 * invisible until it is regenerated, and a pruned skill leaves a dead entry.
 * Both are caught here rather than by noticing a missing capability mid-task.
 */

import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import {
  ESSENTIAL,
  INDEX_PATH,
  PROJECT_ROOT,
  bySource,
  installedSkills,
  kb,
  readLock,
  repoUrl,
} from './registry';
import type { InstalledSkill } from './registry';

const checks: { label: string; pass: boolean }[] = [];
const check = (label: string, pass: boolean): void => {
  checks.push({ label, pass });
};

const skills = installedSkills();
const groups = bySource(skills);

/* ------------------------------------------------------------------ checks */

check('the tree holds the installed skills', skills.length >= 20);
check('every skill comes from a known repository', skills.every((skill) => skill.source !== 'unknown'));
check('every repository resolves to a GitHub URL', groups.every((group) => group.url.startsWith('https://github.com/')));

for (const [capability, required] of Object.entries(ESSENTIAL)) {
  check(`${capability} is available (${required.join(', ')})`, required.every((name) => skills.some((skill) => skill.name === name)));
}

const impeccable = skills.find((skill) => skill.name === 'impeccable');
check('impeccable is installed from pbakaus/impeccable', impeccable?.source === 'pbakaus/impeccable');

const anatomy = skills.find((skill) => skill.name === 'anatomy');
check('anatomy is kept and marked heavy', anatomy !== undefined && anatomy.heavy);
check('heavy skills are at most one in eight', skills.filter((skill) => skill.heavy).length <= Math.ceil(skills.length / 8));

const lock = readLock();
const names = new Set(skills.map((skill) => skill.name));
// The lock is provenance for the whole curation, not a mirror of one checkout:
// a skill can be left out of the tree while its source and commit stay recorded
// (heavy skills are pruned first). Deleting those records to satisfy a count
// would throw away the only way back to them, so the gate asserts what it can
// prove — every installed skill is recorded — and reports the remainder.
const notInstalled = Object.keys(lock).filter((name) => !names.has(name));
const unrecorded = skills.filter((skill) => !(skill.name in lock)).map((skill) => skill.name);
check('every installed skill has a lock entry', unrecorded.length === 0);

/* ------------------------------------------------------------------- index */

const render = (): string => {
  const lines: string[] = [];
  lines.push('# SKILL — installed skills');
  lines.push('');
  lines.push('Generated from `.agents/skills/` by `bun run _engine/TSBE/skills/run-skills.ts generate`.');
  lines.push('Do not hand-edit: change the tree, then regenerate. `check` fails when the two disagree.');
  lines.push('');
  lines.push(`${skills.length} skills from ${groups.length} repositories. Repository links are the install source;`);
  lines.push('a skill is only loaded when its trigger matches the task.');
  lines.push('');
  lines.push('## Essential capabilities (never pruned)');
  lines.push('');
  for (const [capability, required] of Object.entries(ESSENTIAL)) {
    const held = required.filter((name) => names.has(name));
    lines.push(`- **${capability}** — ${held.map((name) => `\`${name}\``).join(', ')}`);
  }
  lines.push('');
  lines.push('## Lazy loading');
  lines.push('');
  lines.push('Skills at or over 1 MB are read on demand, not on every turn:');
  lines.push('');
  const heavy = skills.filter((skill) => skill.heavy);
  for (const skill of heavy) lines.push(`- \`${skill.name}\` (${kb(skill.bytes)}) — \`bun run run-skills.ts open ${skill.name}\``);
  lines.push('');
  lines.push('Every other skill is small enough to read whole when its trigger fires.');
  lines.push('');
  for (const group of groups) {
    lines.push(`## ${group.source}`);
    lines.push('');
    lines.push(`<${group.url}> — ${group.skills.length} skill${group.skills.length === 1 ? '' : 's'}`);
    lines.push('');
    for (const skill of group.skills) {
      const note = skill.heavy ? ` · **${kb(skill.bytes)}**, load on demand` : ` · ${kb(skill.bytes)}`;
      lines.push(`- **${skill.name}** — ${skill.summary || 'no description in SKILL.md.'}${note}`);
    }
    lines.push('');
  }
  lines.push('## Provenance and pruning');
  lines.push('');
  lines.push('- ECC shipped 329 skills; the 16 kept are the TypeScript, React, motion, design-system,');
  lines.push('  security and testing ones, because the rest were outside this project and the tree has a');
  lines.push('  file budget. The lock records the curated set with its source and commit; the check');
  lines.push('  reports anything recorded but not installed instead of deleting the provenance.');
  lines.push('- `impeccable/impeccable` and `impeccable-ai/impeccable` are both 404. The real repository is');
  lines.push('  `pbakaus/impeccable` (design vocabulary for coding agents); that is what is installed.');
  lines.push('- `anatomy` is 27 MB because it ships A4 PDFs of its examples. The instructions are read on');
  lines.push('  demand with `open anatomy`; the examples are opened only when a figure is actually being built.');
  lines.push('');
  return `${lines.join('\n')}`;
};

const rendered = render();
if (existsSync(INDEX_PATH)) {
  const onDisk = readFileSync(INDEX_PATH, 'utf8');
  check('SKILL.md lists every skill', skills.every((skill) => onDisk.includes(`**${skill.name}**`)));
  check('SKILL.md links every repository', groups.every((group) => onDisk.includes(group.url)));
  check('SKILL.md is current', onDisk === rendered);
} else {
  check('SKILL.md exists', false);
}

/* -------------------------------------------------------------------- CLI */

const [command = 'check', ...rest] = process.argv.slice(2);

const printList = (): void => {
  for (const skill of skills) {
    console.log(`${skill.name.padEnd(26)} ${skill.source.padEnd(32)} ${kb(skill.bytes).padStart(8)}${skill.heavy ? '  lazy' : ''}`);
  }
  console.log(`\n${skills.length} skills, ${skills.filter((skill) => skill.heavy).length} lazy`);
};

const open = (name: string, full: boolean): number => {
  const skill: InstalledSkill | undefined = skills.find((entry) => entry.name === name);
  if (!skill) {
    console.error(`no installed skill named ${name}; try: bun run run-skills.ts list`);
    return 1;
  }
  console.log(`${skill.name}  (${skill.source}, ${kb(skill.bytes)}${skill.heavy ? ', lazy' : ''})`);
  console.log(`source  ${repoUrl(skill.source)}`);
  console.log(`file    ${skill.path}`);
  console.log(`trigger ${skill.description || '(none)'}`);
  if (full) {
    console.log('\n--- SKILL.md ---\n');
    console.log(readFileSync(`${PROJECT_ROOT}/${skill.path}`, 'utf8'));
  } else if (skill.heavy) {
    console.log('\nbody not printed: this skill is heavy. Add --full to read it.');
  }
  return 0;
};

if (command === 'check') {
  for (const entry of checks) if (!entry.pass) console.error(`FAIL ${entry.label}`);
  if (unrecorded.length > 0) console.error(`unrecorded: ${unrecorded.join(', ')}`);
  if (notInstalled.length > 0) {
    const shown = notInstalled.slice(0, 3).join(', ');
    const rest = notInstalled.length > 3 ? `, +${notInstalled.length - 3}` : '';
    console.log(`note: ${notInstalled.length} locked skills are not installed here (${shown}${rest})`);
  }
  console.log(`\n${checks.length} skill checks, ${checks.filter((entry) => !entry.pass).length} failing`);
  process.exit(checks.every((entry) => entry.pass) ? 0 : 1);
} else if (command === 'generate') {
  writeFileSync(INDEX_PATH, rendered);
  console.log(`wrote ${INDEX_PATH} (${skills.length} skills, ${groups.length} repositories)`);
} else if (command === 'list') {
  printList();
} else if (command === 'open') {
  const name = rest.find((arg) => !arg.startsWith('--')) ?? '';
  if (name === '') {
    console.error('open: name a skill, e.g. open anatomy');
    process.exit(2);
  }
  process.exit(open(name, rest.includes('--full')));
} else {
  console.error(`unknown command: ${command}`);
  console.error('usage: bun run run-skills.ts [check|generate|list|open <name> [--full]]');
  process.exit(2);
}
