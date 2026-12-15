/**
 * The two settings sheets.
 *
 * Presentational on purpose: the sheet renders whatever value it is handed and
 * calls `onChange` with the whole document. Validation, canonical serialisation
 * and the text direction come from Rust through the bridge, so a field cannot
 * show a value the engine would reject.
 */
import type { Dispatch, ReactNode, SetStateAction } from 'react';
import {
  defaultEditor,
  defaultProject,
  type EditorDocument,
  type Layout,
  type Orientation,
  type Platform,
  type ProjectDocument,
  type Quality,
  type Renderer,
  type Shortcuts,
} from './model';

type FieldProps = { label: string; hint?: string; children: ReactNode };

function Field({ label, hint, children }: FieldProps) {
  return (
    <label className="studio-field">
      <span>{label}</span>
      {children}
      {hint && <small className="studio-hint">{hint}</small>}
    </label>
  );
}

type ProjectProps = {
  value: ProjectDocument;
  onChange: Dispatch<SetStateAction<ProjectDocument>>;
  onSave: () => void;
  onClose: () => void;
  savedAt: string | null;
};

const PLATFORMS: { id: Platform; title: string }[] = [
  { id: 'android', title: 'Android' },
  { id: 'windows', title: 'Windows' },
  { id: 'linux', title: 'Linux' },
];

export function ProjectSettingsPanel({ value, onChange, onSave, onClose, savedAt }: ProjectProps) {
  const patch = (part: Partial<ProjectDocument>) => onChange((current) => ({ ...current, ...part }));
  const toggleTarget = (platform: Platform) =>
    onChange((current) => ({
      ...current,
      targets: current.targets.includes(platform)
        ? current.targets.filter((item) => item !== platform)
        : [...current.targets, platform],
    }));

  return (
    <section className="studio-sheet" aria-label="Project settings">
      <div>
        <h2>Project</h2>
        <p className="studio-hint">
          Saved as <code>project.json</code> beside the project. Rust validates every field before
          the file is written.
        </p>
      </div>

      <div className="studio-sheet-grid">
        <div className="studio-group">
          <h3>Identity</h3>
          <Field label="Game name">
            <input
              type="text"
              value={value.name}
              maxLength={80}
              onChange={(event) => patch({ name: event.target.value })}
            />
          </Field>
          <Field label="Package" hint="Reverse-DNS, lowercase: com.studio.game">
            <input
              type="text"
              value={value.package}
              spellCheck={false}
              onChange={(event) => patch({ package: event.target.value })}
            />
          </Field>
          <Field label="Version" hint="major.minor.patch">
            <input
              type="text"
              value={value.version}
              inputMode="numeric"
              onChange={(event) => patch({ version: event.target.value })}
            />
          </Field>
          <Field label="Icon" hint="Relative path to a .png, .svg or .webp">
            <input
              type="text"
              value={value.icon}
              placeholder="art/icon.png"
              onChange={(event) => patch({ icon: event.target.value })}
            />
          </Field>
        </div>

        <div className="studio-group">
          <h3>Targets</h3>
          {PLATFORMS.map((platform) => (
            <label className="studio-check" key={platform.id}>
              <input
                type="checkbox"
                checked={value.targets.includes(platform.id)}
                onChange={() => toggleTarget(platform.id)}
              />
              {platform.title}
            </label>
          ))}
          <Field label="Orientation" hint="Both is the default; pinning one is for fixed layouts">
            <select
              value={value.orientation}
              onChange={(event) => patch({ orientation: event.target.value as Orientation })}
            >
              <option value="auto">Both orientations</option>
              <option value="portrait">Portrait</option>
              <option value="landscape">Landscape</option>
            </select>
          </Field>
          <Field label="Renderer">
            <select
              value={value.renderer}
              onChange={(event) => patch({ renderer: event.target.value as Renderer })}
            >
              <option value="vulkan">Vulkan 1.3</option>
              <option value="gl">OpenGL 3.2 fallback</option>
            </select>
          </Field>
        </div>

        <div className="studio-group">
          <h3>Frame</h3>
          <Field label="Target fps">
            <input
              type="number"
              min={15}
              max={240}
              value={value.target_fps}
              onChange={(event) => patch({ target_fps: Number(event.target.value) })}
            />
          </Field>
          <Field label="Mesh quality">
            <select
              value={value.quality}
              onChange={(event) => patch({ quality: event.target.value as Quality })}
            >
              <option value="low">Low</option>
              <option value="medium">Medium</option>
              <option value="high">High</option>
            </select>
          </Field>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.global_illumination}
              onChange={(event) => patch({ global_illumination: event.target.checked })}
            />
            Probe global illumination
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.virtual_geometry}
              onChange={(event) => patch({ virtual_geometry: event.target.checked })}
            />
            Virtual geometry
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.volumetric_fog}
              onChange={(event) => patch({ volumetric_fog: event.target.checked })}
            />
            Volumetric fog
          </label>
        </div>

        <div className="studio-group">
          <h3>Audio</h3>
          {(['master', 'music', 'sfx'] as const).map((channel) => (
            <Field key={channel} label={channel.charAt(0).toUpperCase() + channel.slice(1)}>
              <input
                type="range"
                min={0}
                max={100}
                value={value.audio[channel]}
                onChange={(event) =>
                  onChange((current) => ({
                    ...current,
                    audio: { ...current.audio, [channel]: Number(event.target.value) },
                  }))
                }
              />
              <output>{value.audio[channel]}%</output>
            </Field>
          ))}
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.audio.muted}
              onChange={(event) =>
                onChange((current) => ({ ...current, audio: { ...current.audio, muted: event.target.checked } }))
              }
            />
            Start muted
          </label>
        </div>

        <div className="studio-group">
          <h3>Input</h3>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.input.touch}
              onChange={(event) =>
                onChange((current) => ({ ...current, input: { ...current.input, touch: event.target.checked } }))
              }
            />
            Touch
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.input.gamepad}
              onChange={(event) =>
                onChange((current) => ({ ...current, input: { ...current.input, gamepad: event.target.checked } }))
              }
            />
            Gamepad
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.input.keyboard}
              onChange={(event) =>
                onChange((current) => ({ ...current, input: { ...current.input, keyboard: event.target.checked } }))
              }
            />
            Keyboard and mouse
          </label>
          <Field label="Look sensitivity">
            <input
              type="range"
              min={25}
              max={200}
              value={value.input.sensitivity}
              onChange={(event) =>
                onChange((current) => ({
                  ...current,
                  input: { ...current.input, sensitivity: Number(event.target.value) },
                }))
              }
            />
            <output>{value.input.sensitivity}%</output>
          </Field>
        </div>

        <div className="studio-group">
          <h3>Scene</h3>
          <Field label="Default scene" hint="Opened when the project starts">
            <input
              type="text"
              value={value.default_scene}
              placeholder="scenes/main.tsbe"
              onChange={(event) => patch({ default_scene: event.target.value })}
            />
          </Field>
        </div>
      </div>

      <div className="studio-save">
        <button type="button" className="studio-button" data-variant="primary" onClick={onSave}>
          Save project.json
        </button>
        <button type="button" className="studio-button" data-variant="quiet" onClick={() => onChange(defaultProject())}>
          Reset to defaults
        </button>
        <button type="button" className="studio-button" data-variant="quiet" onClick={onClose}>
          Back to editor
        </button>
        <code>{savedAt ? `saved ${savedAt}` : 'not saved this session'}</code>
      </div>
    </section>
  );
}

type EditorProps = {
  value: EditorDocument;
  onChange: Dispatch<SetStateAction<EditorDocument>>;
  onSave: () => void;
  onClose: () => void;
  direction: 'ltr' | 'rtl';
  savedAt: string | null;
  /** Starts the native window, or explains why this tab cannot. */
  onLaunchNative?: () => Promise<string>;
};

const LAYOUTS: { id: Layout; title: string }[] = [
  { id: 'auto', title: 'Follow the window' },
  { id: 'columns', title: 'Docked columns' },
  { id: 'stacked', title: 'Single stack' },
];

const SHORTCUTS: { id: Shortcuts; title: string }[] = [
  { id: 'native', title: 'TSBE' },
  { id: 'blender', title: 'Blender (G to move)' },
  { id: 'unity', title: 'Unity (W to move)' },
];

export function EditorSettingsPanel({ value, onChange, onSave, onClose, direction, savedAt, onLaunchNative }: EditorProps) {
  const patch = (part: Partial<EditorDocument>) => onChange((current) => ({ ...current, ...part }));

  return (
    <section className="studio-sheet" aria-label="Editor settings">
      <div>
        <h2>Editor</h2>
        <p className="studio-hint">
          Saved as <code>editor_settings.json</code>. This build ships one neutral dark theme;
          text direction comes from the language, not a separate switch.
        </p>
      </div>

      <div className="studio-sheet-grid">
        <div className="studio-group">
          <h3>Appearance</h3>
          <div className="studio-row">
            <span>Theme</span>
            <code>Dark</code>
          </div>
          <Field label="Font size" hint="Interface text, separate from the zoom below">
            <select value={value.font_size} onChange={(event) => patch({ font_size: Number(event.target.value) })}>
              {[11, 13, 15, 17, 19, 22].map((size) => (
                <option key={size} value={size}>
                  {size} px
                </option>
              ))}
            </select>
          </Field>
          <Field label="Interface scale">
            <input
              type="range"
              min={75}
              max={250}
              step={5}
              value={value.ui_scale}
              onChange={(event) => patch({ ui_scale: Number(event.target.value) })}
            />
            <output>{value.ui_scale}%</output>
          </Field>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.high_contrast}
              onChange={(event) => patch({ high_contrast: event.target.checked })}
            />
            High contrast borders
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.reduced_motion}
              onChange={(event) => patch({ reduced_motion: event.target.checked })}
            />
            Reduced motion
          </label>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.screen_reader}
              onChange={(event) => patch({ screen_reader: event.target.checked })}
            />
            Screen-reader hints
          </label>
        </div>

        <div className="studio-group">
          <h3>Layout and keys</h3>
          <Field label="Panel layout" hint="Auto uses columns in landscape and one stack in portrait">
            <select value={value.layout} onChange={(event) => patch({ layout: event.target.value as Layout })}>
              {LAYOUTS.map((layout) => (
                <option key={layout.id} value={layout.id}>
                  {layout.title}
                </option>
              ))}
            </select>
          </Field>
          <Field label="Shortcut preset">
            <select
              value={value.shortcuts}
              onChange={(event) => patch({ shortcuts: event.target.value as Shortcuts })}
            >
              {SHORTCUTS.map((preset) => (
                <option key={preset.id} value={preset.id}>
                  {preset.title}
                </option>
              ))}
            </select>
          </Field>
          <Field
            label="UI host"
            hint="Native draws the editor with the Rust screen; WebView uses this React shell"
          >
            <select
              value={value.ui_host ?? 'webview'}
              onChange={(event) => patch({ ui_host: event.target.value as 'webview' | 'native' })}
            >
              <option value="webview">WebView (React)</option>
              <option value="native">Native (Rust · egui)</option>
            </select>
          </Field>
          {value.ui_host === 'native' && (
            <div className="studio-row studio-host-note">
              <span>
                The native screen is a desktop window. This tab saves the choice; the desktop build
                opens it on the next start.
              </span>
              {onLaunchNative && (
                <button
                  type="button"
                  className="studio-btn"
                  onClick={() => void onLaunchNative()}
                >
                  Launch native UI
                </button>
              )}
            </div>
          )}
          <Field label="Autosave" hint="Seconds; 0 disables">
            <input
              type="number"
              min={0}
              max={3600}
              value={value.autosave_seconds}
              onChange={(event) => patch({ autosave_seconds: Number(event.target.value) })}
            />
          </Field>
          <label className="studio-check">
            <input
              type="checkbox"
              checked={value.show_fps}
              onChange={(event) => patch({ show_fps: event.target.checked })}
            />
            Show frame time
          </label>
          <button type="button" className="studio-button studio-button-wide" onClick={() => onChange(defaultEditor())}>
            Reset editor defaults
          </button>
        </div>

        <div className="studio-group">
          <h3>Language</h3>
          <Field label="Interface language" hint="Tag such as en, en-GB, ar or he">
            <input
              type="text"
              value={value.language}
              spellCheck={false}
              onChange={(event) => patch({ language: event.target.value })}
            />
          </Field>
          <div className="studio-row">
            <span>Text direction</span>
            <span className="studio-badge" data-tone={direction === 'rtl' ? 'warn' : undefined}>
              {direction.toUpperCase()}
            </span>
          </div>
          <p className="studio-hint">
            Arabic, Hebrew, Farsi, Urdu, Pashto, Sindhi, Yiddish, Divehi and Kurdish are laid out
            right to left; everything else is left to right.
          </p>
        </div>
      </div>

      <div className="studio-save">
        <button type="button" className="studio-button" data-variant="primary" onClick={onSave}>
          Save editor_settings.json
        </button>
        <button type="button" className="studio-button" data-variant="quiet" onClick={onClose}>
          Back to editor
        </button>
        <code>{savedAt ? `saved ${savedAt}` : 'not saved this session'}</code>
      </div>
    </section>
  );
}
