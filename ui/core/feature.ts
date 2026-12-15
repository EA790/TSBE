/**
 * Feature contract for the UI package.
 *
 * Same shape as the game and app packages — an id, a described surface and a
 * deterministic self-check — with one addition: `contract` states what the host
 * has to do with the output. `paint` means the display list is the whole story;
 * `paint+input` means the host must also forward pointer or key events; and
 * `host-api` means a platform API (a file dialog, a clipboard) is required and
 * only the model half is real here.
 */

import type { Check } from '../../games/core/feature';

export { eq, near, truth, throws } from '../../games/core/feature';
export type { Check };

export type UiGroup = 'components' | 'menus' | 'ux';

export type Contract = 'paint' | 'paint+input' | 'host-api';

export interface UiFeature {
  id: number;
  key: string;
  name: string;
  group: UiGroup;
  api: readonly string[];
  contract: Contract;
  check(c: Check): void | Promise<void>;
}

export const defineUiFeature = (feature: UiFeature): UiFeature => feature;
