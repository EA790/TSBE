/**
 * Headless gate for the ten portfolio components.
 *
 *   bun run run-portfolio.ts        # run every self-check
 *   bun run run-portfolio.ts --list # ids, intents, references
 *
 * "Implemented" is measured, not claimed: every component must be present, its
 * id unique, and every assertion in its `check` must pass. A missing id fails
 * the gate even if the other nine are perfect, which is what stops a component
 * from quietly disappearing during a refactor.
 */

import type { Check } from './core/feature';
import type { PortfolioFeature } from './core/feature';

const EXPECTED = 10;
const args = process.argv.slice(2);
const list = args.includes('--list');

const found: PortfolioFeature[] = [];
const glob = new Bun.Glob('*.ts');
for await (const file of glob.scan('components')) {
  if (file.includes('.test.')) continue;
  const mod = (await import(`./components/${file}`)) as Record<string, unknown>;
  for (const value of Object.values(mod)) {
    const feature = value as PortfolioFeature;
    if (
      feature &&
      typeof feature === 'object' &&
      typeof feature.id === 'number' &&
      typeof feature.key === 'string' &&
      typeof feature.name === 'string' &&
      typeof feature.intent === 'string' &&
      typeof feature.check === 'function' &&
      typeof feature.build === 'function' &&
      Array.isArray(feature.api)
    ) {
      found.push(feature);
    }
  }
}

found.sort((a, b) => a.id - b.id);

if (list) {
  for (const feature of found) {
    const reference = feature.reference ? `  ${feature.reference}` : '';
    console.log(`${String(feature.id).padStart(2)} ${feature.key.padEnd(18)} ${feature.name}${reference}`);
    console.log(`   ${feature.intent}`);
  }
  console.log(`\n${found.length}/${EXPECTED} components`);
  process.exit(found.length === EXPECTED ? 0 : 1);
}

let broken = 0;

const seen = new Map<number, string>();
for (const feature of found) {
  const first = seen.get(feature.id);
  if (first !== undefined) {
    console.log(`DUPLICATE id ${feature.id}: ${first} and ${feature.key}`);
    broken++;
  }
  seen.set(feature.id, feature.key);
}

const missing: number[] = [];
for (let id = 1; id <= EXPECTED; id++) if (!seen.has(id)) missing.push(id);
if (missing.length > 0) {
  console.log(`MISSING components: ${missing.join(', ')}`);
  broken++;
}

let checks = 0;
for (const feature of found) {
  const failures: string[] = [];
  const c: Check = (label, pass) => {
    checks++;
    if (!pass) failures.push(label);
  };
  try {
    feature.check(c);
  } catch (error) {
    failures.push(`threw: ${error instanceof Error ? error.message : String(error)}`);
  }
  if (failures.length === 0) {
    console.log(`PASS ${String(feature.id).padStart(2)} ${feature.name}`);
  } else {
    broken++;
    console.log(`FAIL ${String(feature.id).padStart(2)} ${feature.name}`);
    for (const failure of failures) console.log(`     ${failure}`);
  }
}

console.log(`\n${found.length}/${EXPECTED} components, ${checks} checks, ${broken} failing`);
process.exit(broken > 0 ? 1 : 0);
