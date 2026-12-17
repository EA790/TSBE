/**
 * The bottom dock: console, assets, terminal, script and profiler.
 *
 * Each tab reads Rust. The console shows the session log, the asset browser the
 * import records, the terminal runs `Session::run_command`, and the profiler
 * turns measured frame samples into percentiles in `profiler::Capture` rather
 * than averaging them in JavaScript. The script tab sends the same console
 * commands one line at a time, so it cannot do anything the terminal cannot.
 */
import { useEffect, useRef, useState } from 'react';
import type { StudioAudio } from '../../core-bridge';
import type { AssetRow, LogLine, ProfileState, SceneState } from '../../studio-bridge';
import type { WorldStats } from './scene3d';
import { AudioPanel } from './AudioPanel';
import { formatRam, type RamReading } from './memory';

export type BottomTab = 'console' | 'assets' | 'terminal' | 'script' | 'audio' | 'profiler';

export const BOTTOM_TABS: { id: BottomTab; label: string }[] = [
  { id: 'console', label: 'Console' },
  { id: 'assets', label: 'Assets' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'script', label: 'Script' },
  { id: 'audio', label: 'Audio' },
  { id: 'profiler', label: 'Profiler' },
];

const LEVEL_TONE: Record<LogLine['level'], string> = {
  info: '',
  warn: 'warn',
  error: 'bad',
};

function Console({ logs }: { logs: LogLine[] }) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    end.current?.scrollIntoView({ block: 'end' });
  }, [logs.length]);
  return (
    <div className="console" role="log" aria-label="Console output">
      {logs.length === 0 && <p className="dock-empty">No log lines yet.</p>}
      {logs.map((line, index) => (
        <div className="console-line" key={`${index}-${line.text}`} data-tone={LEVEL_TONE[line.level] || undefined}>
          <span className="console-level">{line.level}</span>
          <span className="console-text">{line.text}</span>
        </div>
      ))}
      <div ref={end} />
    </div>
  );
}

function Assets({ assets, onPick }: { assets: AssetRow[]; onPick: (name: string) => void }) {
  if (assets.length === 0) {
    return (
      <div className="asset-browser">
        <p className="dock-empty">
          No imports yet. Use File → Import to load an .obj or a self-contained .gltf.
        </p>
      </div>
    );
  }
  return (
    <div className="asset-browser">
      <table className="studio-table asset-table">
        <thead>
          <tr>
            <th scope="col">Name</th>
            <th scope="col">Type</th>
            <th scope="col">Vertices</th>
            <th scope="col">Faces</th>
          </tr>
        </thead>
        <tbody>
          {assets.map((asset) => (
            <tr key={asset.name} onClick={() => onPick(asset.name)} tabIndex={0}>
              <td>{asset.name}</td>
              <td>
                <span className="pill">{asset.kind}</span>
              </td>
              <td>{asset.verts.toLocaleString()}</td>
              <td>{asset.faces.toLocaleString()}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Terminal({
  onCommand,
  history,
}: {
  onCommand: (line: string) => Promise<string>;
  history: string[];
}) {
  const [lines, setLines] = useState<{ text: string; tone?: 'bad' }[]>([]);
  const [input, setInput] = useState('');
  const [cursor, setCursor] = useState(history.length);
  const end = useRef<HTMLDivElement>(null);

  useEffect(() => {
    end.current?.scrollIntoView({ block: 'end' });
  }, [lines.length]);

  const run = async () => {
    const line = input.trim();
    if (!line) return;
    setInput('');
    setCursor(history.length + 1);
    if (line === 'clear') {
      setLines([]);
      return;
    }
    const output = await onCommand(line);
    setLines((current) => [
      ...current,
      { text: `> ${line}` },
      ...output.split('\n').filter(Boolean).map((text) => ({ text, tone: undefined })),
    ]);
  };

  return (
    <div className="terminal">
      <div className="terminal-out" role="log" aria-label="Terminal output">
        {lines.length === 0 && (
          <p className="dock-empty">
            Studio console. Try <code>scene</code>, <code>stats</code>, <code>sculpt 0 0 1 0.8 0.6 draw</code>{' '}
            or <code>help</code>.
          </p>
        )}
        {lines.map((line, index) => (
          <div key={index} className="terminal-line" data-tone={line.tone}>
            {line.text}
          </div>
        ))}
        <div ref={end} />
      </div>
      <form
        className="terminal-input"
        onSubmit={(event) => {
          event.preventDefault();
          void run();
        }}
      >
        <span aria-hidden="true">›</span>
        <input
          value={input}
          placeholder="command"
          aria-label="Command"
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          onChange={(event) => setInput(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'ArrowUp' && history.length) {
              event.preventDefault();
              const at = Math.max(0, Math.min(history.length - 1, cursor - 1));
              setCursor(at);
              setInput(history[at] ?? '');
            }
            if (event.key === 'ArrowDown' && history.length) {
              event.preventDefault();
              const at = Math.min(history.length, cursor + 1);
              setCursor(at);
              setInput(history[at] ?? '');
            }
          }}
        />
        <button type="submit" className="dock-action">
          Run
        </button>
      </form>
    </div>
  );
}

const SCRIPT_EXAMPLE = `# Studio console script
# One command per line. Lines starting with # are ignored.
scene
select Cube
move 0 1 0
scale 1 1 1
sculpt 0 1 2 0.9 0.5 draw
stats`;

function Script({ onCommand }: { onCommand: (line: string) => Promise<string> }) {
  const [source, setSource] = useState(SCRIPT_EXAMPLE);
  const [output, setOutput] = useState<{ line: string; text: string; ok: boolean }[]>([]);
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    const lines = source.split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith('#'));
    const results: { line: string; text: string; ok: boolean }[] = [];
    for (const line of lines) {
      const text = await onCommand(line);
      results.push({ line, text, ok: !text.startsWith('error:') });
    }
    setOutput(results);
    setBusy(false);
  };

  return (
    <div className="script">
      <div className="script-editor">
        <div className="script-bar">
          <span className="dock-foot-note">Studio console language · evaluated by the Rust session</span>
          <button type="button" className="dock-action" disabled={busy} onClick={() => void run()}>
            {busy ? 'Running…' : 'Run script'}
          </button>
        </div>
        <textarea
          value={source}
          onChange={(event) => setSource(event.target.value)}
          aria-label="Script"
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          wrap="off"
        />
      </div>
      <div className="script-out" role="log" aria-label="Script output">
        {output.length === 0 && <p className="dock-empty">Run the script to see each command's result.</p>}
        {output.map((row, index) => (
          <div key={index} className="script-row" data-tone={row.ok ? undefined : 'bad'}>
            <code>{row.line}</code>
            <span>{row.text || 'ok'}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

export function Profiler({
  stats,
  profile,
  gpu,
  ram,
  budget,
}: {
  stats: WorldStats | null;
  profile: ProfileState | null;
  gpu: string;
  /** Current app RAM reading; `ramMb` is null when this host exposes none. */
  ram: RamReading | null;
  budget: number | null;
}) {
  const running = stats && stats.fps > 0;
  return (
    <div className="profiler">
      <div className="profiler-grid">
        <div className="meter">
          <span>Frame rate</span>
          <strong>{running ? `${stats.fps} fps` : '—'}</strong>
          <small>{running ? `${stats.frameMs} ms median` : 'waiting for a frame'}</small>
          <div className="meter-bar">
            <i style={{ width: `${running ? Math.min(100, (stats.fps / 144) * 100) : 0}%` }} />
          </div>
        </div>
        <div className="meter">
          <span>Frame time</span>
          <strong>{profile ? `${profile.p50} ms` : '—'}</strong>
          <small>
            {profile ? `p95 ${profile.p95} ms · worst ${profile.worst} ms` : 'captured in Rust'}
          </small>
          <div className="meter-bar">
            <i
              data-tone={profile && profile.misses > 0 ? 'warn' : undefined}
              style={{ width: `${profile ? Math.min(100, (profile.p50 / 33.3) * 100) : 0}%` }}
            />
          </div>
        </div>
        <div className="meter">
          <span>Missed budgets</span>
          <strong>{profile ? profile.misses : '—'}</strong>
          <small>{profile ? `of ${profile.samples} samples over ${profile.budget} ms` : 'no samples yet'}</small>
          <div className="meter-bar">
            <i
              data-tone="warn"
              style={{ width: `${profile && profile.samples ? Math.min(100, (profile.misses / profile.samples) * 100) : 0}%` }}
            />
          </div>
        </div>
        <div className="meter">
          <span>Triangles</span>
          <strong>{stats ? stats.triangles.toLocaleString() : '—'}</strong>
          <small>{stats ? `${stats.draws} draws in this frame` : 'measured from the viewport'}</small>
          <div className="meter-bar">
            <i
              style={{
                width: `${budget && stats ? Math.min(100, (stats.triangles / budget) * 100) : 0}%`,
              }}
            />
          </div>
        </div>
      </div>

      <dl className="profiler-facts">
        <dt>GPU</dt>
        <dd>{gpu || 'not reported by this browser'}</dd>
        <dt>Budget</dt>
        <dd>{budget ? `${budget.toLocaleString()} triangles / frame` : 'no device profile'}</dd>
        <dt>RAM</dt>
        <dd>
          {ram && ram.ramMb !== null ? `${formatRam(ram.ramMb)} — ${ram.label}` : 'not exposed by this host'}
        </dd>
        <dt>Overlay</dt>
        <dd>
          <code>{profile ? profile.overlay : '—'}</code>
        </dd>
      </dl>
      <p className="dock-foot-note profiler-note">
        Percentiles are computed by <code>profiler::Capture</code> from frame times measured in this
        viewport. RAM is the memory this app is using right now: the process RSS read by the desktop
        shell (sysinfo) or Android plugin, otherwise the JS heap plus the wasm heap the Rust core
        reports — never <code>navigator.deviceMemory</code>, which is installed RAM. The GPU name
        comes from the WebGL debug renderer string. No driver counters are read.
      </p>
    </div>
  );
}

export function BottomDock({
  tab,
  onTab,
  state,
  stats,
  profile,
  gpu,
  ram,
  budget,
  history,
  onCommand,
  audio,
}: {
  tab: BottomTab;
  onTab: (tab: BottomTab) => void;
  state: SceneState;
  stats: WorldStats | null;
  profile: ProfileState | null;
  gpu: string;
  ram: RamReading | null;
  budget: number | null;
  history: string[];
  onCommand: (line: string) => Promise<string>;
  audio: StudioAudio | null;
}) {
  return (
    <section className="bottom" aria-label="Console and assets">
      <div className="dock-tabs" role="tablist" aria-label="Bottom panels">
        {BOTTOM_TABS.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={tab === item.id}
            className="dock-tab"
            onClick={() => onTab(item.id)}
          >
            {item.label}
            {item.id === 'assets' && state.assets.length > 0 && (
              <span className="tab-count">{state.assets.length}</span>
            )}
          </button>
        ))}
        <span className="dock-tabs-fill" />
        <span className="dock-foot-note">{state.logs.length} log lines</span>
      </div>
      <div className="bottom-body" role="tabpanel">
        {tab === 'console' && <Console logs={state.logs} />}
        {tab === 'assets' && <Assets assets={state.assets} onPick={() => undefined} />}
        {tab === 'terminal' && <Terminal onCommand={onCommand} history={history} />}
        {tab === 'script' && <Script onCommand={onCommand} />}
        {tab === 'audio' && <AudioPanel audio={audio} onBack={() => onTab('console')} embedded />}
        {tab === 'profiler' && (
          <Profiler stats={stats} profile={profile} gpu={gpu} ram={ram} budget={budget} />
        )}
      </div>
    </section>
  );
}
