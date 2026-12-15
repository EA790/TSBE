/**
 * Headless feature runner.
 *
 *   bun run _engine/TSBE/games/run-features.ts          # everything
 *   bun run _engine/TSBE/games/run-features.ts rust     # only the Rust core
 *
 * Two sources, one gate:
 *
 * * **Rust** owns every ported logic feature. It is executed by the
 *   `tsbe-feature-run` binary in `core-rust/crates/tsbe-features`, which prints
 *   the same report schema the React bridge consumes.
 * * **TypeScript** still holds the features not yet ported. Their modules keep
 *   their own self-checks until each one moves.
 *
 * Ids must be unique across both and contiguous from 1, so a port that forgets
 * to delete its TypeScript copy shows up as a duplicate rather than a larger
 * green total. Exits non-zero if any check fails or the catalog has a gap.
 */
import { runFeature, type Feature } from './core/feature';

// The runner scans `.` and imports `./<file>`. Both are relative paths, so it
// must run from `games/`; resolving that here means `bun run
// _engine/TSBE/games/run-features.ts` works from any directory instead of
// failing on an unrelated-looking module error.
process.chdir(import.meta.dir);

/** One result, from either source. */
type Result = {
  id: number;
  key: string;
  name: string;
  group: string;
  api: readonly string[];
  checks: number;
  ok: boolean;
  failures: string[];
};

const folders = ['core', 'sim', 'render', 'ui', 'battle', 'world', 'net', 'narrative', 'audio'];
const only = process.argv[2];
const results: Result[] = [];
let rustPorts = 0;

if (only !== 'rust') {
  for (const folder of folders) {
    if (only && folder !== only) continue;
    const glob = new Bun.Glob(`${folder}/**/*.ts`);
    for await (const file of glob.scan('.')) {
      const mod = (await import(`./${file}`)) as Record<string, unknown>;
      for (const value of Object.values(mod)) {
        const f = value as Feature;
        if (
          f &&
          typeof f === 'object' &&
          typeof f.id === 'number' &&
          typeof f.key === 'string' &&
          typeof f.check === 'function' &&
          Array.isArray(f.api)
        ) {
          results.push(await runFeature(f));
        }
      }
    }
  }
}

/**
 * Runs the Rust core's features. `cargo run` reuses the existing build, so this
 * is a process start rather than a compile after the first invocation.
 */
function rustResults(keys: string[]): Result[] {
  const cargo = `${process.env.HOME ?? ''}/.cargo/bin/cargo`;
  const args = ['run', '--quiet', '-p', 'tsbe-features', '--bin', 'tsbe-feature-run', '--', ...keys];
  const cwd = `${import.meta.dir}/../core-rust`;
  let run;
  try {
    run = Bun.spawnSync({ cmd: [cargo, ...args], cwd, stderr: 'pipe' });
  } catch {
    // cargo is not in ~/.cargo/bin on every machine; fall back to PATH.
    run = Bun.spawnSync({ cmd: ['cargo', ...args], cwd, stderr: 'pipe' });
  }
  const decoder = new TextDecoder();
  const stdout = decoder.decode(run.stdout).trim();
  if (!stdout.startsWith('[')) {
    console.log('RUST RUNNER FAILED — the feature binary produced no report');
    const stderr = decoder.decode(run.stderr).trim();
    if (stderr) console.log(stderr.split('\n').slice(-12).join('\n'));
    process.exit(1);
  }
  return JSON.parse(stdout) as Result[];
}

if (!only || only === 'rust') {
  const ports = rustResults([]);
  rustPorts += ports.length;
  results.push(...ports);
}

results.sort((a, b) => a.id - b.id);

const seen = new Map<number, number>();
for (const result of results) seen.set(result.id, (seen.get(result.id) ?? 0) + 1);
for (const [id, count] of seen) {
  if (count > 1) {
    console.log(`DUPLICATE feature id ${id} appears ${count} times across Rust and TypeScript`);
    process.exit(1);
  }
}

// Contiguity only makes sense for a full run; a folder subset starts elsewhere.
if (!only) {
  const missing: number[] = [];
  for (let id = 1; id <= results.length; id++) if (!seen.has(id)) missing.push(id);
  if (missing.length > 0) {
    console.log(`MISSING feature ids: ${missing.join(', ')}`);
    process.exit(1);
  }
}

let failed = 0;
for (const result of results) {
  if (result.ok) {
    console.log(`PASS ${String(result.id).padStart(2)} ${result.name}`);
  } else {
    failed += 1;
    console.log(`FAIL ${String(result.id).padStart(2)} ${result.name}`);
    for (const failure of result.failures) console.log(`     ${failure}`);
  }
}

console.log(`\n${results.length} features implemented (${rustPorts} in Rust), ${failed} failing`);
process.exit(failed === 0 ? 0 : 1);
