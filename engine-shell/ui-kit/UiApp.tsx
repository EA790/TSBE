/**
 * The UI route.
 *
 * Two halves, one rule. The realm is real: its data comes from Rust and every
 * control sends a command back. The kit below is a static style bench for the
 * same primitives, so the visual language can be inspected without inventing
 * game state in React.
 */
import { useCallback, useEffect, useState } from 'react';
import {
  currentMode, initCore, isUiError, uiCommand, uiSurface,
  type CoreMode, type UiSurface,
} from '../core-bridge';
import { SurfaceView } from './SurfaceView';
import { UxDemo } from './ux/demo';
import {
  Alert, Badge, Button, Card, Chip, Header, Panel, Progress, SearchBar, Slider,
  Stat, Switch, Table, Tabs, Toast,
} from './components/primitives';

const QUIET = () => undefined;

export function UiApp() {
  const [mode, setMode] = useState<CoreMode>('demo');
  const [surface, setSurface] = useState<UiSurface | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const loaded = await initCore();
      if (!alive) return;
      setMode(loaded);
      try {
        const state = await uiSurface();
        if (alive) setSurface(state);
      } catch (problem) {
        if (alive) setError(problem instanceof Error ? problem.message : String(problem));
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  const run = useCallback(async (command: string, arg = '') => {
    setBusy(true);
    setNotice(null);
    try {
      const result = await uiCommand(command, arg);
      if (isUiError(result)) {
        setNotice(result.error);
      } else {
        setSurface(result);
      }
    } catch (problem) {
      setNotice(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  }, []);

  return (
    <main className="shell ui-shell">
      <header>
        <p className="eyebrow">TSBE interface</p>
        <h1>React surface, Rust realm</h1>
        <p className="lede">
          The provinces, treasury and chronicle below are produced by the Rust core. These controls
          send a command and render whatever surface comes back — no simulation lives in a component.
        </p>
        <div className="ui-shell-links">
          <Badge id="backend" label={mode.toUpperCase()} tone={mode === 'demo' ? 'warn' : 'good'} />
          <a href="./index.html">Game</a>
          <a href="./engine.html">Engine console</a>
          <a href="./studio.html">Studio</a>
        </div>
      </header>

      {error && (
        <Alert id="backend-error" label="Core unavailable" tone="bad">
          {error}. Build the module with <code>sh _engine/TSBE/core-rust/scripts/build-wasm.sh</code>.
        </Alert>
      )}

      {surface ? (
        <SurfaceView surface={surface} busy={busy} notice={notice} onCommand={(command, arg) => void run(command, arg)} />
      ) : (
        !error && <p className="hint">Loading the realm from the core…</p>
      )}

      <section aria-labelledby="kit">
        <h2 id="kit">React kit</h2>
        <p className="hint">
          The same presentational primitives, rendered with fixed data. The catalogue checks every
          one of the fifty components and fifteen menus by server-rendering it.
        </p>

        <div className="ui-grid kit-grid">
          <Card id="kit-actions" label="Actions">
            <Button id="kit-save" label="Save realm" onCommand={QUIET} />
            <Button id="kit-delete" label="Abandon" variant="danger" disabled onCommand={QUIET} />
          </Card>

          <Card id="kit-controls" label="Controls">
            <Slider id="kit-volume" label="Volume" value={62} onCommand={QUIET} />
            <Switch id="kit-music" label="Music" checked onCommand={QUIET} />
            <Chip id="kit-filter" label="Coastal" selected onCommand={QUIET} />
          </Card>

          <Card id="kit-progress" label="Progress">
            <Progress id="kit-siege" label="Siege" value={68} />
            <div className="kit-row">
              <Badge id="kit-good" label="Stable" tone="good" />
              <Badge id="kit-warn" label="Unrest" tone="warn" />
            </div>
          </Card>

          <Card id="kit-search" label="Search">
            <SearchBar id="kit-search-field" label="Find a province" value="Uruk" onCommand={QUIET} />
          </Card>
        </div>

        <Panel id="kit-ledger" label="Ledger">
          <Tabs
            id="kit-tabs"
            label="Ledger sections"
            active="treasury"
            onCommand={QUIET}
            tabs={[
              { id: 'treasury', label: 'Treasury' },
              { id: 'army', label: 'Army' },
            ]}
          />
          <Table
            id="kit-table"
            label="Treasury ledger"
            columns={['Province', 'Gold', 'Unrest']}
            rows={[['Ashur', '120', '8%'], ['Uruk', '80', '22%'], ['Nineveh', '95', '41%']]}
          />
        </Panel>

        <div className="ui-grid kit-grid">
          <Stat id="kit-stat" label="Treasury" value="295 gold" delta="+35 / turn" />
          <Toast id="kit-toast" label="Realm saved" tone="good" onCommand={QUIET} />
          <Header id="kit-header" label="Court of Ashur"><Badge id="kit-season" label="Winter" /></Header>
        </div>
      </section>

      <UxDemo />

      <footer>
        <p>Core: Rust (200+ features) · UI: React · Packaging: Tauri · Mode: {currentMode()}</p>
      </footer>
    </main>
  );
}
