/**
 * Globals used only by the headless feature runner (`bun run run-features.ts`).
 *
 * The engine tsconfig deliberately has `types: []` so no module can reach for a
 * DOM or Node global by accident. The runner genuinely needs `process` and
 * `Bun.Glob`, so they are declared here, narrowly, instead of pulling in a whole
 * type package that would leak those globals into every module.
 */
declare const process: {
  argv: string[];
  env: Record<string, string | undefined>;
  exit(code: number): never;
  chdir(directory: string): void;
};

/** Bun's directory of the current module, used to resolve the scan root. */
interface ImportMeta {
  readonly dir: string;
}

declare const Bun: {
  Glob: new (pattern: string) => {
    scan(root: string): AsyncIterable<string>;
  };
  /** Used to run the Rust feature binary; stdout arrives as raw bytes. */
  spawnSync(options: {
    cmd: string[];
    cwd?: string;
    stdout?: 'pipe' | 'inherit';
    stderr?: 'pipe' | 'inherit';
  }): { stdout: Uint8Array; stderr: Uint8Array; exitCode: number };
};
