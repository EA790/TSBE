/**
 * Presentational React primitives for the TSBE interface.
 *
 * Every component here is a pure function of its props: it renders the data it
 * is given and reports intent through `onCommand`. None of them lays out a
 * world, resolves a menu, or keeps simulation state — those belong to Rust.
 * The `data-ui` and `data-command` attributes are deliberate: they make the
 * rendered surface inspectable from the feature runner and from a browser.
 */
import type { ReactNode } from 'react';

export type UiCommand = {
  /** Stable command name, interpreted by the Rust core. */
  id: string;
  /** Optional value for sliders, switches and text fields. */
  value?: string | number | boolean;
};

export type Dispatch = (command: UiCommand) => void;

export interface BaseProps {
  id: string;
  label?: string;
  disabled?: boolean;
  onCommand?: Dispatch;
  className?: string;
  children?: ReactNode;
}

const classes = (...parts: Array<string | false | undefined>): string =>
  parts.filter(Boolean).join(' ');

function send(onCommand: Dispatch | undefined, id: string, value?: UiCommand['value']): void {
  onCommand?.(value === undefined ? { id } : { id, value });
}

/* ---------------------------------------------------------------- surfaces */

export function Panel({ id, label, className, children }: BaseProps) {
  return (
    <section className={classes('ui-panel', className)} data-ui="panel" data-id={id} aria-label={label}>
      {label && <h3 className="ui-panel-title">{label}</h3>}
      {children}
    </section>
  );
}

export function Card({ id, label, className, children }: BaseProps) {
  return (
    <article className={classes('ui-card', className)} data-ui="card" data-id={id} aria-label={label}>
      {label && <h4 className="ui-card-title">{label}</h4>}
      {children}
    </article>
  );
}

export function Stack({ id, className, children }: BaseProps) {
  return (
    <div className={classes('ui-stack', className)} data-ui="stack" data-id={id}>
      {children}
    </div>
  );
}

export function Grid({ id, className, children }: BaseProps) {
  return (
    <div className={classes('ui-grid', className)} data-ui="grid" data-id={id}>
      {children}
    </div>
  );
}

export function Divider({ id }: { id: string }) {
  return <hr className="ui-divider" data-ui="divider" data-id={id} />;
}

export function Spacer({ id, size = 8 }: { id: string; size?: number }) {
  return <div className="ui-spacer" data-ui="spacer" data-id={id} style={{ height: size }} aria-hidden="true" />;
}

/* ----------------------------------------------------------------- actions */

export interface ActionProps extends BaseProps {
  variant?: 'primary' | 'quiet' | 'danger';
}

export function Button({ id, label, disabled, onCommand, variant = 'primary', children }: ActionProps) {
  return (
    <button
      type="button"
      className={classes('ui-button', `ui-button-${variant}`)}
      data-ui="button"
      data-command={id}
      data-id={id}
      disabled={disabled}
      aria-disabled={disabled || undefined}
      onClick={() => send(onCommand, id)}
    >
      {children ?? label}
    </button>
  );
}

export function IconButton({ id, label, disabled, onCommand, children }: BaseProps) {
  return (
    <button
      type="button"
      className="ui-icon-button"
      data-ui="icon-button"
      data-command={id}
      data-id={id}
      aria-label={label}
      disabled={disabled}
      onClick={() => send(onCommand, id)}
    >
      {children ?? label}
    </button>
  );
}

export function LinkButton({ id, label, onCommand }: BaseProps) {
  return (
    <button type="button" className="ui-link" data-ui="link-button" data-command={id} onClick={() => send(onCommand, id)}>
      {label}
    </button>
  );
}

/* ------------------------------------------------------------------ fields */

export interface FieldProps extends BaseProps {
  value?: string;
  placeholder?: string;
  type?: 'text' | 'email' | 'password' | 'number';
  hint?: string;
}

export function Input({ id, label, value, placeholder, type = 'text', hint, disabled, onCommand }: FieldProps) {
  return (
    <label className="ui-field" data-ui="input" data-id={id}>
      {label && <span className="ui-field-label">{label}</span>}
      <input
        type={type}
        defaultValue={value}
        placeholder={placeholder}
        disabled={disabled}
        aria-label={label}
        data-command={id}
        aria-describedby={hint ? `${id}-hint` : undefined}
        onChange={(event) => send(onCommand, id, event.currentTarget.value)}
      />
      {hint && <span id={`${id}-hint`} className="ui-field-hint">{hint}</span>}
    </label>
  );
}

export function TextArea({ id, label, value, placeholder, onCommand }: FieldProps) {
  return (
    <label className="ui-field" data-ui="textarea" data-id={id}>
      {label && <span className="ui-field-label">{label}</span>}
      <textarea defaultValue={value} placeholder={placeholder} onChange={(event) => send(onCommand, id, event.currentTarget.value)} />
    </label>
  );
}

export function SearchBar({ id, label = 'Search', value, onCommand }: FieldProps) {
  return (
    <div className="ui-search" data-ui="search" data-id={id} role="search">
      <input type="search" aria-label={label} defaultValue={value} onChange={(event) => send(onCommand, id, event.currentTarget.value)} />
    </div>
  );
}

export interface Option {
  id: string;
  label: string;
  disabled?: boolean;
}

export function Select({ id, label, options = [], value, onCommand }: FieldProps & { options?: readonly Option[] }) {
  return (
    <label className="ui-field" data-ui="select" data-id={id}>
      {label && <span className="ui-field-label">{label}</span>}
      <select defaultValue={value} onChange={(event) => send(onCommand, id, event.currentTarget.value)}>
        {options.map((option) => (
          <option key={option.id} value={option.id} disabled={option.disabled}>
            {option.label}
          </option>
        ))}
      </select>
    </label>
  );
}

export function Slider({ id, label, value = 0, min = 0, max = 100, step = 1, disabled, onCommand }: { id: string; label?: string; value?: number; min?: number; max?: number; step?: number; disabled?: boolean; onCommand?: Dispatch }) {
  const percent = max > min ? ((value - min) / (max - min)) * 100 : 0;
  return (
    <label className="ui-field" data-ui="slider" data-id={id}>
      <span className="ui-field-label">
        {label} <span className="ui-mono">{value}</span>
      </span>
      <input
        type="range"
        role="slider"
        aria-label={label}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={value}
        data-command={id}
        defaultValue={value}
        min={min}
        max={max}
        step={step}
        disabled={disabled}
        style={{ backgroundSize: `${percent}% 100%` }}
        onChange={(event) => send(onCommand, id, Number(event.currentTarget.value))}
      />
    </label>
  );
}

export function Progress({ id, label, value = 0, max = 100 }: { id: string; label?: string; value?: number; max?: number }) {
  const percent = max > 0 ? Math.max(0, Math.min(100, (value / max) * 100)) : 0;
  return (
    <div className="ui-progress" data-ui="progress" data-id={id}>
      {label && <span className="ui-field-label">{label}</span>}
      <div className="ui-progress-track" role="progressbar" aria-label={label} aria-valuenow={value} aria-valuemin={0} aria-valuemax={max}>
        <span style={{ width: `${percent}%` }} />
      </div>
    </div>
  );
}

export function Switch({ id, label, checked = false, disabled, onCommand }: BaseProps & { checked?: boolean }) {
  return (
    <label className="ui-switch" data-ui="switch" data-id={id}>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        disabled={disabled}
        data-command={id}
        className={checked ? 'on' : undefined}
        onClick={() => send(onCommand, id, !checked)}
      >
        <span />
      </button>
      <span>{label}</span>
    </label>
  );
}

export function Checkbox({ id, label, checked = false, disabled, onCommand }: BaseProps & { checked?: boolean }) {
  return (
    <label className="ui-check" data-ui="checkbox" data-id={id}>
      <input type="checkbox" defaultChecked={checked} disabled={disabled} onChange={(event) => send(onCommand, id, event.currentTarget.checked)} />
      <span>{label}</span>
    </label>
  );
}

export function RadioGroup({ id, label, options = [], value, onCommand }: BaseProps & { options?: readonly Option[]; value?: string }) {
  return (
    <fieldset className="ui-radios" data-ui="radio-group" data-id={id}>
      {label && <legend>{label}</legend>}
      {options.map((option) => (
        <label key={option.id}>
          <input
            type="radio"
            name={id}
            value={option.id}
            defaultChecked={option.id === value}
            disabled={option.disabled}
            onChange={() => send(onCommand, id, option.id)}
          />
          {option.label}
        </label>
      ))}
    </fieldset>
  );
}

export function Segmented({ id, label, options = [], value, onCommand }: BaseProps & { options?: readonly Option[]; value?: string }) {
  return (
    <div className="ui-segmented" data-ui="segmented" data-id={id} role="tablist" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.id}
          type="button"
          role="tab"
          aria-selected={option.id === value}
          data-command={id}
          data-value={option.id}
          onClick={() => send(onCommand, id, option.id)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function Tabs({ id, label, tabs = [], active, onCommand }: BaseProps & { tabs?: readonly Option[]; active?: string }) {
  return (
    <div className="ui-tabs" data-ui="tabs" data-id={id} role="tablist" aria-label={label}>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          role="tab"
          aria-selected={tab.id === active}
          data-command={id}
          data-value={tab.id}
          onClick={() => send(onCommand, id, tab.id)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}

export function Dropdown({ id, label, options = [], value, onCommand }: BaseProps & { options?: readonly Option[]; value?: string }) {
  const current = options.find((option) => option.id === value) ?? options[0];
  return (
    <details className="ui-dropdown" data-ui="dropdown" data-id={id}>
      <summary aria-label={label}>{current?.label ?? label}</summary>
      <div role="menu">
        {options.map((option) => (
          <button key={option.id} type="button" role="menuitem" data-command={id} data-value={option.id} onClick={() => send(onCommand, id, option.id)}>
            {option.label}
          </button>
        ))}
      </div>
    </details>
  );
}

/* ---------------------------------------------------------------- displays */

export function Badge({ id, label, tone = 'neutral' }: { id: string; label: string; tone?: 'neutral' | 'good' | 'warn' | 'bad' }) {
  return <span className={classes('ui-badge', `tone-${tone}`)} data-ui="badge" data-id={id}>{label}</span>;
}

export function Chip({ id, label, selected, onCommand }: BaseProps & { selected?: boolean }) {
  return (
    <button type="button" className={classes('ui-chip', selected && 'on')} data-ui="chip" data-command={id} aria-pressed={selected} onClick={() => send(onCommand, id, !selected)}>
      {label}
    </button>
  );
}

export function Tag({ id, label }: { id: string; label: string }) {
  return <span className="ui-tag" data-ui="tag" data-id={id}>{label}</span>;
}

export function Avatar({ id, label, initials }: { id: string; label: string; initials: string }) {
  return <span className="ui-avatar" data-ui="avatar" data-id={id} role="img" aria-label={label}>{initials}</span>;
}

export function Alert({ id, label, tone = 'info', children }: BaseProps & { tone?: 'info' | 'good' | 'warn' | 'bad' }) {
  return (
    <div className={classes('ui-alert', `tone-${tone}`)} data-ui="alert" data-id={id} role="alert">
      <strong>{label}</strong>
      {children && <span>{children}</span>}
    </div>
  );
}

export function Banner({ id, label, children }: BaseProps) {
  return <div className="ui-banner" data-ui="banner" data-id={id} role="status"><strong>{label}</strong> {children}</div>;
}

export function Toast({ id, label, tone = 'neutral', onCommand }: BaseProps & { tone?: string }) {
  return (
    <div className={classes('ui-toast', `tone-${tone}`)} data-ui="toast" data-id={id} role="status">
      <span>{label}</span>
      <IconButton id={`${id}.dismiss`} label="Dismiss" onCommand={onCommand}>×</IconButton>
    </div>
  );
}

export function Tooltip({ id, label, children }: BaseProps) {
  return <span className="ui-tooltip" data-ui="tooltip" data-id={id} data-tip={label}>{children ?? label}</span>;
}

export function EmptyState({ id, label, children }: BaseProps) {
  return <div className="ui-empty" data-ui="empty-state" data-id={id}><strong>{label}</strong>{children}</div>;
}

export function Skeleton({ id, width = '100%' }: { id: string; width?: string }) {
  return <span className="ui-skeleton" data-ui="skeleton" data-id={id} style={{ width }} aria-hidden="true" />;
}

export function Spinner({ id, label = 'Loading' }: { id: string; label?: string }) {
  return <span className="ui-spinner" data-ui="spinner" data-id={id} role="status" aria-label={label} />;
}

/* ------------------------------------------------------------------- menus */

export interface MenuRow {
  id: string;
  label: string;
  shortcut?: string;
  disabled?: boolean;
  checked?: boolean;
}

export function MenuSurface({
  id,
  label,
  rows = [],
  variant = 'dropdown',
  active,
  onCommand,
}: BaseProps & { rows?: readonly MenuRow[]; variant?: string; active?: string }) {
  return (
    <div className={classes('ui-menu', `ui-menu-${variant}`)} data-ui="menu" data-variant={variant} data-id={id}>
      {label && <p className="ui-menu-label">{label}</p>}
      <div role="menu" aria-label={label}>
        {rows.map((row) => (
          <button
            key={row.id}
            type="button"
            role={row.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
            aria-checked={row.checked}
            aria-current={row.id === active}
            disabled={row.disabled}
            data-command={id}
            data-value={row.id}
            onClick={() => send(onCommand, id, row.id)}
          >
            <span>{row.label}</span>
            {row.shortcut && <kbd>{row.shortcut}</kbd>}
          </button>
        ))}
      </div>
    </div>
  );
}

export function Stat({ id, label, value, delta }: { id: string; label: string; value: string; delta?: string }) {
  return (
    <div className="ui-stat" data-ui="stat" data-id={id}>
      <span className="ui-field-label">{label}</span>
      <strong className="ui-mono">{value}</strong>
      {delta && <span className="ui-mono">{delta}</span>}
    </div>
  );
}

/* ------------------------------------------------------------------ lists */

export interface ListItem {
  id: string;
  label: string;
  detail?: string;
  disabled?: boolean;
}

export function List({ id, label, items = [], active, onCommand }: BaseProps & { items?: readonly ListItem[]; active?: string }) {
  return (
    <ul className="ui-list" data-ui="list" data-id={id} aria-label={label}>
      {items.map((item) => (
        <li key={item.id}>
          <button type="button" data-command={id} data-value={item.id} aria-current={item.id === active} disabled={item.disabled} onClick={() => send(onCommand, id, item.id)}>
            <span>{item.label}</span>
            {item.detail && <small>{item.detail}</small>}
          </button>
        </li>
      ))}
    </ul>
  );
}

export function KeyValue({ id, rows = [] }: { id: string; rows?: readonly [string, string][] }) {
  return (
    <dl className="ui-kv" data-ui="key-value" data-id={id}>
      {rows.map(([key, value]) => (
        <div key={key}><dt>{key}</dt><dd>{value}</dd></div>
      ))}
    </dl>
  );
}

export function Table({ id, label, columns = [], rows = [] }: { id: string; label: string; columns?: readonly string[]; rows?: readonly (readonly string[])[] }) {
  return (
    <table className="ui-table" data-ui="table" data-id={id} aria-label={label}>
      <thead><tr>{columns.map((column) => <th key={column}>{column}</th>)}</tr></thead>
      <tbody>{rows.map((row, index) => <tr key={index}>{row.map((cell, cellIndex) => <td key={cellIndex}>{cell}</td>)}</tr>)}</tbody>
    </table>
  );
}

export interface TreeItem {
  id: string;
  label: string;
  depth?: number;
  expanded?: boolean;
}

export function Tree({ id, items = [], onCommand }: { id: string; items?: readonly TreeItem[]; onCommand?: Dispatch }) {
  return (
    <ul className="ui-tree" data-ui="tree" data-id={id} role="tree">
      {items.map((item) => (
        <li key={item.id} role="treeitem" aria-expanded={item.expanded} style={{ paddingLeft: `${(item.depth ?? 0) * 14}px` }}>
          <button type="button" data-command={id} data-value={item.id} onClick={() => send(onCommand, id, item.id)}>
            {item.label}
          </button>
        </li>
      ))}
    </ul>
  );
}

export function Accordion({ id, items = [], open, onCommand }: { id: string; items?: readonly { id: string; label: string; body: string }[]; open?: string; onCommand?: Dispatch }) {
  return (
    <div className="ui-accordion" data-ui="accordion" data-id={id}>
      {items.map((item) => (
        <details key={item.id} open={item.id === open}>
          <summary data-command={id} data-value={item.id} onClick={() => send(onCommand, id, item.id)}>{item.label}</summary>
          <p>{item.body}</p>
        </details>
      ))}
    </div>
  );
}

export function Breadcrumbs({ id, items = [], onCommand }: { id: string; items?: readonly string[]; onCommand?: Dispatch }) {
  return (
    <nav className="ui-breadcrumbs" data-ui="breadcrumbs" data-id={id} aria-label="Breadcrumb">
      <ol>
        {items.map((item, index) => (
          <li key={item}>
            <button type="button" data-command={id} data-value={index} onClick={() => send(onCommand, id, index)}>{item}</button>
          </li>
        ))}
      </ol>
    </nav>
  );
}

export function Pagination({ id, page = 1, pages = 1, onCommand }: { id: string; page?: number; pages?: number; onCommand?: Dispatch }) {
  return (
    <nav className="ui-pagination" data-ui="pagination" data-id={id} aria-label="Pagination">
      <button type="button" data-command={id} data-value={page - 1} disabled={page <= 1} onClick={() => send(onCommand, id, page - 1)}>Previous</button>
      <span className="ui-mono">{page} / {pages}</span>
      <button type="button" data-command={id} data-value={page + 1} disabled={page >= pages} onClick={() => send(onCommand, id, page + 1)}>Next</button>
    </nav>
  );
}

export function Stepper({ id, steps = [], active = 0 }: { id: string; steps?: readonly string[]; active?: number }) {
  return (
    <ol className="ui-stepper" data-ui="stepper" data-id={id}>
      {steps.map((step, index) => (
        <li key={step} aria-current={index === active ? 'step' : undefined} className={index < active ? 'done' : undefined}>
          <span className="ui-mono">{index + 1}</span>{step}
        </li>
      ))}
    </ol>
  );
}

export function Timeline({ id, events = [] }: { id: string; events?: readonly { id: string; label: string; when: string }[] }) {
  return (
    <ol className="ui-timeline" data-ui="timeline" data-id={id}>
      {events.map((event) => (
        <li key={event.id}><time>{event.when}</time><span>{event.label}</span></li>
      ))}
    </ol>
  );
}

export function Chart({ id, label, values = [] }: { id: string; label: string; values?: readonly number[] }) {
  const max = Math.max(1, ...values);
  return (
    <figure className="ui-chart" data-ui="chart" data-id={id} role="img" aria-label={label}>
      {values.map((value, index) => <span key={index} style={{ height: `${(value / max) * 100}%` }} />)}
      <figcaption>{label}</figcaption>
    </figure>
  );
}

export function Calendar({ id, month = 'December 2026', days = 31, active = 12, onCommand }: { id: string; month?: string; days?: number; active?: number; onCommand?: Dispatch }) {
  return (
    <div className="ui-calendar" data-ui="calendar" data-id={id}>
      <strong>{month}</strong>
      <div role="grid">
        {Array.from({ length: days }, (_, index) => (
          <button key={index} type="button" role="gridcell" aria-selected={index + 1 === active} data-command={id} data-value={index + 1} onClick={() => send(onCommand, id, index + 1)}>
            {index + 1}
          </button>
        ))}
      </div>
    </div>
  );
}

export function Rating({ id, label, value = 0, max = 5, onCommand }: { id: string; label: string; value?: number; max?: number; onCommand?: Dispatch }) {
  return (
    <div className="ui-rating" data-ui="rating" data-id={id} role="group" aria-label={label}>
      {Array.from({ length: max }, (_, index) => (
        <button key={index} type="button" aria-label={`${index + 1} of ${max}`} aria-pressed={index < value} data-command={id} data-value={index + 1} onClick={() => send(onCommand, id, index + 1)}>
          {index < value ? '★' : '☆'}
        </button>
      ))}
    </div>
  );
}

export function ColorPicker({ id, label, value = '#6ea8fe', onCommand }: { id: string; label: string; value?: string; onCommand?: Dispatch }) {
  return (
    <label className="ui-color" data-ui="color-picker" data-id={id}>
      <span className="ui-field-label">{label}</span>
      <input type="color" defaultValue={value} data-command={id} onChange={(event) => send(onCommand, id, event.currentTarget.value)} />
      <span className="ui-mono">{value}</span>
    </label>
  );
}

export function FilePicker({ id, label, files = [], onCommand }: { id: string; label: string; files?: readonly string[]; onCommand?: Dispatch }) {
  return (
    <div className="ui-files" data-ui="file-picker" data-id={id}>
      <strong>{label}</strong>
      <ul>
        {files.map((file) => (
          <li key={file}><button type="button" data-command={id} data-value={file} onClick={() => send(onCommand, id, file)}>{file}</button></li>
        ))}
      </ul>
    </div>
  );
}

export function Carousel({ id, slides = [], active = 0, onCommand }: { id: string; slides?: readonly string[]; active?: number; onCommand?: Dispatch }) {
  return (
    <div className="ui-carousel" data-ui="carousel" data-id={id} aria-roledescription="carousel">
      <div>{slides[active] ?? ''}</div>
      <div className="ui-carousel-dots">
        {slides.map((slide, index) => (
          <button key={slide} type="button" aria-label={`Slide ${index + 1}`} aria-current={index === active} data-command={id} data-value={index} onClick={() => send(onCommand, id, index)} />
        ))}
      </div>
    </div>
  );
}

export function Gallery({ id, items = [], onCommand }: { id: string; items?: readonly string[]; onCommand?: Dispatch }) {
  return (
    <div className="ui-gallery" data-ui="gallery" data-id={id}>
      {items.map((item, index) => (
        <button key={item} type="button" data-command={id} data-value={index} onClick={() => send(onCommand, id, index)}>{item}</button>
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ chrome */

export function Header({ id, label, children }: BaseProps) {
  return <header className="ui-header" data-ui="header" data-id={id}><h2>{label}</h2>{children}</header>;
}

export function Footer({ id, children }: BaseProps) {
  return <footer className="ui-footer" data-ui="footer" data-id={id}>{children}</footer>;
}

export function NavBar({ id, items = [], active, onCommand }: BaseProps & { items?: readonly Option[]; active?: string }) {
  return (
    <nav className="ui-nav" data-ui="navigation-bar" data-id={id} aria-label="Main">
      {items.map((item) => (
        <button key={item.id} type="button" data-command={id} data-value={item.id} aria-current={item.id === active ? 'page' : undefined} onClick={() => send(onCommand, id, item.id)}>
          {item.label}
        </button>
      ))}
    </nav>
  );
}

export function Sidebar({ id, items = [], active, onCommand }: BaseProps & { items?: readonly Option[]; active?: string }) {
  return (
    <aside className="ui-sidebar" data-ui="sidebar" data-id={id}>
      <nav aria-label="Sections">
        {items.map((item) => (
          <button key={item.id} type="button" data-command={id} data-value={item.id} aria-current={item.id === active ? 'page' : undefined} onClick={() => send(onCommand, id, item.id)}>
            {item.label}
          </button>
        ))}
      </nav>
    </aside>
  );
}

export function Hero({ id, label, children }: BaseProps) {
  return <section className="ui-hero" data-ui="hero" data-id={id}><h2>{label}</h2>{children}</section>;
}

export function Modal({ id, label, open = true, onCommand, children }: BaseProps & { open?: boolean }) {
  if (!open) return null;
  return (
    <div className="ui-modal-backdrop">
      <div className="ui-modal" data-ui="modal" data-id={id} role="dialog" aria-modal="true" aria-label={label}>
        <h3>{label}</h3>
        {children}
        <IconButton id={`${id}.close`} label="Close" onCommand={onCommand}>×</IconButton>
      </div>
    </div>
  );
}
