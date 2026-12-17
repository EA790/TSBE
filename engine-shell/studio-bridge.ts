/**
 * The Studio editor transport.
 *
 * Every call here lands in `studio_session.rs`, which owns the scene, the
 * materials, the sculpt mesh, the console log and the profiler capture. React
 * draws the answers and holds no scene of its own, so the hierarchy, the
 * inspector and the viewport cannot disagree about what is in the project.
 *
 * The wasm module is loaded by `core-bridge.initCore`. If it is unavailable the
 * editor refuses to open rather than starting with an empty fake scene.
 */
import { initCore } from './core-bridge';

type SessionModule = {
  studio_session_new: (name: string) => string;
  studio_session_state: () => string;
  studio_session_select: (id: number) => string;
  studio_session_inspector: (id: number) => string;
  studio_session_add: (kind: string) => string;
  studio_session_remove: (id: number) => string;
  studio_session_visible: (id: number, visible: boolean) => string;
  studio_session_transform: (id: number, values: string) => string;
  studio_session_material: (id: number, hex: string, metallic: number, roughness: number) => string;
  studio_session_mesh: (id: number) => string;
  studio_session_sculpt: (
    x: number,
    y: number,
    z: number,
    radius: number,
    strength: number,
    invert: boolean,
    brush: string,
  ) => string;
  studio_session_undo: () => string;
  studio_session_import: (name: string, text: string) => string;
  studio_session_export: (id: number, format: string) => string;
  studio_session_command: (line: string) => string;
  studio_session_profile: (samples: string) => string;
  studio_session_log: (level: string, text: string) => string;
  studio_session_rename: (name: string) => string;
  studio_session_save: () => string;
  studio_session_saved: () => string;
  studio_session_geometry: (id: number) => Float32Array;
  studio_session_open: (text: string) => string;
  studio_memory_json: () => string;
};

let core: SessionModule | null = null;
let loading: Promise<boolean> | null = null;

export async function loadStudio(): Promise<boolean> {
  if (core) return true;
  if (loading) return loading;
  loading = (async () => {
    const mode = await initCore();
    if (mode !== 'wasm') return false;
    const module = (await import('./wasm/tsbe_core.js')) as unknown as SessionModule;
    if (typeof module.studio_session_new !== 'function') return false;
    core = module;
    return true;
  })();
  return loading;
}

export const studioReady = (): boolean => core !== null;

function call<T extends string | Float32Array>(run: (module: SessionModule) => T): T {
  if (!core) throw new Error('the Rust core is not loaded');
  return run(core);
}

/* ------------------------------------------------------------------- types */

export type NodeKind = 'mesh' | 'light' | 'camera' | 'helper' | 'node';

export type SceneNode = {
  id: number;
  name: string;
  kind: NodeKind;
  parent: number;
  visible: boolean;
  albedo: string;
  metallic: number;
  roughness: number;
  t: [number, number, number];
  r: [number, number, number, number];
  s: [number, number, number];
  mesh: boolean;
};

export type LogLine = { level: 'info' | 'warn' | 'error'; text: string };

export type AssetRow = { name: string; kind: string; verts: number; faces: number };

export type SceneState = {
  name: string;
  dirty: boolean;
  selection: number | null;
  nodes: SceneNode[];
  logs: LogLine[];
  assets: AssetRow[];
  sculptNode: number;
};

export type InspectorState = {
  id: number;
  name: string;
  kind: NodeKind;
  translation: [number, number, number];
  rotation: [number, number, number];
  scale: [number, number, number];
  material: { albedo: string; metallic: number; roughness: number };
  mesh: { verts: number; faces: number; closed: boolean } | null;
  error?: string;
};

export type MeshState = {
  id: number;
  positions: number[];
  normals: number[];
  indices: number[];
  verts: number;
  tris: number;
};

export type ProfileState = {
  samples: number;
  fps: number;
  p50: number;
  p95: number;
  worst: number;
  misses: number;
  budget: number;
  overlay: string;
};

type Reply = { ok: boolean; error?: string; state?: SceneState; inspector?: InspectorState };

const parse = <T>(text: string): T => JSON.parse(text) as T;

/* ------------------------------------------------------------------- calls */

export async function sessionNew(name: string): Promise<SceneState> {
  const reply = parse<Reply>(call((m) => m.studio_session_new(name)));
  if (!reply.state) throw new Error(reply.error ?? 'the project did not start');
  return reply.state;
}

/** Interleaved `[verts, tris, positions…, normals…, indices…]`, empty if none. */
export function sessionGeometry(id: number): Float32Array {
  return call((m) => m.studio_session_geometry(id));
}

/** Clears the unsaved marker after the file has been downloaded. */
export function sessionSaved(): SceneState {
  const reply = parse<Reply>(call((m) => m.studio_session_saved()));
  return reply.state ?? sessionState();
}

export function sessionState(): SceneState {
  return parse<SceneState>(call((m) => m.studio_session_state()));
}

export function sessionSelect(id: number): Reply {
  return parse<Reply>(call((m) => m.studio_session_select(id)));
}

export function sessionInspector(id: number): InspectorState {
  return parse<InspectorState>(call((m) => m.studio_session_inspector(id)));
}

export function sessionAdd(kind: NodeKind): Reply {
  return parse<Reply>(call((m) => m.studio_session_add(kind)));
}

export function sessionRemove(id: number): Reply {
  return parse<Reply>(call((m) => m.studio_session_remove(id)));
}

export function sessionVisible(id: number, visible: boolean): Reply {
  return parse<Reply>(call((m) => m.studio_session_visible(id, visible)));
}

export function sessionTransform(id: number, values: number[]): Reply {
  return parse<Reply>(call((m) => m.studio_session_transform(id, values.join(' '))));
}

export function sessionMaterial(
  id: number,
  hex: string,
  metallic: number,
  roughness: number,
): Reply {
  return parse<Reply>(call((m) => m.studio_session_material(id, hex, metallic, roughness)));
}

export function sessionMesh(id: number): { ok: boolean; mesh?: MeshState; error?: string } {
  return parse(call((m) => m.studio_session_mesh(id)));
}

export function sessionSculpt(options: {
  x: number;
  y: number;
  z: number;
  radius: number;
  strength: number;
  invert: boolean;
  brush: string;
}): { ok: boolean; moved?: number; mesh?: MeshState; state?: SceneState; error?: string } {
  return parse(
    call((m) =>
      m.studio_session_sculpt(
        options.x,
        options.y,
        options.z,
        options.radius,
        options.strength,
        options.invert,
        options.brush,
      ),
    ),
  );
}

export function sessionUndo(): { ok: boolean; mesh?: MeshState; state?: SceneState; error?: string } {
  return parse(call((m) => m.studio_session_undo()));
}

export function sessionImport(
  name: string,
  text: string,
): { ok: boolean; id?: number; state?: SceneState; inspector?: InspectorState; error?: string } {
  return parse(call((m) => m.studio_session_import(name, text)));
}

export function sessionExport(
  id: number,
  format: 'obj' | 'gltf',
): { ok: boolean; filename?: string; document?: string; error?: string } {
  return parse(call((m) => m.studio_session_export(id, format)));
}

export function sessionCommand(
  line: string,
): { ok: boolean; output?: string; state?: SceneState; error?: string } {
  return parse(call((m) => m.studio_session_command(line)));
}

export function sessionProfile(samples: number[]): { ok: boolean; profile?: ProfileState } {
  return parse(call((m) => m.studio_session_profile(samples.join(' '))));
}

/**
 * Memory the Rust core holds in this webview: the wasm linear memory size.
 * `null` while the core is not loaded. The viewport adds this to the JS heap
 * (when `performance.memory` exists) — see `memory.ts`.
 */
export function studioMemoryMb(): number | null {
  if (!core) return null;
  try {
    const reply = parse<{ ok?: boolean; wasm_mb?: number }>(core.studio_memory_json());
    return reply.ok && typeof reply.wasm_mb === 'number' ? reply.wasm_mb : null;
  } catch {
    return null;
  }
}

export function sessionLog(level: string, text: string): SceneState {
  return parse<SceneState>(call((m) => m.studio_session_log(level, text)));
}

export function sessionRename(name: string): Reply {
  return parse<Reply>(call((m) => m.studio_session_rename(name)));
}

export function sessionSave(): { ok: boolean; filename?: string; document?: string; error?: string } {
  return parse(call((m) => m.studio_session_save()));
}

export function sessionOpen(
  text: string,
): { ok: boolean; state?: SceneState; inspector?: InspectorState; error?: string } {
  return parse(call((m) => m.studio_session_open(text)));
}
