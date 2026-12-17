/**
 * Viewport HUD figures: the one-line performance readout and the RAM figure.
 *
 * "RAM" here means memory this app is using right now, not the device's
 * installed memory. Three sources are tried, most precise first:
 *
 *  1. `native`      — the desktop shell's Rust command (sysinfo, process RSS).
 *  2. `js-heap`     — `performance.memory.usedJSHeapSize`, which Chromium-based
 *                     webviews expose (WebView2 on Windows, Android WebView),
 *                     plus the wasm linear memory the Rust core has committed.
 *  3. `wasm`        — the wasm linear memory alone, for WebKitGTK where
 *                     `performance.memory` does not exist.
 *
 * When none is available the reading is `null` and the HUD shows a dash. It
 * never substitutes `navigator.deviceMemory`: that is installed RAM, and
 * showing it as usage would be a lie.
 *
 * The functions are pure and take their host objects as arguments so the
 * selection rules are covered by `tests/studio-memory.test.ts`.
 */

export type RamSource = 'native' | 'js-heap' | 'wasm' | 'none';

export type RamReading = {
  ramMb: number | null;
  source: RamSource;
  /** Short description for the profiler fact row. */
  label: string;
};

export type MemoryHost = {
  performance?: {
    memory?: {
      usedJSHeapSize?: number;
      totalJSHeapSize?: number;
    };
  };
};

const MB = 1024 * 1024;

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}

/** `performance.memory.usedJSHeapSize` in MB, or null where it is not exposed. */
export function jsHeapMb(scope: unknown = globalThis): number | null {
  const memory = (scope as MemoryHost | null | undefined)?.performance?.memory;
  const used = memory?.usedJSHeapSize;
  if (typeof used !== 'number' || !Number.isFinite(used) || used <= 0) return null;
  return used / MB;
}

/** A byte count as MB with one decimal, or null when it is not a real figure. */
export function bytesToMb(bytes: number | null | undefined): number | null {
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) return null;
  return bytes / MB;
}

/**
 * Picks the RAM figure from whatever the host can honestly provide.
 *
 * `nativeMb` (process RSS) wins when present. Otherwise the JS heap and the
 * wasm heap are summed, because both are memory this app holds; if the heap
 * is withheld only the wasm figure is reported and said to be so.
 */
export function appRam(parts: {
  nativeMb?: number | null;
  jsHeapMb?: number | null;
  wasmMb?: number | null;
}): RamReading {
  const native = parts.nativeMb;
  if (typeof native === 'number' && Number.isFinite(native) && native > 0) {
    return { ramMb: round1(native), source: 'native', label: 'process RAM, read by the desktop shell (sysinfo)' };
  }
  const heap = parts.jsHeapMb;
  const wasm = parts.wasmMb;
  if (typeof heap === 'number' && Number.isFinite(heap) && heap > 0) {
    const total = heap + (typeof wasm === 'number' && wasm > 0 ? wasm : 0);
    const label =
      typeof wasm === 'number' && wasm > 0
        ? 'JS heap (performance.memory) + wasm heap (Rust)'
        : 'JS heap, reported by performance.memory';
    return { ramMb: round1(total), source: 'js-heap', label };
  }
  if (typeof wasm === 'number' && Number.isFinite(wasm) && wasm > 0) {
    return { ramMb: round1(wasm), source: 'wasm', label: 'wasm heap, measured in Rust' };
  }
  return { ramMb: null, source: 'none', label: 'not exposed by this host' };
}

/** Convenience wrapper: reads the browser heap and combines it with Rust's figure. */
export function browserRam(scope: unknown, wasmMb: number | null, nativeMb: number | null = null): RamReading {
  return appRam({ nativeMb, jsHeapMb: jsHeapMb(scope), wasmMb });
}

/** `182 MB`, or a dash when no figure is known. */
export function formatRam(ramMb: number | null | undefined): string {
  if (typeof ramMb !== 'number' || !Number.isFinite(ramMb) || ramMb <= 0) return '— MB';
  return `${Math.round(ramMb).toLocaleString('en-US')} MB`;
}

export type HudStats = {
  fps: number;
  frameMs: number;
  triangles: number;
};

/**
 * The viewport HUD line, in the fixed order
 * `FPS · Frame ms · Triangles · RAM MB`.
 */
export function hudText(stats: HudStats | null, ramMb: number | null | undefined): string {
  const fps = stats ? `${stats.fps} fps` : 'FPS —';
  const frame = stats ? `${stats.frameMs.toFixed(1)} ms` : 'Frame —';
  const tris = stats ? `${stats.triangles.toLocaleString('en-US')} tris` : 'Tris —';
  return `${fps} · ${frame} · ${tris} · ${formatRam(ramMb)} RAM`;
}

/** The same four fields as separate cells, so a narrow viewport can wrap cleanly. */
export function hudCells(stats: HudStats | null, ramMb: number | null | undefined): { fps: string; frame: string; triangles: string; ram: string } {
  return {
    fps: stats ? `${stats.fps} fps` : 'FPS —',
    frame: stats ? `${stats.frameMs.toFixed(1)} ms` : 'Frame —',
    triangles: stats ? `${stats.triangles.toLocaleString('en-US')} tris` : 'Tris —',
    ram: `${formatRam(ramMb)} RAM`,
  };
}
