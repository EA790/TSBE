/**
 * The 50 UI component features, rewritten as React.
 *
 * Each entry owns a small React composition and a check that server-renders it.
 * The check asserts what the host depends on: the semantic role, the accessible
 * name, the data the component displays, and the command id it would send. No
 * component computes layout or game state; those arrive as props from Rust.
 */
import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  Accordion, Alert, Avatar, Badge, Banner, Breadcrumbs, Button, Calendar, Card, Carousel,
  Chart, Checkbox, Chip, ColorPicker, Divider, Dropdown, EmptyState, FilePicker, Footer, Gallery,
  Grid, Header, Hero, IconButton, Input, List, Modal, NavBar, Pagination, Panel, Progress,
  RadioGroup, Rating, SearchBar, Segmented, Select, Sidebar, Skeleton, Slider, Spacer, Spinner,
  Stat, Stepper, Switch, Table, Tabs, Tag, TextArea, Timeline, Toast, Tooltip, Tree,
} from './primitives';

export type Check = (label: string, pass: boolean) => void;

export interface ReactUiFeature {
  id: number;
  key: string;
  name: string;
  group: 'components';
  api: readonly string[];
  contract: 'paint' | 'paint+input' | 'host-api';
  check(c: Check): void;
}

interface Spec {
  id: number;
  key: string;
  name: string;
  contract: 'paint' | 'paint+input' | 'host-api';
  api: readonly string[];
  sample: () => ReactElement;
  /** Literal text the rendered surface must contain. */
  contains: ReadonlyArray<readonly [string, string]>;
  /** Pattern the rendered markup must match, for roles and ARIA state. */
  matches?: ReadonlyArray<readonly [RegExp, string]>;
  /** Extra assertions that need the markup. */
  more?: (c: Check, html: string) => void;
}

const define = (spec: Spec): ReactUiFeature => ({
  id: spec.id,
  key: spec.key,
  name: spec.name,
  group: 'components',
  api: spec.api,
  contract: spec.contract,
  check(c) {
    const html = renderToStaticMarkup(createElement(spec.sample));
    for (const [text, label] of spec.contains) c(`${label}: expected ${JSON.stringify(text)}`, html.includes(text));
    for (const [pattern, label] of spec.matches ?? []) c(label, pattern.test(html));
    spec.more?.(c, html);
  },
});

const noop = () => undefined;

export const buttonsFeature = define({
  id: 1,
  key: 'buttons',
  name: 'Buttons',
  contract: 'paint+input',
  api: ['Button', 'IconButton'],
  sample: () => (
    <Panel id="actions" label="Actions">
      <Button id="save" label="Save realm" onCommand={noop} />
      <Button id="delete" label="Delete" variant="danger" disabled onCommand={noop} />
      <IconButton id="close" label="Close panel" onCommand={noop}>×</IconButton>
    </Panel>
  ),
  contains: [['Save realm', 'renders its label'], ['Delete', 'renders the destructive action']],
  matches: [
    [/data-ui="button"/, 'paints a button'],
    [/aria-label="Close panel"/, 'names the icon button'],
    [/disabled=""/, 'marks the disabled action'],
  ],
  more: (c, html) => c('attaches the save command', html.includes('data-command="save"')),
});

export const slidersFeature = define({
  id: 2,
  key: 'sliders',
  name: 'Sliders',
  contract: 'paint+input',
  api: ['Slider'],
  sample: () => <Slider id="volume" label="Volume" value={62} onCommand={noop} />,
  contains: [['Volume', 'renders its label'], ['62', 'shows the current value']],
  matches: [
    [/role="slider"/, 'exposes the slider role'],
    [/aria-valuenow="62"/, 'reports its value to assistive tech'],
    [/data-command="volume"/, 'attaches its command'],
  ],
});

export const togglesFeature = define({
  id: 3,
  key: 'toggles',
  name: 'Toggles',
  contract: 'paint+input',
  api: ['Switch'],
  sample: () => <Switch id="music" label="Music" checked onCommand={noop} />,
  contains: [['Music', 'renders its label']],
  matches: [[/role="switch"/, 'exposes the switch role']],
  more: (c, html) => {
    c('reports its checked state', html.includes('aria-checked="true"'));
    c('attaches its command', html.includes('data-command="music"'));
  },
});

export const inputsFeature = define({
  id: 4,
  key: 'inputs',
  name: 'Inputs',
  contract: 'paint+input',
  api: ['Input', 'TextArea'],
  sample: () => (
    <Panel id="form" label="Rename realm">
      <Input id="name" label="Name" value="Akkad" hint="Shown on the map" onCommand={noop} />
      <TextArea id="note" label="Chronicle" value="The river rose." onCommand={noop} />
      <Select id="rank" label="Rank" value="noble" onCommand={noop} options={[{ id: 'noble', label: 'Noble' }, { id: 'scribe', label: 'Scribe' }]} />
    </Panel>
  ),
  contains: [['Name', 'labels the text field'], ['Shown on the map', 'shows the hint'], ['The river rose.', 'displays the value'], ['Noble', 'renders a select option']],
  matches: [[/data-ui="input"/, 'paints a text input'], [/data-ui="textarea"/, 'paints a text area']],
});

export const cardsFeature = define({
  id: 5,
  key: 'cards',
  name: 'Cards',
  contract: 'paint',
  api: ['Card'],
  sample: () => <Card id="province" label="Assyria"><p>Population 1,240</p></Card>,
  contains: [['Assyria', 'renders its title'], ['Population 1,240', 'renders its body']],
  matches: [[/data-ui="card"/, 'paints a card'], [/aria-label="Assyria"/, 'names the card']],
});

export const listsFeature = define({
  id: 6,
  key: 'lists',
  name: 'Lists',
  contract: 'paint+input',
  api: ['List'],
  sample: () => (
    <List
      id="provinces"
      label="Provinces"
      active="uruk"
      onCommand={noop}
      items={[
        { id: 'ashur', label: 'Ashur', detail: '1,240' },
        { id: 'uruk', label: 'Uruk', detail: '980' },
      ]}
    />
  ),
  contains: [['Ashur', 'renders a row'], ['980', 'renders row detail']],
  matches: [[/aria-current="true"/, 'marks the active row'], [/data-command="provinces"/, 'attaches the row command']],
});

export const gridsFeature = define({
  id: 7,
  key: 'grids',
  name: 'Grids',
  contract: 'paint',
  api: ['Grid'],
  sample: () => (
    <Grid id="province-grid">
      <Card id="one" label="Ashur"><p>Core</p></Card>
      <Card id="two" label="Uruk"><p>Core</p></Card>
    </Grid>
  ),
  contains: [['Ashur', 'renders the first tile'], ['Uruk', 'renders the second tile']],
  matches: [[/data-ui="grid"/, 'paints a grid'], [/data-ui="card"[^>]*data-id="one"/, 'places a card in the grid']],
});

export const tabsFeature = define({
  id: 8,
  key: 'tabs',
  name: 'Tabs',
  contract: 'paint+input',
  api: ['Tabs'],
  sample: () => (
    <Tabs
      id="realm-tabs"
      label="Realm sections"
      active="court"
      onCommand={noop}
      tabs={[
        { id: 'court', label: 'Court' },
        { id: 'army', label: 'Army' },
      ]}
    />
  ),
  contains: [['Court', 'renders a tab'], ['Army', 'renders another tab']],
  matches: [[/role="tablist"/, 'exposes the tab list'], [/aria-selected="true"/, 'marks the selected tab']],
});

export const modalsFeature = define({
  id: 9,
  key: 'modals',
  name: 'Modals',
  contract: 'paint+input',
  api: ['Modal'],
  sample: () => <Modal id="confirm" label="Abandon campaign" onCommand={noop}><p>This cannot be undone.</p></Modal>,
  contains: [['Abandon campaign', 'renders its title'], ['This cannot be undone.', 'renders its body']],
  matches: [[/role="dialog"/, 'exposes a dialog'], [/aria-modal="true"/, 'marks it modal'], [/aria-label="Close"/, 'names the close control']],
});

export const toastsFeature = define({
  id: 10,
  key: 'toasts',
  name: 'Toasts',
  contract: 'paint+input',
  api: ['Toast'],
  sample: () => <Toast id="saved" label="Realm saved" tone="good" onCommand={noop} />,
  contains: [['Realm saved', 'shows the message']],
  matches: [[/role="status"/, 'announces politely'], [/aria-label="Dismiss"/, 'names the dismiss control']],
});

export const badgesFeature = define({
  id: 11,
  key: 'badges',
  name: 'Badges',
  contract: 'paint',
  api: ['Badge'],
  sample: () => <div><Badge id="gold" label="+120" tone="good" /><Badge id="war" label="At war" tone="bad" /></div>,
  contains: [['+120', 'renders a value'], ['At war', 'renders a state']],
  matches: [[/data-ui="badge"/, 'paints a badge'], [/tone-bad/, 'keeps the tone']],
});

export const chipsFeature = define({
  id: 12,
  key: 'chips',
  name: 'Chips',
  contract: 'paint+input',
  api: ['Chip'],
  sample: () => <Chip id="filter" label="Coastal" selected onCommand={noop} />,
  contains: [['Coastal', 'renders its label']],
  matches: [[/aria-pressed="true"/, 'reports selection'], [/data-command="filter"/, 'attaches its command']],
});

export const progressBarsFeature = define({
  id: 13,
  key: 'progress-bars',
  name: 'Progress Bars',
  contract: 'paint',
  api: ['Progress'],
  sample: () => <Progress id="siege" label="Siege progress" value={68} />,
  contains: [['Siege progress', 'labels the bar']],
  matches: [[/role="progressbar"/, 'exposes progress'], [/aria-valuenow="68"/, 'reports the value']],
});

export const spinnersFeature = define({
  id: 14,
  key: 'spinners',
  name: 'Spinners',
  contract: 'paint',
  api: ['Spinner'],
  sample: () => <Spinner id="loading" label="Mustering troops" />,
  contains: [],
  matches: [[/role="status"/, 'announces the wait'], [/aria-label="Mustering troops"/, 'names the spinner']],
});

export const avatarsFeature = define({
  id: 15,
  key: 'avatars',
  name: 'Avatars',
  contract: 'paint',
  api: ['Avatar'],
  sample: () => <Avatar id="hero" label="Ashur, king" initials="AK" />,
  contains: [['AK', 'renders the initials']],
  matches: [[/role="img"/, 'exposes an image'], [/aria-label="Ashur, king"/, 'names the person']],
});

export const tooltipsFeature = define({
  id: 16,
  key: 'tooltips',
  name: 'Tooltips',
  contract: 'paint+input',
  api: ['Tooltip'],
  sample: () => <Tooltip id="hint" label="Costs 40 gold">Recruit</Tooltip>,
  contains: [['Recruit', 'renders its trigger']],
  matches: [[/data-tip="Costs 40 gold"/, 'stores the hint'], [/data-ui="tooltip"/, 'paints a tooltip']],
});

export const breadcrumbsFeature = define({
  id: 17,
  key: 'breadcrumbs',
  name: 'Breadcrumbs',
  contract: 'paint+input',
  api: ['Breadcrumbs'],
  sample: () => <Breadcrumbs id="path" items={['Realm', 'Court', 'Chancellor']} onCommand={noop} />,
  contains: [['Realm', 'renders the root'], ['Chancellor', 'renders the leaf']],
  matches: [[/aria-label="Breadcrumb"/, 'names the navigation'], [/data-command="path"/, 'attaches a command']],
});

export const paginationFeature = define({
  id: 18,
  key: 'pagination',
  name: 'Pagination',
  contract: 'paint+input',
  api: ['Pagination'],
  sample: () => <Pagination id="page" page={2} pages={5} onCommand={noop} />,
  contains: [['2 / 5', 'shows the position']],
  matches: [[/aria-label="Pagination"/, 'names the navigation'], [/data-command="page"/, 'attaches a command']],
});

export const accordionsFeature = define({
  id: 19,
  key: 'accordions',
  name: 'Accordions',
  contract: 'paint+input',
  api: ['Accordion'],
  sample: () => (
    <Accordion
      id="law"
      open="law"
      onCommand={noop}
      items={[
        { id: 'law', label: 'Succession law', body: 'Primogeniture' },
        { id: 'tax', label: 'Taxation', body: 'One tenth' },
      ]}
    />
  ),
  contains: [['Succession law', 'renders the first summary'], ['Primogeniture', 'renders the open body']],
  matches: [[/data-ui="accordion"/, 'paints an accordion'], [/open=""/, 'opens the selected panel']],
});

export const steppersFeature = define({
  id: 20,
  key: 'steppers',
  name: 'Steppers',
  contract: 'paint',
  api: ['Stepper'],
  sample: () => <Stepper id="turn" steps={['Tax', 'Levy', 'March']} active={1} />,
  contains: [['Levy', 'renders a step'], ['March', 'renders the next step']],
  matches: [[/aria-current="step"/, 'marks the current step'], [/class="done"/, 'marks completed steps']],
});

export const timelinesFeature = define({
  id: 21,
  key: 'timelines',
  name: 'Timelines',
  contract: 'paint',
  api: ['Timeline'],
  sample: () => <Timeline id="history" events={[{ id: 'founded', label: 'City founded', when: '2334 BCE' }]} />,
  contains: [['City founded', 'renders the event'], ['2334 BCE', 'renders the date']],
  matches: [[/<time>/, 'uses a time element'], [/data-ui="timeline"/, 'paints a timeline']],
});

export const chartsFeature = define({
  id: 22,
  key: 'charts',
  name: 'Charts',
  contract: 'paint',
  api: ['Chart'],
  sample: () => <Chart id="harvest" label="Grain by year" values={[12, 18, 9, 22]} />,
  contains: [['Grain by year', 'labels the chart']],
  matches: [[/role="img"/, 'describes the chart as an image'], [/data-ui="chart"/, 'paints bars']],
});

export const tablesFeature = define({
  id: 23,
  key: 'tables',
  name: 'Tables',
  contract: 'paint+input',
  api: ['Table'],
  sample: () => (
    <Table
      id="ledger"
      label="Treasury ledger"
      columns={['Province', 'Gold']}
      rows={[['Ashur', '120'], ['Uruk', '80']]}
    />
  ),
  contains: [['Treasury ledger', 'names the table'], ['Ashur', 'renders a row'], ['120', 'renders a cell']],
  matches: [[/<th>Province<\/th>/, 'renders a column header'], [/<td>80<\/td>/, 'renders a cell']],
});

export const treesFeature = define({
  id: 24,
  key: 'trees',
  name: 'Trees',
  contract: 'paint+input',
  api: ['Tree'],
  sample: () => (
    <Tree
      id="dynasty"
      onCommand={noop}
      items={[
        { id: 'root', label: 'House of Ashur', expanded: true },
        { id: 'heir', label: 'Bel', depth: 1 },
      ]}
    />
  ),
  contains: [['House of Ashur', 'renders the root'], ['Bel', 'renders the child']],
  matches: [[/role="tree"/, 'exposes a tree'], [/aria-expanded="true"/, 'reports expansion']],
});

export const carouselsFeature = define({
  id: 25,
  key: 'carousels',
  name: 'Carousels',
  contract: 'paint+input',
  api: ['Carousel'],
  sample: () => <Carousel id="scenes" slides={['Court', 'Market', 'Wall']} active={1} onCommand={noop} />,
  contains: [['Market', 'shows the active slide']],
  matches: [[/aria-label="Slide 1"/, 'names each slide control'], [/aria-current="true"/, 'marks the active slide']],
});

export const galleriesFeature = define({
  id: 26,
  key: 'galleries',
  name: 'Galleries',
  contract: 'paint+input',
  api: ['Gallery'],
  sample: () => <Gallery id="relics" items={['Seal', 'Tablet', 'Bowl']} onCommand={noop} />,
  contains: [['Seal', 'renders an item'], ['Bowl', 'renders the last item']],
  matches: [[/data-command="relics"/, 'attaches a command'], [/data-ui="gallery"/, 'paints a gallery']],
});

export const calendarsFeature = define({
  id: 27,
  key: 'calendars',
  name: 'Calendars',
  contract: 'paint+input',
  api: ['Calendar'],
  sample: () => <Calendar id="month" month="December 2026" days={31} active={12} onCommand={noop} />,
  contains: [['December 2026', 'names the month'], ['12', 'renders a day']],
  matches: [[/role="grid"/, 'exposes a grid'], [/aria-selected="true"/, 'marks the selected day']],
});

export const colorPickersFeature = define({
  id: 28,
  key: 'color-pickers',
  name: 'Color Pickers',
  contract: 'paint+input',
  api: ['ColorPicker'],
  sample: () => <ColorPicker id="banner" label="Banner colour" value="#6ea8fe" onCommand={noop} />,
  contains: [['Banner colour', 'labels the picker'], ['#6ea8fe', 'shows the value']],
  matches: [[/type="color"/, 'renders a native colour input'], [/data-command="banner"/, 'attaches a command']],
});

export const filePickersFeature = define({
  id: 29,
  key: 'file-pickers',
  name: 'File Pickers',
  contract: 'host-api',
  api: ['FilePicker'],
  sample: () => <FilePicker id="save-file" label="Save games" files={['realm-01.save', 'realm-02.save']} onCommand={noop} />,
  contains: [['realm-01.save', 'renders a file']],
  matches: [[/data-command="save-file"/, 'attaches a command'], [/data-ui="file-picker"/, 'paints the file list']],
});

export const dateTimePickersFeature = define({
  id: 30,
  key: 'date-time-pickers',
  name: 'Date / Time Pickers',
  contract: 'paint+input',
  api: ['Calendar', 'Input'],
  sample: () => (
    <Panel id="schedule" label="Schedule">
      <Calendar id="date" month="March 2027" days={31} active={4} onCommand={noop} />
      <Input id="time" label="Hour" value="09:30" onCommand={noop} />
    </Panel>
  ),
  contains: [['March 2027', 'renders the date'], ['09:30', 'renders the time']],
  matches: [[/role="grid"/, 'renders a calendar grid'], [/aria-label="Hour"/, 'labels the time field']],
});

export const ratingStarsFeature = define({
  id: 31,
  key: 'rating-stars',
  name: 'Rating Stars',
  contract: 'paint+input',
  api: ['Rating'],
  sample: () => <Rating id="review" label="Chronicler rating" value={3} onCommand={noop} />,
  contains: [['Chronicler rating', 'names the group']],
  matches: [[/aria-label="4 of 5"/, 'names a star control'], [/aria-pressed="true"/, 'marks filled stars']],
});

export const tagsFeature = define({
  id: 32,
  key: 'tags',
  name: 'Tags',
  contract: 'paint',
  api: ['Tag'],
  sample: () => <div><Tag id="era" label="Bronze Age" /><Tag id="region" label="Levant" /></div>,
  contains: [['Bronze Age', 'renders a tag'], ['Levant', 'renders another tag']],
  matches: [[/data-ui="tag"/, 'paints a tag']],
});

export const segmentedControlsFeature = define({
  id: 33,
  key: 'segmented-controls',
  name: 'Segmented Controls',
  contract: 'paint+input',
  api: ['Segmented'],
  sample: () => (
    <Segmented
      id="map-mode"
      label="Map mode"
      value="terrain"
      onCommand={noop}
      options={[
        { id: 'terrain', label: 'Terrain' },
        { id: 'diplomacy', label: 'Diplomacy' },
      ]}
    />
  ),
  contains: [['Terrain', 'renders a segment'], ['Diplomacy', 'renders a segment']],
  matches: [[/role="tablist"/, 'exposes a tab list'], [/aria-selected="true"/, 'marks the active segment']],
});

export const switchesFeature = define({
  id: 34,
  key: 'switches',
  name: 'Switches',
  contract: 'paint+input',
  api: ['Switch'],
  sample: () => <Switch id="autosave" label="Auto-save" onCommand={noop} />,
  contains: [['Auto-save', 'renders its label']],
  matches: [[/aria-checked="false"/, 'reports the off state'], [/data-command="autosave"/, 'attaches its command']],
});

export const radioGroupsFeature = define({
  id: 35,
  key: 'radio-groups',
  name: 'Radio Groups',
  contract: 'paint+input',
  api: ['RadioGroup'],
  sample: () => (
    <RadioGroup
      id="law-choice"
      label="Succession"
      value="elective"
      onCommand={noop}
      options={[
        { id: 'primogeniture', label: 'Primogeniture' },
        { id: 'elective', label: 'Elective' },
      ]}
    />
  ),
  contains: [['Succession', 'renders the legend'], ['Elective', 'renders an option']],
  matches: [[/type="radio"/, 'renders radio inputs'], [/checked=""/, 'checks the selected option']],
});

export const checkboxesFeature = define({
  id: 36,
  key: 'checkboxes',
  name: 'Checkboxes',
  contract: 'paint+input',
  api: ['Checkbox'],
  sample: () => <Checkbox id="terms" label="Accept the treaty" checked onCommand={noop} />,
  contains: [['Accept the treaty', 'renders its label']],
  matches: [[/type="checkbox"/, 'renders a checkbox'], [/checked=""/, 'reports the checked state']],
});

export const dropdownsFeature = define({
  id: 37,
  key: 'dropdowns',
  name: 'Dropdowns',
  contract: 'paint+input',
  api: ['Dropdown'],
  sample: () => (
    <Dropdown
      id="sort"
      label="Sort"
      value="gold"
      onCommand={noop}
      options={[
        { id: 'gold', label: 'By gold' },
        { id: 'name', label: 'By name' },
      ]}
    />
  ),
  contains: [['By gold', 'shows the selection'], ['By name', 'renders an option']],
  matches: [[/role="menu"/, 'exposes a menu'], [/data-command="sort"/, 'attaches a command']],
});

export const searchBarsFeature = define({
  id: 38,
  key: 'search-bars',
  name: 'Search Bars',
  contract: 'paint+input',
  api: ['SearchBar'],
  sample: () => <SearchBar id="search" label="Search provinces" value="Uruk" onCommand={noop} />,
  contains: [['Uruk', 'shows the query']],
  matches: [[/role="search"/, 'exposes search'], [/aria-label="Search provinces"/, 'names the field'], [/type="search"/, 'uses a search input']],
});

export const navigationBarsFeature = define({
  id: 39,
  key: 'navigation-bars',
  name: 'Navigation Bars',
  contract: 'paint+input',
  api: ['NavBar'],
  sample: () => (
    <NavBar
      id="nav"
      active="realm"
      onCommand={noop}
      items={[
        { id: 'realm', label: 'Realm' },
        { id: 'army', label: 'Army' },
      ]}
    />
  ),
  contains: [['Realm', 'renders a destination'], ['Army', 'renders another destination']],
  matches: [[/aria-label="Main"/, 'names the navigation'], [/aria-current="page"/, 'marks the current page']],
});

export const sidebarsFeature = define({
  id: 40,
  key: 'sidebars',
  name: 'Sidebars',
  contract: 'paint+input',
  api: ['Sidebar'],
  sample: () => (
    <Sidebar
      id="side"
      active="court"
      onCommand={noop}
      items={[
        { id: 'court', label: 'Court' },
        { id: 'treasury', label: 'Treasury' },
      ]}
    />
  ),
  contains: [['Court', 'renders a section'], ['Treasury', 'renders a section']],
  matches: [[/<aside/, 'uses an aside'], [/data-command="side"/, 'attaches a command']],
});

export const footersFeature = define({
  id: 41,
  key: 'footers',
  name: 'Footers',
  contract: 'paint+input',
  api: ['Footer'],
  sample: () => <Footer id="foot"><p>Turn 12 · 120 gold</p></Footer>,
  contains: [['Turn 12', 'renders status']],
  matches: [[/<footer/, 'uses a footer'], [/data-ui="footer"/, 'paints a footer']],
});

export const headersFeature = define({
  id: 42,
  key: 'headers',
  name: 'Headers',
  contract: 'paint+input',
  api: ['Header'],
  sample: () => <Header id="head" label="The court of Ashur"><Badge id="season" label="Winter" /></Header>,
  contains: [['The court of Ashur', 'renders the title'], ['Winter', 'renders a badge']],
  matches: [[/<header/, 'uses a header'], [/data-ui="header"/, 'paints a header']],
});

export const heroSectionsFeature = define({
  id: 43,
  key: 'hero-sections',
  name: 'Hero Sections',
  contract: 'paint+input',
  api: ['Hero'],
  sample: () => <Hero id="hero" label="Empires rise and fall"><p>Begin the second dynasty.</p></Hero>,
  contains: [['Empires rise and fall', 'renders the headline'], ['Begin the second dynasty.', 'renders the body']],
  matches: [[/data-ui="hero"/, 'paints a hero section']],
});

export const bannersFeature = define({
  id: 44,
  key: 'banners',
  name: 'Banners',
  contract: 'paint+input',
  api: ['Banner'],
  sample: () => <Banner id="mobilise" label="War declared">The northern levies are marching.</Banner>,
  contains: [['War declared', 'renders the title'], ['northern levies', 'renders the detail']],
  matches: [[/role="status"/, 'announces the banner']],
});

export const alertsFeature = define({
  id: 45,
  key: 'alerts',
  name: 'Alerts',
  contract: 'paint+input',
  api: ['Alert'],
  sample: () => <Alert id="famine" label="Famine" tone="warn">Grain stores are low.</Alert>,
  contains: [['Famine', 'renders the title'], ['Grain stores are low.', 'renders the detail']],
  matches: [[/role="alert"/, 'asserts the alert role'], [/tone-warn/, 'keeps the tone']],
});

export const emptyStatesFeature = define({
  id: 46,
  key: 'empty-states',
  name: 'Empty States',
  contract: 'paint+input',
  api: ['EmptyState'],
  sample: () => <EmptyState id="no-heir" label="No heir appointed">Name a successor in the court.</EmptyState>,
  contains: [['No heir appointed', 'renders the title'], ['Name a successor', 'renders the guidance']],
  matches: [[/data-ui="empty-state"/, 'paints an empty state']],
});

export const skeletonsFeature = define({
  id: 47,
  key: 'skeletons',
  name: 'Skeletons',
  contract: 'paint',
  api: ['Skeleton'],
  sample: () => <div><Skeleton id="line-1" width="80%" /><Skeleton id="line-2" width="55%" /></div>,
  contains: [],
  matches: [[/aria-hidden="true"/, 'hides the placeholder from assistive tech'], [/width:80%/, 'keeps the measured width']],
});

export const dividersFeature = define({
  id: 48,
  key: 'dividers',
  name: 'Dividers',
  contract: 'paint',
  api: ['Divider'],
  sample: () => <Divider id="rule" />,
  contains: [],
  matches: [[/<hr/, 'uses a thematic break'], [/data-ui="divider"/, 'paints a divider']],
});

export const spacersFeature = define({
  id: 49,
  key: 'spacers',
  name: 'Spacers',
  contract: 'paint',
  api: ['Spacer'],
  sample: () => <Spacer id="gap" size={24} />,
  contains: [],
  matches: [[/height:\s*24px/, 'uses the requested size'], [/aria-hidden="true"/, 'hides the spacer']],
});

export const statsFeature = define({
  id: 50,
  key: 'stats',
  name: 'Stat Tiles',
  contract: 'paint',
  api: ['Stat'],
  sample: () => <Stat id="gold" label="Treasury" value="1,240" delta="+80" />,
  contains: [['Treasury', 'renders the label'], ['1,240', 'renders the value'], ['+80', 'renders the delta']],
  matches: [[/data-ui="stat"/, 'paints a stat tile']],
});

export const componentFeatures: readonly ReactUiFeature[] = [
  buttonsFeature, slidersFeature, togglesFeature, inputsFeature, cardsFeature, listsFeature,
  gridsFeature, tabsFeature, modalsFeature, toastsFeature, badgesFeature, chipsFeature,
  progressBarsFeature, spinnersFeature, avatarsFeature, tooltipsFeature, breadcrumbsFeature,
  paginationFeature, accordionsFeature, steppersFeature, timelinesFeature, chartsFeature,
  tablesFeature, treesFeature, carouselsFeature, galleriesFeature, calendarsFeature,
  colorPickersFeature, filePickersFeature, dateTimePickersFeature, ratingStarsFeature,
  tagsFeature, segmentedControlsFeature, switchesFeature, radioGroupsFeature, checkboxesFeature,
  dropdownsFeature, searchBarsFeature, navigationBarsFeature, sidebarsFeature, footersFeature,
  headersFeature, heroSectionsFeature, bannersFeature, alertsFeature, emptyStatesFeature,
  skeletonsFeature, dividersFeature, spacersFeature, statsFeature,
];
