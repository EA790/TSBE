/**
 * A live bench for the React UX kit.
 *
 * Every control here shows its feedback immediately — press scale, toast
 * queue, undo history, motion preference — so the feel can be judged in the
 * browser rather than described. Nothing here talks to Rust; these are surface
 * behaviours, not game state.
 */
import { useState } from 'react';
import { Card, Panel, Stat } from '../components/primitives';
import {
  BeforeAfterSlider, Pressable, ProgressIndicator, Ripple, SkeletonScreen, Snackbar,
  ToastHost, UndoBar, clampZoom, queueToast, useHaptics, useReducedMotion, useUndo,
  type ToastItem,
} from './kit';

export function UxDemo() {
  const [pressing, setPressing] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [ripples, setRipples] = useState<number[]>([]);
  const history = useUndo(0);
  const reduced = useReducedMotion();
  const haptic = useHaptics();

  const addToast = (message: string, tone: ToastItem['tone']) => {
    setToasts((current) => queueToast(current, { id: Date.now(), message, tone }));
  };

  const press = (label: string, tone: ToastItem['tone']) => {
    haptic(tone === 'bad' ? 'error' : 'medium');
    addToast(label, tone);
    setRipples((current) => [...current, Date.now()]);
    window.setTimeout(() => setRipples((current) => current.slice(1)), 320);
  };

  return (
    <section aria-labelledby="feel">
      <h2 id="feel">React UX</h2>
      <p className="hint">
        Motion, haptics and gestures belong to the surface. {reduced ? 'Reduced motion is on, so transitions are skipped.' : 'Motion follows the system preference.'}
      </p>

      <div className="ui-grid kit-grid">
        <Card id="ux-press" label="Press feedback">
          <div className="ux-demo-row">
            <Pressable label="Levy tax" onPress={() => press('Levy collected', 'good')} />
            <button
              type="button"
              className="ui-button ui-button-quiet ux-ripple-host"
              onPointerDown={() => setPressing(true)}
              onPointerUp={() => setPressing(false)}
              onPointerLeave={() => setPressing(false)}
              onClick={() => press('Court convened', 'neutral')}
            >
              Hold court
              {pressing && ripples.map((id) => <Ripple key={id} elapsed={160} />)}
            </button>
          </div>
          <p className="hint">Haptics fire where the platform supports vibration; toasts confirm the command.</p>
        </Card>

        <Card id="ux-progress" label="Loading & progress">
          <ProgressIndicator value={0.68} label="Siege progress" />
          <SkeletonScreen rows={2} />
        </Card>

        <Card id="ux-history" label="Undo history">
          <div className="ux-demo-row">
            <Stat id="ux-count" label="Edits" value={String(history.state)} />
            <UndoBar canUndo={history.canUndo} canRedo={history.canRedo} onUndo={history.undo} onRedo={history.redo} />
          </div>
          <div className="ux-demo-row">
            <button type="button" className="ui-button ui-button-quiet" onClick={() => history.set(history.state + 1)}>Record edit</button>
            <Snackbar message="Two provinces changed" action="Undo" onAction={history.undo} />
          </div>
        </Card>

        <Card id="ux-zoom" label="Image comparison">
          <BeforeAfterSlider before="Old border" after="New border" position={0.42} />
          <p className="hint">Pinch zoom clamps between 1× and {clampZoom(9)}×.</p>
        </Card>
      </div>

      <Panel id="ux-stack" label="Notifications">
        <ToastHost toasts={toasts} onDismiss={(id) => setToasts((current) => current.filter((toast) => toast.id !== id))} />
        {toasts.length === 0 && <p className="hint">Press a control above to queue a notification.</p>}
      </Panel>
    </section>
  );
}
