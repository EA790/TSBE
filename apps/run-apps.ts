/**
 * Headless feature runner for `apps/`.
 *
 *   bun run _engine/TSBE/apps/run-apps.ts           # all 50 features
 *   bun run _engine/TSBE/apps/run-apps.ts net       # one domain folder
 *   bun run _engine/TSBE/apps/run-apps.ts --list    # ids, names, host needs
 *
 * The gate is now the Rust core: `tsbe-app-run` in
 * `core-rust/crates/tsbe-apps` prints one report per feature in the same schema
 * the React bridge consumes. Ids must be unique and contiguous from 1, so a
 * port that accidentally leaves a TypeScript copy behind shows up as a
 * duplicate rather than a larger green total.
 */
process.chdir(import.meta.dir);

/** One result from the Rust runner. */
type Result = {
  id: number;
  key: string;
  name: string;
  group: string;
  api: readonly string[];
  requires: readonly string[];
  simulated: boolean;
  note: string;
  checks: number;
  ok: boolean;
  failures: string[];
};

const args = process.argv.slice(2);
const list = args.includes('--list');
const only = args.find((arg) => !arg.startsWith('--'));

/**
 * Runs the Rust core's features. `cargo run` reuses the existing build, so this
 * is a process start rather than a compile after the first invocation.
 */
function rustResults(): Result[] {
  const cargo = `${process.env.HOME ?? ''}/.cargo/bin/cargo`;
  const cargoArgs = ['run', '--quiet', '--offline', '-p', 'tsbe-apps', '--bin', 'tsbe-app-run'];
  const cwd = `${import.meta.dir}/../core-rust`;
  let run;
  try {
    run = Bun.spawnSync({ cmd: [cargo, ...cargoArgs], cwd, stderr: 'pipe' });
  } catch {
    // cargo is not in ~/.cargo/bin on every machine; fall back to PATH.
    run = Bun.spawnSync({ cmd: ['cargo', ...cargoArgs], cwd, stderr: 'pipe' });
  }
  const decoder = new TextDecoder();
  const stdout = decoder.decode(run.stdout).trim();
  if (!stdout.startsWith('[')) {
    console.log('RUST RUNNER FAILED — the app binary produced no report');
    const stderr = decoder.decode(run.stderr).trim();
    if (stderr) console.log(stderr.split('\n').slice(-12).join('\n'));
    process.exit(1);
  }
  return JSON.parse(stdout) as Result[];
}

let results = rustResults();
if (only) results = results.filter((result) => result.group === only);
results.sort((a, b) => a.id - b.id);

if (list) {
  for (const result of results) {
    const host = result.requires.length === 0 ? 'pure' : result.requires.join('+');
    console.log(`${String(result.id).padStart(2)} ${result.key.padEnd(20)} host:${host.padEnd(18)} ${result.name}`);
  }
  console.log(`\n${results.length} features`);
  process.exit(0);
}

const seen = new Map<number, number>();
for (const result of results) seen.set(result.id, (seen.get(result.id) ?? 0) + 1);
for (const [id, count] of seen) {
  if (count > 1) {
    console.log(`DUPLICATE feature id ${id} appears ${count} times`);
    process.exit(1);
  }
}
if (!only) {
  // The spec is a fixed 1..50; checking only up to results.length would hide
  // every missing id above the highest feature that does exist.
  const missing: number[] = [];
  for (let id = 1; id <= 50; id++) if (!seen.has(id)) missing.push(id);
  if (missing.length > 0) {
    console.log(`MISSING feature ids: ${missing.join(', ')}`);
    process.exit(1);
  }
}

let failed = 0;
let pure = 0;
for (const result of results) {
  const hostTag = result.requires.length === 0 ? 'pure' : result.requires.join('+');
  if (result.ok) {
    if (result.requires.length === 0) pure += 1;
    console.log(`PASS ${String(result.id).padStart(2)} ${result.name}  [${hostTag}]`);
  } else {
    failed += 1;
    console.log(`FAIL ${String(result.id).padStart(2)} ${result.name}  [${hostTag}]`);
    for (const failure of result.failures) console.log(`     ${failure}`);
  }
}

console.log(`\n${results.length} app features in Rust, ${failed} failing, ${pure} with no host dependency`);
process.exit(failed === 0 ? 0 : 1);
