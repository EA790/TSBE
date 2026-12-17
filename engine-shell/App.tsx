/**
 * Engine console.
 *
 * The engine's own React interface. It reports the Rust core's state, runs the
 * navmesh, and shows paths. It sends commands and renders results; every
 * calculation happens in Rust.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  coreVersion,
  currentMode,
  decide,
  gridPath,
  initCore,
  navmeshPath,
  runAll,
  type CoreMode,
  type FeatureReport,
} from './core-bridge';

const MAP = [
  '............',
  '............',
  '....#...#...',
  '....#...#...',
  '....#...#...',
  '............',
  '............',
].join('\n');

export function App() {
  const [mode, setMode] = useState<CoreMode>('demo');
  const [version, setVersion] = useState('unknown');
  const [reports, setReports] = useState<FeatureReport[]>([]);
  const [polygons, setPolygons] = useState<number | null>(null);
  const [path, setPath] = useState<[number, number, number][] | null>(null);
  const [grid, setGrid] = useState<[number, number][] | null>(null);
  const [choice, setChoice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const loaded = await initCore();
      if (!alive) return;
      setMode(loaded);
      setVersion(coreVersion());
      const result = await runAll();
      if (alive) setReports(result);
    })();
    return () => {
      alive = false;
    };
  }, []);

  const total = useMemo(() => reports.reduce((sum, r) => sum + r.checks, 0), [reports]);
  const failing = useMemo(() => reports.filter((r) => !r.ok).length, [reports]);

  const runNavmesh = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const result = await navmeshPath(MAP, [0.5, 0.5], [11.5, 6.5]);
      setPolygons(result.polygons);
      setPath(result.path);
      const direct = await gridPath(MAP, [0, 0], [11, 6]);
      setGrid(direct.path);
      const decision = await decide(0.9, 0.1);
      setChoice(decision.choice);
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  }, []);

  return (
    <main className="shell">
      <header>
        <p className="eyebrow">TSBE engine console</p>
        <h1>Rust core, React surface</h1>
        <p className="lede">
          Physics, navigation, rendering and AI run in Rust. This page sends commands and draws the
          answers — it does no simulation of its own.
        </p>
        <dl className="status">
          <div>
            <dt>Backend</dt>
            <dd className={mode}>{mode.toUpperCase()}</dd>
          </div>
          <div>
            <dt>Core</dt>
            <dd>v{version}</dd>
          </div>
          <div>
            <dt>Assertions</dt>
            <dd>
              {total} run · {failing === 0 ? 'all passing' : `${failing} failing`}
            </dd>
          </div>
        </dl>
      </header>

      {mode === 'demo' && (
        <p className="notice">
          No Rust backend is loaded, so the numbers below are placeholders. Build the module with{' '}
          <code>sh _engine/TSBE/core-rust/scripts/build-wasm.sh</code> to run the real core.
        </p>
      )}

      <section aria-labelledby="features">
        <h2 id="features">Subsystems</h2>
        <ul className="features">
          {reports.map((report) => (
            <li key={`${report.id}-${report.key}`} className={report.ok ? 'ok' : 'bad'}>
              <span className="dot" aria-hidden="true" />
              <strong>{report.name}</strong>
              <span className="tag">{report.id > 0 ? `#${report.id} · ${report.group}` : report.group}</span>
              {report.api.length > 0 && <span className="api">{report.api.join(' · ')}</span>}
              <span className="checks">{report.checks} checks</span>
              {report.failures.length > 0 && <em>{report.failures.join('; ')}</em>}
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="probe">
        <h2 id="probe">Navmesh probe</h2>
        <p className="hint">
          A 12×7 room split by two walls with doorways. Recast builds the polygons; A* walks the
          polygon graph.
        </p>
        <button type="button" onClick={() => void runNavmesh()} disabled={busy}>
          {busy ? 'Querying core…' : 'Run navmesh query'}
        </button>
        {error && <p className="notice bad">{error}</p>}

        {polygons !== null && (
          <div className="results">
            <p>
              <strong>{polygons}</strong> navmesh polygons built
            </p>
            <p>
              Navmesh path: <strong>{path ? `${path.length} waypoints` : 'no route'}</strong>
            </p>
            <p>
              Grid path: <strong>{grid ? `${grid.length} cells` : 'no route'}</strong>
            </p>
            <p>
              AI choice: <strong>{choice ?? 'none'}</strong>
            </p>
            {path && (
              <svg viewBox="-1 -1 14 9" className="map" role="img" aria-label="Navmesh route over the room">
                <rect x="0" y="0" width="12" height="7" className="floor" />
                {MAP.split('\n').map((row, y) =>
                  [...row].map((cell, x) =>
                    cell === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" className="wall" /> : null,
                  ),
                )}
                <polyline
                  points={path.map((p) => `${p[0]},${p[2]}`).join(' ')}
                  className="route"
                />
                {path.map((p, i) => (
                  <circle key={i} cx={p[0]} cy={p[2]} r="0.16" className="waypoint" />
                ))}
              </svg>
            )}
          </div>
        )}
      </section>

      <footer>
        <p>
          Core: Rust (200+ features) · UI: React · Packaging: Tauri · Mode:{' '}
          {currentMode()}
        </p>
      </footer>
    </main>
  );
}
