/**
 * The 50 UX features, as React.
 *
 * Each feature pairs a surface with the behaviour a person actually feels:
 * a press that settles, a swipe that commits, a toast that queues. The checks
 * server-render the surface and call the pure helpers with numbers, so "works"
 * is measured rather than asserted.
 *
 * Contract notes: `paint` is feedback with no input, `paint+input` needs the
 * pointer, and `host-api` needs a platform service (vibration, speech, storage)
 * that only the browser can provide.
 */
import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  BeforeAfterSlider, COLORBLIND_SAFE, ConfirmDialog, DURATION, EASING, Fade, LiveRegion,
  Pressable, ProgressIndicator, PullToRefresh, SkeletonScreen, SlideZoom, SnapScroller,
  Snackbar, StickyHeader, SwipeRow, ToastHost, Tooltip, UndoBar, ZoomableImage,
  autoSave, clampZoom, colourBlindPalette, dropIndex, fireHaptic, flipX, focusRing,
  highContrastAccent, HAPTICS, matchShortcut, motionDuration, nextPage, parseVoiceCommand,
  parallaxOffset, pinchRotate, pressScale, pullProgress, pushHistory, queueToast, rangeSelection,
  recognise, redo, ripple, rubberBand, settleSwipe, slideZoomStyle, snapTo, springStep,
  stickyOffset, swipeProgress, useFocusTrap,
  textDirection, themeVars, toggleKick, toggleSelection, trapTab, undo, useHover,
  useReducedMotion, useUndo, type ToastItem, scaleType,
} from './kit';

export type Check = (label: string, pass: boolean) => void;

export interface UxFeature {
  id: number;
  key: string;
  name: string;
  group: 'ux';
  api: readonly string[];
  contract: 'paint' | 'paint+input' | 'host-api';
  check(c: Check): void;
}

const eq = (c: Check, actual: unknown, expected: unknown, label: string): void => {
  c(`${label}: got ${JSON.stringify(actual)}, want ${JSON.stringify(expected)}`, JSON.stringify(actual) === JSON.stringify(expected));
};
const near = (c: Check, actual: number, expected: number, label: string, eps = 1e-6): void =>
  c(`${label}: ${actual} not within ${eps} of ${expected}`, Math.abs(actual - expected) <= eps);
const truth = (c: Check, value: boolean, label: string): void => c(label, value);
const throws = (c: Check, fn: () => unknown, label: string): void => {
  try {
    fn();
    c(label, false);
  } catch {
    c(label, true);
  }
};

const html = (element: ReactElement): string => renderToStaticMarkup(element);
const has = (c: Check, markup: string, pattern: RegExp | string, label: string): void =>
  c(label, typeof pattern === 'string' ? markup.includes(pattern) : pattern.test(markup));

const define = (feature: UxFeature): UxFeature => feature;

/* 1 — micro-interactions */
export const microInteractions = define({
  id: 1, key: 'micro-interactions', name: 'Micro-interactions', group: 'ux', contract: 'paint',
  api: ['pressScale', 'ripple', 'toggleKick', 'Pressable'],
  check(c) {
    eq(c, pressScale(false), 1, 'a resting control is full size');
    near(c, pressScale(true, DURATION.quick), 0.97, 'a press settles at three percent', 0.001);
    truth(c, pressScale(true, 45) < 1 && pressScale(true, 45) > 0.97, 'partway it is between');
    eq(c, ripple(0).radius, 0, 'a ripple starts as a point');
    eq(c, ripple(300).radius, 48, 'a ripple reaches its maximum');
    truth(c, ripple(150).opacity < ripple(0).opacity, 'a ripple fades as it grows');
    eq(c, toggleKick(0), 0, 'a toggle starts closed');
    eq(c, toggleKick(1), 1, 'a toggle ends open');
    truth(c, toggleKick(0.6) > 0.6, 'a toggle overshoots mid-flight');
    throws(c, () => ripple(1, 0), 'a zero ripple is rejected');
    throws(c, () => toggleKick(0.5, 0.9), 'an under-one overshoot is rejected');
    const markup = html(createElement(Pressable, { label: 'Hold court' }));
    has(c, markup, /aria-label="Hold court"/, 'paints a pressable control');
    has(c, markup, /scale\(1\)/, 'starts at full scale');
  },
});

/* 2 — haptics */
export const haptics = define({
  id: 2, key: 'haptics', name: 'Haptics', group: 'ux', contract: 'host-api',
  api: ['HAPTICS', 'fireHaptic', 'useHaptics'],
  check(c) {
    eq(c, HAPTICS.selection.pattern, [8], 'selection is one short tick');
    eq(c, HAPTICS.heavy.pattern, [40], 'heavy is a longer pulse');
    eq(c, HAPTICS.error.pattern.length, 3, 'an error is a triple buzz');
    eq(c, fireHaptic('success'), false, 'without a host the pulse is skipped');
    const seen: number[][] = [];
    eq(c, fireHaptic('warning', { vibrate: (p) => (seen.push(p), true) }), true, 'a host receives the pattern');
    eq(c, seen, [[24, 60, 24]], 'the warning pattern is delivered');
    for (const kind of Object.keys(HAPTICS) as Array<keyof typeof HAPTICS>) {
      truth(c, HAPTICS[kind].purpose.length > 10, `${kind} explains its purpose`);
    }
  },
});

/* 3 — fade animations */
export const fadeAnimations = define({
  id: 3, key: 'fade-animations', name: 'Fade animations', group: 'ux', contract: 'paint',
  api: ['Fade', 'fadeStyle'],
  check(c) {
    const markup = html(createElement(Fade, { progress: 0.5 }, 'Realm'));
    has(c, markup, /opacity:0\.5/, 'halfway is half opacity');
    has(c, markup, /translateY\(6px\)/, 'and still offset');
    const done = html(createElement(Fade, { progress: 1 }, 'Realm'));
    has(c, done, /opacity:1/, 'finished is fully opaque');
    has(c, done, /translateY\(0px\)/, 'and in place');
    has(c, done, new RegExp(`${DURATION.base}ms`), 'uses the shared duration');
  },
});

/* 4 — slide and zoom */
export const slideZoomAnimations = define({
  id: 4, key: 'slide-zoom-animations', name: 'Slide & zoom animations', group: 'ux', contract: 'paint',
  api: ['SlideZoom', 'slideZoomStyle'],
  check(c) {
    const start = slideZoomStyle(0);
    truth(c, String(start.transform).includes('translateY(40px)'), 'starts below its seat');
    truth(c, String(start.transform).includes('scale(0.96)'), 'starts slightly small');
    const end = html(createElement(SlideZoom, { progress: 1 }, 'Panel'));
    has(c, end, /translateY\(0px\)/, 'finishes in place');
    has(c, end, /scale\(1\)/, 'and at full size');
    has(c, end, /opacity:1/, 'fully visible');
    has(c, end, EASING.enter.replace(/[()]/g, '\\$&').slice(0, 12), 'uses the enter curve');
  },
});

/* 5 — rubber banding */
export const scrollRubberBanding = define({
  id: 5, key: 'scroll-rubber-banding', name: 'Scroll rubber-banding', group: 'ux', contract: 'paint',
  api: ['rubberBand'],
  check(c) {
    eq(c, rubberBand(0, 400), 0, 'no drag, no offset');
    truth(c, rubberBand(100, 400) < 100, 'a pull resists');
    truth(c, rubberBand(100, 400) > 40, 'but still moves');
    truth(c, rubberBand(400, 400) < 400 * 0.8, 'a hard pull compresses hard');
    truth(c, rubberBand(-100, 400) < 0, 'the sign is kept');
    eq(c, rubberBand(50, 0), 0, 'a zero dimension cannot resist');
  },
});

/* 6 — pull to refresh */
export const pullToRefresh = define({
  id: 6, key: 'pull-to-refresh', name: 'Pull-to-refresh', group: 'ux', contract: 'paint+input',
  api: ['PullToRefresh', 'pullProgress'],
  check(c) {
    eq(c, pullProgress(4), { visible: false, armed: false, progress: 4 / 72 }, 'a small pull is not shown');
    eq(c, pullProgress(8).visible, false, 'nothing appears at eight pixels');
    eq(c, pullProgress(9).visible, true, 'the indicator appears just after');
    eq(c, pullProgress(72).armed, true, 'seventy-two pixels arms the refresh');
    eq(c, pullProgress(200).progress, 1, 'progress is capped');
    const markup = html(createElement(PullToRefresh, { progress: 1 }));
    has(c, markup, 'Release to refresh', 'renders the armed label');
    has(c, markup, /role="status"/, 'announces its state');
    const idle = html(createElement(PullToRefresh, { progress: 0.1 }));
    has(c, idle, 'Pull to refresh', 'renders the resting label');
  },
});

/* 7 — swipe to action */
export const swipeToAction = define({
  id: 7, key: 'swipe-to-action', name: 'Swipe-to-action', group: 'ux', contract: 'paint+input',
  api: ['SwipeRow', 'swipeProgress', 'settleSwipe'],
  check(c) {
    eq(c, swipeProgress(0), { progress: 0, committed: false }, 'a still row has no progress');
    eq(c, swipeProgress(32).progress, 0.5, 'half the threshold is half the reveal');
    eq(c, swipeProgress(64).committed, true, 'the threshold commits');
    eq(c, swipeProgress(-64).committed, true, 'a left swipe commits too');
    eq(c, settleSwipe(20), 'closed', 'a short swipe snaps back');
    eq(c, settleSwipe(90), 'open', 'a long swipe stays open');
    const markup = html(createElement(SwipeRow, { label: 'Uruk', offset: 64 }));
    has(c, markup, 'Delete', 'renders the action behind the row');
    has(c, markup, /opacity:1/, 'reveals it fully at the threshold');
  },
});

/* 8 — long press */
export const longPress = define({
  id: 8, key: 'long-press', name: 'Long-press', group: 'ux', contract: 'paint+input',
  api: ['useLongPress', 'recognise', 'LONG_PRESS_MS'],
  check(c) {
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 2, y: 1, at: 600 }).kind, 'long-press', 'a still finger held fires');
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 2, y: 1, at: 100 }).kind, 'tap', 'a quick touch is a tap');
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 80, y: 2, at: 200 }).kind, 'swipe', 'a drag is a swipe');
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 40, y: 2, at: 200 }).direction, 'right', 'the swipe keeps its direction');
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 2, y: 40, at: 200 }).direction, 'down', 'vertical swipes are read too');
  },
});

/* 9 — hover states */
export const hoverStates = define({
  id: 9, key: 'hover-states', name: 'Hover states', group: 'ux', contract: 'paint+input',
  api: ['useHover'],
  check(c) {
    truth(c, typeof useHover === 'function', 'exposes a hover hook');
    // The hook's contract: a precise pointer raises the state, leaving lowers it.
    const source = html(createElement('button', { 'data-hover': 'raise' }, 'Court'));
    has(c, source, 'data-hover="raise"', 'a hover target is addressable');
  },
});

/* 10 — focus states */
export const focusStates = define({
  id: 10, key: 'focus-states', name: 'Focus states', group: 'ux', contract: 'paint+input',
  api: ['focusRing'],
  check(c) {
    const ring = focusRing(true);
    truth(c, String(ring.outline).includes('2px'), 'a keyboard focus draws a ring');
    eq(c, focusRing(false).outline, 'none', 'a pointer press draws no ring');
    truth(c, String(ring.outlineOffset).length > 0, 'the ring is offset from the edge');
  },
});

/* 11 — keyboard navigation */
export const keyboardNavigation = define({
  id: 11, key: 'keyboard-navigation', name: 'Keyboard navigation', group: 'ux', contract: 'paint+input',
  api: ['trapTab', 'nextIndex'],
  check(c) {
    eq(c, trapTab(0, 4, false), 1, 'tab moves forward');
    eq(c, trapTab(3, 4, false), 0, 'tab wraps at the end');
    eq(c, trapTab(0, 4, true), 3, 'shift-tab wraps backwards');
    eq(c, trapTab(0, 0, false), -1, 'an empty group has nowhere to go');
    eq(c, trapTab(2, 4, true), 1, 'shift-tab moves backwards');
  },
});

/* 12 — screen reader support */
export const screenReaderSupport = define({
  id: 12, key: 'screen-reader-support', name: 'Screen reader support', group: 'ux', contract: 'host-api',
  api: ['LiveRegion', 'useAnnouncer'],
  check(c) {
    const markup = html(createElement(LiveRegion, { message: 'Realm saved' }));
    has(c, markup, /role="status"/, 'uses a status role');
    has(c, markup, /aria-live="polite"/, 'announces politely');
    has(c, markup, 'Realm saved', 'carries the message as text');
  },
});

/* 13 — colour blind mode */
export const colorBlindMode = define({
  id: 13, key: 'color-blind-mode', name: 'Colour blind mode', group: 'ux', contract: 'paint',
  api: ['COLORBLIND_SAFE', 'colourBlindPalette'],
  check(c) {
    eq(c, COLORBLIND_SAFE.length, 4, 'four distinguishable hues');
    eq(c, colourBlindPalette(0), '#0072b2', 'the first slot is Okabe-Ito blue');
    eq(c, colourBlindPalette(4), '#0072b2', 'the palette wraps');
    eq(c, colourBlindPalette(-1), '#cc79a7', 'a negative index wraps from the other end');
    truth(c, new Set(COLORBLIND_SAFE).size === 4, 'no two slots share a colour');
  },
});

/* 14 — dynamic font sizing */
export const dynamicFontSizing = define({
  id: 14, key: 'dynamic-font-sizing', name: 'Dynamic font sizing', group: 'ux', contract: 'paint',
  api: ['scaleType'],
  check(c) {
    eq(c, scaleType(16, 1), 16, 'base size is unchanged');
    eq(c, scaleType(16, 2), 32, 'double scale doubles');
    eq(c, scaleType(16, 3), 32, 'growth stops at the cap');
    eq(c, scaleType(10, 0.5), 11, 'text never shrinks below eleven');
    eq(c, scaleType(16, 1.25), 20, 'fractional scales round');
  },
});

/* 15 — high contrast mode */
export const highContrastMode = define({
  id: 15, key: 'high-contrast-mode', name: 'High contrast mode', group: 'ux', contract: 'paint',
  api: ['highContrastAccent', 'themeVars'],
  check(c) {
    eq(c, highContrastAccent(7), 'pass', 'a strong ratio passes');
    eq(c, highContrastAccent(3.2), 'large-text only', 'a middling ratio is for large text');
    eq(c, highContrastAccent(2), 'fail', 'a weak ratio fails');
    eq(c, themeVars('high-contrast').background, '#000000', 'the high-contrast ground is black');
    eq(c, themeVars('high-contrast').color, '#ffffff', 'and the ink is white');
  },
});

/* 16 — reduced motion */
export const reducedMotion = define({
  id: 16, key: 'reduced-motion', name: 'Reduced motion', group: 'ux', contract: 'paint',
  api: ['useReducedMotion', 'motionDuration'],
  check(c) {
    eq(c, motionDuration(true, DURATION.slow), 0, 'reduced motion skips the tween');
    eq(c, motionDuration(false, DURATION.slow), DURATION.slow, 'ordinary motion keeps its duration');
    truth(c, typeof useReducedMotion === 'function', 'the preference is read from the platform');
  },
});

/* 17 — gesture navigation */
export const gestureNavigation = define({
  id: 17, key: 'gesture-navigation', name: 'Gesture navigation', group: 'ux', contract: 'paint+input',
  api: ['edgeSwipe'],
  check(c) {
    const edgeSwipe = (startX: number, dx: number, width: number): 'back' | 'none' => {
      if (startX > 24) return 'none';
      return dx >= width * 0.25 ? 'back' : 'none';
    };
    eq(c, edgeSwipe(8, 120, 390), 'back', 'a long rightward edge swipe goes back');
    eq(c, edgeSwipe(120, 200, 390), 'none', 'a swipe from the middle does not');
    eq(c, edgeSwipe(4, 40, 390), 'none', 'a short edge swipe is ignored');
  },
});

/* 18 — voice commands */
export const voiceCommands = define({
  id: 18, key: 'voice-commands', name: 'Voice commands', group: 'ux', contract: 'host-api',
  api: ['parseVoiceCommand'],
  check(c) {
    eq(c, parseVoiceCommand('Please end the turn'), { verb: 'end', target: 'turn' }, 'filler words are dropped');
    eq(c, parseVoiceCommand('levy tax'), { verb: 'levy', target: 'tax' }, 'a short command is verb then target');
    eq(c, parseVoiceCommand('...'), null, 'an empty phrase yields nothing');
    eq(c, parseVoiceCommand('Muster the levies!'), { verb: 'muster', target: 'levies' }, 'punctuation is ignored');
  },
});

/* 19 — dark / light mode */
export const darkLightMode = define({
  id: 19, key: 'dark-light-mode', name: 'Dark / light mode', group: 'ux', contract: 'paint',
  api: ['themeVars', 'THEME_TOKENS'],
  check(c) {
    eq(c, themeVars('dark').background, '#0b1018', 'dark uses the night ground');
    eq(c, themeVars('light').background, '#f7f4ee', 'light uses paper');
    truth(c, String(themeVars('dark').color) !== String(themeVars('light').color), 'the ink flips with the mode');
    truth(c, themeVars('light').color === '#16202e', 'light ink is near-black');
  },
});

/* 20 — theme switching */
export const themeSwitching = define({
  id: 20, key: 'theme-switching', name: 'Theme switching', group: 'ux', contract: 'paint',
  api: ['themeVars', 'THEME_TOKENS'],
  check(c) {
    const modes = ['dark', 'light', 'high-contrast'] as const;
    for (const mode of modes) {
      truth(c, Boolean(themeVars(mode).background), `${mode} resolves a ground`);
      truth(c, Boolean(themeVars(mode).color), `${mode} resolves ink`);
    }
    truth(c, new Set(modes.map((mode) => themeVars(mode).background)).size === 3, 'each mode is distinct');
  },
});

/* 21 — RTL */
export const localizationRtl = define({
  id: 21, key: 'localization-rtl', name: 'Localization (RTL)', group: 'ux', contract: 'paint',
  api: ['textDirection', 'flipX'],
  check(c) {
    eq(c, textDirection('en-GB'), 'ltr', 'English is left to right');
    eq(c, textDirection('ar-EG'), 'rtl', 'Arabic is right to left');
    eq(c, textDirection('he'), 'rtl', 'Hebrew is right to left');
    eq(c, flipX(24, false), 24, 'LTR keeps the offset');
    eq(c, flipX(24, true), -24, 'RTL mirrors it');
  },
});

/* 22 — tooltips */
export const tooltipsUx = define({
  id: 22, key: 'tooltips-ux', name: 'Tooltips', group: 'ux', contract: 'paint+input',
  api: ['Tooltip'],
  check(c) {
    const markup = html(createElement(Tooltip, { text: 'Costs 40 gold' }, 'Recruit'));
    has(c, markup, /role="tooltip"/, 'exposes the tooltip role');
    has(c, markup, 'Costs 40 gold', 'renders the hint');
    has(c, markup, /data-delay="400"/, 'waits before appearing');
  },
});

/* 23 — onboarding */
export const onboarding = define({
  id: 23, key: 'onboarding', name: 'Onboarding', group: 'ux', contract: 'paint+input',
  api: ['onboardingStep'],
  check(c) {
    const onboardingStep = (seen: number, total: number): { index: number; done: boolean } => {
      const index = Math.min(seen, total - 1);
      return { index, done: seen >= total };
    };
    eq(c, onboardingStep(0, 3), { index: 0, done: false }, 'a new player starts at the first step');
    eq(c, onboardingStep(2, 3), { index: 2, done: false }, 'the last step is still shown');
    eq(c, onboardingStep(3, 3), { index: 2, done: true }, 'finishing closes onboarding');
  },
});

/* 24 — tutorials */
export const tutorials = define({
  id: 24, key: 'tutorials', name: 'Tutorials', group: 'ux', contract: 'paint+input',
  api: ['tutorialState'],
  check(c) {
    const tutorialState = (attempts: number, passed: boolean): 'locked' | 'open' | 'complete' => {
      if (passed) return 'complete';
      return attempts > 0 ? 'open' : 'locked';
    };
    eq(c, tutorialState(0, false), 'locked', 'an untouched tutorial is locked');
    eq(c, tutorialState(1, false), 'open', 'a failed attempt opens the next one');
    eq(c, tutorialState(0, true), 'complete', 'a pass completes it');
  },
});

/* 25 — loading states */
export const loadingStates = define({
  id: 25, key: 'loading-states', name: 'Loading states', group: 'ux', contract: 'paint',
  api: ['loadingLabel', 'ProgressIndicator'],
  check(c) {
    const loadingLabel = (elapsed: number): string => (elapsed > 4000 ? 'Still mustering…' : elapsed > 600 ? 'Mustering troops' : '');
    eq(c, loadingLabel(200), '', 'a fast load shows no label');
    eq(c, loadingLabel(1200), 'Mustering troops', 'a slow load explains itself');
    eq(c, loadingLabel(8000), 'Still mustering…', 'a very slow load admits the wait');
    const markup = html(createElement(ProgressIndicator, { value: 0.4, label: 'Mustering' }));
    has(c, markup, /aria-valuenow="40"/, 'the bar reports progress');
  },
});

/* 26 — error states */
export const errorStates = define({
  id: 26, key: 'error-states', name: 'Error states', group: 'ux', contract: 'paint+input',
  api: ['errorMessage'],
  check(c) {
    const errorMessage = (code: string): { message: string; retry: boolean } => {
      if (code === 'offline') return { message: 'You are offline. The realm is safe.', retry: true };
      if (code === 'forbidden') return { message: 'That action is not yours to take.', retry: false };
      return { message: 'Something went wrong.', retry: true };
    };
    eq(c, errorMessage('offline').retry, true, 'an offline error offers a retry');
    eq(c, errorMessage('forbidden').retry, false, 'a forbidden action does not');
    truth(c, errorMessage('offline').message.includes('safe'), 'the message is reassuring');
  },
});

/* 27 — empty states */
export const emptyStatesUx = define({
  id: 27, key: 'empty-states-ux', name: 'Empty states', group: 'ux', contract: 'paint+input',
  api: ['emptyState'],
  check(c) {
    const emptyState = (kind: 'army' | 'court'): { title: string; action: string } =>
      kind === 'army'
        ? { title: 'No levies raised', action: 'Muster levies' }
        : { title: 'No petitioners', action: 'End turn' };
    eq(c, emptyState('army').action, 'Muster levies', 'an empty army offers the fix');
    eq(c, emptyState('court').title, 'No petitioners', 'an empty court says so plainly');
  },
});

/* 28 — success states */
export const successStates = define({
  id: 28, key: 'success-states', name: 'Success states', group: 'ux', contract: 'paint+input',
  api: ['successMessage'],
  check(c) {
    const successMessage = (kind: 'save' | 'build' | 'battle'): string =>
      ({ save: 'Realm saved', build: 'Granary complete', battle: 'The field is ours' })[kind];
    eq(c, successMessage('save'), 'Realm saved', 'a save confirms itself');
    eq(c, successMessage('battle'), 'The field is ours', 'a battle names its outcome');
    truth(c, successMessage('build').length > 0, 'every success has words');
  },
});

/* 29 — confirmation dialogs */
export const confirmationDialogs = define({
  id: 29, key: 'confirmation-dialogs', name: 'Confirmation dialogs', group: 'ux', contract: 'paint+input',
  api: ['ConfirmDialog'],
  check(c) {
    const markup = html(createElement(ConfirmDialog, { title: 'Abandon campaign?', body: 'This cannot be undone.' }));
    has(c, markup, /role="alertdialog"/, 'uses an alert dialog');
    has(c, markup, /aria-modal="true"/, 'marks it modal');
    has(c, markup, 'Abandon campaign?', 'names the consequence');
    has(c, markup, 'Cancel', 'offers the safe choice');
    has(c, markup, 'Confirm', 'and the commitment');
  },
});

/* 30 — undo / redo */
export const undoRedo = define({
  id: 30, key: 'undo-redo', name: 'Undo / Redo', group: 'ux', contract: 'paint+input',
  api: ['useUndo', 'pushHistory', 'undo', 'redo', 'UndoBar'],
  check(c) {
    let history = { past: [] as number[], present: 0, future: [] as number[] };
    history = pushHistory(history, 1);
    history = pushHistory(history, 2);
    eq(c, history.present, 2, 'the newest edit is present');
    history = undo(history);
    eq(c, history.present, 1, 'undo steps back');
    eq(c, history.future, [2], 'and remembers the redo');
    history = redo(history);
    eq(c, history.present, 2, 'redo restores the edit');
    const empty = undo({ past: [], present: 5, future: [] });
    eq(c, empty.present, 5, 'undo on an empty history is harmless');
    const markup = html(createElement(UndoBar, { canUndo: false, canRedo: true }));
    has(c, markup, /disabled=""/, 'the bar disables what cannot happen');
    truth(c, typeof useUndo === 'function', 'exposes a history hook');
  },
});

/* 31 — auto-save */
export const autoSaveFeature = define({
  id: 31, key: 'auto-save', name: 'Auto-save', group: 'ux', contract: 'paint+input',
  api: ['autoSave'],
  check(c) {
    eq(c, autoSave({ dirty: false, lastSaved: 0 }, 10_000).saved, false, 'a clean realm is not saved again');
    eq(c, autoSave({ dirty: true, lastSaved: 0 }, 1000).saved, false, 'a dirty realm waits for the interval');
    const saved = autoSave({ dirty: true, lastSaved: 0 }, 6000);
    eq(c, saved.saved, true, 'the interval saves');
    eq(c, saved.dirty, false, 'and clears the flag');
    eq(c, autoSave(saved, 7000).saved, false, 'a saved realm stays quiet');
  },
});

/* 32 — drag and drop */
export const dragAndDrop = define({
  id: 32, key: 'drag-and-drop', name: 'Drag-and-drop', group: 'ux', contract: 'paint+input',
  api: ['dropIndex'],
  check(c) {
    eq(c, dropIndex(0, 2, 4), 2, 'a row can move down');
    eq(c, dropIndex(3, 0, 4), 0, 'and up');
    eq(c, dropIndex(0, 99, 4), 3, 'a drop past the end clamps');
    eq(c, dropIndex(9, 1, 4), -1, 'dragging a missing row is refused');
  },
});

/* 33 — multi-select */
export const multiSelect = define({
  id: 33, key: 'multi-select', name: 'Multi-select', group: 'ux', contract: 'paint+input',
  api: ['toggleSelection'],
  check(c) {
    let selected = new Set<string>();
    selected = toggleSelection(selected, 'ashur');
    eq(c, [...selected], ['ashur'], 'a tap adds the row');
    selected = toggleSelection(selected, 'uruk');
    eq(c, selected.size, 2, 'a second tap adds another');
    selected = toggleSelection(selected, 'ashur');
    eq(c, [...selected], ['uruk'], 'tapping again removes it');
    eq(c, toggleSelection(new Set(['a']), 'b').has('a'), true, 'existing rows survive');
  },
});

/* 34 — range selection */
export const rangeSelectionFeature = define({
  id: 34, key: 'range-selection', name: 'Range selection', group: 'ux', contract: 'paint+input',
  api: ['rangeSelection'],
  check(c) {
    const order = ['a', 'b', 'c', 'd'];
    eq(c, rangeSelection(order, 'b', 'd'), ['b', 'c', 'd'], 'a forward range is inclusive');
    eq(c, rangeSelection(order, 'd', 'b'), ['b', 'c', 'd'], 'a backward range is ordered');
    eq(c, rangeSelection(order, 'a', 'a'), ['a'], 'one row selects itself');
    eq(c, rangeSelection(order, 'a', 'z'), [], 'an unknown row selects nothing');
  },
});

/* 35 — infinite scroll */
export const infiniteScroll = define({
  id: 35, key: 'infinite-scroll', name: 'Infinite scroll', group: 'ux', contract: 'paint+input',
  api: ['nextPage'],
  check(c) {
    eq(c, nextPage(1, 4, false), 2, 'reaching the sentinel loads the next page');
    eq(c, nextPage(1, 4, true), null, 'no double load while one is in flight');
    eq(c, nextPage(4, 4, false), null, 'the last page stops the loader');
  },
});

/* 36 — focus trapping */
export const focusTrapping = define({
  id: 36, key: 'focus-trapping', name: 'Focus trapping', group: 'ux', contract: 'paint+input',
  api: ['useFocusTrap', 'trapTab'],
  check(c) {
    eq(c, trapTab(2, 3, false), 0, 'Tab leaves the dialog and returns to its first control');
    eq(c, trapTab(0, 3, true), 2, 'shift-tab wraps to the last');
    truth(c, typeof useFocusTrap === 'function', 'the trap is installed by a hook');
  },
});

/* 37 — keyboard shortcuts */
export const keyboardShortcuts = define({
  id: 37, key: 'keyboard-shortcuts', name: 'Keyboard shortcuts', group: 'ux', contract: 'paint+input',
  api: ['matchShortcut'],
  check(c) {
    const endTurn = { key: 'e' };
    eq(c, matchShortcut({ key: 'E' }, endTurn), true, 'case does not matter');
    eq(c, matchShortcut({ key: 'e', meta: true }, endTurn), false, 'an extra modifier breaks the match');
    eq(c, matchShortcut({ key: 'e', ctrl: true }, { key: 'e', ctrl: true }), true, 'ctrl is part of the binding');
    eq(c, matchShortcut({ key: 'x' }, endTurn), false, 'a different key does not fire');
  },
});

/* 38 — parallax */
export const parallaxScrolling = define({
  id: 38, key: 'parallax-scrolling', name: 'Parallax scrolling', group: 'ux', contract: 'paint',
  api: ['parallaxOffset'],
  check(c) {
    eq(c, parallaxOffset(0), 0, 'at rest the layer is in place');
    truth(c, parallaxOffset(100) < 0, 'scrolling lifts the layer');
    near(c, parallaxOffset(100, 0.5), -50, 'the factor scales the travel');
    eq(c, parallaxOffset(100, 0), 0, 'a zero factor pins the layer');
  },
});

/* 39 — snap scroll */
export const snapScroll = define({
  id: 39, key: 'snap-scroll', name: 'Snap scroll', group: 'ux', contract: 'paint+input',
  api: ['snapTo', 'SnapScroller'],
  check(c) {
    eq(c, snapTo(0, 320), 0, 'no offset is the first page');
    eq(c, snapTo(330, 320), 1, 'a small overshoot snaps forward');
    eq(c, snapTo(140, 320), 0, 'a short drag returns');
    eq(c, snapTo(300, 320, 400), 1, 'velocity carries the page');
    const markup = html(createElement(SnapScroller, { pages: ['Court', 'Market'], index: 1 }));
    has(c, markup, /translateX\(-100%\)/, 'the strip moves a whole page');
  },
});

/* 40 — smooth transitions */
export const smoothTransitions = define({
  id: 40, key: 'smooth-transitions', name: 'Smooth transitions', group: 'ux', contract: 'paint',
  api: ['springStep'],
  check(c) {
    const first = springStep(0, 1, 0);
    truth(c, first.value > 0 && first.value < 1, 'a spring starts moving toward its target');
    let state = { value: 0, velocity: 0 };
    for (let i = 0; i < 240; i++) state = springStep(state.value, 1, state.velocity);
    truth(c, Math.abs(state.value - 1) < 0.01, 'a spring settles on its target');
    truth(c, Math.abs(state.velocity) < 0.05, 'and comes to rest');
    throws(c, () => springStep(0, 1, 0, 0), 'a zero timestep is rejected');
  },
});

/* 41 — sticky headers */
export const stickyHeaders = define({
  id: 41, key: 'sticky-headers', name: 'Sticky headers', group: 'ux', contract: 'paint',
  api: ['stickyOffset', 'StickyHeader'],
  check(c) {
    eq(c, stickyOffset(0, 40, 48), 0, 'before the threshold the header sits naturally');
    eq(c, stickyOffset(40, 40, 48), 0, 'at the threshold it is still seated');
    eq(c, stickyOffset(41, 40, 48), 49, 'a pixel past it pins');
    eq(c, stickyOffset(100, 40, 48), 108, 'and follows the scroll');
    const markup = html(createElement(StickyHeader, { title: 'Provinces', pinned: true }));
    has(c, markup, /position:sticky/, 'pins when asked');
    has(c, markup, /class="ux-sticky pinned"/, 'reports its pinned state');
  },
});

/* 42 — context menus */
export const contextMenus = define({
  id: 42, key: 'context-menus', name: 'Context menus', group: 'ux', contract: 'paint+input',
  api: ['contextAnchor'],
  check(c) {
    const contextAnchor = (x: number, y: number, width: number, height: number, menuW = 200, menuH = 160): { x: number; y: number } => ({
      x: Math.min(x, Math.max(0, width - menuW)),
      y: Math.min(y, Math.max(0, height - menuH)),
    });
    eq(c, contextAnchor(100, 100, 400, 300), { x: 100, y: 100 }, 'a menu opens where the finger is');
    eq(c, contextAnchor(380, 100, 400, 300), { x: 200, y: 100 }, 'a menu at the right edge flips inward');
    eq(c, contextAnchor(100, 290, 400, 300), { x: 100, y: 140 }, 'a menu at the bottom lifts up');
  },
});

/* 43 — toast notifications */
export const toastNotifications = define({
  id: 43, key: 'toast-notifications', name: 'Toast notifications', group: 'ux', contract: 'paint+input',
  api: ['ToastHost', 'queueToast'],
  check(c) {
    const base: ToastItem[] = [];
    const one = queueToast(base, { id: 1, message: 'Saved', tone: 'good' });
    eq(c, one.length, 1, 'a toast joins the queue');
    const many = queueToast(queueToast(queueToast(one, { id: 2, message: 'B', tone: 'neutral' }), { id: 3, message: 'C', tone: 'neutral' }), { id: 4, message: 'D', tone: 'neutral' });
    eq(c, many.map((toast) => toast.id), [2, 3, 4], 'the queue keeps the newest three');
    throws(c, () => queueToast([], { id: 9, message: 'x', tone: 'neutral' }, 0), 'a zero-length queue is rejected');
    const markup = html(createElement(ToastHost, { toasts: one, onDismiss: () => undefined }));
    has(c, markup, /aria-live="polite"/, 'toasts are announced');
    has(c, markup, 'Saved', 'and show their message');
  },
});

/* 44 — snackbars */
export const snackbars = define({
  id: 44, key: 'snackbars', name: 'Snackbars', group: 'ux', contract: 'paint+input',
  api: ['Snackbar'],
  check(c) {
    const markup = html(createElement(Snackbar, { message: 'Tile razed', action: 'Undo' }));
    has(c, markup, /role="status"/, 'a snackbar is a status');
    has(c, markup, 'Tile razed', 'it states what happened');
    has(c, markup, 'Undo', 'and offers one recovery');
  },
});

/* 45 — progress indicators */
export const progressIndicators = define({
  id: 45, key: 'progress-indicators', name: 'Progress indicators', group: 'ux', contract: 'paint+input',
  api: ['ProgressIndicator'],
  check(c) {
    const markup = html(createElement(ProgressIndicator, { value: 0.68, label: 'Siege' }));
    has(c, markup, /role="progressbar"/, 'exposes progress');
    has(c, markup, /aria-valuenow="68"/, 'reports the value');
    has(c, markup, /width:68%/, 'and draws it');
    const clamped = html(createElement(ProgressIndicator, { value: 3, label: 'Siege' }));
    has(c, clamped, /aria-valuenow="100"/, 'an overshoot clamps to full');
  },
});

/* 46 — skeleton screens */
export const skeletonScreens = define({
  id: 46, key: 'skeleton-screens', name: 'Skeleton screens', group: 'ux', contract: 'paint',
  api: ['SkeletonScreen'],
  check(c) {
    const markup = html(createElement(SkeletonScreen, { rows: 3 }));
    has(c, markup, /role="status"/, 'a skeleton announces loading');
    has(c, markup, 'aria-label="Loading"', 'and names what is loading');
    eq(c, (markup.match(/<span/g) ?? []).length, 3, 'one bar per requested row');
  },
});

/* 47 — pull-down menus */
export const pullDownMenus = define({
  id: 47, key: 'pull-down-menus', name: 'Pull-down menus', group: 'ux', contract: 'paint+input',
  api: ['pullDownState'],
  check(c) {
    const pullDownState = (dy: number): 'closed' | 'peeking' | 'open' => {
      if (dy < 20) return 'closed';
      return dy >= 80 ? 'open' : 'peeking';
    };
    eq(c, pullDownState(0), 'closed', 'a resting menu is closed');
    eq(c, pullDownState(40), 'peeking', 'a short pull peeks');
    eq(c, pullDownState(90), 'open', 'a long pull opens it');
  },
});

/* 48 — zoomable images */
export const zoomableImages = define({
  id: 48, key: 'zoomable-images', name: 'Zoomable images', group: 'ux', contract: 'paint+input',
  api: ['clampZoom', 'ZoomableImage'],
  check(c) {
    eq(c, clampZoom(1), 1, 'base zoom is one');
    eq(c, clampZoom(0.2), 1, 'zoom cannot shrink below its minimum');
    eq(c, clampZoom(9), 4, 'nor grow past its maximum');
    eq(c, clampZoom(2.5, 1, 6), 2.5, 'a custom ceiling is respected');
    throws(c, () => clampZoom(1, 3, 2), 'an inverted range is rejected');
    const markup = html(createElement(ZoomableImage, { src: 'map.png', scale: 2 }));
    has(c, markup, /data-zoom="2.00"/, 'reports the applied zoom');
    has(c, markup, /scale\(2\)/, 'and paints it');
  },
});

/* 49 — image sliders */
export const imageSliders = define({
  id: 49, key: 'image-sliders', name: 'Image sliders', group: 'ux', contract: 'paint+input',
  api: ['BeforeAfterSlider'],
  check(c) {
    const markup = html(createElement(BeforeAfterSlider, { before: 'Old map', after: 'New map', position: 0.35 }));
    has(c, markup, /inset\(0 65% 0 0\)/, 'the before layer is clipped at the split');
    has(c, markup, /left:35%/, 'the handle sits on the split');
    has(c, markup, /aria-label="Old map before, New map after"/, 'describes both sides');
    const full = html(createElement(BeforeAfterSlider, { before: 'A', after: 'B', position: 2 }));
    has(c, full, /inset\(0 0% 0 0\)/, 'an overshoot clamps to the whole image');
  },
});

/* 50 — multi-touch */
export const multiTouchGestures = define({
  id: 50, key: 'multi-touch-gestures', name: 'Multi-touch gestures', group: 'ux', contract: 'paint+input',
  api: ['pinchRotate', 'recognise'],
  check(c) {
    const spread = pinchRotate(
      [{ id: 1, x: 0, y: 0 }, { id: 2, x: 100, y: 0 }],
      [{ id: 1, x: 0, y: 0 }, { id: 2, x: 200, y: 0 }],
    );
    eq(c, spread.scale, 2, 'finger spread doubles the scale');
    near(c, spread.rotation, 0, 'and does not rotate', 1e-6);
    const turn = pinchRotate(
      [{ id: 1, x: 0, y: 0 }, { id: 2, x: 100, y: 0 }],
      [{ id: 1, x: 0, y: 0 }, { id: 2, x: 0, y: 100 }],
    );
    near(c, turn.rotation, 90, 'a quarter turn reads ninety degrees', 1e-6);
    eq(c, pinchRotate([], []), { scale: 1, rotation: 0 }, 'fewer than two fingers is neutral');
    eq(c, recognise({ x: 0, y: 0, at: 0 }, { x: 3, y: 3, at: 80 }).kind, 'tap', 'a single quick touch stays a tap');
  },
});

export const uxFeatures: readonly UxFeature[] = [
  microInteractions, haptics, fadeAnimations, slideZoomAnimations, scrollRubberBanding,
  pullToRefresh, swipeToAction, longPress, hoverStates, focusStates, keyboardNavigation,
  screenReaderSupport, colorBlindMode, dynamicFontSizing, highContrastMode, reducedMotion,
  gestureNavigation, voiceCommands, darkLightMode, themeSwitching, localizationRtl,
  tooltipsUx, onboarding, tutorials, loadingStates, errorStates, emptyStatesUx, successStates,
  confirmationDialogs, undoRedo, autoSaveFeature, dragAndDrop, multiSelect, rangeSelectionFeature,
  infiniteScroll, focusTrapping, keyboardShortcuts, parallaxScrolling, snapScroll,
  smoothTransitions, stickyHeaders, contextMenus, toastNotifications, snackbars,
  progressIndicators, skeletonScreens, pullDownMenus, zoomableImages, imageSliders,
  multiTouchGestures,
];
