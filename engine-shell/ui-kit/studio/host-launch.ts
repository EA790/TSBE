/**
 * Host hand-off: the browser tab can only draw the React shell, while the
 * desktop build can start the Rust window. This module decides which is
 * possible and never pretends a tab launched a process it cannot.
 *
 * Keeping the decision here (rather than inline in a component) means the
 * "Native" path is covered by tests instead of being a button nobody verifies.
 */

export type UiHost = 'webview' | 'native';

export type LaunchEnvironment = {
  /** True when the page runs inside the Tauri webview. */
  tauri: boolean;
  /** The Tauri invoke bridge, when present. */
  invoke?: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
};

export type LaunchResult =
  | { kind: 'launching'; message: string }
  | { kind: 'saved'; message: string }
  | { kind: 'blocked'; message: string };

/** Detects the host from the globals Tauri injects. Safe on a plain page. */
export function detectEnvironment(scope: unknown): LaunchEnvironment {
  const globals = (scope ?? {}) as {
    __TAURI__?: { core?: { invoke?: LaunchEnvironment['invoke'] } };
    __TAURI_INTERNALS__?: { invoke?: LaunchEnvironment['invoke'] };
  };
  const invoke = globals.__TAURI_INTERNALS__?.invoke ?? globals.__TAURI__?.core?.invoke;
  return { tauri: typeof invoke === 'function', invoke };
}

/** The host a stored setting asks for. Unknown values fall back to the shell. */
export function hostOf(value: string | undefined | null): UiHost {
  return value === 'native' ? 'native' : 'webview';
}

/**
 * Starts the native window when the platform allows it.
 *
 * `persist` runs first in both paths, so the desktop app picks the choice up on
 * its next start even when this tab cannot launch anything.
 */
export async function launchNativeHost(
  environment: LaunchEnvironment,
  persist: () => Promise<boolean>,
  invokeTimeoutMs = 4000,
): Promise<LaunchResult> {
  const saved = await persist();
  if (!saved) {
    return { kind: 'blocked', message: 'Settings could not be saved, so the host was not changed.' };
  }
  if (!environment.tauri || !environment.invoke) {
    return {
      kind: 'saved',
      message:
        'Saved. The native window is part of the desktop build — start the desktop app and it will open with Native.',
    };
  }

  try {
    const reply = await Promise.race([
      environment.invoke('open_native_ui'),
      new Promise((_, reject) =>
        setTimeout(() => reject(new Error(`no reply in ${invokeTimeoutMs} ms`)), invokeTimeoutMs),
      ),
    ]);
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
