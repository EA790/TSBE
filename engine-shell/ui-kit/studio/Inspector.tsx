/**
 * The inspector.
 *
 * Transform, material and topology come from `studio_session::inspector_json`.
 * Numeric fields commit on blur or Enter, one axis at a time, and then redraw
 * from the scene Rust returns. The panel labels the transform components for
 * what they are: a scene node's translation, a quaternion shown as Euler
 * degrees, and a scale — there is no ECS component list to pretend otherwise.
 */
import { useEffect, useRef, useState } from 'react';
import type { InspectorState } from '../../studio-bridge';

type Props = {
  value: InspectorState | null;
  onTransform: (values: number[]) => void;
  onMaterial: (hex: string, metallic: number, roughness: number) => void;
  onFocusSculpt: (id: number) => void;
  sculptTarget: number | null;
};

function NumberField({
  label,
  value,
  step = 0.1,
  onCommit,
}: {
  label: string;
  value: number;
  step?: number;
  onCommit: (next: number) => void;
}) {
  const [text, setText] = useState(String(Number(value.toFixed(3))));
  const active = useRef(false);

  useEffect(() => {
    if (!active.current) setText(String(Number(value.toFixed(3))));
  }, [value]);

  const commit = () => {
    active.current = false;
    const parsed = Number.parseFloat(text);
    if (!Number.isFinite(parsed)) {
      setText(String(Number(value.toFixed(3))));
      return;
    }
    if (Math.abs(parsed - value) > 1e-6) onCommit(parsed);
    else setText(String(Number(value.toFixed(3))));
  };

  return (
    <label className="axis-field">
      <span aria-hidden="true">{label}</span>
      <input
        type="number"
        step={step}
        value={text}
        aria-label={label}
        onFocus={() => {
          active.current = true;
        }}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === 'Enter') (event.target as HTMLInputElement).blur();
          if (event.key === 'Escape') {
            active.current = false;
            setText(String(Number(value.toFixed(3))));
            (event.target as HTMLInputElement).blur();
          }
        }}
      />
    </label>
  );
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="inspector-row">
      <span className="inspector-label">{label}</span>
      <div className="inspector-value">{children}</div>
    </div>
  );
}

export function Inspector({ value, onTransform, onMaterial, onFocusSculpt, sculptTarget }: Props) {
  if (!value) {
    return (
      <section className="dock-panel inspector" aria-label="Inspector">
        <header className="dock-head">
          <h2>Inspector</h2>
        </header>
        <p className="dock-empty">Select a node in the hierarchy to edit it.</p>
      </section>
    );
  }

  const t = value.translation;
  const r = value.rotation;
  const s = value.scale;
  const write = (axis: number, next: number, group: 't' | 'r' | 's') => {
    const out = [...t, ...r, ...s];
    const base = group === 't' ? 0 : group === 'r' ? 3 : 6;
    out[base + axis] = next;
    onTransform(out);
  };

  return (
    <section className="dock-panel inspector" aria-label="Inspector">
      <header className="dock-head">
        <h2>Inspector</h2>
        <span className="dock-badge">{value.kind}</span>
      </header>

      <Row label="Name">
        <strong className="inspector-name">{value.name}</strong>
      </Row>

      <fieldset className="inspector-group">
        <legend>Position</legend>
        <div className="axis-row">
          {(['X', 'Y', 'Z'] as const).map((axis, i) => (
            <NumberField key={axis} label={axis} value={t[i]!} onCommit={(n) => write(i, n, 't')} />
          ))}
        </div>
      </fieldset>

      <fieldset className="inspector-group">
        <legend>Rotation</legend>
        <div className="axis-row">
          {(['X', 'Y', 'Z'] as const).map((axis, i) => (
            <NumberField
              key={axis}
              label={axis}
              value={r[i]!}
              step={1}
              onCommit={(n) => write(i, n, 'r')}
            />
          ))}
        </div>
        <p className="inspector-note">Euler degrees, pitch · yaw · roll</p>
      </fieldset>

      <fieldset className="inspector-group">
        <legend>Scale</legend>
        <div className="axis-row">
          {(['X', 'Y', 'Z'] as const).map((axis, i) => (
            <NumberField key={axis} label={axis} value={s[i]!} onCommit={(n) => write(i, n, 's')} />
          ))}
        </div>
      </fieldset>

      <fieldset className="inspector-group">
        <legend>Material</legend>
        <Row label="Base">
          <input
            type="color"
            className="colour-input"
            value={value.material.albedo}
            aria-label="Base colour"
            onChange={(event) =>
              onMaterial(event.target.value, value.material.metallic, value.material.roughness)
            }
          />
          <code>{value.material.albedo}</code>
        </Row>
        <label className="slider-row">
          <span>Metallic</span>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={value.material.metallic}
            onChange={(event) =>
              onMaterial(value.material.albedo, Number(event.target.value), value.material.roughness)
            }
          />
          <output>{value.material.metallic.toFixed(2)}</output>
        </label>
        <label className="slider-row">
          <span>Roughness</span>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={value.material.roughness}
            onChange={(event) =>
              onMaterial(value.material.albedo, value.material.metallic, Number(event.target.value))
            }
          />
          <output>{value.material.roughness.toFixed(2)}</output>
        </label>
      </fieldset>

      <fieldset className="inspector-group">
        <legend>Geometry</legend>
        {value.mesh ? (
          <>
            <Row label="Vertices">
              <code>{value.mesh.verts.toLocaleString()}</code>
            </Row>
            <Row label="Faces">
              <code>{value.mesh.faces.toLocaleString()}</code>
            </Row>
            <Row label="Surface">
              <span className="pill" data-tone={value.mesh.closed ? 'good' : 'warn'}>
                {value.mesh.closed ? 'closed' : 'open'}
              </span>
            </Row>
            <button
              type="button"
              className="dock-action"
              data-active={sculptTarget === value.id || undefined}
              onClick={() => onFocusSculpt(value.id)}
            >
              {sculptTarget === value.id ? 'Sculpting this mesh' : 'Sculpt this mesh'}
            </button>
          </>
        ) : (
          <p className="inspector-note">This node has no mesh.</p>
        )}
      </fieldset>
    </section>
  );
}
