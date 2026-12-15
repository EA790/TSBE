/**
 * App feature contract.
 *
 * Reuses the game engine's `Feature` shape so one runner pattern covers both
 * packages: a feature is a value with an id, a key, a described API and a
 * deterministic self-check that runs headless.
 *
 * App features add two fields the game ones do not need:
 *
 *  - `requires` — the platform capabilities the *host* must provide. The engine
 *    can implement a ZIP writer in pure TypeScript; it cannot open a socket.
 *  - `simulated` — true when the engine half is real and tested but the device
 *    half belongs to the app shell. This is recorded in code rather than only in
 *    a doc so a listing cannot overstate what runs here.
 */

export * from '../../games/core/feature';
export type { Feature } from '../../games/core/feature';
/** The per-assertion callback the game package calls `Check`. */
export type { Check as Checker } from '../../games/core/feature';

/** Platform services a host can offer. Nothing here is assumed to exist. */
export type AppCapability =
  | 'files'
  | 'network'
  | 'media'
  | 'device'
  | 'telephony'
  | 'system'
  | 'ui';

export interface AppFeature {
  id: number;
  key: string;
  name: string;
  group: string;
  api: readonly string[];
  requires: readonly AppCapability[];
  /** True when the engine implements the logic and the host supplies the device. */
  simulated: boolean;
  /** One sentence on what the host must inject, for the feature listing. */
  note: string;
  check(c: import('../../games/core/feature').Check): void | Promise<void>;
}

/** Identity helper that keeps a feature literal checked at the definition site. */
export const defineAppFeature = (feature: AppFeature): AppFeature => feature;
