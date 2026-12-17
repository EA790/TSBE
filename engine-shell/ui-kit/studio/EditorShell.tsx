/**
 * The editor dock.
 *
 * One Rust session per editor: the hierarchy, the inspector, the viewport and
 * the console all read the scene the session returns, never a local copy. The
 * only state here is view state — which tab is open, which tool is armed, the
 * brush settings and the measured frame samples.
 *
 * The keyboard and the Android back gesture both leave through `onBack`, so
 * returning to the menu is one path, not three.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  loadStudio,
  sessionAdd,
  sessionCommand,
  sessionExport,
  sessionGeometry,
  sessionImport,
  sessionInspector,
  sessionMaterial,
  sessionNew,
  sessionOpen,
  sessionProfile,
  sessionRemove,
  sessionSave,
  sessionSaved,
  sessionSculpt,
  sessionSelect,
  sessionTransform,
  sessionUndo,
  sessionVisible,
  studioMemoryMb,
  type InspectorState,
  type NodeKind,
  type ProfileState,
  type SceneState,
} from '../../studio-bridge';
import { studioAudio, type StudioAudio } from '../../core-bridge';
import { download, type StudioPage } from './model';
import type { DeviceMeasure } from './gpu';
import { viewportHint } from './copy';
import { detectEnvironment, nativeRamReader } from './host-launch';
import { browserRam, hudCells, type RamReading } from './memory';
import { ProfileChip, StatusBar } from './StudioApp';
import { BOTTOM_TABS, BottomDock, type BottomTab } from './BottomDock';
import { Hierarchy } from './Hierarchy';
import { Inspector } from './Inspector';
import { Scene3D, type WorldStats } from './scene3d';

const BRUSHES = ['draw', 'smooth', 'pinch', 'flatten'] as const;
type Brush = (typeof BRUSHES)[number];

const clock = (): string => new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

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

export function EditorShell({
  onBack,
  onNavigate,
  device,
  startName = 'Untitled',
  autoplay = false,
}: {
  onBack: () => void;
  onNavigate: (page: StudioPage) => void;
  device: DeviceMeasure | null;
  startName?: string;
  autoplay?: boolean;
}) {
  const [scene, setScene] = useState<SceneState | null>(null);
  const [inspector, setInspector] = useState<InspectorState | null>(null);
  const [tab, setTab] = useState<BottomTab>('console');
  const [stats, setStats] = useState<WorldStats | null>(null);
  const [profile, setProfile] = useState<ProfileState | null>(null);
  const [gpu, setGpu] = useState('');
  const [budget, setBudget] = useState<number | null>(null);
  const [ram, setRam] = useState<RamReading | null>(null);
  const [fileMenu, setFileMenu] = useState(false);
  const [playing, setPlaying] = useState(autoplay);
  const [sculpting, setSculpting] = useState(false);
  const [brush, setBrush] = useState<Brush>('draw');
  const [radius, setRadius] = useState(0.7);
  const [strength, setStrength] = useState(0.45);
  const [savedAt, setSavedAt] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [cursor, setCursor] = useState<{ x: number; y: number; px: number } | null>(null);
  const [drawer, setDrawer] = useState<'none' | 'hierarchy' | 'inspector'>('none');
  const [audio, setAudio] = useState<StudioAudio | null>(null);

  const canvas = useRef<HTMLCanvasElement>(null);
  const surface = useRef<Scene3D | null>(null);
  const loaded = useRef(new Set<number>());
  const samples = useRef<number[]>([]);
  const lastProfile = useRef(0);
  const sceneRef = useRef<SceneState | null>(null);
  const sculptRef = useRef({ sculpting: false, radius: 0.7, strength: 0.45, brush: 'draw' as Brush });
  const history = useRef<string[]>([]);
  const importInput = useRef<HTMLInputElement>(null);
  const openInput = useRef<HTMLInputElement>(null);
  const busy = useRef(false);

  sceneRef.current = scene;
  sculptRef.current = { sculpting, radius, strength, brush };

  const say = useCallback((message: string) => {
    setNotice(message);
    window.setTimeout(() => setNotice((current) => (current === message ? null : current)), 3600);
  }, []);

  /* ------------------------------------------------------------ geometry */

  const syncMeshes = useCallback((next: SceneState) => {
    const view = surface.current;
    if (!view) return;
    for (const node of next.nodes) {
      if (!node.mesh || loaded.current.has(node.id)) continue;
      const data = sessionGeometry(node.id);
      if (data.length >= 2) {
        const verts = data[0]!;
        const tris = data[1]!;
        const positions = data.slice(2, 2 + verts * 3);
        const normals = data.slice(2 + verts * 3, 2 + verts * 6);
        const indices = data.slice(2 + verts * 6, 2 + verts * 6 + tris * 3);
        view.setMesh(node.id, new Float32Array(positions), new Float32Array(normals), new Uint32Array(indices));
        loaded.current.add(node.id);
      }
    }
    view.setScene(
      next.nodes.map((node) => ({
        id: node.id,
        name: node.name,
        kind: node.kind,
        t: node.t,
        r: node.r,
        s: node.s,
        albedo: node.albedo,
        metallic: node.metallic,
        roughness: node.roughness,
        mesh: node.mesh && node.visible,
      })),
      next.selection,
      sculptRef.current.sculpting ? next.sculptNode : null,
    );
  }, []);

  const accept = useCallback(
    (next: SceneState | undefined, nextInspector?: InspectorState) => {
      if (!next) return;
      setScene(next);
      if (nextInspector) setInspector(nextInspector);
      else if (next.selection !== null) setInspector(sessionInspector(next.selection));
      else setInspector(null);
      syncMeshes(next);
    },
    [syncMeshes],
  );

  // The shell measures the GPU once; the editor only reads the grade it got.
  useEffect(() => {
    if (device?.device) setBudget(device.device.triangles);
  }, [device]);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const registry = await studioAudio();
      if (alive && registry) setAudio(registry);
    })();
    return () => {
      alive = false;
    };
  }, []);

  /* ------------------------------------------------------------- startup */

  useEffect(() => {
    let alive = true;
    void (async () => {
      if (!(await loadStudio())) {
        if (alive) setFatal('The Rust core did not load, so the editor cannot start.');
        return;
      }
      try {
        const fresh = await sessionNew(startName.trim() || 'Untitled');
        if (!alive) return;
        loaded.current.clear();
        accept(fresh, fresh.selection !== null ? sessionInspector(fresh.selection) : undefined);
        window.setTimeout(() => {
          if (surface.current?.renderer) setGpu(surface.current.renderer);
        }, 120);
      } catch (error) {
        if (alive) setFatal(error instanceof Error ? error.message : 'the session did not start');
      }
    })();
    return () => {
      alive = false;
    };
  }, [accept, startName]);

  /*
   * RAM for the HUD and profiler. Read on a 2 s timer, never per frame: the
   * figure is app memory in use right now — desktop process RSS through Tauri
   * (or the Android plugin), otherwise the JS heap plus the wasm heap the Rust
   * core reports. `navigator.deviceMemory` is never used: that is installed
   * RAM, not usage.
   */
  useEffect(() => {
    let alive = true;
    const environment = detectEnvironment(window);
    const readNative = nativeRamReader(environment);
    const sample = async () => {
      const nativeMb = readNative ? await readNative() : null;
      if (!alive) return;
      const next = browserRam(window, studioMemoryMb(), nativeMb);
      setRam((previous) =>
        previous && previous.ramMb === next.ramMb && previous.source === next.source ? previous : next,
      );
    };
    void sample();
    const timer = window.setInterval(() => void sample(), 2000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  /* ------------------------------------------------------------- viewport */

  useEffect(() => {
    const element = canvas.current;
    if (!element || fatal) return;
    const view = new Scene3D(element, {
      onStats: (next) => {
        setStats(next);
        if (next.frameMs > 0) {
          samples.current.push(next.frameMs);
          if (samples.current.length > 90) samples.current.shift();
        }
        const now = performance.now();
        if (now - lastProfile.current > 1200 && samples.current.length > 4) {
          lastProfile.current = now;
          const reply = sessionProfile(samples.current.slice(-60));
          if (reply.profile) setProfile(reply.profile);
        }
      },
    });
    if (!view.supported) {
      setFatal(view.failure || 'this browser did not create a WebGL2 context');
      return;
    }
    surface.current = view;
    if (view.renderer) setGpu(view.renderer);
    if (sceneRef.current) syncMeshes(sceneRef.current);
    view.onPick = (id) => {
      if (id === null) return;
      const reply = sessionSelect(id);
      accept(reply.state, reply.inspector);
    };

    return () => {
      view.dispose();
      surface.current = null;
      loaded.current.clear();
    };
  }, [accept, fatal, syncMeshes]);

  // The scene graph is redrawn whenever the selection or visibility changes, so
  // the accent selection outline follows the hierarchy without a render loop.
  useEffect(() => {
    if (!scene) return;
    syncMeshes(scene);
  }, [scene, sculpting, syncMeshes]);

  useEffect(() => {
    surface.current?.setAutoOrbit(playing);
  }, [playing]);

  /* -------------------------------------------------------------- sculpt */

  const dab = useCallback(
    (point: [number, number, number], invert: boolean) => {
      const sculpt = sculptRef.current;
      if (!sculpt.sculpting || busy.current) return;
      busy.current = true;
      try {
        const reply = sessionSculpt({
          x: point[0],
          y: point[1],
          z: point[2],
          radius: sculpt.radius,
          strength: sculpt.strength,
          invert,
          brush: sculpt.brush,
        });
        if (reply.state) setScene(reply.state);
        if (reply.moved === 0) return;
        const id = reply.state?.sculptNode;
        if (id !== undefined) {
          const data = sessionGeometry(id);
          if (data.length >= 2 && surface.current) {
            const verts = data[0]!;
            const tris = data[1]!;
            surface.current.setMesh(
              id,
              new Float32Array(data.slice(2, 2 + verts * 3)),
              new Float32Array(data.slice(2 + verts * 3, 2 + verts * 6)),
              new Uint32Array(data.slice(2 + verts * 6, 2 + verts * 6 + tris * 3)),
            );
          }
        }
      } finally {
        busy.current = false;
      }
    },
    [],
  );

  // Attach the brush after the viewport exists: the surface owns pointer input,
  // and this keeps one handler rather than a second listener competing with it.
  useEffect(() => {
    const view = surface.current;
    if (!view) return;
    view.onDab = (point, invert) => dab(point, invert);
    return () => {
      if (view) view.onDab = undefined;
    };
  }, [dab, fatal]);

  /* ------------------------------------------------------------ commands */

  const runCommand = useCallback(
    async (line: string): Promise<string> => {
      const trimmed = line.trim();
      if (!trimmed) return '';
      history.current.push(trimmed);
      try {
        const reply = sessionCommand(trimmed);
        if (reply.state) accept(reply.state);
        if (reply.ok) return reply.output ?? '';
        return `error: ${reply.error ?? 'the command failed'}`;
      } catch (error) {
        return `error: ${error instanceof Error ? error.message : 'the core is unavailable'}`;
      }
    },
    [accept],
  );

  const newProject = useCallback(async () => {
    const fresh = await sessionNew('Untitled');
    loaded.current.clear();
    accept(fresh, fresh.selection !== null ? sessionInspector(fresh.selection) : undefined);
    setSavedAt(null);
    setPlaying(false);
    say('New project');
  }, [accept, say]);

  const save = useCallback(() => {
    const reply = sessionSave();
    if (!reply.ok || !reply.document || !reply.filename) {
      say(reply.error ?? 'the project could not be serialised');
      return;
    }
    download(reply.filename, reply.document);
    accept(sessionSaved());
    setSavedAt(clock());
    say(`Saved ${reply.filename}`);
  }, [accept, say]);

  const exportMesh = useCallback(
    (format: 'obj' | 'gltf') => {
      const id = sceneRef.current?.selection;
      if (id === null || id === undefined) {
        say('Select a mesh to export.');
        return;
      }
      const reply = sessionExport(id, format);
      if (!reply.ok || !reply.document || !reply.filename) {
        say(reply.error ?? 'the export failed');
        return;
      }
      download(reply.filename, reply.document);
      say(`Exported ${reply.filename}`);
    },
    [say],
  );

  const importFile = useCallback(
    async (file: File) => {
      const text = await file.text();
      const reply = sessionImport(file.name, text);
      if (!reply.ok) {
        say(reply.error ?? 'the file was refused');
        return;
      }
      if (reply.state) {
        accept(reply.state, reply.inspector);
      }
      setTab('assets');
      say(`Imported ${file.name}`);
    },
    [accept, say],
  );

  const openFile = useCallback(
    async (file: File) => {
      const text = await file.text();
      const reply = sessionOpen(text);
      if (!reply.ok) {
        say(reply.error ?? 'the project file was refused');
        return;
      }
      loaded.current.clear();
      if (reply.state) accept(reply.state, reply.inspector);
      setSavedAt(null);
      say(`Opened ${file.name}`);
    },
    [accept, say],
  );

  /* --------------------------------------------------------- hardware back */

  useEffect(() => {
    let stop: (() => void) | undefined;
    let disposed = false;
    void (async () => {
      try {
        const { App } = await import('@capacitor/app');
        const handle = await App.addListener('backButton', () => {
          // Back closes the nearest layer first; only the editor root leaves for
          // the menu. The app never exits from a hardware press here.
          if (drawer !== 'none') return setDrawer('none');
          if (fileMenu) return setFileMenu(false);
          if (sculpting) return setSculpting(false);
          onBack();
        });
        if (disposed) void handle.remove();
        else stop = () => void handle.remove();
      } catch {
        // The web build has no native back button; the browser owns history.
      }
    })();
    return () => {
      disposed = true;
      stop?.();
    };
  }, [drawer, fileMenu, sculpting, onBack]);

  /* ----------------------------------------------------------- shortcuts */

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (event.key === 'Escape') {
        if (fileMenu) setFileMenu(false);
        else if (sculpting) setSculpting(false);
        else onBack();
        return;
      }
      if (event.key.toLowerCase() === 'b' && !event.ctrlKey && !event.metaKey) {
        setSculpting((on) => !on);
        return;
      }
      if (!(event.ctrlKey || event.metaKey)) return;
      const key = event.key.toLowerCase();
      if (key === 's') {
        event.preventDefault();
        save();
      } else if (key === 'e') {
        event.preventDefault();
        exportMesh('gltf');
      } else if (key === 'n') {
        event.preventDefault();
        void newProject();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [exportMesh, fileMenu, newProject, onBack, save, sculpting]);

  const selection = scene?.selection ?? null;
  const name = scene?.name ?? 'Untitled';
  const dirty = scene?.dirty ?? false;
  const mode = sculpting ? 'sculpt' : 'select';

  const sculptTarget = useMemo(() => (scene && sculpting ? scene.sculptNode : null), [scene, sculpting]);

  // `FPS · Frame ms · Triangles · RAM MB`, refreshed from measured stats and
  // the 2 s RAM sample rather than a per-frame React state update.
  const hud = hudCells(stats, ram?.ramMb ?? null);

  const canvasMove = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (!sculpting) return;
    const rect = event.currentTarget.getBoundingClientRect();
    const px = (radius * rect.height) / (2 * Math.tan(0.4) * 9.4);
    setCursor({ x: event.clientX - rect.left, y: event.clientY - rect.top, px: Math.max(4, px) });
  };

  if (fatal) {
    return (
      <div className="editor fatal">
        <div className="fatal-card">
          <h1>The editor did not start</h1>
          <p>{fatal}</p>
          <button type="button" className="dock-action" onClick={onBack}>
            Back to main menu
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="editor">
      <input
        ref={importInput}
        type="file"
        accept=".obj,.gltf"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void importFile(file);
        }}
      />
      <input
        ref={openInput}
        type="file"
        accept="application/json,.json"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void openFile(file);
        }}
      />

      <header className="topbar">
        <button type="button" className="brand" onClick={() => setFileMenu(false)} aria-label="TSBE Studio">
          <Monogram />
          <span className="brand-word">TSBE</span>
          <span className="brand-sub">Studio</span>
        </button>

        <button type="button" className="bar-button back" onClick={onBack} title="Back to the launcher">
          <span aria-hidden="true">←</span> Home
        </button>

        <span className="shell-divider" aria-hidden="true" />

        <div className="menu-root">
          <button
            type="button"
            className="bar-button"
            aria-haspopup="menu"
            aria-expanded={fileMenu}
            onClick={() => setFileMenu((open) => !open)}
          >
            File
          </button>
          {fileMenu && (
            <>
              <div className="menu-scrim" onClick={() => setFileMenu(false)} />
              <div className="menu" role="menu" aria-label="File">
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); void newProject(); }}>
                  New project <kbd>Ctrl N</kbd>
                </button>
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); openInput.current?.click(); }}>
                  Open project… <kbd>Ctrl O</kbd>
                </button>
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); save(); }}>
                  Save project <kbd>Ctrl S</kbd>
                </button>
                <div className="menu-sep" />
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); importInput.current?.click(); }}>
                  Import OBJ / glTF…
                </button>
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); exportMesh('obj'); }}>
                  Export selection as OBJ
                </button>
                <button type="button" role="menuitem" onClick={() => { setFileMenu(false); exportMesh('gltf'); }}>
                  Export selection as glTF <kbd>Ctrl E</kbd>
                </button>
                <div className="menu-sep" />
                <p className="menu-note">
                  Import reads OBJ text and self-contained glTF. glTF with an external .bin is refused
                  by the core, which has no filesystem in the browser.
                </p>
              </div>
            </>
          )}
        </div>

        <div className="tool-group" role="group" aria-label="Tools">
          <button
            type="button"
            className="bar-button"
            data-active={!sculpting || undefined}
            onClick={() => setSculpting(false)}
            title="Select and transform"
          >
            Select
          </button>
          <button
            type="button"
            className="bar-button"
            data-active={sculpting || undefined}
            onClick={() => setSculpting(true)}
            title="Sculpt the selected mesh (B)"
          >
            Sculpt
          </button>
          <button
            type="button"
            className="bar-button"
            onClick={() => surface.current?.resetCamera()}
            title="Reset the camera"
          >
            Frame
          </button>
        </div>

        <span className="topbar-title">
          {name}
          {dirty && <i className="dirty" title="Unsaved changes" />}
          <small>{savedAt ? `saved ${savedAt}` : 'unsaved'}</small>
        </span>

        <span className="topbar-fill" />

        <button
          type="button"
          className="bar-button drawer-button hierarchy-toggle"
          data-active={drawer === 'hierarchy' || undefined}
          onClick={() => setDrawer((current) => (current === 'hierarchy' ? 'none' : 'hierarchy'))}
          aria-label="Toggle hierarchy"
        >
          <span className="drawer-glyph" aria-hidden="true">☰</span>
          <span className="drawer-label">Hierarchy</span>
        </button>
        <button
          type="button"
          className="bar-button drawer-button inspector-toggle"
          data-active={drawer === 'inspector' || undefined}
          onClick={() => setDrawer((current) => (current === 'inspector' ? 'none' : 'inspector'))}
          aria-label="Toggle inspector"
        >
          <span className="drawer-glyph" aria-hidden="true">▤</span>
          <span className="drawer-label">Inspector</span>
        </button>

        <button
          type="button"
          className="play-button"
          data-playing={playing || undefined}
          onClick={() => setPlaying((on) => !on)}
          aria-label={playing ? 'Pause camera preview' : 'Play camera preview'}
          title="Orbits the camera. This build has no game runtime, so nothing simulates."
        >
          {playing ? '❚❚' : '▶'}
          <span>{playing ? 'Pause' : 'Play'}</span>
        </button>

        <button
          type="button"
          className="bar-button settings-button"
          onClick={() => onNavigate('settings')}
          aria-label="Settings"
          title="Settings"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true" className="bar-icon">
            <path d="M12 15.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4Zm8-3.2-2.1-.6-.8-1.9 1-1.9-1.7-1.7-1.9 1-1.9-.8L12 4l-.6 2.1-1.9.8-1.9-1L5.9 7.6l1 1.9-.8 1.9L4 12l.6 2.1.8 1.9-1 1.9 1.7 1.7 1.9-1 1.9.8L12 20l.6-2.1 1.9-.8 1.9 1 1.7-1.7-1-1.9.8-1.9Z" />
          </svg>
        </button>
        <ProfileChip device={device} />

      </header>

      <main className="dock" data-mode={mode} data-drawer={drawer === 'none' ? undefined : drawer}>
        {drawer !== 'none' && (
          <button type="button" className="drawer-scrim" aria-label="Close panel" onClick={() => setDrawer('none')} />
        )}
        <Hierarchy
          state={scene ?? EMPTY}
          onSelect={(id) => {
            const reply = sessionSelect(id);
            accept(reply.state, reply.inspector);
            if (drawer === 'hierarchy') setDrawer('none');
          }}
          onAdd={(kind: NodeKind) => {
            const reply = sessionAdd(kind);
            accept(reply.state, reply.inspector);
          }}
          onRemove={(id) => {
            const reply = sessionRemove(id);
            accept(reply.state, reply.inspector);
            loaded.current.delete(id);
          }}
          onVisible={(id, visible) => {
            const reply = sessionVisible(id, visible);
            accept(reply.state);
          }}
        />

        <section className="viewport" aria-label="3D viewport">
          <canvas
            ref={canvas}
            className="viewport-canvas"
            aria-label="Scene viewport"
            onPointerMove={canvasMove}
            onPointerLeave={() => setCursor(null)}
          />
          {cursor && (
            <span
              className="brush-ring"
              style={{ left: cursor.x, top: cursor.y, width: cursor.px * 2, height: cursor.px * 2 }}
              aria-hidden="true"
            />
          )}
          <div className="viewport-head">
            <span className="viewport-chip">{sculpting ? `Sculpt · ${brush}` : 'Viewport'}</span>
            <span
              className="viewport-chip viewport-hud"
              role="status"
              aria-label="Viewport performance"
              title={ram && ram.source !== 'none' ? `RAM: ${ram.label}` : 'RAM is not exposed by this host'}
            >
              <span>{hud.fps}</span>
              <span aria-hidden="true">·</span>
              <span>{hud.frame}</span>
              <span aria-hidden="true">·</span>
              <span>{hud.triangles}</span>
              <span aria-hidden="true">·</span>
              <span data-field="ram">{hud.ram}</span>
            </span>
            <span className="viewport-chip viewport-chip--api">WebGL2</span>
          </div>

          {sculpting && (
            <div className="brush-bar" role="toolbar" aria-label="Brush">
              <div className="brush-types">
                {BRUSHES.map((item) => (
                  <button
                    key={item}
                    type="button"
                    className="brush-type"
                    data-active={brush === item || undefined}
                    onClick={() => setBrush(item)}
                  >
                    {item}
                  </button>
                ))}
              </div>
              <label className="brush-slider">
                <span>Radius</span>
                <input
                  type="range"
                  min={0.1}
                  max={2.5}
                  step={0.05}
                  value={radius}
                  onChange={(event) => setRadius(Number(event.target.value))}
                />
                <output>{radius.toFixed(2)}</output>
              </label>
              <label className="brush-slider">
                <span>Strength</span>
                <input
                  type="range"
                  min={0.05}
                  max={1}
                  step={0.05}
                  value={strength}
                  onChange={(event) => setStrength(Number(event.target.value))}
                />
                <output>{strength.toFixed(2)}</output>
              </label>
              <button
                type="button"
                className="bar-button"
                onClick={() => {
                  const reply = sessionUndo();
                  if (!reply.ok) {
                    say(reply.error ?? 'nothing to undo');
                    return;
                  }
                  if (reply.state) accept(reply.state);
                  if (reply.state) {
                    const id = reply.state.sculptNode;
                    const data = sessionGeometry(id);
                    if (data.length >= 2 && surface.current) {
                      const verts = data[0]!;
                      const tris = data[1]!;
                      surface.current.setMesh(
                        id,
                        new Float32Array(data.slice(2, 2 + verts * 3)),
                        new Float32Array(data.slice(2 + verts * 3, 2 + verts * 6)),
                        new Uint32Array(data.slice(2 + verts * 6, 2 + verts * 6 + tris * 3)),
                      );
                    }
                  }
                }}
              >
                Undo stroke
              </button>
            </div>
          )}

          <span className="viewport-hint">
            {sculpting ? 'Drag on the mesh to sculpt · shift-drag inverts' : viewportHint()}
          </span>
        </section>

        <Inspector
          value={inspector}
          onTransform={(values) => {
            if (selection === null) return;
            const reply = sessionTransform(selection, values);
            if (reply.ok) {
              accept(reply.state, reply.inspector);
            }
          }}
          onMaterial={(hex, metallic, roughness) => {
            if (selection === null) return;
            const reply = sessionMaterial(selection, hex, metallic, roughness);
            if (reply.ok) accept(reply.state, reply.inspector);
            else say(reply.error ?? 'the material was refused');
          }}
          onFocusSculpt={() => {
            if (selection !== null) {
              setSculpting(true);
              setTab('console');
            }
          }}
          sculptTarget={sculptTarget}
        />

        <BottomDock
          tab={tab}
          onTab={setTab}
          state={scene ?? EMPTY}
          stats={stats}
          profile={profile}
          gpu={gpu}
          ram={ram}
          budget={budget}
          history={history.current}
          onCommand={runCommand}
          audio={audio}
        />
      </main>

      <StatusBar
        page="editor"
        stats={stats}
        device={device}
        core={fatal ? 'offline' : 'wasm'}
        detail={sculpting ? `sculpt · ${brush}` : 'select'}
      />

      {notice && (
        <div className="toast" role="status">
          {notice}
        </div>
      )}
    </div>
  );
}

const EMPTY: SceneState = {
  name: 'Untitled',
  dirty: false,
  selection: null,
  nodes: [],
  logs: [],
  assets: [],
  sculptNode: 0,
};

export { BOTTOM_TABS };
