/**
 * The 15 menu features, rewritten as React.
 *
 * A menu is a data-driven surface: Rust decides which rows exist, which are
 * disabled and which command each row sends. These components render that list
 * and forward the chosen row. The only local state is what the browser owns for
 * a native `<details>` element, which keeps the components presentational.
 */
import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { IconButton, MenuSurface, Tabs, type MenuRow } from '../components/primitives';

export type Check = (label: string, pass: boolean) => void;

export interface MenuFeature {
  id: number;
  key: string;
  name: string;
  group: 'menus';
  api: readonly string[];
  contract: 'paint+input';
  check(c: Check): void;
}

const noop = () => undefined;

const COURT: readonly MenuRow[] = [
  { id: 'court', label: 'Hold court', shortcut: 'C' },
  { id: 'audience', label: 'Grant audience', shortcut: 'A' },
  { id: 'dismiss', label: 'Dismiss petitioners', disabled: true },
];

const ARMY: readonly MenuRow[] = [
  { id: 'muster', label: 'Muster levies', shortcut: 'M' },
  { id: 'march', label: 'March north', shortcut: 'N' },
  { id: 'siege', label: 'Besiege Uruk' },
];

const TREASURY: readonly MenuRow[] = [
  { id: 'tax', label: 'Levy tax', shortcut: 'T' },
  { id: 'build', label: 'Fund granary' },
  { id: 'audit', label: 'Audit ledgers', checked: true },
];

export function DropdownMenu(props: { onCommand?: typeof noop }) {
  return <MenuSurface id="dropdown" label="Court" rows={COURT} variant="dropdown" onCommand={props.onCommand} />;
}

export function FloatingMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="floating"
      label="Edit"
      variant="floating"
      onCommand={props.onCommand}
      rows={[
        { id: 'cut', label: 'Cut', shortcut: '⌘X' },
        { id: 'copy', label: 'Copy', shortcut: '⌘C' },
        { id: 'paste', label: 'Paste', shortcut: '⌘V' },
      ]}
    />
  );
}

export function ContextMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="context"
      label="Province actions"
      variant="context"
      onCommand={props.onCommand}
      rows={[
        { id: 'rename', label: 'Rename province' },
        { id: 'govern', label: 'Appoint governor' },
        { id: 'raze', label: 'Raze settlement' },
      ]}
    />
  );
}

export function Popover(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="popover"
      label="Unit details"
      variant="popover"
      onCommand={props.onCommand}
      rows={[
        { id: 'stats', label: 'Open stats' },
        { id: 'disband', label: 'Disband unit' },
      ]}
    />
  );
}

export function BottomSheet(props: { onCommand?: typeof noop }) {
  return <MenuSurface id="sheet" label="Share realm" rows={COURT} variant="bottom-sheet" onCommand={props.onCommand} />;
}

export function SideSheet(props: { onCommand?: typeof noop }) {
  return <MenuSurface id="side-sheet" label="Sections" rows={[...COURT, ...ARMY]} variant="side-sheet" onCommand={props.onCommand} />;
}

export function MegaMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="mega"
      label="All sections"
      variant="mega"
      onCommand={props.onCommand}
      rows={[
        { id: 'realm', label: 'Realm' },
        { id: 'army', label: 'Army' },
        { id: 'diplomacy', label: 'Diplomacy' },
        { id: 'academy', label: 'Academy' },
        { id: 'archive', label: 'Archive' },
      ]}
    />
  );
}

export function FullScreenMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="full"
      label="Paused"
      variant="full-screen"
      onCommand={props.onCommand}
      rows={[
        { id: 'continue', label: 'Continue' },
        { id: 'new', label: 'New campaign' },
        { id: 'settings', label: 'Settings' },
        { id: 'quit', label: 'Quit to title' },
      ]}
    />
  );
}

export function RadialMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="radial"
      label="Orders"
      variant="radial"
      onCommand={props.onCommand}
      rows={[
        { id: 'attack', label: 'Attack' },
        { id: 'defend', label: 'Defend' },
        { id: 'retreat', label: 'Retreat' },
        { id: 'hold', label: 'Hold position' },
      ]}
    />
  );
}

export function AccordionMenu(props: { onCommand?: typeof noop }) {
  return <MenuSurface id="accordion-menu" label="Government" rows={[...COURT, ...TREASURY]} variant="accordion" onCommand={props.onCommand} />;
}

export function TreeMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="tree-menu"
      label="Dynasty"
      variant="tree"
      onCommand={props.onCommand}
      rows={[
        { id: 'house', label: 'House of Ashur' },
        { id: 'bel', label: 'Bel, heir' },
        { id: 'nabu', label: 'Nabu, second son' },
      ]}
    />
  );
}

export function TabbedMenu(props: { onCommand?: typeof noop }) {
  return (
    <div data-ui="tabbed-menu">
      <Tabs
        id="tabbed-menu"
        label="Ledger"
        active="court"
        onCommand={props.onCommand}
        tabs={[
          { id: 'court', label: 'Court' },
          { id: 'army', label: 'Army' },
        ]}
      />
      <MenuSurface id="tabbed-menu.body" label="Entries" rows={COURT} variant="tabbed" onCommand={props.onCommand} />
    </div>
  );
}

export function Ribbon(props: { onCommand?: typeof noop }) {
  return <MenuSurface id="ribbon" label="Commands" rows={[...COURT, ...ARMY]} variant="ribbon" onCommand={props.onCommand} />;
}

export function PieMenu(props: { onCommand?: typeof noop }) {
  return (
    <MenuSurface
      id="pie"
      label="Build"
      variant="pie"
      onCommand={props.onCommand}
      rows={[
        { id: 'granary', label: 'Granary' },
        { id: 'barracks', label: 'Barracks' },
        { id: 'temple', label: 'Temple' },
      ]}
    />
  );
}

export function Hamburger(props: { onCommand?: typeof noop }) {
  return (
    <div data-ui="hamburger">
      <IconButton id="menu" label="Menu" onCommand={props.onCommand}>≡</IconButton>
      <MenuSurface id="hamburger" label="Main menu" rows={COURT} variant="hamburger" onCommand={props.onCommand} />
    </div>
  );
}

const define = (
  id: number,
  key: string,
  name: string,
  api: readonly string[],
  sample: () => ReactElement,
  expect: ReadonlyArray<readonly [string, string]>,
  variant: string,
  command: string,
): MenuFeature => ({
  id,
  key,
  name,
  group: 'menus',
  api,
  contract: 'paint+input',
  check(c) {
    const html = renderToStaticMarkup(createElement(sample));
    c('renders a menu surface', html.includes('role="menu"'));
    c(`uses the ${variant} presentation`, html.includes(`data-variant="${variant}"`));
    c('forwards a row command', html.includes(`data-command="${command}"`));
    for (const [text, label] of expect) c(`${label}: expected ${JSON.stringify(text)}`, html.includes(text));
  },
});

export const dropdownMenuFeature = define(1, 'dropdown-menu', 'Dropdown Menu', ['DropdownMenu'], () => <DropdownMenu onCommand={noop} />, [['Hold court', 'renders a row']], 'dropdown', 'dropdown');
export const floatingMenuFeature = define(2, 'floating-menu', 'Floating Menu', ['FloatingMenu'], () => <FloatingMenu onCommand={noop} />, [['Copy', 'renders a row']], 'floating', 'floating');
export const contextMenuFeature = define(3, 'context-menu', 'Context Menu', ['ContextMenu'], () => <ContextMenu onCommand={noop} />, [['Rename province', 'renders the action']], 'context', 'context');
export const popoverFeature = define(4, 'popover', 'Popover', ['Popover'], () => <Popover onCommand={noop} />, [['Open stats', 'renders the action']], 'popover', 'popover');
export const bottomSheetFeature = define(5, 'bottom-sheet', 'Bottom Sheet', ['BottomSheet'], () => <BottomSheet onCommand={noop} />, [['Hold court', 'renders the sheet row']], 'bottom-sheet', 'sheet');
export const sideSheetFeature = define(6, 'side-sheet', 'Side Sheet', ['SideSheet'], () => <SideSheet onCommand={noop} />, [['March north', 'renders a sheet row']], 'side-sheet', 'side-sheet');
export const megaMenuFeature = define(7, 'mega-menu', 'Mega Menu', ['MegaMenu'], () => <MegaMenu onCommand={noop} />, [['Diplomacy', 'renders a section']], 'mega', 'mega');
export const fullScreenMenuFeature = define(8, 'full-screen-menu', 'Full-screen Menu', ['FullScreenMenu'], () => <FullScreenMenu onCommand={noop} />, [['Continue', 'renders the primary action']], 'full-screen', 'full');
export const radialMenuFeature = define(9, 'radial-menu', 'Radial Menu', ['RadialMenu'], () => <RadialMenu onCommand={noop} />, [['Attack', 'renders an order']], 'radial', 'radial');
export const accordionMenuFeature = define(10, 'accordion-menu', 'Accordion Menu', ['AccordionMenu'], () => <AccordionMenu onCommand={noop} />, [['Levy tax', 'renders a section row']], 'accordion', 'accordion-menu');
export const treeMenuFeature = define(11, 'tree-menu', 'Tree Menu', ['TreeMenu'], () => <TreeMenu onCommand={noop} />, [['Bel, heir', 'renders a child row']], 'tree', 'tree-menu');
export const tabbedMenuFeature = define(12, 'tabbed-menu', 'Tabbed Menu', ['TabbedMenu'], () => <TabbedMenu onCommand={noop} />, [['Court', 'renders the tab strip']], 'tabbed', 'tabbed-menu.body');
export const ribbonFeature = define(13, 'ribbon', 'Ribbon', ['Ribbon'], () => <Ribbon onCommand={noop} />, [['Muster levies', 'renders a command']], 'ribbon', 'ribbon');
export const pieMenuFeature = define(14, 'pie-menu', 'Pie Menu', ['PieMenu'], () => <PieMenu onCommand={noop} />, [['Barracks', 'renders a slice']], 'pie', 'pie');
export const hamburgerFeature = define(15, 'hamburger', 'Hamburger', ['Hamburger'], () => <Hamburger onCommand={noop} />, [['Hold court', 'opens the menu']], 'hamburger', 'menu');

export const menuFeatures: readonly MenuFeature[] = [
  dropdownMenuFeature, floatingMenuFeature, contextMenuFeature, popoverFeature, bottomSheetFeature,
  sideSheetFeature, megaMenuFeature, fullScreenMenuFeature, radialMenuFeature, accordionMenuFeature,
  treeMenuFeature, tabbedMenuFeature, ribbonFeature, pieMenuFeature, hamburgerFeature,
];
