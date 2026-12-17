/**
 * The studio shell: Home, Projects and Settings.
 *
 * This is the launcher, not the editor. It reads the Rust core for the menu
 * labels, the project.json/editor_settings.json validation, the device grading
 * and the audio registry; it owns only what a browser owns — the working copy in
 * localStorage, the file picker, downloads, and which page is on screen.
 *
 * The editor is a different screen (`EditorShell`) mounted by `studio-main.tsx`
 * when a page calls `onOpen`. Nothing here renders a second viewport.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  initCore,
  studioEditor,
  studioMenus,
  studioProject,
  type CoreMode,
  type StudioDevice,
  type StudioDocument,
} from '../../core-bridge';
import type { DeviceMeasure } from './gpu';
import { EditorSettingsPanel, ProjectSettingsPanel } from './Panels';
import { detectEnvironment, launchNativeHost } from './host-launch';
import {
  EDITOR_STORAGE,
  PROJECT_STORAGE,
  RECENT_STORAGE,
  defaultEditor,
  defaultProject,
  download,
  editorDocument,
  formatOpened,
  projectDocument,
  pushRecent,
  readProjectDoc,
  readRecent,
  readStored,
  recentDocument,
  writeProjectDoc,
  writeStored,
  type EditorDocument,
  type ProjectDocument,
  type RecentEntry,
  type StudioPage,
} from './model';

type Props = {
  page: StudioPage;
  onNavigate: (page: StudioPage) => void;
  /** Mounts the editor on a fresh Rust session named after the project. */
  onOpen: (name: string) => void;
  /** Mounts the editor with the camera turntable already running. */
  onPlay: (name: string) => void;
  /** The last project the shell opened, shown in the top bar. */
  projectName: string;
  /** Null while the probe is still running. */
  device: DeviceMeasure | null;
};

const clock = (): string => new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

/** Labels normally come from Rust (`studio_menus_json`). These are the offline
 *  fallback so the shell still names its rows when the core is unavailable. */
const FALLBACK_ROWS: Record<string, { title: string; shortcut: string }> = {
  'project.new': { title: 'New Project', shortcut: 'Ctrl+N' },
  'project.open': { title: 'Open Project', shortcut: 'Ctrl+O' },
  'project.recent': { title: 'Recent Projects', shortcut: '' },
  'app.settings': { title: 'Settings', shortcut: 'Ctrl+,' },
  'app.quit': { title: 'Quit', shortcut: 'Ctrl+Q' },
};

type MenuRow = { id: string; title: string; shortcut: string; enabled: boolean; note: string };

export function StudioApp({ page, onNavigate, onOpen, onPlay, projectName, device }: Props) {
  const [ready, setReady] = useState(false);
  const [mode, setMode] = useState<CoreMode>('demo');
  const [project, setProject] = useState<ProjectDocument>(() => readStored(PROJECT_STORAGE, defaultProject()));
  const [editor, setEditor] = useState<EditorDocument>(() => readStored(EDITOR_STORAGE, defaultEditor()));
  const [recent, setRecent] = useState<RecentEntry[]>(() => readRecent());
  const [menuRows, setMenuRows] = useState<MenuRow[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const [projectError, setProjectError] = useState<string | null>(null);
  const [editorError, setEditorError] = useState<string | null>(null);
  const [direction, setDirection] = useState<'ltr' | 'rtl'>('ltr');
  const [savedProject, setSavedProject] = useState<string | null>(null);
  const [savedEditor, setSavedEditor] = useState<string | null>(null);
  // Icons-only is the default; the collapse control expands the rail to names.
  const [collapsed, setCollapsed] = useState(true);
  const fileInput = useRef<HTMLInputElement>(null);

  const refreshMenus = useCallback(async (items: RecentEntry[]) => {
    const menus = await studioMenus(recentDocument(items));
    if (menus.main.length > 0) setMenuRows(menus.main);
  }, []);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const loaded = await initCore();
      if (!alive) return;
      setMode(loaded);
      void refreshMenus(readRecent());
      // Re-validate the stored preferences so a hand-edited file shows its error.
      const checked = await studioEditor(editorDocument(readStored(EDITOR_STORAGE, defaultEditor())));
      if (alive && checked.ok && checked.direction) setDirection(checked.direction);
      if (alive) setReady(true);
    })();
    return () => {
      alive = false;
    };
  }, [refreshMenus]);

  const say = useCallback((message: string) => {
    setNotice(message);
    window.setTimeout(() => setNotice((current) => (current === message ? null : current)), 4200);
  }, []);

  const recordRecent = useCallback(
    (name: string, path: string) => {
      const next = pushRecent(readRecent(), { name, path, at: Date.now() });
      setRecent(next);
      writeStored(RECENT_STORAGE, { capacity: 8, items: next });
      void refreshMenus(next);
    },
    [refreshMenus],
  );

  /* ------------------------------------------------------------- actions */

  const newProject = useCallback(() => {
    const fresh = defaultProject();
    setProject(fresh);
    setProjectError(null);
    writeStored(PROJECT_STORAGE, fresh);
    // Keep the document beside the recent entry, so the Projects card can name
    // its renderer and the entry reopens after a reload.
    const path = `browser://${fresh.package}`;
    writeProjectDoc(path, fresh);
    recordRecent(fresh.name, path);
    onOpen(fresh.name);
  }, [onOpen, recordRecent]);

  const openRecent = useCallback(
    (entry: RecentEntry) => {
      const stored = readProjectDoc(entry.path) ?? readStored<ProjectDocument | null>(PROJECT_STORAGE, null);
      if (!stored) {
        say('That project is not stored in this browser. Use Open .json to load its file.');
        onNavigate('projects');
        return;
      }
      setProject(stored);
      setProjectError(null);
      writeStored(PROJECT_STORAGE, stored);
      recordRecent(entry.name, entry.path);
      onOpen(entry.name);
    },
    [onNavigate, onOpen, recordRecent, say],
  );

  const openFile = useCallback(
    async (file: File) => {
      const text = await file.text();
      const checked = await studioProject(text);
      if (!checked.ok || !checked.document) {
        setProjectError(checked.error ?? 'the file is not a project');
        onNavigate('projects');
        return;
      }
      const loaded = JSON.parse(checked.document) as ProjectDocument;
      setProject(loaded);
      setProjectError(null);
      writeStored(PROJECT_STORAGE, loaded);
      writeProjectDoc(file.name, loaded);
      recordRecent(loaded.name, file.name);
      setSavedProject(clock());
      onOpen(loaded.name);
      say(`Opened ${file.name}`);
    },
    [onNavigate, onOpen, recordRecent, say],
  );

  const saveProject = async () => {
    const checked = await studioProject(projectDocument(project));
    if (!checked.ok || !checked.document) {
      setProjectError(checked.error ?? 'the project could not be saved');
      return;
    }
    const canonical = JSON.parse(checked.document) as ProjectDocument;
    setProject(canonical);
    setProjectError(null);
    writeStored(PROJECT_STORAGE, canonical);
    writeProjectDoc(`browser://${canonical.package}`, canonical);
    setSavedProject(clock());
    recordRecent(canonical.name, `browser://${canonical.package}`);
    say('project.json saved');
  };

  const saveEditor = async () => {
    const checked: StudioDocument = await studioEditor(editorDocument(editor));
    if (!checked.ok || !checked.document) {
      setEditorError(checked.error ?? 'the preferences could not be saved');
      return;
    }
    const canonical = JSON.parse(checked.document) as EditorDocument;
    setEditor(canonical);
    setEditorError(null);
    setDirection(checked.direction ?? 'ltr');
    writeStored(EDITOR_STORAGE, canonical);
    setSavedEditor(clock());
    say('editor_settings.json saved');
  };

  /**
   * Saves the choice and, inside the desktop build, asks the Rust host to open
   * its window. A browser tab can only persist the setting, and says so.
   */
  const launchNative = async (): Promise<string> => {
    const result = await launchNativeHost(detectEnvironment(window), async () => {
      const checked: StudioDocument = await studioEditor(editorDocument(editor));
      if (!checked.ok || !checked.document) {
        setEditorError(checked.error ?? 'the preferences could not be saved');
        return false;
      }
      const canonical = JSON.parse(checked.document) as EditorDocument;
      setEditor(canonical);
      setEditorError(null);
      writeStored(EDITOR_STORAGE, canonical);
      setSavedEditor(clock());
      // The document text goes back to the host hand-off, which on desktop
      // writes editor_settings.json through the Tauri bridge so the launcher
      // and this panel read the same choice.
      return JSON.stringify(canonical);
    });
    say(result.message);
    return result.message;
  };

  const quit = () => {
    window.close();
    say('A browser tab cannot close itself unless it was opened by script. Close the tab to quit.');
  };

  /* ----------------------------------------------------------- shortcuts */

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (event.key === 'Escape' && page !== 'home') {
        onNavigate('home');
        return;
      }
      if (!(event.ctrlKey || event.metaKey)) return;
      if (event.key === ',') {
        event.preventDefault();
        onNavigate('settings');
      }
      if (event.key.toLowerCase() === 'n') {
        event.preventDefault();
        newProject();
      }
      if (event.key.toLowerCase() === 'o') {
        event.preventDefault();
        fileInput.current?.click();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [newProject, onNavigate, page]);

  const rootStyle = useMemo(
    () =>
      ({
        direction,
        opacity: ready ? 1 : 0.9,
        '--s-zoom': String(editor.ui_scale / 100),
      }) as React.CSSProperties,
    [direction, ready, editor.ui_scale],
  );

  const row = (id: string): { title: string; shortcut: string } =>
    menuRows.find((item) => item.id === id) ?? FALLBACK_ROWS[id] ?? { title: id, shortcut: '' };

  const latest = recent.length > 0 ? recent[0]! : null;
  const latestDoc = latest ? readProjectDoc(latest.path) : null;

  return (
    <div
      className="studio studio-shell"
      data-theme={editor.theme}
      data-font-size={editor.font_size}
      data-contrast={editor.high_contrast ? 'high' : undefined}
      data-page={page}
      data-rail={collapsed ? 'collapsed' : 'open'}
      dir={direction}
      style={rootStyle}
    >
      <aside className="rail" data-collapsed={collapsed || undefined}>
        <nav className="rail-nav" aria-label="Studio pages">
          <RailButton id="home" current={page} onNavigate={onNavigate} label="Home">
            <path d="M4 11.2 12 4l8 7.2V20h-5.5v-5h-5v5H4Z" />
          </RailButton>
          <RailButton id="projects" current={page} onNavigate={onNavigate} label="Projects">
            <path d="M4 6.5h6l1.6 2H20v10.5H4Zm0 2h16" />
          </RailButton>
          <RailButton id="settings" current={page} onNavigate={onNavigate} label="Settings">
            <path d="M12 15.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4Zm8-3.2-2.1-.6-.8-1.9 1-1.9-1.7-1.7-1.9 1-1.9-.8L12 4l-.6 2.1-1.9.8-1.9-1L5.9 7.6l1 1.9-.8 1.9L4 12l.6 2.1.8 1.9-1 1.9 1.7 1.7 1.9-1 1.9.8L12 20l.6-2.1 1.9-.8 1.9 1 1.7-1.7-1-1.9.8-1.9Z" />
          </RailButton>
        </nav>
        <span className="rail-fill" />
        <button
          type="button"
          className="rail-button rail-collapse"
          onClick={() => setCollapsed((on) => !on)}
          aria-label={collapsed ? 'Expand the sidebar' : 'Collapse the sidebar'}
          aria-expanded={!collapsed}
          title={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d={collapsed ? 'M9 5l7 7-7 7' : 'M15 5l-7 7 7 7'} />
          </svg>
        </button>
      </aside>

      <div className="shell-body">
        <header className="shell-bar">
          <button type="button" className="shell-logo" onClick={() => onNavigate('home')} aria-label="TSBE Studio, Home">
            <Monogram />
          </button>
          <span className="shell-wordmark">
            TSBE <span>Studio</span>
          </span>
          <span className="shell-divider" aria-hidden="true" />
          <span className="shell-project">
            {projectName}
            <small>{page === 'home' ? 'launcher' : page}</small>
          </span>
          <span className="shell-fill" />
          <button
            type="button"
            className="bar-chip play-chip"
            onClick={() => onPlay(projectName || 'Untitled')}
            title="Open the editor with the camera turntable running"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true" className="play-glyph">
              <path d="M5.5 3.6 12 8l-6.5 4.4Z" />
            </svg>
            Play
          </button>
          <button
            type="button"
            className="icon-button"
            onClick={() => onNavigate('settings')}
            aria-label="Settings"
            title="Settings"
            data-active={page === 'settings' || undefined}
          >
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M12 15.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4Zm8-3.2-2.1-.6-.8-1.9 1-1.9-1.7-1.7-1.9 1-1.9-.8L12 4l-.6 2.1-1.9.8-1.9-1L5.9 7.6l1 1.9-.8 1.9L4 12l.6 2.1.8 1.9-1 1.9 1.7 1.7 1.9-1 1.9.8L12 20l.6-2.1 1.9-.8 1.9 1 1.7-1.7-1-1.9.8-1.9Z" />
            </svg>
          </button>
          <ProfileChip device={device} />
        </header>

        {page === 'home' && (
          <main className="shell-page" data-page="home">
            <section className="hero" aria-labelledby="hero-title">
              <h1 id="hero-title">TSBE Studio</h1>
              <p className="hero-sub">
                A scene graph in Rust with a live WebGL2 viewport. Open a project, or start with a
                grid and a cube.
              </p>
            </section>

            <div className="home-bench">
              <button
                type="button"
                className="resume-card"
                data-empty={!latest || undefined}
                onClick={() => (latest ? openRecent(latest) : newProject())}
                title={latest ? `Open ${latest.name}` : 'Start a new project'}
              >
                <span className="resume-plan">
                  <PlanCube />
                </span>
                <span className="resume-text">
                  <span className="resume-label">{latest ? 'Continue' : 'Start here'}</span>
                  <strong className="resume-name">{latest ? latest.name : 'Your first scene'}</strong>
                  <span className="resume-note">
                    {latest
                      ? [
                          latestDoc
                            ? latestDoc.renderer === 'vulkan'
                              ? 'Vulkan 1.3'
                              : 'GL 3.2'
                            : null,
                          formatOpened(latest.at),
                        ]
                          .filter(Boolean)
                          .join(', ')
                      : 'Grid, cube and a key light, built by the Rust session'}
                  </span>
                </span>
                <span className="resume-action">{latest ? 'Open' : 'New project'}</span>
              </button>

              <div className="bench-side">
                <button type="button" className="bench-row" onClick={newProject}>
                  <span className="bench-icon" aria-hidden="true">
                    <svg viewBox="0 0 24 24">
                      <path d="M12 5v14M5 12h14" />
                    </svg>
                  </span>
                  <span className="bench-copy">
                    <strong>{row('project.new').title}</strong>
                    <small>Grid, cube and key light</small>
                  </span>
                </button>

                <button
                  type="button"
                  className="bench-row"
                  onClick={() => onNavigate('projects')}
                >
                  <span className="bench-icon" aria-hidden="true">
                    <svg viewBox="0 0 24 24">
                      <path d="M3.5 7h7l1.6 2H20.5V19h-17Z" />
                    </svg>
                  </span>
                  <span className="bench-copy">
                    <strong>Projects</strong>
                    <small>
                      {recent.length === 0
                        ? 'Nothing opened yet'
                        : `${recent.length} ${recent.length === 1 ? 'project' : 'projects'} in this browser`}
                    </small>
                  </span>
                </button>
              </div>
            </div>

            <div className="hero-links">
              <button type="button" className="link-button" onClick={() => onNavigate('settings')}>
                {row('app.settings').title}
              </button>
              <button type="button" className="link-button" onClick={quit}>
                {row('app.quit').title}
              </button>
            </div>
          </main>
        )}

        {page === 'projects' && (
          <main className="shell-page" data-page="projects">
            <header className="page-head">
              <div className="page-head-text">
                <button type="button" className="back-link" onClick={() => onNavigate('home')}>
                  <span aria-hidden="true">←</span> Home
                </button>
                <h1>Projects</h1>
                <p className="studio-hint">
                  Projects this browser has opened. Files live in this browser's storage, not on a
                  server.
                </p>
              </div>
              <div className="page-actions">
                <button
                  type="button"
                  className="studio-button"
                  onClick={() => fileInput.current?.click()}
                >
                  Open .json
                </button>
                <button
                  type="button"
                  className="studio-button"
                  data-variant="primary"
                  onClick={newProject}
                >
                  {row('project.new').title}
                </button>
              </div>
            </header>

            {projectError && <p className="studio-error">{projectError}</p>}

            {recent.length === 0 ? (
              <div className="studio-empty-state">
                <p>No project has been opened here yet.</p>
                <p className="studio-hint">
                  New project starts a Rust session with a grid and a cube. Open .json loads a
                  project file you choose.
                </p>
              </div>
            ) : (
              <div className="ledger">
                <div className="ledger-head" aria-hidden="true">
                  <span>Project</span>
                  <span>Renderer</span>
                  <span>Targets</span>
                  <span>Last opened</span>
                </div>
                {recent.map((entry) => (
                  <ProjectRow key={entry.path} entry={entry} onOpen={() => openRecent(entry)} />
                ))}
              </div>
            )}

          </main>
        )}

        {page === 'settings' && (
          <main className="shell-page" data-page="settings">
            <header className="page-head">
              <div className="page-head-text">
                <button type="button" className="back-link" onClick={() => onNavigate('home')}>
                  <span aria-hidden="true">←</span> Home
                </button>
                <h1>Settings</h1>
                <p className="studio-hint">
                  What this device can draw, and how the editor behaves. Both documents save as
                  plain files.
                </p>
              </div>
            </header>

            <DevicePanel
              device={device?.device ?? null}
              assumed={device?.assumed ?? true}
              why={device?.why ?? ''}
              pending={device === null}
            />

            {editorError && <p className="studio-error">{editorError}</p>}
            <EditorSettingsPanel
              value={editor}
              onChange={setEditor}
              onSave={() => void saveEditor()}
              onClose={() => onNavigate('home')}
              direction={direction}
              savedAt={savedEditor}
              onLaunchNative={launchNative}
            />

            {projectError && <p className="studio-error">{projectError}</p>}
            <ProjectSettingsPanel
              value={project}
              onChange={setProject}
              onSave={() => void saveProject()}
              onClose={() => onNavigate('home')}
              savedAt={savedProject}
            />

            <div className="studio-sheet" style={{ paddingTop: 0 }}>
              <div className="settings-downloads">
                <button
                  type="button"
                  className="studio-button"
                  onClick={() => download('editor_settings.json', editorDocument(editor))}
                >
                  Download editor_settings.json
                </button>
                <button
                  type="button"
                  className="studio-button"
                  onClick={() => download('project.json', projectDocument(project))}
                >
                  Download project.json
                </button>
              </div>
              <p className="studio-hint">
                The editor keeps <code>project.json</code> and <code>editor_settings.json</code> as plain
                files beside their assets. Nothing here is stored in a database.
              </p>
            </div>
          </main>
        )}

        <StatusBar
          page={page}
          stats={null}
          device={device}
          core={mode}
          detail={page === 'home' ? 'launcher' : undefined}
        />
      </div>

      <input
        ref={fileInput}
        type="file"
        accept="application/json,.json"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void openFile(file);
          else say('No file chosen.');
        }}
      />

      {notice && (
        <div className="studio-toast" role="status">
          {notice}
        </div>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ chrome */

function RailButton({
  id,
  current,
  onNavigate,
  label,
  children,
}: {
  id: StudioPage;
  current: StudioPage;
  onNavigate: (page: StudioPage) => void;
  label: string;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      className="rail-button"
      data-active={current === id || undefined}
      aria-current={current === id ? 'page' : undefined}
      onClick={() => onNavigate(id)}
      title={label}
      aria-label={label}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true">{children}</svg>
      <span className="rail-label">{label}</span>
    </button>
  );
}

/**
 * The device grade, with the reason attached.
 *
 * The chip is a button so the tooltip opens on focus as well as hover: on a
 * phone, tapping the chip is the only way to read it. The sentence says plainly
 * whether the number was measured here or is a fallback, because a grade from a
 * software rasteriser is not a GPU reading and must never look like one.
 */
export function ProfileChip({ device }: { device: DeviceMeasure | null }) {
  const pending = !device || !device.device;
  const report = device?.device ?? null;
  const assumed = device?.assumed ?? true;
  const tone = pending
    ? 'pending'
    : report!.quality === 'high'
      ? 'good'
      : report!.quality === 'medium'
        ? 'warn'
        : 'bad';

  return (
    <span className="chip-wrap">
      <button
        type="button"
        className="profile-chip"
        data-tone={tone}
        aria-describedby="device-chip-tip"
        aria-label={pending ? 'Device grade: still checking' : `Device grade: ${report!.quality_title}`}
      >
        <i className="chip-dot" aria-hidden="true" />
        {pending ? 'checking' : report!.quality_title}
        {!pending && assumed && <span aria-hidden="true">est.</span>}
      </button>
      <span className="chip-tip" role="tooltip" id="device-chip-tip">
        {pending
          ? 'Timing this browser\u2019s WebGL2 throughput, then grading it in Rust.'
          : assumed
            ? `Software fallback. ${device!.why}. This browser would not report a timing it can trust, so the grade is an estimate. Measured on a real device, the same check reads the GPU itself and would be accurate.`
            : `Measured in this browser: ${device!.why}. The grade comes from a live WebGL2 timing pass, not a device name.`}
      </span>
    </span>
  );
}

export function StatusBar({
  page,
  stats,
  device,
  core,
  detail,
}: {
  page: string;
  stats: { fps: number; frameMs: number; triangles: number } | null;
  device: DeviceMeasure | null;
  core: string;
  detail?: string;
}) {
  const report = device?.device ?? null;
  const pageLabel = { home: 'Home', projects: 'Projects', settings: 'Settings', editor: 'Editor' }[
    page
  ] ?? page;
  return (
    <footer className="status-bar" aria-label="Status">
      <span className="status-item status-page">
        <i className="status-dot" aria-hidden="true" /> {pageLabel}
      </span>
      {detail && <span className="status-item status-detail">{detail}</span>}
      {stats && (
        <>
          <span className="status-item status-fps">{`${stats.fps} fps`}</span>
          <span className="status-item status-ms">{`${stats.frameMs.toFixed(1)} ms`}</span>
          <span className="status-item status-tris">{`${stats.triangles.toLocaleString()} tris`}</span>
        </>
      )}
      <span className="status-fill" />
      <span className="status-item status-device">
        {report && device ? report.quality_title : 'device: checking'}
        {report && device && (
          <span className="status-source"> · {device.assumed ? 'assumed' : 'measured'}</span>
        )}
      </span>
      <span className="status-item status-profile">{report?.profile ?? 'not measured'}</span>
      <span className="status-item status-core">CORE {core.toUpperCase()}</span>
    </footer>
  );
}

const Monogram = () => (
  <svg className="monogram" viewBox="0 0 1024 1024" aria-hidden="true">
    <path d="M512 120 L836 306 L836 718 L512 904 L188 718 L188 306 Z" className="monogram-hex" />
    <g transform="translate(512 512) scale(0.74) translate(-512 -512)">
      <path fill="currentColor" d="M243 415 L367 415 L367 443 L319 443 L319 585 L291 585 L291 443 L243 443 Z" />
      <path d="M485.31 438.69 A33.10 33.10 0 0 0 438.5 485.5 L467.5 514.5 A33.10 33.10 0 0 1 420.69 561.31" fill="none" stroke="currentColor" strokeWidth="28" />
      <rect x="539" y="415" width="28" height="170" fill="currentColor" />
      <path fill="currentColor" d="M567 415 A66 47 0 0 1 567 509 L567 481 A38 19 0 0 0 567 443 Z M567 491 A66 47 0 0 1 567 585 L567 557 A38 19 0 0 0 567 519 Z" />
      <path fill="currentColor" d="M663 415 L781 415 L781 443 L691 443 L691 486 L763 486 L763 514 L691 514 L691 557 L781 557 L781 585 L663 585 Z" />
    </g>
  </svg>
);

/**
 * The plan drawing on the resume card: an isometric cube over a ground grid.
 * It is a motif, not a screenshot — it says "this is a scene" without pretending
 * to preview the project.
 */
function PlanCube() {
  return (
    <svg viewBox="0 0 160 140" aria-hidden="true" focusable="false">
      <g className="plan-grid">
        <path d="M22 116 H138" />
        <path d="M34 126 H126" opacity="0.7" />
        <path d="M50 136 H110" opacity="0.45" />
      </g>
      <ellipse cx="80" cy="112" rx="44" ry="6" fill="rgba(255, 255, 255, 0.04)" stroke="none" />
      <path className="plan-fill" d="M80 16 L126 39 L126 87 L80 110 L34 87 L34 39 Z" />
      <path d="M80 16 L126 39 L126 87 L80 110 L34 87 L34 39 Z" />
      <path d="M34 39 L80 62 L126 39 M80 62 V110" />
      <path d="M80 62 L97 53.5 M80 62 L63 53.5" opacity="0.4" />
    </svg>
  );
}

/**
 * A project row, laid out like a file browser: the name carries the weight, the
 * settings follow in their own columns, and the time is right-aligned where a
 * date belongs. On a phone the two middle columns drop and their facts join the
 * subline, so nothing is lost.
 */
function ProjectRow({ entry, onOpen }: { entry: RecentEntry; onOpen: () => void }) {
  const doc = readProjectDoc(entry.path);
  const renderer = doc ? (doc.renderer === 'vulkan' ? 'Vulkan 1.3' : 'GL 3.2') : null;
  const targets = doc && doc.targets.length > 0 ? doc.targets.join(', ') : null;
  const subline = [renderer, targets, doc?.quality].filter(Boolean).join(' \u00b7 ');

  return (
    <button type="button" className="ledger-row" onClick={onOpen} title={`Open ${entry.name}`}>
      <span className="ledger-name">
        <span className="ledger-thumb" aria-hidden="true">
          <svg viewBox="0 0 64 64">
            <path d="M32 12 51 22v20L32 52 13 42V22Z" />
            <path d="M13 22l19 10 19-10M32 32v20" />
          </svg>
        </span>
        <span className="ledger-title">
          <b>{entry.name}</b>
          <small>{subline || 'No project.json stored here yet'}</small>
        </span>
      </span>
      <span className="ledger-cell">{renderer ?? '—'}</span>
      <span className="ledger-cell">{targets ?? '—'}</span>
      <span className="ledger-when">{formatOpened(entry.at)}</span>
    </button>
  );
}

/* ----------------------------------------------------------------- device */

function DevicePanel({
  device,
  assumed,
  why,
  pending,
}: {
  device: StudioDevice | null;
  assumed: boolean;
  why: string;
  pending: boolean;
}) {
  if (!device) {
    return (
      <section className="studio-device" aria-label="Device specs">
        <h2>Device specs</h2>
        <p className="studio-device-sentence">
          {pending ? 'Measuring this browser’s GPU…' : 'The Rust core is not loaded, so there is no budget to quote.'}
        </p>
        <p className="studio-hint">
          The check times a real WebGL2 triangle and fill pass, then Rust grades the result. Until that
          finishes no number is shown.
        </p>
      </section>
    );
  }
  const level = device.quality === 'high' ? 3 : device.quality === 'medium' ? 2 : 1;
  const limits = [
    { label: 'Global illumination', on: device.gi_allowed },
    { label: 'Virtual geometry', on: device.virtual_geometry_allowed },
    { label: 'Volumetric fog', on: device.volumetric_fog_allowed },
  ];
  return (
    <section className="studio-device" aria-label="Device specs">
      <div className="device-head">
        <h2>Device specs</h2>
        <span className="studio-badge" data-tone={assumed ? 'warn' : 'good'}>
          {assumed ? 'assumed' : 'measured'}
        </span>
      </div>
      <p className="studio-device-sentence">{device.summary}</p>

      <div className="device-body">
        <div className="device-grade">
          <div className="studio-quality" aria-label={`Mesh quality ${device.quality_title}`}>
            {[1, 2, 3].map((step) => (
              <i key={step} data-on={step <= level} />
            ))}
            <span className="studio-hint">{device.quality_title}</span>
          </div>
          <dl>
            <dt>{device.measured ? 'GPU' : 'Profile'}</dt>
            <dd>{device.measured ? device.device : `${device.profile} · ${device.device}`}</dd>
            {device.measured && typeof device.frame_ms === 'number' && (
              <>
                <dt>Frame</dt>
                <dd>
                  {device.frame_ms.toFixed(1)} ms
                  {typeof device.fill_mpps === 'number'
                    ? ` · ${device.fill_mpps.toLocaleString()} MP/s`
                    : ''}
                </dd>
              </>
            )}
            <dt>Triangles</dt>
            <dd className="device-number">{device.triangles.toLocaleString()} / frame</dd>
            <dt>Models</dt>
            <dd className="device-number">{device.models} × 100k</dd>
            <dt>RAM</dt>
            <dd className="device-number">{device.ram_mb.toLocaleString()} MB</dd>
          </dl>
        </div>

        <div className="device-limits">
          <h3>What this grade allows</h3>
          <ul>
            {limits.map((limit) => (
              <li key={limit.label} data-on={limit.on || undefined}>
                <span>{limit.label}</span>
                <b>{limit.on ? 'on' : 'off'}</b>
              </li>
            ))}
          </ul>
          <p className="studio-hint">
            Off means the budget or the fill rate measured below the bar Rust requires. The
            reasons are listed underneath.
          </p>
        </div>
      </div>

      <p className="studio-hint">
        {assumed ? 'Assumed from browser capabilities' : 'Measured in this browser'}
        {why ? ` · ${why}` : ''}
      </p>
      {device.reasons.length > 0 && (
        <details>
          <summary className="studio-hint" style={{ cursor: 'pointer' }}>
            What stays off, and why
          </summary>
          <ul className="studio-hint" style={{ paddingInlineStart: 18, margin: '6px 0 0' }}>
            {device.reasons.map((reason) => (
              <li key={reason}>{reason}</li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );

}
