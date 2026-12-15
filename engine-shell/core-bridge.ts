/**
 * Bridge to the Rust core.
 *
 * Two transports, picked at runtime:
 *
 * * **Desktop (Tauri):** `window.__TAURI__` is injected by the shell. Work goes
 *   to the Rust worker thread over IPC, so the UI never blocks on physics or a
 *   navmesh build.
 * * **Browser / wasm:** the `tsbe-core` module compiled by `scripts/build-wasm.sh`
 *   runs on the main thread. Same functions, same JSON.
 *
 * Everything crosses as JSON strings, so neither path needs generated types.
 * If no backend is available the shell runs in a labelled demo mode rather than
 * pretending to compute anything.
 */

export type FeatureReport = {
  /** Catalog id; 0 for engine subsystems with no TypeScript counterpart. */
  id: number;
  key: string;
  name: string;
  group: string;
  /** Public surface of the feature, so the console can show what it calls. */
  api: string[];
  checks: number;
  ok: boolean;
  failures: string[];
};

export type CoreMode = 'tauri' | 'wasm' | 'demo';

/** One province as the Rust surface reports it. */
export type UiProvince = {
  id: string;
  name: string;
  unrest: number;
  income: number;
};

/** The realm surface. React displays these fields; it does not derive them. */
export type UiSurface = {
  turn: number;
  gold: number;
  menu: boolean;
  selected: string | null;
  provinces: UiProvince[];
  log: string[];
};

export type UiResult = UiSurface | { error: string };

export const isUiError = (result: UiResult): result is { error: string } => 'error' in result;

type WasmModule = {
  default: (input?: { module_or_path?: BufferSource | string }) => Promise<unknown>;
  run_all_json: () => string;
  feature_keys_json: () => string;
  find_path_json: (rows: string, sx: number, sy: number, gx: number, gy: number) => string;
  navmesh_path_json: (rows: string, fx: number, fz: number, tx: number, tz: number) => string;
  decide_json: (attack: number, threat: number) => string;
  total_checks: () => number;
  core_version: () => string;
  ui_surface_json: () => string;
  ui_command_json: (command: string, arg: string) => string;
  studio_menus_json: (recentJson: string) => string;
  studio_project_json: (document: string) => string;
  studio_editor_json: (document: string) => string;
  studio_device_json: (profile: string) => string;
  studio_device_measured_json: (
    renderer: string,
    vendor: string,
    triangles: number,
    frameMs: number,
    fillMpps: number,
    ramMb: number,
  ) => string;
  studio_audio_json: () => string;
};

/** One row of the Studio start screen, as Rust built it. */
export type StudioMenuRow = {
  id: string;
  title: string;
  shortcut: string;
  enabled: boolean;
  note: string;
};

export type StudioMenus = {
  main: StudioMenuRow[];
  recent: { name: string; path: string }[];
};

/** The canonical document plus the error when validation failed. */
export type StudioDocument = {
  ok: boolean;
  file?: string;
  document?: string;
  error?: string;
  direction?: 'ltr' | 'rtl';
  rtl?: boolean;
};

/** The Device Specs Check. `profile` is the assumption the shell fed in. */
export type StudioDevice = {
  profile: string;
  device: string;
  vendor?: string;
  measured?: boolean;
  frame_ms?: number;
  fill_mpps?: number;
  ram_mb: number;
  triangles: number;
  models: number;
  quality: 'low' | 'medium' | 'high';
  quality_title: string;
  meets_floor: boolean;
  summary: string;
  gi_allowed: boolean;
  virtual_geometry_allowed: boolean;
  volumetric_fog_allowed: boolean;
  reasons: string[];
};

/** One platform audio API, as the Rust registry describes it. */
export type StudioAudioRow = {
  id: string;
  name: string;
  kind: string;
  status: 'I' | 'S' | 'D';
  latency: string;
  channels: number;
  resamples: boolean;
  hotplug: boolean;
  dsp: string;
};

export type StudioAudioPlatform = {
  id: string;
  label: string;
  count: number;
  implemented: number;
  preference: string[];
  rows: StudioAudioRow[];
};

export type StudioAudio = { total: number; platforms: StudioAudioPlatform[] };

declare global {
  interface Window {
    __TAURI__?: {
      core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> };
    };
  }
}

let wasm: WasmModule | null = null;
let mode: CoreMode = 'demo';
let nativeVersion = 'unknown';

/**
 * Runs one job on the native worker.
 *
 * The desktop commands return a job id immediately — the core runs on its own
 * thread — so the answer is collected by polling `take_result`. A timeout turns
 * a wedged worker into a visible error instead of a spinner that never stops.
 */
async function nativeJob<T>(command: string, args: Record<string, unknown>): Promise<T> {
  const core = window.__TAURI__?.core;
  if (!core) throw new Error('the desktop bridge is unavailable');
  const id = await core.invoke<number>(command, args);
  const deadline = Date.now() + 20_000;
  for (;;) {
    const raw = await core.invoke<string | null>('take_result', { id });
    if (raw !== null) return JSON.parse(raw) as T;
    if (Date.now() > deadline) throw new Error(`the core did not finish ${command} in time`);
    await new Promise((resolve) => setTimeout(resolve, 16));
  }
}

/** Loads whichever backend exists. Safe to call repeatedly. */
export async function initCore(): Promise<CoreMode> {
  if (wasm || (mode === 'tauri' && window.__TAURI__)) return mode;

  if (window.__TAURI__) {
    mode = 'tauri';
    try {
      const info = await window.__TAURI__.core.invoke<{ version: string }>('core_info');
      nativeVersion = info.version;
    } catch {
      nativeVersion = 'unknown';
    }
    return mode;
  }

  try {
    // Kept in a variable so Vite does not try to resolve a missing artefact at
    // build time: the wasm package is generated, not committed.
    // Generated by `scripts/build-wasm.sh`; treated as source so Vite emits
    // both the glue and the .wasm asset with the right URLs.
    const module = (await import('./wasm/tsbe_core.js')) as WasmModule;
    await module.default();
    wasm = module;
    mode = 'wasm';
  } catch {
    mode = 'demo';
  }
  return mode;
}

/** Reads the realm surface from the core. */
export async function uiSurface(): Promise<UiSurface> {
  if (mode === 'tauri') return nativeJob<UiSurface>('submit_ui_surface', {});
  if (mode === 'wasm' && wasm) return JSON.parse(wasm.ui_surface_json()) as UiSurface;
  throw new Error('the Rust core is not loaded');
}

/**
 * Sends one interface command. The returned surface is authoritative — the
 * view replaces its state with it rather than patching a local copy.
 */
export async function uiCommand(command: string, arg = ''): Promise<UiResult> {
  if (mode === 'tauri') return nativeJob<UiResult>('submit_ui_command', { command, arg });
  if (mode === 'wasm' && wasm) return JSON.parse(wasm.ui_command_json(command, arg)) as UiResult;
  throw new Error('the Rust core is not loaded');
}

export function currentMode(): CoreMode {
  return mode;
}

export function coreVersion(): string {
  if (mode === 'wasm' && wasm) return wasm.core_version();
  if (mode === 'tauri') return nativeVersion;
  return 'unknown';
}

export async function runAll(): Promise<FeatureReport[]> {
  if (mode === 'tauri') {
    return nativeJob<FeatureReport[]>('submit_run_all', {});
  }
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.run_all_json()) as FeatureReport[];
  }
  return demoReports();
}

export async function navmeshPath(
  rows: string,
  from: [number, number],
  to: [number, number],
): Promise<{ polygons: number; path: [number, number, number][] | null }> {
  if (mode === 'tauri') {
    return nativeJob('submit_navmesh_path', {
      rows,
      fromX: from[0],
      fromZ: from[1],
      toX: to[0],
      toZ: to[1],
    });
  }
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.navmesh_path_json(rows, from[0], from[1], to[0], to[1]));
  }
  return { polygons: 0, path: null };
}

export async function gridPath(
  rows: string,
  from: [number, number],
  to: [number, number],
): Promise<{ path: [number, number][] | null }> {
  if (mode === 'tauri') {
    return nativeJob('submit_grid_path', {
      rows,
      fromX: from[0],
      fromY: from[1],
      toX: to[0],
      toY: to[1],
    });
  }
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.find_path_json(rows, from[0], from[1], to[0], to[1]));
  }
  return { path: null };
}

/** The Studio start screen, with the recent list the shell persisted. */
export async function studioMenus(recentJson: string): Promise<StudioMenus> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.studio_menus_json(recentJson)) as StudioMenus;
  }
  return { main: [], recent: [] };
}

/** Rust validates a project document and returns the canonical form. */
export async function studioProject(document: string): Promise<StudioDocument> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.studio_project_json(document)) as StudioDocument;
  }
  return { ok: false, error: 'the Rust core is not loaded' };
}

/** Rust validates editor preferences and derives the text direction. */
export async function studioEditor(document: string): Promise<StudioDocument> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.studio_editor_json(document)) as StudioDocument;
  }
  return { ok: false, error: 'the Rust core is not loaded' };
}

/**
 * The Device Specs Check for one of the three profiles the browser can infer.
 * Returns null rather than inventing numbers when the core is not available.
 */
export async function studioDevice(profile: string): Promise<StudioDevice | null> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.studio_device_json(profile)) as StudioDevice;
  }
  return null;
}

/**
 * The Device Specs Check from a real WebGL2 probe. Rust grades the numbers; the
 * browser supplies only what it measured. Returns null when the core is absent,
 * so the panel can fall back to the labelled profile estimate.
 */
export async function studioDeviceMeasured(probe: {
  renderer: string;
  vendor: string;
  trianglesPerFrame: number;
  frameMs: number;
  fillMpps: number;
  ramMb: number;
}): Promise<StudioDevice | null> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(
      wasm.studio_device_measured_json(
        probe.renderer,
        probe.vendor,
        probe.trianglesPerFrame,
        probe.frameMs,
        probe.fillMpps,
        probe.ramMb,
      ),
    ) as StudioDevice;
  }
  return null;
}

/** The 100 platform audio backends and the routing order per platform. */
export async function studioAudio(): Promise<StudioAudio | null> {
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.studio_audio_json()) as StudioAudio;
  }
  return null;
}

export async function decide(attack: number, threat: number): Promise<{ choice: string | null; score: number }> {
  if (mode === 'tauri') {
    return nativeJob('submit_decide', { attack, threat });
  }
  if (mode === 'wasm' && wasm) {
    return JSON.parse(wasm.decide_json(attack, threat));
  }
  return { choice: null, score: 0 };
}

/**
 * Shown when no backend loaded. It is labelled as a demo in the UI so a visitor
 * never mistakes placeholder numbers for a passing core.
 */
function demoReports(): FeatureReport[] {
  const placeholder = (key: string, name: string, group: string) => ({
    id: 0,
    key,
    name,
    group,
    api: [],
    checks: 0,
    ok: false,
    failures: ['core not loaded'],
  });
  return [
    placeholder('physics', 'Physics', 'engine'),
    placeholder('navigation', 'Navigation', 'engine'),
    placeholder('render', '3D rendering', 'engine'),
    placeholder('ai', 'AI', 'engine'),
  ];
}
