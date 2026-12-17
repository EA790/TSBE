import { describe, expect, it, vi } from 'vitest';
import {
  detectEnvironment,
  hostOf,
  launchNativeHost,
  nativeRamReader,
  parseNativeMemory,
} from '../engine-shell/ui-kit/studio/host-launch';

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

  it('saves the settings document to the launcher file before relaunching', async () => {
    const calls: [string, Record<string, unknown> | undefined][] = [];
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      if (command === 'save_host_settings') return '{"ok":true,"plan":"native"}';
      return 'native window starting';
    });
    const result = await launchNativeHost({ tauri: true, invoke }, async () => '{"ui_host":"native"}');
    expect(calls.map(([command]) => command)).toEqual(['save_host_settings', 'open_native_ui']);
    expect(calls[0]![1]).toEqual({ text: '{"ui_host":"native"}' });
    expect(result.kind).toBe('launching');
  });

  it('still relaunches with --native-ui when saving the launcher file fails', async () => {
    const invoke = vi.fn(async (command: string) => {
      if (command === 'save_host_settings') throw new Error('read-only config dir');
      return 'native window starting';
    });
    const result = await launchNativeHost({ tauri: true, invoke }, async () => '{"ui_host":"native"}');
    expect(invoke).toHaveBeenCalledWith('open_native_ui');
    expect(result.kind).toBe('launching');
  });

  it('detects the Capacitor Android host and its plugin', () => {
    const start = vi.fn(async () => ({ started: true }));
    const plugin = { start, memoryMb: vi.fn(async () => ({ ramMb: 120 })) };
    const env = detectEnvironment({
      Capacitor: {
        isNativePlatform: () => true,
        getPlatform: () => 'android',
        Plugins: { TsbeNativeHost: plugin },
      },
    });
    expect(env.tauri).toBe(false);
    expect(env.android).toBe(true);
    expect(env.nativePlugin?.memoryMb).toBeTypeOf('function');
    // A desktop browser or iOS is not the Android host.
    const ios = detectEnvironment({
      Capacitor: { isNativePlatform: () => true, getPlatform: () => 'ios', Plugins: { TsbeNativeHost: plugin } },
    });
    expect(ios.android).toBe(false);
    const web = detectEnvironment({
      Capacitor: { isNativePlatform: () => false, getPlatform: () => 'web', Plugins: { TsbeNativeHost: plugin } },
    });
    expect(web.android).toBe(false);
  });

  it('starts the native Android screen through the plugin', async () => {
    const start = vi.fn(async () => ({ started: true, width: 1280, height: 800 }));
    const env = detectEnvironment({
      Capacitor: {
        isNativePlatform: () => true,
        getPlatform: () => 'android',
        Plugins: { TsbeNativeHost: { start } },
      },
    });
    const result = await launchNativeHost(env, async () => '{"ui_host":"native"}');
    expect(start).toHaveBeenCalledOnce();
    expect(result.kind).toBe('launching');
    expect(result.message).toMatch(/Android/);
  });

  it('reports an Android build without the native library instead of claiming success', async () => {
    const env = detectEnvironment({
      Capacitor: { isNativePlatform: () => true, getPlatform: () => 'android', Plugins: {} },
    });
    const result = await launchNativeHost(env, async () => true);
    expect(result.kind).toBe('saved');
    expect(result.message).toMatch(/libtsbe_native_ui\.so/);
  });

  it('surfaces a refusal from the Android plugin with its reason', async () => {
    const start = vi.fn(async () => ({ started: false, reason: 'surface too small' }));
    const env = { tauri: false, android: true, nativePlugin: { start } };
    const result = await launchNativeHost(env, async () => true);
    expect(result.kind).toBe('blocked');
    expect(result.message).toContain('surface too small');
  });

  it('parses both native memory replies and rejects junk', () => {
    expect(parseNativeMemory('{"ok":true,"ram_mb":182.4}')).toBe(182.4);
    expect(parseNativeMemory({ ramMb: 96 })).toBe(96);
    expect(parseNativeMemory('{"ok":false,"ram_mb":0}')).toBeNull();
    expect(parseNativeMemory({ ramMb: 0 })).toBeNull();
    expect(parseNativeMemory('not json')).toBeNull();
    expect(parseNativeMemory(null)).toBeNull();
  });

  it('reads native RAM on desktop and Android, and nothing in a browser tab', async () => {
    expect(nativeRamReader(detectEnvironment({}))).toBeNull();
    const invoke = vi.fn(async () => '{"ok":true,"ram_mb":150.5}');
    const desktop = nativeRamReader({ tauri: true, invoke });
    expect(await desktop?.()).toBe(150.5);
    expect(invoke).toHaveBeenCalledWith('process_memory_mb');
    const memoryMb = vi.fn(async () => ({ ramMb: 88 }));
    const android = nativeRamReader({ tauri: false, android: true, nativePlugin: { memoryMb } });
    expect(await android?.()).toBe(88);
    const broken = nativeRamReader({ tauri: true, invoke: vi.fn(async () => { throw new Error('nope'); }) });
    expect(await broken?.()).toBeNull();
  });
});
