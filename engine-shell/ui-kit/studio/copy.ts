/**
 * Fixed Studio strings that a check or a test depends on.
 *
 * The viewport hint is here rather than inline because a wording change is
 * invisible: the hint is a small caption, and an end-to-end check that looks for
 * the old text fails for a reason that has nothing to do with the scene. Both the
 * component and `tests/studio-copy.test.ts` read this constant, so the expected
 * text cannot drift from the rendered text.
 */

/** Mouse wording: desktop and laptop, where the scene is dragged and dollied. */
export const VIEWPORT_HINT_POINTER = 'Drag to orbit · scroll to dolly';

/** Touch wording: one finger orbits, two pinch to dolly. */
export const VIEWPORT_HINT_TOUCH = 'Drag to orbit · pinch to dolly';

/**
 * The hint the viewport renders. A coarse pointer (touch) gets the pinch
 * wording; everything else gets the scroll wording. `matchMedia` is read at
 * call time so a laptop with a touchscreen is not pinned to one answer.
 */
export function viewportHint(): string {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return VIEWPORT_HINT_POINTER;
  }
  return window.matchMedia('(pointer: coarse)').matches ? VIEWPORT_HINT_TOUCH : VIEWPORT_HINT_POINTER;
}
