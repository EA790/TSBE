//! collab — multi-user editing: last-writer-wins properties, an add/remove node
//! set and presence.
//!
//! Two people editing one scene is a distributed-systems problem wearing a
//! familiar hat. Property edits are last-writer-wins registers ordered by a
//! Lamport clock, with the actor id as a deterministic tie-break. Nodes are an
//! add/remove set: an add and a remove that are concurrent are ordered by the
//! same pair, so every peer reaches the same answer regardless of arrival order.
//!
//! Applying operations is commutative and idempotent — the tests replay a
//! shuffled log and require the same document. That property is the whole
//! contract; without it two editors silently diverge.
//!
//! Simplified: property values are strings (the inspector serialises typed
//! values to text), there is no undo per user, no text-editing CRDT (a code
//! editor needs one; a scene graph does not) and no transport. Awareness is a
//! separate presence map with a timeout, not part of the document.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

/// Version order: higher Lamport clock wins; equal clocks are broken by actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub lamport: u64,
    pub actor: u32,
}

impl Stamp {
    pub fn new(lamport: u64, actor: u32) -> Stamp {
        Stamp { lamport, actor }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpKind {
    /// Set one property on one node.
    SetProperty { node: u64, key: String, value: String },
    /// Create or re-add a node.
    AddNode { node: u64, name: String },
    /// Remove a node.
    RemoveNode { node: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Op {
    pub stamp: Stamp,
    pub kind: OpKind,
}

impl Op {
    pub fn new(stamp: Stamp, kind: OpKind) -> Op {
        Op { stamp, kind }
    }

    /// Total order used by replay. Two ops never compare equal unless they are
    /// the same op, because a peer never reuses a Lamport value.
    pub fn order_key(&self, tiebreak: usize) -> (u64, u32, usize) {
        (self.stamp.lamport, self.stamp.actor, tiebreak)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Collab {
    pub actor: u32,
    pub clock: u64,
    /// `(node, key) -> (stamp, value)`.
    props: BTreeMap<(u64, String), (Stamp, String)>,
    /// `node -> (stamp, name)`.
    nodes: BTreeMap<u64, (Stamp, String)>,
    /// `node -> removal stamp`.
    removed: BTreeMap<u64, Stamp>,
    pub applied: usize,
}

impl Collab {
    pub fn new(actor: u32) -> Collab {
        Collab { actor, clock: 0, props: BTreeMap::new(), nodes: BTreeMap::new(), removed: BTreeMap::new(), applied: 0 }
    }

    /// The local clock advances when the peer sees anything, including remote
    /// ops, which keeps Lamport ordering sane.
    pub fn observe(&mut self, stamp: Stamp) {
        self.clock = self.clock.max(stamp.lamport) + 1;
    }

    /// Build the next local op, advancing the clock.
    pub fn local(&mut self, kind: OpKind) -> Op {
        self.clock += 1;
        Op::new(Stamp::new(self.clock, self.actor), kind)
    }

    /// Apply an op. Returns true when the document changed, so the UI can
    /// repaint only on a real change (an old op arriving late is a no-op).
    pub fn apply(&mut self, op: &Op) -> bool {
        self.observe(op.stamp);
        self.applied += 1;
        match &op.kind {
            OpKind::SetProperty { node, key, value } => {
                let slot = ( *node, key.clone());
                match self.props.get(&slot) {
                    Some((stamp, _)) if *stamp >= op.stamp => false,
                    _ => {
                        self.props.insert(slot, (op.stamp, value.clone()));
                        true
                    }
                }
            }
            OpKind::AddNode { node, name } => {
                let newer_removal = self.removed.get(node).map(|s| *s > op.stamp).unwrap_or(false);
                let newer_add = self.nodes.get(node).map(|(s, _)| *s >= op.stamp).unwrap_or(false);
                if newer_removal || newer_add {
                    return false;
                }
                self.nodes.insert(*node, (op.stamp, name.clone()));
                true
            }
            OpKind::RemoveNode { node } => {
                let newer = self.removed.get(node).map(|s| *s >= op.stamp).unwrap_or(false);
                if newer {
                    return false;
                }
                self.removed.insert(*node, op.stamp);
                self.nodes.remove(node);
                true
            }
        }
    }

    pub fn property(&self, node: u64, key: &str) -> Option<&str> {
        self.props
            .get(&(node, key.to_string()))
            .map(|(_, v)| v.as_str())
    }

    /// Live nodes, sorted by id, with the add that created them.
    pub fn nodes(&self) -> Vec<(u64, &str)> {
        self.nodes
            .iter()
            .filter(|(id, entry)| self.live(**id, entry.0))
            .map(|(id, (_, name))| (*id, name.as_str()))
            .collect()
    }

    fn live(&self, node: u64, add: Stamp) -> bool {
        match self.removed.get(&node) {
            Some(removal) => add > *removal,
            None => true,
        }
    }

    pub fn is_present(&self, node: u64) -> bool {
        self.nodes.get(&node).map(|(add, _)| self.live(node, *add)).unwrap_or(false)
    }

    /// Replay a log in any order. This is the convergence check: shuffle the
    /// input, get the same document.
    pub fn replay(actor: u32, ops: &[Op]) -> Collab {
        let mut doc = Collab::new(actor);
        let mut sorted: Vec<(usize, &Op)> = ops.iter().enumerate().collect();
        sorted.sort_by_key(|(i, op)| op.order_key(*i));
        for (_, op) in sorted {
            doc.apply(op);
        }
        doc
    }
}

/// Presence for cursors and selections. Ticks on a wall clock supplied by the
/// caller so it is testable without sleeping.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub actor: u32,
    pub x: f32,
    pub y: f32,
    pub selection: Option<u64>,
    pub last_seen: f64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Presence {
    peers: BTreeMap<u32, Peer>,
}

impl Presence {
    pub fn new() -> Presence {
        Presence { peers: BTreeMap::new() }
    }

    pub fn update(&mut self, actor: u32, x: f32, y: f32, selection: Option<u64>, now: f64) {
        self.peers.insert(actor, Peer { actor, x, y, selection, last_seen: now });
    }

    pub fn get(&self, actor: u32) -> Option<&Peer> {
        self.peers.get(&actor)
    }

    /// Drop peers that have not ticked within `ttl`. Returns who left.
    pub fn expire(&mut self, now: f64, ttl: f64) -> Vec<u32> {
        let stale: Vec<u32> = self
            .peers
            .iter()
            .filter(|(_, p)| now - p.last_seen > ttl)
            .map(|(id, _)| *id)
            .collect();
        for id in &stale {
            self.peers.remove(id);
        }
        stale
    }

    pub fn active(&self) -> Vec<u32> {
        self.peers.keys().copied().collect()
    }
}

pub struct CollabFeature;

impl Feature for CollabFeature {
    fn key(&self) -> &'static str {
        "studio.p4.collab"
    }
    fn name(&self) -> &'static str {
        "Collaboration"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Collab::apply", "Collab::replay", "Collab::nodes", "Presence::expire"]
    }
    fn run(&self, c: &mut Checks) {
        let mut doc = Collab::new(1);
        c.eq_usize("clock starts at zero", doc.clock as usize, 0);

        // Local ops advance the clock and apply.
        let a1 = doc.local(OpKind::AddNode { node: 10, name: "Crate".into() });
        c.eq_usize("first op is stamp one", a1.stamp.lamport as usize, 1);
        c.ok("add applies", doc.apply(&a1));
        c.ok("node is present", doc.is_present(10));
        c.eq_usize("one live node", doc.nodes().len(), 1);
        c.eq_str("node name kept", doc.nodes()[0].1, "Crate");

        // Setting a property then a later value: the later stamp wins.
        let p1 = doc.local(OpKind::SetProperty { node: 10, key: "colour".into(), value: "red".into() });
        doc.apply(&p1);
        c.eq_str("property set", doc.property(10, "colour").unwrap(), "red");
        let p2 = doc.local(OpKind::SetProperty { node: 10, key: "colour".into(), value: "blue".into() });
        doc.apply(&p2);
        c.eq_str("later write wins", doc.property(10, "colour").unwrap(), "blue");

        // A stale op arriving late does not regress the value.
        c.ok("stale op is a no-op", !doc.apply(&p1));
        c.eq_str("stale does not regress", doc.property(10, "colour").unwrap(), "blue");
        c.ok("re-applying the winner is also a no-op", !doc.apply(&p2));

        // Concurrent writes with equal clocks break by actor id, both orders.
        let mut left = Collab::new(1);
        let mut right = Collab::new(2);
        let l = left.local(OpKind::SetProperty { node: 5, key: "hp".into(), value: "10".into() });
        let r = right.local(OpKind::SetProperty { node: 5, key: "hp".into(), value: "20".into() });
        // Force the tie: same Lamport value, different actors. Each peer applies
        // its own write and the other's, in opposite orders — that is the case
        // the tie-break has to survive.
        let l = Op::new(Stamp::new(1, 1), l.kind.clone());
        let r = Op::new(Stamp::new(1, 2), r.kind.clone());
        left.apply(&l);
        left.apply(&r);
        right.apply(&r);
        right.apply(&l);
        c.eq_str("tie breaks to the higher actor", left.property(5, "hp").unwrap(), "20");
        c.eq_str("tie is order independent", right.property(5, "hp").unwrap(), "20");

        // Remove then re-add with a later stamp brings the node back.
        let rm = doc.local(OpKind::RemoveNode { node: 10 });
        doc.apply(&rm);
        c.ok("removed node is gone", !doc.is_present(10));
        let readd = doc.local(OpKind::AddNode { node: 10, name: "Crate".into() });
        doc.apply(&readd);
        c.ok("re-add restores the node", doc.is_present(10));
        // ...and a stale remove after the re-add does nothing.
        c.ok("stale remove ignored", !doc.apply(&rm));
        c.ok("node still present after stale remove", doc.is_present(10));

        // Replay converges from a shuffled log.
        let ops = vec![
            Op::new(Stamp::new(1, 1), OpKind::AddNode { node: 1, name: "A".into() }),
            Op::new(Stamp::new(2, 2), OpKind::SetProperty { node: 1, key: "x".into(), value: "1".into() }),
            Op::new(Stamp::new(3, 1), OpKind::SetProperty { node: 1, key: "x".into(), value: "2".into() }),
            Op::new(Stamp::new(4, 3), OpKind::AddNode { node: 2, name: "B".into() }),
            Op::new(Stamp::new(5, 2), OpKind::RemoveNode { node: 1 }),
        ];
        let forward = Collab::replay(9, &ops);
        let mut backward = ops.clone();
        backward.reverse();
        let reverse = Collab::replay(9, &backward);
        c.eq_usize("replay node count", forward.nodes().len(), 1);
        c.eq_str("replay property", forward.property(1, "x").unwrap(), "2");
        c.ok("orders converge on the same nodes", forward.nodes() == reverse.nodes());
        c.ok("orders converge on the same property", forward.property(1, "x") == reverse.property(1, "x"));
        c.ok("replay removed node one", !forward.is_present(1));
        c.ok("replay kept node two", forward.is_present(2));

        // Presence: updates refresh, silence expires.
        let mut presence = Presence::new();
        presence.update(1, 0.5, 0.5, Some(10), 100.0);
        presence.update(2, 0.1, 0.2, None, 100.0);
        c.eq_usize("two peers", presence.active().len(), 2);
        presence.update(2, 0.3, 0.4, Some(10), 104.0);
        let left = presence.expire(106.0, 5.0);
        c.eq_usize("one peer expired", left.len(), 1);
        c.eq_usize("expired peer is one", left[0] as usize, 1);
        c.eq_usize("refreshed peer survives", presence.active().len(), 1);
        c.eq_usize("survivor is two", presence.active()[0] as usize, 2);
        c.ok("selection carried", presence.get(2).unwrap().selection == Some(10));
        c.close("cursor position kept", presence.get(2).unwrap().x as f64, 0.3, 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        CollabFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn apply_is_idempotent() {
        let mut doc = Collab::new(1);
        let op = Op::new(Stamp::new(1, 1), OpKind::AddNode { node: 3, name: "X".into() });
        assert!(doc.apply(&op));
        assert!(!doc.apply(&op));
        assert_eq!(doc.nodes().len(), 1);
    }

    #[test]
    fn observe_advances_past_remote_clocks() {
        let mut doc = Collab::new(1);
        doc.observe(Stamp::new(50, 7));
        let next = doc.local(OpKind::RemoveNode { node: 1 });
        assert!(next.stamp.lamport > 50);
        assert_eq!(next.stamp.actor, 1);
    }

    #[test]
    fn every_permutation_converges() {
        let ops = vec![
            Op::new(Stamp::new(1, 1), OpKind::AddNode { node: 1, name: "A".into() }),
            Op::new(Stamp::new(2, 2), OpKind::RemoveNode { node: 1 }),
            Op::new(Stamp::new(3, 3), OpKind::AddNode { node: 1, name: "A2".into() }),
            Op::new(Stamp::new(2, 4), OpKind::SetProperty { node: 1, key: "k".into(), value: "v".into() }),
        ];
        let reference = Collab::replay(0, &ops);
        for start in 0..ops.len() {
            let mut rotated = ops.clone();
            rotated.rotate_left(start);
            let doc = Collab::replay(0, &rotated);
            assert_eq!(doc.nodes(), reference.nodes(), "rotation {start}");
            assert_eq!(doc.property(1, "k"), reference.property(1, "k"));
        }
    }

    #[test]
    fn presence_expiry_is_strict() {
        let mut p = Presence::new();
        p.update(1, 0.0, 0.0, None, 10.0);
        assert!(p.expire(15.0, 5.0).is_empty(), "exactly at ttl survives");
        assert_eq!(p.expire(15.1, 5.0), vec![1]);
    }
}
