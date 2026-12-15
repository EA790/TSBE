/**
 * Renders the realm surface Rust sends.
 *
 * There is no model here: the turn, treasury, unrest and log all arrive in the
 * `surface` prop. `onCommand` is the only way out. That is why this component
 * can be checked by server-rendering it — it is a function of its props.
 */
import type { UiSurface } from '../core-bridge';
import {
  Badge, Button, Card, Divider, Header, List, MenuSurface, Panel, Stat, Toast,
} from './components/primitives';

export interface SurfaceViewProps {
  surface: UiSurface;
  busy?: boolean;
  notice?: string | null;
  onCommand: (command: string, arg?: string) => void;
}

const month = (turn: number): string => ['Nisan', 'Ayar', 'Simanu', 'Dumuzu'][(turn - 1) % 4] ?? 'Nisan';

export function SurfaceView({ surface, busy = false, notice, onCommand }: SurfaceViewProps) {
  const selected = surface.provinces.find((province) => province.id === surface.selected);
  const unrest = surface.provinces.reduce((sum, province) => sum + province.unrest, 0) / Math.max(1, surface.provinces.length);

  return (
    <div className="realm" data-ui="surface">
      <Header id="realm-head" label={selected ? `The court of ${selected.name}` : 'The court'}>
        <Badge id="turn" label={`Turn ${surface.turn} · ${month(surface.turn)}`} />
      </Header>

      <div className="ui-grid realm-stats">
        <Stat id="treasury" label="Treasury" value={`${surface.gold} gold`} />
        <Stat id="unrest" label="Mean unrest" value={`${unrest.toFixed(1)}%`} />
        <Stat id="provinces" label="Provinces" value={String(surface.provinces.length)} />
      </div>

      <Panel id="provinces" label="Provinces" className="realm-provinces">
        <List
          id="province"
          label="Choose a province"
          active={surface.selected ?? undefined}
          onCommand={(command) => onCommand('select', String(command.value))}
          items={surface.provinces.map((province) => ({
            id: province.id,
            label: province.name,
            detail: `${province.unrest.toFixed(0)} unrest · ${province.income} gold`,
          }))}
        />
      </Panel>

      <Card id="orders" label="Orders">
        <div className="realm-actions">
          <Button id="end-turn" label="End turn" onCommand={(command) => onCommand(command.id)} disabled={busy} />
          <Button id="levy" label="Levy tax" variant="quiet" onCommand={(command) => onCommand(command.id)} disabled={busy} />
          <Button id="relieve" label="Relieve unrest" variant="quiet" onCommand={(command) => onCommand(command.id)} disabled={busy || surface.gold < 40} />
          <Button id="menu" label="Court menu" variant="quiet" onCommand={() => onCommand('menu')} disabled={busy} />
        </div>
        {notice && <Toast id="notice" label={notice} tone="bad" />}
      </Card>

      {surface.menu && (
        <MenuSurface
          id="court-menu"
          label="Commands"
          variant="side-sheet"
          rows={[
            { id: 'end-turn', label: 'End turn', shortcut: 'E' },
            { id: 'levy', label: 'Levy tax', shortcut: 'L' },
            { id: 'relieve', label: 'Relieve unrest', shortcut: 'R', disabled: surface.gold < 40 },
            { id: 'menu', label: 'Close menu' },
          ]}
          onCommand={(command) => onCommand(String(command.value))}
        />
      )}

      <Divider id="log-rule" />
      <Panel id="log" label="Chronicle">
        <ol className="realm-log">
          {surface.log.map((line, index) => <li key={`${index}-${line}`}>{line}</li>)}
        </ol>
      </Panel>
    </div>
  );
}
