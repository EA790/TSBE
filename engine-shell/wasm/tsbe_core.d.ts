/* tslint:disable */
/* eslint-disable */

/**
 * Core version, so a stale artefact is visible from the browser console.
 */
export function core_version(): string;

/**
 * The AI's choice for two named considerations, as JSON.
 */
export function decide_json(attack_pressure: number, threat: number): string;

/**
 * Drops a sphere from `height` and returns the settled state as JSON.
 */
export function drop_sphere_json(height: number, radius: number): string;

export function feature_keys_json(): string;

/**
 * Path between two cells of a map given as rows of `.` and `#`.
 */
export function find_path_json(rows: string, start_x: number, start_y: number, goal_x: number, goal_y: number): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function fs_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function ik_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function material_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function mesh_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function mocap_tools(op: string, args_json: string): string;

/**
 * Builds a Recast navmesh and paths across it.
 *
 * Returns polygon count plus the centroid chain, so the UI can draw the route
 * it will actually steer along rather than a grid approximation.
 */
export function navmesh_path_json(rows: string, from_x: number, from_z: number, to_x: number, to_z: number): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function pixel_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function rig_tools(op: string, args_json: string): string;

/**
 * Runs every subsystem's checks and returns
 * `[{"key":"physics","name":"…","checks":12,"ok":true,"failures":[]}, …]`.
 */
export function run_all_json(): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function sculpt_tools(op: string, args_json: string): string;

/**
 * The 100 platform audio backends, grouped by platform with the routing order.
 *
 * This is the audio panel's whole source of truth: name, kind, status, latency
 * class, channels, resampling, hotplug and the Rust processor for implemented
 * rows. The panel does not carry a second copy of the list.
 */
export function studio_audio_json(): string;

/**
 * The Device Specs Check for one of the three profiles the shell can infer.
 *
 * The browser cannot measure triangle throughput, so this is honest about the
 * profile it used: the panel shows the profile name beside the numbers instead
 * of presenting a guess as a reading.
 */
export function studio_device_json(profile: string): string;

/**
 * The Device Specs Check from numbers the browser measured itself.
 *
 * The caller supplies the WebGL renderer string, the triangles sustained in a
 * 60 fps frame, the frame time, the fill rate and `deviceMemory`. Rust decides
 * the tier, so the browser cannot award itself a quality level. `measured`
 * in the reply is what the panel uses to distinguish a reading from a guess.
 */
export function studio_device_measured_json(renderer: string, vendor: string, triangles_per_frame: number, frame_ms: number, fill_mpps: number, ram_mb: number): string;

/**
 * Validate an `editor_settings.json` document, and derive the text direction
 * here so the shell never re-implements the RTL language list.
 */
export function studio_editor_json(document: string): string;

/**
 * Heap the Rust core holds in this webview: `{"ok":true,"wasm_bytes":N,"wasm_mb":M}`.
 * The shell adds the JS heap (when `performance.memory` exists) to make the
 * viewport's RAM figure; see `engine-shell/ui-kit/studio/memory.ts`.
 */
export function studio_memory_json(): string;

/**
 * The start screen's rows, with the recent list the browser persisted.
 */
export function studio_menus_json(recent_json: string): string;

/**
 * Validate a `project.json` document and return the canonical form. The shell
 * keeps its own copy in localStorage, but Rust decides whether it is legal.
 */
export function studio_project_json(document: string): string;

export function studio_session_add(kind: string): string;

export function studio_session_command(line: string): string;

export function studio_session_export(id: number, format: string): string;

/**
 * Interleaved geometry: `[verts, tris, positions…, normals…, indices…]`.
 * Empty when the node has no mesh.
 */
export function studio_session_geometry(id: number): Float32Array;

export function studio_session_import(name: string, text: string): string;

export function studio_session_inspector(id: number): string;

export function studio_session_log(level: string, text: string): string;

export function studio_session_material(id: number, hex: string, metallic: number, roughness: number): string;

export function studio_session_mesh(id: number): string;

/**
 * Start a project. Returns the scene the editor should draw.
 */
export function studio_session_new(name: string): string;

export function studio_session_open(text: string): string;

export function studio_session_profile(samples: string): string;

export function studio_session_remove(id: number): string;

export function studio_session_rename(name: string): string;

export function studio_session_save(): string;

export function studio_session_saved(): string;

export function studio_session_sculpt(x: number, y: number, z: number, radius: number, strength: number, invert: boolean, brush: string): string;

export function studio_session_select(id: number): string;

/**
 * The scene, selection, console log and asset list.
 */
export function studio_session_state(): string;

export function studio_session_transform(id: number, values: string): string;

export function studio_session_undo(): string;

export function studio_session_visible(id: number, visible: boolean): string;

/**
 * Write the modelling mesh back onto the selected scene node.
 */
export function studio_wb_apply(): string;

/**
 * Route one Studio workbench operation (`ns`, `op`, JSON args) to Rust.
 * Script lines and the build suite run against the live editing session.
 */
export function studio_wb_exec(ns: string, op: string, args_json: string): string;

/**
 * Modelling geometry: `[verts, tris, positions…, normals…, mask…, indices…]`.
 */
export function studio_wb_model_geometry(): Float32Array;

/**
 * Pixel-art sprite as raw RGBA (32 x 32).
 */
export function studio_wb_pixel_pixels(): Uint8Array;

/**
 * GGX-shaded material preview sphere as raw RGBA.
 */
export function studio_wb_preview_pixels(): Uint8Array;

/**
 * Copy the selected scene mesh into the modelling document.
 */
export function studio_wb_pull(): string;

/**
 * Painted texture as raw RGBA.
 */
export function studio_wb_texture_pixels(): Uint8Array;

/**
 * Named wasm export for one workbench tool group.
 */
export function terminal_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function texture_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function tiles_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function timeline_tools(op: string, args_json: string): string;

/**
 * Number of assertions the core runs, so the UI gate can compare totals.
 */
export function total_checks(): number;

/**
 * Applies one interface command and returns the new surface, or `{"error":…}`.
 */
export function ui_command_json(command: string, arg: string): string;

/**
 * The realm surface: turn, treasury, provinces and recent log.
 */
export function ui_surface_json(): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function uv_tools(op: string, args_json: string): string;

/**
 * Named wasm export for one workbench tool group.
 */
export function vscript_tools(op: string, args_json: string): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly core_version: (a: number) => void;
    readonly decide_json: (a: number, b: number, c: number) => void;
    readonly drop_sphere_json: (a: number, b: number, c: number) => void;
    readonly feature_keys_json: (a: number) => void;
    readonly find_path_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly fs_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly ik_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly material_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly mesh_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly mocap_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly navmesh_path_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly pixel_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly rig_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly run_all_json: (a: number) => void;
    readonly sculpt_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly studio_audio_json: (a: number) => void;
    readonly studio_device_json: (a: number, b: number, c: number) => void;
    readonly studio_device_measured_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => void;
    readonly studio_editor_json: (a: number, b: number, c: number) => void;
    readonly studio_memory_json: (a: number) => void;
    readonly studio_menus_json: (a: number, b: number, c: number) => void;
    readonly studio_project_json: (a: number, b: number, c: number) => void;
    readonly studio_session_add: (a: number, b: number, c: number) => void;
    readonly studio_session_command: (a: number, b: number, c: number) => void;
    readonly studio_session_export: (a: number, b: number, c: number, d: number) => void;
    readonly studio_session_geometry: (a: number, b: number) => void;
    readonly studio_session_import: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly studio_session_inspector: (a: number, b: number) => void;
    readonly studio_session_log: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly studio_session_material: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly studio_session_mesh: (a: number, b: number) => void;
    readonly studio_session_new: (a: number, b: number, c: number) => void;
    readonly studio_session_open: (a: number, b: number, c: number) => void;
    readonly studio_session_profile: (a: number, b: number, c: number) => void;
    readonly studio_session_remove: (a: number, b: number) => void;
    readonly studio_session_rename: (a: number, b: number, c: number) => void;
    readonly studio_session_save: (a: number) => void;
    readonly studio_session_saved: (a: number) => void;
    readonly studio_session_sculpt: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => void;
    readonly studio_session_select: (a: number, b: number) => void;
    readonly studio_session_state: (a: number) => void;
    readonly studio_session_transform: (a: number, b: number, c: number, d: number) => void;
    readonly studio_session_undo: (a: number) => void;
    readonly studio_session_visible: (a: number, b: number, c: number) => void;
    readonly studio_wb_apply: (a: number) => void;
    readonly studio_wb_exec: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly studio_wb_model_geometry: (a: number) => void;
    readonly studio_wb_pixel_pixels: (a: number) => void;
    readonly studio_wb_preview_pixels: (a: number) => void;
    readonly studio_wb_pull: (a: number) => void;
    readonly studio_wb_texture_pixels: (a: number) => void;
    readonly terminal_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly texture_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly tiles_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly timeline_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly total_checks: () => number;
    readonly ui_command_json: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly ui_surface_json: (a: number) => void;
    readonly uv_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly vscript_tools: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export: (a: number, b: number, c: number) => void;
    readonly __wbindgen_export2: (a: number, b: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
