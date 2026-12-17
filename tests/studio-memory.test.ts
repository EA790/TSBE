import { describe, expect, it } from 'vitest';
import {
  appRam,
  browserRam,
  bytesToMb,
  formatRam,
  hudCells,
  hudText,
  jsHeapMb,
} from '../engine-shell/ui-kit/studio/memory';

describe('studio RAM reading', () => {
  it('reads the JS heap from performance.memory', () => {
    const scope = { performance: { memory: { usedJSHeapSize: 64 * 1024 * 1024 } } };
    expect(jsHeapMb(scope)).toBe(64);
    expect(jsHeapMb({})).toBeNull();
    expect(jsHeapMb({ performance: { memory: { usedJSHeapSize: 0 } } })).toBeNull();
    expect(jsHeapMb(null)).toBeNull();
  });

  it('converts a wasm byte count to MB and ignores junk', () => {
    expect(bytesToMb(2 * 1024 * 1024)).toBe(2);
    expect(bytesToMb(0)).toBeNull();
    expect(bytesToMb(Number.NaN)).toBeNull();
    expect(bytesToMb(undefined)).toBeNull();
  });

  it('prefers the native process RSS over every browser figure', () => {
    const reading = appRam({ nativeMb: 182.46, jsHeapMb: 40, wasmMb: 12 });
    expect(reading.ramMb).toBe(182.5);
    expect(reading.source).toBe('native');
    expect(reading.label).toMatch(/sysinfo/);
  });

  it('adds the JS heap and the wasm heap when only the webview can report', () => {
    const reading = appRam({ jsHeapMb: 40, wasmMb: 12 });
    expect(reading.ramMb).toBe(52);
    expect(reading.source).toBe('js-heap');
    expect(reading.label).toMatch(/performance\.memory/);
    expect(reading.label).toMatch(/wasm/);
  });

  it('reports the wasm heap alone when performance.memory is withheld', () => {
    const reading = appRam({ wasmMb: 9.25 });
    expect(reading.ramMb).toBe(9.3);
    expect(reading.source).toBe('wasm');
    expect(reading.label).toMatch(/Rust/);
  });

  it('returns a dash-worthy null rather than inventing a figure', () => {
    const reading = appRam({});
    expect(reading.ramMb).toBeNull();
    expect(reading.source).toBe('none');
    // Installed RAM is never substituted for usage.
    expect(JSON.stringify(reading)).not.toMatch(/deviceMemory/);
  });

  it('browserRam combines the window heap with the Rust and native figures', () => {
    const scope = { performance: { memory: { usedJSHeapSize: 30 * 1024 * 1024 } } };
    expect(browserRam(scope, 10).ramMb).toBe(40);
    expect(browserRam(scope, 10, 210).source).toBe('native');
    expect(browserRam({}, null, null).source).toBe('none');
  });

  it('formats megabytes for the HUD', () => {
    expect(formatRam(182.4)).toBe('182 MB');
    expect(formatRam(1234.6)).toBe('1,235 MB');
    expect(formatRam(null)).toBe('— MB');
    expect(formatRam(0)).toBe('— MB');
  });
});

describe('viewport HUD line', () => {
  const stats = { fps: 60, frameMs: 4.25, triangles: 1234 };

  it('is ordered FPS · Frame ms · Triangles · RAM MB', () => {
    expect(hudText(stats, 182.4)).toBe('60 fps · 4.3 ms · 1,234 tris · 182 MB RAM');
    expect(hudCells(stats, 182.4)).toEqual({
      fps: '60 fps',
      frame: '4.3 ms',
      triangles: '1,234 tris',
      ram: '182 MB RAM',
    });
  });

  it('shows placeholders before the first frame and when RAM is unknown', () => {
    expect(hudCells(null, null)).toEqual({
      fps: 'FPS —',
      frame: 'Frame —',
      triangles: 'Tris —',
      ram: '— MB RAM',
    });
    const order = hudText(null, null);
    expect(order.indexOf('FPS')).toBeLessThan(order.indexOf('Frame'));
    expect(order.indexOf('Frame')).toBeLessThan(order.indexOf('Tris'));
    expect(order.indexOf('Tris')).toBeLessThan(order.indexOf('RAM'));
  });
});
