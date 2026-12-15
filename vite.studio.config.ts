import { resolve } from 'node:path';
import { defineConfig } from 'vite';

/**
 * Studio-only build for the Android package.
 *
 * Capacitor loads `index.html` from the web directory, so the Studio entry is
 * emitted under that name rather than `studio.html`. `base: './'` matters: the
 * page is served from the app's asset scheme, not from a web root, and absolute
 * `/assets/...` paths would 404 inside the APK.
 *
 * Output goes to `dist-studio/`, which is generated and git-ignored. The desktop
 * build in `vite.config.ts` is untouched.
 */
export default defineConfig({
  base: './',
  esbuild: { jsx: 'automatic' },
  build: {
    target: 'es2022',
    outDir: 'dist-studio',
    emptyOutDir: true,
    assetsInlineLimit: 0,
    rollupOptions: {
      input: { index: resolve(import.meta.dirname, 'studio.html') },
    },
  },
});
