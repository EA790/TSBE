/**
 * The Studio documents, mirrored from `crates/tsbe-studio/src/settings.rs`.
 *
 * Rust is authoritative: every edit is serialised here, sent across the wasm
 * bridge, and the canonical document that comes back replaces the local one. If
 * the two disagree the browser shows the error Rust returned rather than a
 * silently different value.
 *
 * `localStorage` holds the working copy so a reload does not lose the panel,
 * plus the recent-project list. That list is what `studio_menus_json` reads to
 * decide whether Recent Projects is enabled.
 */

export type Platform = 'android' | 'windows' | 'linux';
export type Renderer = 'vulkan' | 'gl';
export type Orientation = 'auto' | 'portrait' | 'landscape';
export type Quality = 'low' | 'medium' | 'high';
export type Theme = 'dark' | 'light';
export type Layout = 'auto' | 'columns' | 'stacked';
export type Shortcuts = 'native' | 'blender' | 'unity';

export type ProjectDocument = {
  name: string;
  package: string;
  version: string;
  icon: string;
  targets: Platform[];
  renderer: Renderer;
  orientation: Orientation;
  quality: Quality;
  target_fps: number;
  audio: { master: number; music: number; sfx: number; muted: boolean };
  input: { touch: boolean; gamepad: boolean; keyboard: boolean; sensitivity: number };
  global_illumination: boolean;
  virtual_geometry: boolean;
  volumetric_fog: boolean;
  default_scene: string;
  /** Keys from a newer build, carried through untouched. */
  extra?: Record<string, unknown>;
};

export type EditorDocument = {
  theme: Theme;
  font_size: number;
  layout: Layout;
  shortcuts: Shortcuts;
  /** Which process draws the chrome. 'native' starts the Rust screen. */
  ui_host: 'webview' | 'native';
  language: string;
  ui_scale: number;
  autosave_seconds: number;
  show_fps: boolean;
  reduced_motion: boolean;
  high_contrast: boolean;
  screen_reader: boolean;
  extra?: Record<string, unknown>;
};

/** A project the launcher has opened. `at` is when it was last opened here;
 *  entries written before this field existed simply have no timestamp. */
export type RecentEntry = { name: string; path: string; at?: number };

/** The three pages of the studio shell. The editor is a fourth screen but it is
 *  owned by the shell router, not by this component. */
export type StudioPage = 'home' | 'projects' | 'settings';

/** Short, human wording for a recent entry. No timestamp means "earlier",
 *  never an invented date. */
export function formatOpened(at: number | undefined, now = Date.now()): string {
  if (!at || !Number.isFinite(at)) return 'opened earlier';
  const diff = Math.max(0, now - at);
  if (diff < 60_000) return 'just now';
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} min ago`;
  const then = new Date(at);
  if (then.toDateString() === new Date(now).toDateString()) {
    return `today ${then.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
  }
  return then.toLocaleDateString([], { month: 'short', day: 'numeric' });
}

export const PROJECT_STORAGE = 'tsbe.project.json';
export const EDITOR_STORAGE = 'tsbe.editor_settings.json';
export const RECENT_STORAGE = 'tsbe.recent_projects.json';
const PROJECT_DOCS = 'tsbe.project_docs';

export const defaultProject = (): ProjectDocument => ({
  name: 'Untitled',
  package: 'com.example.untitled',
  version: '0.1.0',
  icon: '',
  targets: ['android'],
  renderer: 'vulkan',
  orientation: 'auto',
  quality: 'medium',
  target_fps: 60,
  audio: { master: 80, music: 70, sfx: 80, muted: false },
  input: { touch: true, gamepad: true, keyboard: true, sensitivity: 100 },
  global_illumination: false,
  virtual_geometry: false,
  volumetric_fog: false,
  default_scene: '',
});

export const defaultEditor = (): EditorDocument => ({
  theme: 'dark',
  font_size: 15,
  layout: 'auto',
  shortcuts: 'native',
  ui_host: 'webview',
  language: 'en',
  ui_scale: 100,
  autosave_seconds: 120,
  show_fps: true,
  reduced_motion: false,
  high_contrast: false,
  screen_reader: false,
});

const KEY_ORDER: Record<string, string[]> = {
  project: [
    'name', 'package', 'version', 'icon', 'targets', 'renderer', 'orientation', 'quality',
    'target_fps', 'audio', 'input', 'global_illumination', 'virtual_geometry',
    'volumetric_fog', 'default_scene',
  ],
  editor: [
    'theme', 'font_size', 'layout', 'shortcuts', 'ui_host', 'language', 'ui_scale',
    'autosave_seconds', 'show_fps', 'reduced_motion', 'high_contrast', 'screen_reader',
  ],
};

const ordered = (value: Record<string, unknown>, keys: string[]): Record<string, unknown> => {
  const out: Record<string, unknown> = {};
  for (const key of keys) {
    if (key in value) out[key] = value[key];
  }
  for (const [key, item] of Object.entries(value)) {
    if (!(key in out)) out[key] = item;
  }
  return out;
};

/**
 * The same shape Rust writes: sorted keys inside a group, unknown keys kept at
 * the end. Rust will re-sort and normalise anyway; matching here means the
 * download and the canonical document are the same file, not two dialects.
 */
export function projectDocument(project: ProjectDocument): string {
  const body = ordered(
    {
      ...project,
      audio: {
        master: project.audio.master,
        music: project.audio.music,
        sfx: project.audio.sfx,
        muted: project.audio.muted,
      },
      input: {
        touch: project.input.touch,
        gamepad: project.input.gamepad,
        keyboard: project.input.keyboard,
        sensitivity: project.input.sensitivity,
      },
      extra: undefined,
    },
    KEY_ORDER.project ?? [],
  );
  if (project.extra) Object.assign(body, project.extra);
  return `${JSON.stringify(body, null, 2)}\n`;
}

export function editorDocument(editor: EditorDocument): string {
  const body = ordered({ ...editor, extra: undefined }, KEY_ORDER.editor ?? []);
  if (editor.extra) Object.assign(body, editor.extra);
  return `${JSON.stringify(body, null, 2)}\n`;
}

/** Read a stored document, keeping anything that fails to parse out of the way. */
export function readStored<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return { ...fallback, ...(JSON.parse(raw) as T) };
  } catch {
    return fallback;
  }
}

export function writeStored(key: string, value: unknown): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Private-mode quotas are not an error the editor should interrupt for.
  }
}

export const readRecent = (): RecentEntry[] => {
  try {
    const raw = window.localStorage.getItem(RECENT_STORAGE);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as { items?: RecentEntry[] };
    return Array.isArray(parsed.items) ? parsed.items.slice(0, 8) : [];
  } catch {
    return [];
  }
};

/** Canonical recent JSON for `studio_menus_json`; Rust also de-dupes. */
export const recentDocument = (items: RecentEntry[]): string =>
  `${JSON.stringify({ capacity: 8, items: items.slice(0, 8) }, null, 2)}\n`;

export const pushRecent = (items: RecentEntry[], entry: RecentEntry): RecentEntry[] => {
  const rest = items.filter((item) => item.path !== entry.path);
  return [entry, ...rest].slice(0, 8);
};

/** Trigger a real file download; the browser owns the save dialog. */
export function download(name: string, text: string): void {
  const blob = new Blob([text], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = name;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/**
 * Which device profile to check. The browser reports cores and (on Chromium)
 * `deviceMemory` in GB; neither is a GPU measurement, so the caller labels the
 * result as a profile rather than a reading.
 */
export function inferredProfile(): { profile: 'mobile' | 'low' | 'desktop'; why: string } {
  const nav = navigator as Navigator & { deviceMemory?: number };
  const memory = nav.deviceMemory ?? 0;
  const cores = nav.hardwareConcurrency ?? 0;
  const touch = matchMedia('(pointer: coarse)').matches;
  if (memory && memory <= 3) return { profile: 'low', why: `${memory} GB reported by the browser` };
  if (touch && cores && cores <= 8) {
    return { profile: 'mobile', why: `${cores} cores, coarse pointer` };
  }
  return { profile: 'desktop', why: `${cores || 'unknown'} cores, fine pointer` };
}

type ProjectDocs = Record<string, ProjectDocument>;

/**
 * Documents for the recent list. A browser has no filesystem path to reopen, so
 * the panel keeps the whole (small) document the user last saved under that key.
 * A project opened from disk is stored by file name.
 */
export function readProjectDoc(path: string): ProjectDocument | null {
  try {
    const raw = window.localStorage.getItem(PROJECT_DOCS);
    if (!raw) return null;
    const docs = JSON.parse(raw) as ProjectDocs;
    return docs[path] ?? null;
  } catch {
    return null;
  }
}

export function writeProjectDoc(path: string, project: ProjectDocument): void {
  try {
    const raw = window.localStorage.getItem(PROJECT_DOCS);
    const docs: ProjectDocs = raw ? (JSON.parse(raw) as ProjectDocs) : {};
    docs[path] = project;
    const keys = Object.keys(docs);
    for (const stale of keys.slice(0, Math.max(0, keys.length - 16))) delete docs[stale];
    window.localStorage.setItem(PROJECT_DOCS, JSON.stringify(docs));
  } catch {
    // Quota or private mode: the recent list will simply not reopen this one.
  }
}
