/**
 * Host hand-off: the browser tab can only draw the React shell, while the
 * desktop build can start the Rust window and the Android build can put the
 * Rust screen over the webview through a Capacitor plugin. This module decides
 * which is possible and never pretends a tab launched a process it cannot.
 *
 * Keeping the decision here (rather than inline in a component) means the
 * "Native" path is covered by tests instead of being a button nobody verifies.
 *
 * Where `ui_host = "native"` actually starts the Rust UI:
 *
 *  - Desktop (Windows/Linux): Tauri. `save_host_settings` writes
 *    editor_settings.json where the launcher reads it, then `open_native_ui`
 *    starts this executable again with `--native-ui` and exits the webview.
 *  - Android: Capacitor. `TsbeNativeHost.start()` loads `libtsbe_native_ui.so`
 *    and draws egui frames in a view over the webview
 *    (android/.../TsbeNativeHostPlugin.java).
 *  - Plain browser: the choice is saved; the desktop/Android build picks it up
 *    the next time it starts.
 */

export type UiHost = 'webview' | 'native';

/** The parts of the Android `TsbeNativeHost` Capacitor plugin this module calls. */
export type NativePlugin = {
  start?: (options?: { width?: number; height?: number }) => Promise<unknown>;
  stop?: () => Promise<unknown>;
  available?: () => Promise<unknown>;
  memoryMb?: () => Promise<unknown>;
};

export type LaunchEnvironment = {
  /** True when the page runs inside the Tauri webview (desktop). */
  tauri: boolean;
  /** The Tauri invoke bridge, when present. */
  invoke?: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
  /** True inside the Capacitor Android app. */
  android?: boolean;
  /** The `TsbeNativeHost` plugin, when this Android build packages it. */
  nativePlugin?: NativePlugin;
};

export type LaunchResult =
  | { kind: 'launching'; message: string }
  | { kind: 'saved'; message: string }
  | { kind: 'blocked'; message: string };

type Globals = {
  __TAURI__?: { core?: { invoke?: LaunchEnvironment['invoke'] } };
  __TAURI_INTERNALS__?: { invoke?: LaunchEnvironment['invoke'] };
  Capacitor?: {
    isNativePlatform?: () => boolean;
    getPlatform?: () => string;
    Plugins?: Record<string, unknown>;
  };
};

/** Wraps the plugin proxy so its methods keep their receiver. */
function pickPlugin(raw: unknown): NativePlugin | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const source = raw as Record<string, unknown>;
  const wrapped: NativePlugin = {};
  if (typeof source.start === 'function') {
    wrapped.start = (options) => (source.start as (o?: unknown) => Promise<unknown>).call(source, options);
  }
  if (typeof source.stop === 'function') {
    wrapped.stop = () => (source.stop as () => Promise<unknown>).call(source);
  }
  if (typeof source.available === 'function') {
    wrapped.available = () => (source.available as () => Promise<unknown>).call(source);
  }
  if (typeof source.memoryMb === 'function') {
    wrapped.memoryMb = () => (source.memoryMb as () => Promise<unknown>).call(source);
  }
  return Object.keys(wrapped).length > 0 ? wrapped : undefined;
}

/**
 * Detects the host from the globals Tauri and Capacitor inject. Safe on a
 * plain page: everything is optional and a missing global is just "no".
 */
export function detectEnvironment(scope: unknown): LaunchEnvironment {
  const globals = (scope ?? {}) as Globals;
  const invoke = globals.__TAURI_INTERNALS__?.invoke ?? globals.__TAURI__?.core?.invoke;
  const tauri = typeof invoke === 'function';
  const capacitor = globals.Capacitor;
  const platform = typeof capacitor?.getPlatform === 'function' ? capacitor.getPlatform() : undefined;
  const android = !tauri && platform === 'android' && capacitor?.isNativePlatform?.() === true;
  const nativePlugin = android ? pickPlugin(capacitor?.Plugins?.TsbeNativeHost) : undefined;
  return { tauri, invoke, android, nativePlugin };
}

/** The host a stored setting asks for. Unknown values fall back to the shell. */
export function hostOf(value: string | undefined | null): UiHost {
  return value === 'native' ? 'native' : 'webview';
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return Promise.race([
    promise,
    new Promise<T>((_, reject) => setTimeout(() => reject(new Error(`no reply in ${ms} ms`)), ms)),
  ]);
}

/**
 * Starts the Rust UI when the platform allows it.
 *
 * `persist` runs first in both paths, so the choice is stored even when this
 * tab cannot launch anything. It may return the validated settings document as
 * a string: on desktop that text is written to `editor_settings.json` through
 * the Tauri bridge, so the launcher and the panel cannot disagree.
 */
export async function launchNativeHost(
  environment: LaunchEnvironment,
  persist: () => Promise<boolean | string>,
  invokeTimeoutMs = 4000,
): Promise<LaunchResult> {
  const saved = await persist();
  if (!saved) {
    return { kind: 'blocked', message: 'Settings could not be saved, so the host was not changed.' };
  }
  const documentText = typeof saved === 'string' ? saved : undefined;

  if (environment.tauri && environment.invoke) {
    const invoke = environment.invoke;
    try {
      const reply = await withTimeout(
        (async () => {
          if (documentText) {
            try {
              await invoke('save_host_settings', { text: documentText });
            } catch {
              // The relaunch passes `--native-ui`, which picks the native host
              // regardless of the file; a failed write is reported on next start.
            }
          }
          return invoke('open_native_ui');
        })(),
        invokeTimeoutMs,
      );
      const detail = typeof reply === 'string' && reply.length > 0 ? ` ${reply}` : '';
      return { kind: 'launching', message: `Starting the native window.${detail}` };
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      return {
        kind: 'blocked',
        message: `The desktop bridge refused the switch (${reason}). The setting is saved; restart the app to use it.`,
      };
    }
  }

  if (environment.android) {
    const plugin = environment.nativePlugin;
    if (!plugin?.start) {
      return {
        kind: 'saved',
        message:
          'Saved. This Android build does not include the native screen (libtsbe_native_ui.so), so the webview stays in use.',
      };
    }
    try {
      const reply = await withTimeout(plugin.start({}), invokeTimeoutMs);
      const outcome = (reply ?? {}) as { started?: boolean; reason?: string };
      if (outcome.started === false) {
        return {
          kind: 'blocked',
          message: `Saved, but the native screen did not open (${outcome.reason ?? 'no reason given'}). The webview stays in use.`,
        };
      }
      return { kind: 'launching', message: 'Starting the native Android screen.' };
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      return {
        kind: 'blocked',
        message: `The Android bridge refused the switch (${reason}). The setting is saved; restart the app to use it.`,
      };
    }
  }

  return {
    kind: 'saved',
    message:
      'Saved. The native window is part of the desktop build — start the desktop app and it will open with Native.',
  };
}

/**
 * Reads the native process-memory reply. Tauri's `process_memory_mb` returns a
 * JSON string, the Android plugin returns `{ ramMb }`; both end up as MiB or
 * null when the platform refused the reading. Pure, so it is tested.
 */
export function parseNativeMemory(reply: unknown): number | null {
  let value: unknown = reply;
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (value && typeof value === 'object' && typeof (value as { ramMb?: unknown }).ramMb === 'number') {
    const ramMb = (value as { ramMb: number }).ramMb;
    return Number.isFinite(ramMb) && ramMb > 0 ? ramMb : null;
  }
  if (value && typeof value === 'object' && typeof (value as { ram_mb?: unknown }).ram_mb === 'number') {
    const record = value as { ram_mb: number; ok?: boolean };
    if (record.ok === false) return null;
    return Number.isFinite(record.ram_mb) && record.ram_mb > 0 ? record.ram_mb : null;
  }
  return null;
}

/**
 * A function that reads the app's native process RSS in MiB, or null on hosts
 * without a bridge (a plain browser tab). The viewport HUD polls this every
 * couple of seconds; it is never called per frame.
 */
export function nativeRamReader(environment: LaunchEnvironment): (() => Promise<number | null>) | null {
  if (environment.tauri && environment.invoke) {
    const invoke = environment.invoke;
    return async () => {
      try {
        return parseNativeMemory(await withTimeout(invoke('process_memory_mb'), 2000));
      } catch {
        return null;
      }
    };
  }
  if (environment.android && environment.nativePlugin?.memoryMb) {
    const read = environment.nativePlugin.memoryMb;
    return async () => {
      try {
        return parseNativeMemory(await withTimeout(read(), 2000));
      } catch {
        return null;
      }
    };
  }
  return null;
}
