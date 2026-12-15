/**
 * Headless runner for `web/`.
 *
 *   cd _engine/TSBE/web && bun run run-web.ts      # all 30 features
 *   cd _engine/TSBE/web && bun run run-web.ts ui   # web UI only
 *   cd _engine/TSBE/web && bun run run-web.ts --list
 *
 * Numbering follows the brief: 1–10 are web UI, 11–30 are core. The id range is
 * checked across both folders, so a missing core feature cannot be hidden by a
 * UI feature that happens to hold the same number.
 */

import type { WebFeature } from './core/feature';
import { runFeature } from '../games/core/feature';

const RANGES = { ui: 10, core: 20 } as const;
type Area = keyof typeof RANGES;
const TOTAL = RANGES.ui + RANGES.core;

const args = process.argv.slice(2);
const list = args.includes('--list');
const only = args.find((arg) => !arg.startsWith('--')) as Area | undefined;
if (only !== undefined && !(only in RANGES)) {
  console.log(`not an area: ${only}`);
  process.exit(2);
}

const found: WebFeature[] = [];
for (const area of Object.keys(RANGES) as Area[]) {
  if (only !== undefined && area !== only) continue;
  const glob = new Bun.Glob('**/*.ts');
  for await (const file of glob.scan(area)) {
    if (file.includes('.test.') || file.includes('.check.') || file.startsWith('_') || file.includes('/_')) continue;
    const mod = (await import(`./${area}/${file}`)) as Record<string, unknown>;
    for (const value of Object.values(mod)) {
      const f = value as WebFeature;
      if (
        f &&
        typeof f === 'object' &&
        typeof f.id === 'number' &&
        typeof f.key === 'string' &&
        typeof f.check === 'function' &&
        Array.isArray(f.api) &&
        typeof f.boundary === 'string' &&
        (f.area === 'ui' || f.area === 'core')
      ) {
        found.push(f);
      }
    }
  }
}

found.sort((a, b) => a.id - b.id);

if (list) {
  for (const f of found) {
    console.log(`${String(f.id).padStart(2)} ${f.area.padEnd(4)} ${f.key.padEnd(24)} ${f.boundary.padEnd(9)} ${f.name}`);
  }
  console.log(`\n${found.length} features`);
  process.exit(0);
}

const seen = new Map<number, string>();
let duplicate = false;
for (const f of found) {
  const previous = seen.get(f.id);
  if (previous !== undefined) {
    console.log(`DUPLICATE id ${f.id}: ${previous} and ${f.key}`);
    duplicate = true;
  }
  seen.set(f.id, f.key);
}

let gaps = 0;
for (let id = 1; id <= TOTAL; id++) {
  if (!seen.has(id)) {
    console.log(`MISSING web id ${id}`);
    gaps++;
  }
}
// An id outside the brief is a numbering slip, not an extra feature.
for (const id of seen.keys()) {
  if (id < 1 || id > TOTAL) {
    console.log(`OUT OF RANGE web id ${id}: ${seen.get(id)}`);
    gaps++;
  }
}

// The area a feature declares must match the folder it was discovered in.
for (const f of found) {
  const expected: Area = f.id <= RANGES.ui ? 'ui' : 'core';
  if (f.area !== expected) {
    console.log(`WRONG area for id ${f.id}: ${f.key} is in ${f.area}, expected ${expected}`);
    duplicate = true;
  }
}

let failed = 0;
for (const f of found) {
  const result = await runFeature({ id: f.id, key: f.key, name: f.name, group: 'ui', api: f.api, check: f.check });
  if (result.ok) {
    console.log(`PASS ${String(f.id).padStart(2)} ${f.name}`);
  } else {
    failed++;
    console.log(`FAIL ${String(f.id).padStart(2)} ${f.name}  [${f.area}]`);
    for (const failure of result.failures) console.log(`     ${failure}`);
  }
}

const counts = (Object.keys(RANGES) as Area[])
  .filter((area) => only === undefined || area === only)
  .map((area) => `${found.filter((f) => f.area === area).length}/${RANGES[area]} ${area}`)
  .join(', ');
const hosts = found.filter((f) => f.boundary === 'host-api').length;
console.log(`\n${found.length} features (${counts}), ${failed} failing, ${hosts} needing a host API`);
process.exit(failed > 0 || gaps > 0 || duplicate ? 1 : 0);
