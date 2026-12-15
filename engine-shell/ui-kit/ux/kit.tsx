/**
 * React UX kit.
 *
 * Feedback, motion, gestures and overlay behaviour that belong to the surface.
 * The rule from the UI step carries over: these components never own game
 * state. They own the *feel* of a command — how a press settles, how a sheet
 * snaps, how a toast queues — and they are deliberately small enough to be
 * server-rendered or driven by a pure function in a check.
 *
 * Anything that decides "what happened" (a command's result) comes from Rust;
 * anything that decides "how it looks on the way there" lives here.
 */
import {
  useCallback, useEffect, useMemo, useRef, useState,
  type CSSProperties, type ReactNode,
} from 'react';

/* ------------------------------------------------------------------ motion */

export const DURATION = { instant: 0, quick: 90, base: 200, slow: 320 } as const;

export const EASING = {
  standard: 'cubic-bezier(0.2, 0, 0, 1)',
  enter: 'cubic-bezier(0.05, 0.7, 0.1, 1)',
  exit: 'cubic-bezier(0.3, 0, 0.8, 0.15)',
  spring: 'cubic-bezier(0.2, 0.9, 0.2, 1.15)',
} as const;

const clamp01 = (value: number): number => (value < 0 ? 0 : value > 1 ? 1 : value);
const clamp = (value: number, min: number, max: number): number =>
  value < min ? min : value > max ? max : value;

/** Scale of a control while pressed: 1 → 0.97 over 90ms. */
export function pressScale(pressed: boolean, elapsed = 0, duration = DURATION.quick): number {
  if (!(duration > 0)) throw new RangeError('a press needs a positive duration');
  if (!pressed) return 1;
  return 1 - 0.03 * clamp01(elapsed / duration);
}

/** A ripple grows to its maximum while fading out. */
export function ripple(elapsed: number, maxRadius = 48, duration = 300): { radius: number; opacity: number } {
  if (!(maxRadius > 0)) throw new RangeError('a ripple needs a positive radius');
  if (!(duration > 0)) throw new RangeError('a ripple needs a positive duration');
  const t = clamp01(elapsed / duration);
  return { radius: maxRadius * Math.sqrt(t), opacity: 0.18 * (1 - t) };
}

/** Toggle knobs overshoot slightly, then settle. */
export function toggleKick(t: number, overshoot = 1.08): number {
  if (overshoot < 1) throw new RangeError('a toggle overshoot cannot be under one');
  const progress = clamp01(t);
  return progress + Math.sin(progress * Math.PI) * (overshoot - 1) * (1 - progress);
}

export function fadeStyle(progress: number, distance = 12): CSSProperties {
  const t = clamp01(progress);
  return { opacity: t, transform: `translateY(${(1 - t) * distance}px)`, transition: `opacity ${DURATION.base}ms ${EASING.standard}, transform ${DURATION.base}ms ${EASING.standard}` };
}

export function slideZoomStyle(progress: number, axis: 'x' | 'y' = 'y', distance = 40, scaleFrom = 0.96): CSSProperties {
  const t = clamp01(progress);
  const offset = (1 - t) * distance;
  return {
    opacity: t,
    transform: `translate${axis.toUpperCase()}(${offset}px) scale(${scaleFrom + (1 - scaleFrom) * t})`,
    transition: `opacity ${DURATION.base}ms ${EASING.enter}, transform ${DURATION.base}ms ${EASING.enter}`,
  };
}

/** Critically damped spring step, used by sheets and toggles. */
export function springStep(value: number, target: number, velocity: number, dt = 1 / 60, stiffness = 180, damping = 22): { value: number; velocity: number } {
  if (!(dt > 0)) throw new RangeError('a spring step needs a positive dt');
  const accel = (target - value) * stiffness - velocity * damping;
  const nextVelocity = velocity + accel * dt;
  return { value: value + nextVelocity * dt, velocity: nextVelocity };
}

/** Sticky header offset: pinned to the viewport once scrolled past. */
export function stickyOffset(scrollTop: number, naturalTop: number, headerHeight: number): number {
  if (scrollTop <= naturalTop) return 0;
  return scrollTop - naturalTop + headerHeight;
}

export function parallaxOffset(scrollTop: number, factor = 0.35): number {
  return -scrollTop * clamp(factor, 0, 1);
}

/** Reduces a scroll delta at the edge, the way iOS rubber-bands. */
export function rubberBand(distance: number, dimension: number, resistance = 0.55): number {
  if (!(dimension > 0)) return 0;
  const sign = distance < 0 ? -1 : 1;
  const magnitude = Math.abs(distance);
  return sign * ((1 - 1 / ((magnitude * resistance) / dimension + 1)) * dimension);
}

export const SWIPE_THRESHOLD = 64;

/** Progress of a swipe toward its action, plus whether it has committed. */
export function swipeProgress(dx: number, threshold = SWIPE_THRESHOLD): { progress: number; committed: boolean } {
  const progress = clamp01(Math.abs(dx) / threshold);
  return { progress, committed: Math.abs(dx) >= threshold };
}

export function settleSwipe(dx: number, threshold = SWIPE_THRESHOLD): 'open' | 'closed' {
  return Math.abs(dx) >= threshold ? 'open' : 'closed';
}

/** Pull-to-refresh: the indicator appears after 8px and arms at 72px. */
export function pullProgress(dy: number, arm = 72): { visible: boolean; armed: boolean; progress: number } {
  const travel = Math.max(0, dy);
  return { visible: travel > 8, armed: travel >= arm, progress: clamp01(travel / arm) };
}

/* ---------------------------------------------------------------- gestures */

export type GestureKind = 'tap' | 'long-press' | 'swipe' | 'pinch' | 'rotate';

export interface PointerSample {
  id: number;
  x: number;
  y: number;
}

export interface GestureResult {
  kind: GestureKind;
  /** Distance for a swipe, scale factor for a pinch, degrees for a rotate. */
  value: number;
  direction?: 'left' | 'right' | 'up' | 'down';
}

export const LONG_PRESS_MS = 480;

/**
 * Recognises one gesture from a pointer start and end. Kept pure so the check
 * can call it with numbers instead of synthesising DOM events.
 */
export function recognise(
  start: { x: number; y: number; at: number },
  end: { x: number; y: number; at: number },
  options: { longPressMs?: number; swipePx?: number } = {},
): GestureResult {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  const distance = Math.hypot(dx, dy);
  const elapsed = end.at - start.at;
  if (distance <= 6 && elapsed >= (options.longPressMs ?? LONG_PRESS_MS)) {
    return { kind: 'long-press', value: elapsed };
  }
  if (distance >= (options.swipePx ?? 32)) {
    const direction = Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? 'right' : 'left') : dy > 0 ? 'down' : 'up';
    return { kind: 'swipe', value: distance, direction };
  }
  return { kind: 'tap', value: distance };
}

/** Two-finger scale and rotation from a previous and current pair. */
export function pinchRotate(previous: readonly PointerSample[], current: readonly PointerSample[]): { scale: number; rotation: number } {
  if (previous.length < 2 || current.length < 2) return { scale: 1, rotation: 0 };
  const [a0, b0] = [previous[0]!, previous[1]!];
  const [a1, b1] = [current[0]!, current[1]!];
  const before = Math.hypot(b0.x - a0.x, b0.y - a0.y) || 1;
  const after = Math.hypot(b1.x - a1.x, b1.y - a1.y);
  const angleBefore = Math.atan2(b0.y - a0.y, b0.x - a0.x);
  const angleAfter = Math.atan2(b1.y - a1.y, b1.x - a1.x);
  const degrees = ((angleAfter - angleBefore) * 180) / Math.PI;
  return { scale: after / before, rotation: ((degrees + 540) % 360) - 180 };
}

/** Zoom bounds for a pinchable image. */
export function clampZoom(scale: number, min = 1, max = 4): number {
  if (min > max) throw new RangeError('zoom minimum cannot exceed its maximum');
  return clamp(scale, min, max);
}

/** Which page a snap-scroll offset lands on. */
export function snapTo(offset: number, page: number, velocity = 0): number {
  const projected = offset + velocity * 0.2;
  return Math.max(0, Math.round(projected / page));
}

/* ------------------------------------------------------------------ haptics */

export type HapticKind = 'selection' | 'light' | 'medium' | 'heavy' | 'success' | 'warning' | 'error';

export const HAPTICS: Record<HapticKind, { pattern: readonly number[]; purpose: string }> = {
  selection: { pattern: [8], purpose: 'A value changed under the finger' },
  light: { pattern: [12], purpose: 'A small confirmation' },
  medium: { pattern: [24], purpose: 'An action landed' },
  heavy: { pattern: [40], purpose: 'A destructive or weighty action' },
  success: { pattern: [16, 40, 16], purpose: 'A task finished' },
  warning: { pattern: [24, 60, 24], purpose: 'Something needs attention' },
  error: { pattern: [60, 40, 60], purpose: 'An action failed' },
};

/**
 * Fires the platform's vibration API when it exists. Returns whether it was
 * delivered, so the caller can fall back to a visual pulse.
 */
export function fireHaptic(kind: HapticKind, host?: { vibrate(pattern: number[]): boolean }): boolean {
  const pattern = HAPTICS[kind].pattern;
  if (!host) return false;
  return host.vibrate([...pattern]);
}

export function useHaptics(): (kind: HapticKind) => boolean {
  return useCallback((kind: HapticKind) => {
    const nav = typeof navigator === 'undefined' ? undefined : (navigator as Navigator & { vibrate?: (p: number[]) => boolean });
    if (!nav?.vibrate) return false;
    return nav.vibrate([...HAPTICS[kind].pattern]);
  }, []);
}

/* ----------------------------------------------------------------- overlays */

export interface ToastItem {
  id: number;
  message: string;
  tone: 'neutral' | 'good' | 'warn' | 'bad';
}

/** A toast queue caps visible messages and drops the oldest. */
export function queueToast(queue: readonly ToastItem[], next: ToastItem, limit = 3): ToastItem[] {
  if (limit < 1) throw new RangeError('a queue needs room for one toast');
  return [...queue, next].slice(-limit);
}

export function ToastHost({ toasts, onDismiss }: { toasts: readonly ToastItem[]; onDismiss: (id: number) => void }) {
  return (
    <div className="ux-toasts" aria-live="polite" aria-atomic="false">
      {toasts.map((toast) => (
        <div key={toast.id} className={`ux-toast tone-${toast.tone}`} role="status">
          <span>{toast.message}</span>
          <button type="button" aria-label="Dismiss" onClick={() => onDismiss(toast.id)}>×</button>
        </div>
      ))}
    </div>
  );
}

export function Snackbar({ message, action, onAction }: { message: string; action: string; onAction?: () => void }) {
  return (
    <div className="ux-snackbar" role="status">
      <span>{message}</span>
      <button type="button" onClick={onAction}>{action}</button>
    </div>
  );
}

export function ConfirmDialog({ title, body, confirm = 'Confirm', cancel = 'Cancel', onConfirm, onCancel }: {
  title: string; body: string; confirm?: string; cancel?: string; onConfirm?: () => void; onCancel?: () => void;
}) {
  return (
    <div className="ux-dialog-backdrop">
      <div className="ux-dialog" role="alertdialog" aria-modal="true" aria-labelledby="ux-dialog-title">
        <h3 id="ux-dialog-title">{title}</h3>
        <p>{body}</p>
        <div className="ux-dialog-actions">
          <button type="button" onClick={onCancel}>{cancel}</button>
          <button type="button" className="danger" onClick={onConfirm}>{confirm}</button>
        </div>
      </div>
    </div>
  );
}

export function ProgressIndicator({ value, label }: { value: number; label: string }) {
  const percent = clamp(value, 0, 1) * 100;
  return (
    <div className="ux-progress" role="progressbar" aria-label={label} aria-valuenow={Math.round(percent)} aria-valuemin={0} aria-valuemax={100}>
      <span style={{ width: `${percent}%` }} />
    </div>
  );
}

export function SkeletonScreen({ rows = 3, label = 'Loading' }: { rows?: number; label?: string }) {
  return (
    <div className="ux-skeleton-screen" role="status" aria-label={label}>
      {Array.from({ length: rows }, (_, index) => (
        <span key={index} style={{ width: `${90 - index * 12}%` }} />
      ))}
    </div>
  );
}

/* -------------------------------------------------------------------- state */

export interface History<T> {
  past: T[];
  present: T;
  future: T[];
}

export function pushHistory<T>(history: History<T>, next: T, limit = 50): History<T> {
  const past = [...history.past, history.present].slice(-limit);
  return { past, present: next, future: [] };
}

export function undo<T>(history: History<T>): History<T> {
  const previous = history.past.at(-1);
  if (previous === undefined) return history;
  return { past: history.past.slice(0, -1), present: previous, future: [history.present, ...history.future] };
}

export function redo<T>(history: History<T>): History<T> {
  const next = history.future[0];
  if (next === undefined) return history;
  return { past: [...history.past, history.present], present: next, future: history.future.slice(1) };
}

export function useUndo<T>(initial: T): { state: T; set(next: T): void; undo(): void; redo(): void; canUndo: boolean; canRedo: boolean } {
  const [history, setHistory] = useState<History<T>>({ past: [], present: initial, future: [] });
  return {
    state: history.present,
    set: (next) => setHistory((current) => pushHistory(current, next)),
    undo: () => setHistory((current) => undo(current)),
    redo: () => setHistory((current) => redo(current)),
    canUndo: history.past.length > 0,
    canRedo: history.future.length > 0,
  };
}

/** Auto-save cadence: dirty only saves at the interval, and never twice. */
export function autoSave(state: { dirty: boolean; lastSaved: number }, now: number, interval = 5000): { dirty: boolean; lastSaved: number; saved: boolean } {
  if (!state.dirty || now - state.lastSaved < interval) return { ...state, saved: false };
  return { dirty: false, lastSaved: now, saved: true };
}

/** Selection helpers for multi-select lists. */
export function toggleSelection(selected: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(selected);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}

/** Range selection: every id between anchor and target, inclusive. */
export function rangeSelection(order: readonly string[], anchor: string, target: string): string[] {
  const from = order.indexOf(anchor);
  const to = order.indexOf(target);
  if (from < 0 || to < 0) return [];
  const [start, end] = from <= to ? [from, to] : [to, from];
  return order.slice(start, end + 1);
}

/** Infinite scroll: the next page loads when the sentinel enters view. */
export function nextPage(page: number, total: number, loading: boolean): number | null {
  if (loading || page >= total) return null;
  return page + 1;
}

export function dropIndex(from: number, to: number, length: number): number {
  if (from < 0 || from >= length) return -1;
  return clamp(to, 0, length - 1);
}

/* ---------------------------------------------------------------- a11y/theme */

/** Tab order stays inside a container, wrapping at both ends. */
export function trapTab(index: number, count: number, backwards: boolean): number {
  if (count <= 0) return -1;
  const step = backwards ? -1 : 1;
  return (index + step + count) % count;
}

export function matchShortcut(event: { key: string; meta?: boolean; ctrl?: boolean; shift?: boolean }, binding: { key: string; meta?: boolean; ctrl?: boolean; shift?: boolean }): boolean {
  return event.key.toLowerCase() === binding.key.toLowerCase()
    && Boolean(event.meta) === Boolean(binding.meta)
    && Boolean(event.ctrl) === Boolean(binding.ctrl)
    && Boolean(event.shift) === Boolean(binding.shift);
}

/** Normalises a spoken phrase into a command, ignoring filler words. */
export function parseVoiceCommand(phrase: string): { verb: string; target: string } | null {
  const words = phrase.toLowerCase().replace(/[^a-z0-9 ]/g, ' ').split(/\s+/).filter(Boolean);
  const filler = new Set(['please', 'the', 'a', 'an', 'my', 'now', 'can', 'you']);
  const clean = words.filter((word) => !filler.has(word));
  const verb = clean[0];
  if (!verb) return null;
  return { verb, target: clean.slice(1).join(' ') };
}

export type ThemeMode = 'dark' | 'light' | 'high-contrast';

export const THEME_TOKENS: Record<ThemeMode, { back: string; ink: string; dim: string; accent: string }> = {
  dark: { back: '#0b1018', ink: '#e9edf5', dim: '#97a3b6', accent: '#6ea8fe' },
  light: { back: '#f7f4ee', ink: '#16202e', dim: '#5b6675', accent: '#1f5fbf' },
  'high-contrast': { back: '#000000', ink: '#ffffff', dim: '#d0d0d0', accent: '#ffd400' },
};

export function themeVars(mode: ThemeMode): CSSProperties {
  const tokens = THEME_TOKENS[mode];
  return { background: tokens.back, color: tokens.ink, '--accent': tokens.accent } as CSSProperties;
}

/** Font scaling keeps the body readable up to 200% without overflowing. */
export function scaleType(size: number, scale: number, max = 32): number {
  return clamp(Math.round(size * clamp(scale, 0.8, 2)), 11, max);
}

export function textDirection(locale: string): 'rtl' | 'ltr' {
  return /^(ar|fa|he|ur)(-|$)/i.test(locale) ? 'rtl' : 'ltr';
}

/** Mirrors a horizontal offset for right-to-left layouts. */
export function flipX(x: number, rtl: boolean): number {
  return rtl ? -x : x;
}

export function contrastRatio(a: string, b: string): number {
  const luminance = (hex: string): number => {
    const text = hex.replace('#', '');
    const full = text.length === 3 ? text.split('').map((c) => c + c).join('') : text;
    const [r, g, bl] = [0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16) / 255);
    const channel = (v: number): number => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * channel(r ?? 0) + 0.7152 * channel(g ?? 0) + 0.0722 * channel(bl ?? 0);
  };
  const [l1, l2] = [luminance(a), luminance(b)];
  const [light, dark] = l1 > l2 ? [l1, l2] : [l2, l1];
  return (light + 0.05) / (dark + 0.05);
}

export function highContrastAccent(ratio: number): string {
  return ratio >= 4.5 ? 'pass' : ratio >= 3 ? 'large-text only' : 'fail';
}

/** Colour-blind safe replacements for the difficulty scale. */
export const COLORBLIND_SAFE = ['#0072b2', '#e69f00', '#009e73', '#cc79a7'] as const;

export function colourBlindPalette(index: number): string {
  return COLORBLIND_SAFE[((index % COLORBLIND_SAFE.length) + COLORBLIND_SAFE.length) % COLORBLIND_SAFE.length]!;
}

/* --------------------------------------------------------------------- hooks */

/** True when the person has asked for less motion. */
export function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const query = matchMedia('(prefers-reduced-motion: reduce)');
    setReduced(query.matches);
    const listener = (event: MediaQueryListEvent): void => setReduced(event.matches);
    query.addEventListener('change', listener);
    return () => query.removeEventListener('change', listener);
  }, []);
  return reduced;
}

/** Motion is skipped entirely under reduced motion; the end state still applies. */
export function motionDuration(reduced: boolean, duration: number = DURATION.base): number {
  return reduced ? 0 : duration;
}

export function useLongPress(onLongPress: () => void, delay = LONG_PRESS_MS) {
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const clear = useCallback(() => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  }, []);
  useEffect(() => clear, [clear]);
  return {
    onPointerDown: () => {
      clear();
      timer.current = setTimeout(onLongPress, delay);
    },
    onPointerUp: clear,
    onPointerLeave: clear,
    onPointerCancel: clear,
  };
}

export function useHover(): { hovered: boolean; bind: { onPointerEnter(): void; onPointerLeave(): void } } {
  const [hovered, setHovered] = useState(false);
  return { hovered, bind: { onPointerEnter: () => setHovered(true), onPointerLeave: () => setHovered(false) } };
}

/** Focus ring is only drawn for keyboard focus, never for a mouse press. */
export function focusRing(visible: boolean): CSSProperties {
  return visible ? { outline: '2px solid var(--accent)', outlineOffset: '2px' } : { outline: 'none' };
}

/** Focus trap: remembers the container and cycles Tab inside it. */
export function useFocusTrap(active: boolean) {
  const ref = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!active || !ref.current) return;
    const container = ref.current;
    const focusable = (): HTMLElement[] => Array.from(container.querySelectorAll<HTMLElement>('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'));
    const onKey = (event: KeyboardEvent): void => {
      if (event.key !== 'Tab') return;
      const items = focusable();
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    container.addEventListener('keydown', onKey);
    return () => container.removeEventListener('keydown', onKey);
  }, [active]);
  return ref;
}

/** Announcements for screen readers; the visual surface stays unchanged. */
export function useAnnouncer(): { message: string; announce(message: string): void } {
  const [message, setMessage] = useState('');
  return useMemo(() => ({ message, announce: setMessage }), [message]);
}

/* ---------------------------------------------------------------- components */

export function Pressable({ label, onPress, children }: { label: string; onPress?: () => void; children?: ReactNode }) {
  const [pressed, setPressed] = useState(false);
  return (
    <button
      type="button"
      className="ux-pressable"
      aria-label={label}
      style={{ transform: `scale(${pressScale(pressed)})`, transition: `transform ${DURATION.quick}ms ${EASING.standard}` }}
      onPointerDown={() => setPressed(true)}
      onPointerUp={() => setPressed(false)}
      onPointerLeave={() => setPressed(false)}
      onClick={onPress}
    >
      {children ?? label}
    </button>
  );
}

export function Ripple({ elapsed, maxRadius = 48 }: { elapsed: number; maxRadius?: number }) {
  const { radius, opacity } = ripple(elapsed, maxRadius);
  return <span className="ux-ripple" aria-hidden="true" style={{ width: radius * 2, height: radius * 2, opacity }} />;
}

export function Fade({ progress, children }: { progress: number; children?: ReactNode }) {
  return <div style={fadeStyle(progress)}>{children}</div>;
}

export function SlideZoom({ progress, children }: { progress: number; children?: ReactNode }) {
  return <div style={slideZoomStyle(progress)}>{children}</div>;
}

export function PullToRefresh({ progress, label = 'Release to refresh' }: { progress: number; label?: string }) {
  const state = pullProgress(progress * 72);
  return (
    <div className="ux-pull" role="status" aria-label={label}>
      <span style={{ height: Math.max(0, state.progress * 48) }} />
      <small>{state.armed ? 'Release to refresh' : 'Pull to refresh'}</small>
    </div>
  );
}

export function SwipeRow({ label, action = 'Delete', offset = 0 }: { label: string; action?: string; offset?: number }) {
  const { progress } = swipeProgress(offset);
  return (
    <div className="ux-swipe-row">
      <span className="ux-swipe-action" style={{ opacity: progress }} aria-hidden="true">{action}</span>
      <div style={{ transform: `translateX(${clamp(offset, -120, 120)}px)`, transition: `transform ${DURATION.base}ms ${EASING.standard}` }}>{label}</div>
    </div>
  );
}

export function Tooltip({ children, text, delay = 400 }: { children?: ReactNode; text: string; delay?: number }) {
  return (
    <span className="ux-tooltip" data-delay={delay}>
      {children}
      <span role="tooltip" className="ux-tooltip-body">{text}</span>
    </span>
  );
}

export function BeforeAfterSlider({ before, after, position = 0.5 }: { before: string; after: string; position?: number }) {
  const split = Math.round(clamp01(position) * 100);
  return (
    <div className="ux-before-after" role="img" aria-label={`${before} before, ${after} after`}>
      <div className="ux-before" style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }}>{before}</div>
      <div className="ux-after">{after}</div>
      <span className="ux-split" style={{ left: `${split}%` }} aria-hidden="true" />
    </div>
  );
}

export function ZoomableImage({ src, scale = 1 }: { src: string; scale?: number }) {
  return (
    <div className="ux-zoom" role="img" aria-label="Zoomable image" data-zoom={clampZoom(scale).toFixed(2)}>
      <img src={src} alt="" style={{ transform: `scale(${clampZoom(scale)})`, transition: `transform ${DURATION.base}ms ${EASING.standard}` }} />
    </div>
  );
}

export function SnapScroller({ pages, index = 0 }: { pages: readonly string[]; index?: number }) {
  return (
    <div className="ux-snap" style={{ transform: `translateX(${-index * 100}%)`, transition: `transform ${DURATION.slow}ms ${EASING.standard}` }}>
      {pages.map((page) => <div key={page}>{page}</div>)}
    </div>
  );
}

export function LiveRegion({ message }: { message: string }) {
  return <p className="ux-live" role="status" aria-live="polite">{message}</p>;
}

export function StickyHeader({ title, pinned }: { title: string; pinned: boolean }) {
  return (
    <div className={pinned ? 'ux-sticky pinned' : 'ux-sticky'} style={{ position: pinned ? 'sticky' : 'static', top: 0 }}>
      <strong>{title}</strong>
    </div>
  );
}

export function UndoBar({ canUndo, canRedo, onUndo, onRedo }: { canUndo: boolean; canRedo: boolean; onUndo?: () => void; onRedo?: () => void }) {
  return (
    <div className="ux-undo" role="toolbar" aria-label="History">
      <button type="button" onClick={onUndo} disabled={!canUndo}>Undo</button>
      <button type="button" onClick={onRedo} disabled={!canRedo}>Redo</button>
    </div>
  );
}
