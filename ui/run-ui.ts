/**
 * Headless runner for the UI and UX packages.
 *
 *   bun run run-ui.ts            # every feature
 *   bun run run-ui.ts components # one group
 *   bun run run-ui.ts --list     # ids, names, host contract
 *
 * Feature numbering is per list, matching the brief: components 1..50, menus
 * 1..15, ux 1..50. Each range is checked independently, so a missing component
 * cannot hide behind a menu that happens to share its number.
 */

import type { UiFeature } from './core/feature';
import { runFeature } from '../games/core/feature';

const RANGES = { components: 50, menus: 15, ux: 50 } as const;
type Group = keyof typeof RANGES;

/** Components, menus and UX all live in the React surface under engine-shell. */
const ROOTS: Record<Group, string> = {
  components: '../../../engine-shell/ui-kit/components',
  menus: '../../../engine-shell/ui-kit/menus',
  ux: '../../../engine-shell/ui-kit/ux',
};

const args = process.argv.slice(2);
const list = args.includes('--list');
const only = args.find((arg) => !arg.startsWith('--')) as Group | undefined;

const found: UiFeature[] = [];
for (const group of Object.keys(RANGES) as Group[]) {
  if (only && group !== only) continue;
  const glob = new Bun.Glob('**/*.{ts,tsx}');
  for await (const file of glob.scan(ROOTS[group])) {
    if (file.includes('.test.') || file.includes('_kit') || file.includes('primitives')) continue;
    const mod = (await import(`./${ROOTS[group]}/${file}`)) as Record<string, unknown>;
    for (const value of Object.values(mod)) {
      const f = value as UiFeature;
      if (
        f &&
        typeof f === 'object' &&
        typeof f.id === 'number' &&
        typeof f.key === 'string' &&
        typeof f.check === 'function' &&
        Array.isArray(f.api) &&
        typeof f.contract === 'string'
      ) {
        found.push(f);
      }
    }
  }
}

found.sort((a, b) => a.group.localeCompare(b.group) || a.id - b.id);

if (list) {
  for (const f of found) {
    console.log(`${String(f.id).padStart(2)} ${f.group.padEnd(10)} ${f.key.padEnd(20)} ${f.contract.padEnd(12)} ${f.name}`);
  }
  console.log(`\n${found.length} features`);
  process.exit(0);
}

const seen = new Map<string, number>();
for (const f of found) {
  const key = `${f.group}:${f.id}`;
  seen.set(key, (seen.get(key) ?? 0) + 1);
}
for (const [key, count] of seen) {
  if (count > 1) {
    console.log(`DUPLICATE feature ${key} appears ${count} times`);
    process.exit(1);
  }
}

let missing = 0;
for (const group of Object.keys(RANGES) as Group[]) {
  if (only && group !== only) continue;
  const gaps: number[] = [];
  for (let id = 1; id <= RANGES[group]; id++) if (!seen.has(`${group}:${id}`)) gaps.push(id);
  if (gaps.length > 0) {
    console.log(`MISSING ${group} ids: ${gaps.join(', ')}`);
    missing++;
  }
}

let failed = 0;
for (const f of found) {
  const result = await runFeature({
    id: f.id,
    key: f.key,
    name: f.name,
    group: 'ui',
    api: f.api,
    check: f.check,
  });
  if (result.ok) {
    console.log(`PASS ${String(f.id).padStart(2)} ${f.name}`);
  } else {
    failed++;
    console.log(`FAIL ${String(f.id).padStart(2)} ${f.name}  [${f.group}]`);
    for (const failure of result.failures) console.log(`     ${failure}`);
  }
}

const counts = (['components', 'menus', 'ux'] as Group[])
  .filter((group) => !only || group === only)
  .map((group) => `${found.filter((f) => f.group === group).length}/${RANGES[group]} ${group}`)
  .join(', ');
console.log(`\n${found.length} features (${counts}), ${failed} failing`);
process.exit(failed > 0 || missing > 0 ? 1 : 0);
