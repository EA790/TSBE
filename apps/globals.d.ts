/**
 * Globals used only by the headless runner (`bun run run-apps.ts`) and the
 * Bun test harness.
 *
 * The package tsconfig keeps `types: []` and drops the DOM lib on purpose, so no
 * feature module can reach for a browser or Node global. The runner genuinely
 * needs these two, so they are declared here as narrowly as possible.
 */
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

declare module 'bun:test' {
  export function test(name: string, fn: () => void | Promise<void>): void;
  export function describe(name: string, fn: () => void): void;
  export function expect(actual: unknown): {
    toBe(expected: unknown): void;
    toEqual(expected: unknown): void;
    toBeGreaterThan(expected: number): void;
    toBeGreaterThanOrEqual(expected: number): void;
    toBeLessThan(expected: number): void;
    toBeDefined(): void;
    toContain(expected: string): void;
  };
}
