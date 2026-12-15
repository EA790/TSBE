/**
 * Portfolio feature contract.
 *
 * The same shape as the rest of the engine — an id, a described surface, a
 * deterministic self-check — with one change: a portfolio component is judged by
 * the scene it emits at a given time, so `build` is part of the contract and the
 * checks can assert on both the geometry model and the painted nodes.
 *
 * `build` is pure: time in, display list out. That is what lets the runner prove
 * a component's motion ("at 180 ms the second tile is still waiting") without a
 * browser, a frame loop or a sleep.
 */

import type { Rect } from '../../ui/core/layout';
import type { HitRegion, Node } from '../../ui/core/draw';
import type { Check } from '../../games/core/feature';
import type { PortfolioPalette } from './palette';

export { eq, near, throws, truth } from '../../games/core/feature';
export type { Check };

export type SceneContract = 'paint' | 'paint+input';

export interface Scene {
  nodes: readonly Node[];
  regions: readonly HitRegion[];
}

export interface PortfolioFeature {
  /** Stable number from the brief: 1..10, in the order the brief lists them. */
  id: number;
  key: string;
  name: string;
  /** The one line this component exists to answer. */
  intent: string;
  /**
   * Reference recovered from the brief's link annotations. The PDF's text was
   * unrecoverable, so the mapping of link to component is inferred from order
   * and is labelled as such wherever it is shown.
   */
  reference?: string;
  api: readonly string[];
  contract: SceneContract;
  /** The scene at `t` milliseconds after the component mounts. */
  build(t: number, area: Rect, palette: PortfolioPalette): Scene;
  check(c: Check): void;
}

export const definePortfolio = (feature: PortfolioFeature): PortfolioFeature => feature;

/** Every node in a scene, flattened, for assertions about paint order. */
export const textOf = (scene: Scene): string[] =>
  scene.nodes
    .filter((node): node is Extract<Node, { kind: 'text' }> => node.kind === 'text')
    .map((node) => node.text);

/** Whether a scene paints anything at all. A component that renders nothing fails. */
export const paints = (scene: Scene): boolean => scene.nodes.length > 0;
