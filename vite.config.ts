import { defineConfig } from 'vitest/config';

const previewHost = process.env.FREECODE_PREVIEW_HOST;

/**
 * Editor build for the engine repo.
 *
 * Three pages share the same shell: the Studio, the engine surface and the UI
 * bench. They're built together because they load the same wasm core, and
 * `base: './'` so the output works from a packaged app's asset scheme as well
 * as from a web root.
 */
export default defineConfig({
  base: './',
  // The shell is TSX, so opt into the automatic runtime.
  esbuild: { jsx: 'automatic' },
  server: {
    host: '0.0.0.0',
    port: Number(process.env.PORT ?? 3000),
    allowedHosts: previewHost ? [previewHost] : [],
    watch: {
      // Cargo's target dir holds tens of thousands of files; watching it
      // exhausts the OS inotify limit and takes the dev server down.
      ignored: (path: string) => path.includes('/target/') || path.includes('/node_modules/'),
    },
  },
  // Only `tests/` holds suites; the feature runners under games/ and portfolio/
  // are scripts, not Vitest suites.
  test: {
    include: ['tests/**/*.test.ts'],
  },
  build: {
    target: 'es2022',
    assetsInlineLimit: 0,
    rollupOptions: {
      input: { main: 'engine.html', ui: 'ui.html', studio: 'studio.html' },
    },
  },
});
