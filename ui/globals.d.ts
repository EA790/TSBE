/** Globals the headless UI runner needs, declared as narrowly as possible. */
declare const process: {
  argv: string[];
  exit(code: number): never;
};

declare const console: {
  log(message?: unknown): void;
  error(message?: unknown): void;
};

declare const Bun: {
  Glob: new (pattern: string) => {
    scan(root: string): AsyncIterable<string>;
  };
};

/**
 * Set by Bun for the script that was launched directly, false for anything it
 * imports. The gesture harness uses it to stay inert when the feature runner
 * scans this folder.
 */
interface ImportMeta {
  readonly main?: boolean;
}
