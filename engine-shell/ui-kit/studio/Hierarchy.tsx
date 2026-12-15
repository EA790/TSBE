/**
 * The hierarchy panel.
 *
 * Every row is a `scene::Node` from the Rust session; the tree is built from the
 * parent field the session reports. Adding, deleting and hiding send a command
 * and redraw from the returned scene, so the tree cannot drift from the core.
 */
import { useMemo, useState } from 'react';
import type { NodeKind, SceneNode, SceneState } from '../../studio-bridge';

const GLYPH: Record<NodeKind, string> = {
  mesh: '◈',
  light: '✦',
  camera: '▣',
  helper: '⌗',
  node: '◇',
};

const LABEL: Record<NodeKind, string> = {
  mesh: 'Mesh',
  light: 'Light',
  camera: 'Camera',
  helper: 'Helper',
  node: 'Node',
};

type Row = { node: SceneNode; depth: number };

function flatten(nodes: SceneNode[]): Row[] {
  const rows: Row[] = [];
  const seen = new Set<number>();
  const walk = (parent: number, depth: number, guard: number) => {
    if (guard > 64) return;
    for (const node of nodes) {
      if (node.parent !== parent || seen.has(node.id)) continue;
      seen.add(node.id);
      rows.push({ node, depth });
      walk(node.id, depth + 1, guard + 1);
    }
  };
  walk(0, 0, 0);
  // A node whose parent is missing would otherwise vanish from the tree.
  for (const node of nodes) {
    if (!seen.has(node.id)) rows.push({ node, depth: 0 });
  }
  return rows;
}

export function Hierarchy({
  state,
  onSelect,
  onAdd,
  onRemove,
  onVisible,
}: {
  state: SceneState;
  onSelect: (id: number) => void;
  onAdd: (kind: NodeKind) => void;
  onRemove: (id: number) => void;
  onVisible: (id: number, visible: boolean) => void;
}) {
  const [adding, setAdding] = useState(false);
  const rows = useMemo(() => flatten(state.nodes), [state.nodes]);
  const selected = state.selection;

  return (
    <section className="dock-panel hierarchy" aria-label="Hierarchy">
      <header className="dock-head">
        <h2>Hierarchy</h2>
        <div className="dock-head-tools">
          <button
            type="button"
            className="icon-button"
            aria-label="Add node"
            title="Add a node"
            onClick={() => setAdding((open) => !open)}
          >
            +
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="Delete selected node"
            title="Delete the selected node"
            disabled={selected === null}
            onClick={() => selected !== null && onRemove(selected)}
          >
            −
          </button>
        </div>
      </header>

      {adding && (
        <div className="hierarchy-add" role="menu" aria-label="Add node">
          {(['mesh', 'light', 'camera', 'node'] as NodeKind[]).map((kind) => (
            <button
              key={kind}
              type="button"
              role="menuitem"
              onClick={() => {
                onAdd(kind);
                setAdding(false);
              }}
            >
              <span aria-hidden="true">{GLYPH[kind]}</span>
              {LABEL[kind]}
            </button>
          ))}
        </div>
      )}

      <ul className="tree" role="tree" aria-label={`${state.name} scene`}>
        {rows.map(({ node, depth }) => {
          const active = node.id === selected;
          return (
            <li key={node.id} role="treeitem" aria-selected={active} aria-level={depth + 1}>
              <div
                className="tree-row"
                data-kind={node.kind}
                data-active={active || undefined}
                data-hidden={!node.visible || undefined}
                style={{ paddingLeft: 10 + depth * 14 }}
                onClick={() => onSelect(node.id)}
              >
                <span className="tree-glyph" aria-hidden="true">
                  {GLYPH[node.kind]}
                </span>
                <span className="tree-name">{node.name}</span>
                <button
                  type="button"
                  className="tree-eye"
                  aria-label={`${node.visible ? 'Hide' : 'Show'} ${node.name}`}
                  data-on={node.visible || undefined}
                  onClick={(event) => {
                    event.stopPropagation();
                    onVisible(node.id, !node.visible);
                  }}
                >
                  {node.visible ? '●' : '○'}
                </button>
              </div>
            </li>
          );
        })}
      </ul>

      <footer className="dock-foot">
        <span>{state.nodes.length} nodes</span>
        <span className="dock-foot-note">scene::Node · no ECS</span>
      </footer>
    </section>
  );
}
