/**
 * The viewport hint is asserted, not eyeballed: an end-to-end check looks for
 * this caption, and a wording change used to fail that check for a reason that
 * had nothing to do with the scene. The component and this test read the same
 * constant, so the expected string cannot drift from the rendered string.
 */
import { describe, it, expect, afterEach } from 'vitest';

import {
  VIEWPORT_HINT_POINTER,
  VIEWPORT_HINT_TOUCH,
  viewportHint,
} from '../engine-shell/ui-kit/studio/copy';

describe('studio viewport hint', () => {
  afterEach(() => {
    delete (globalThis as { window?: unknown }).window;
  });

  it('names both gestures a mouse user has', () => {
    expect(VIEWPORT_HINT_POINTER).toBe('Drag to orbit · scroll to dolly');
    expect(VIEWPORT_HINT_POINTER).toContain('Drag to orbit');
    expect(VIEWPORT_HINT_POINTER).toContain('scroll to dolly');
  });

  it('uses the pinch wording on a coarse pointer instead of scroll', () => {
    expect(VIEWPORT_HINT_TOUCH).toBe('Drag to orbit · pinch to dolly');
    expect(VIEWPORT_HINT_TOUCH).not.toContain('scroll');
  });

  it('falls back to the pointer wording without a window', () => {
    expect(viewportHint()).toBe(VIEWPORT_HINT_POINTER);
  });

  it('switches on the media query result', () => {
    const setCoarse = (coarse: boolean) => {
      (globalThis as { window?: unknown }).window = {
        matchMedia: () => ({ matches: coarse }),
      };
    };
    setCoarse(true);
    expect(viewportHint()).toBe(VIEWPORT_HINT_TOUCH);
    setCoarse(false);
    expect(viewportHint()).toBe(VIEWPORT_HINT_POINTER);
  });
});
