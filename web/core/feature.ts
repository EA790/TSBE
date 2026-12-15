/**
 * Feature contract for the web package.
 *
 * Same shape as the game, app, UI and UX packages — id, described surface,
 * deterministic self-check — with one field that matters more here: `boundary`.
 *
 * The browser supplies the DOM, `fetch`, `localStorage`, a service worker
 * container and a WebSocket. None of those exist in this package, on purpose:
 * `types: []` means a module cannot reach for `document` even by accident. So a
 * web feature is always the part that can be pure — a policy, a serializer, a
 * parser, a state machine — and `boundary` says whether the host must do
 * anything beyond calling it.
 */

import type { Check } from '../../games/core/feature';

export { eq, near, truth, throws } from '../../games/core/feature';
export type { Check };

export type WebArea = 'ui' | 'core';

/**
 * `pure` — the function is the whole behaviour.
 * `host-api` — the model is real and checked, but a platform API (DOM, network,
 * sockets, storage) has to be supplied by the host before anything is visible.
 */
export type WebBoundary = 'pure' | 'host-api';

export interface WebFeature {
  id: number;
  key: string;
  name: string;
  area: WebArea;
  /** Where the feature sits in the brief: `ui` for web UI, `core` for core. */
  api: readonly string[];
  boundary: WebBoundary;
  /** One sentence on the host side, or on anything deliberately not implemented. */
  note: string;
  check(c: Check): void | Promise<void>;
}

export const defineWebFeature = (feature: WebFeature): WebFeature => feature;
