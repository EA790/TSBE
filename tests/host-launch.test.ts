import { describe, expect, it, vi } from 'vitest';
import { detectEnvironment, hostOf, launchNativeHost } from '../engine-shell/ui-kit/studio/host-launch';

describe('host hand-off', () => {
  it('maps stored values onto the two hosts', () => {
    expect(hostOf('native')).toBe('native');
    expect(hostOf('webview')).toBe('webview');
    expect(hostOf(undefined)).toBe('webview');
    expect(hostOf('Slint')).toBe('webview');
  });

  it('detects a plain browser', () => {
    const environment = detectEnvironment({});
    expect(environment.tauri).toBe(false);
    expect(environment.invoke).toBeUndefined();
  });

  it('detects both Tauri bridges', () => {
    const invoke = vi.fn();
    expect(detectEnvironment({ __TAURI_INTERNALS__: { invoke } }).tauri).toBe(true);
    expect(detectEnvironment({ __TAURI__: { core: { invoke } } }).tauri).toBe(true);
    expect(detectEnvironment({ __TAURI__: { core: {} } }).tauri).toBe(false);
  });

  it('persists and explains when a tab cannot launch a process', async () => {
    const persist = vi.fn(async () => true);
    const result = await launchNativeHost(detectEnvironment({}), persist);
    expect(persist).toHaveBeenCalledOnce();
    expect(result.kind).toBe('saved');
    expect(result.message).toMatch(/desktop build/);
  });

  it('does not claim success when the save failed', async () => {
    const result = await launchNativeHost(detectEnvironment({}), async () => false);
    expect(result.kind).toBe('blocked');
    expect(result.message).toMatch(/could not be saved/);
  });

  it('invokes the desktop command when available', async () => {
    const invoke = vi.fn(async () => 'native window starting');
    const result = await launchNativeHost({ tauri: true, invoke }, async () => true);
    expect(invoke).toHaveBeenCalledWith('open_native_ui');
    expect(result.kind).toBe('launching');
    expect(result.message).toContain('native window starting');
  });

  it('reports a refused switch instead of hanging', async () => {
    const invoke = vi.fn(async () => {
      throw new Error('command not allowed');
    });
    const result = await launchNativeHost({ tauri: true, invoke }, async () => true);
    expect(result.kind).toBe('blocked');
    expect(result.message).toContain('command not allowed');
  });

  it('times out a bridge that never answers', async () => {
    const invoke = vi.fn(() => new Promise(() => {}));
    const result = await launchNativeHost({ tauri: true, invoke }, async () => true, 20);
    expect(result.kind).toBe('blocked');
    expect(result.message).toContain('no reply');
  });
});
