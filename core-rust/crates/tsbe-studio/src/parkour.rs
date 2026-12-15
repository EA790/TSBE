//! parkour — traversal classification over a small movement graph.
//!
//! Each transition is described by horizontal gap, vertical rise and obstacle
//! height, then classified as walk/vault/jump/ledge-grab/climb/drop. Reachable
//! horizontal reach is `jump_distance + speed*0.35`, so momentum matters;
//! rises above jump height need a grab within `climb_height + momentum*0.25`.
//! Every action has a stamina price, and pathfinding runs a deterministic
//! O(n^2) Dijkstra under a stamina budget (ties resolve to the lower node id).
//!
//! Simplified: point-mass traversal, no animation constraints and no collision
//! response; wall-run exists only as a classification tag.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveKind {
    Walk,
    Vault,
    Jump,
    LedgeGrab,
    Climb,
    WallRun,
    Drop,
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub jump_height: f64,
    pub jump_distance: f64,
    pub climb_height: f64,
    pub stamina: f64,
    pub speed: f64,
}

impl Default for Stats {
    fn default() -> Self {
        Stats { jump_height: 1.2, jump_distance: 3.0, climb_height: 2.0, stamina: 100.0, speed: 4.0 }
    }
}

/// Horizontal reach for a given run-up speed.
pub fn jump_range(stats: &Stats, momentum: f64) -> f64 {
    stats.jump_distance + momentum.max(0.0) * 0.35
}

/// Exponential-ish decay used between frames; callers may prefer analytical.
pub fn decay_momentum(momentum: f64, dt: f64) -> f64 {
    (momentum * (1.0 - 2.0 * dt.max(0.0))).max(0.0)
}

pub fn stamina_cost(kind: MoveKind) -> f64 {
    match kind {
        MoveKind::Walk | MoveKind::Drop => 0.0,
        MoveKind::Vault => 6.0,
        MoveKind::Jump => 10.0,
        MoveKind::LedgeGrab => 14.0,
        MoveKind::WallRun => 18.0,
        MoveKind::Climb => 22.0,
    }
}

pub fn can_afford(stamina: f64, kind: MoveKind) -> bool {
    stamina + 1e-9 >= stamina_cost(kind)
}

/// Classifies one transition. `obstacle` is the blocking height in front of the
/// mover (0 for open air), `vertical` is signed rise in metres.
pub fn classify(
    horizontal: f64,
    vertical: f64,
    obstacle: f64,
    momentum: f64,
    stats: &Stats,
) -> Option<MoveKind> {
    if !horizontal.is_finite() || !vertical.is_finite() || horizontal < 0.0 {
        return None;
    }
    if obstacle <= 0.45 && vertical.abs() <= 0.25 && horizontal <= 0.6 {
        return Some(MoveKind::Walk);
    }
    if obstacle > 0.45 && obstacle <= 1.0 && horizontal <= 1.2 && vertical >= -0.1 {
        return Some(MoveKind::Vault);
    }
    let reach = stats.climb_height + momentum.max(0.0) * 0.25;
    if vertical > stats.jump_height {
        return if vertical <= reach { Some(MoveKind::LedgeGrab) } else { None };
    }
    if horizontal > jump_range(stats, momentum) {
        return None;
    }
    if vertical >= -0.1 {
        Some(MoveKind::Jump)
    } else {
        Some(MoveKind::Drop)
    }
}

/// First sample where the surface rises above `max_step` but stays within reach.
/// `profile` is `(forward distance, ledge height)`, scanned in order.
pub fn detect_ledge(profile: &[(f64, f64)], max_step: f64, reach: f64) -> Option<(f64, f64)> {
    profile
        .iter()
        .copied()
        .find(|(_, height)| *height > max_step && *height <= reach)
}

#[derive(Clone, Debug)]
pub struct Node {
    pub pos: Vec3,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: MoveKind,
    pub stamina: f64,
    pub length: f64,
}
#[derive(Clone, Debug, Default)]
pub struct TraversalGraph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Vec<Edge>>,
}

impl TraversalGraph {
    pub fn new() -> Self {
        TraversalGraph::default()
    }
    pub fn add_node(&mut self, pos: Vec3) -> usize {
        self.nodes.push(Node { pos });
        self.edges.push(Vec::new());
        self.nodes.len() - 1
    }

    /// Adds a directed edge if the transition classifies and the action can be
    /// afforded with the mover's full stamina. Returns the chosen move kind.
    pub fn link(&mut self, from: usize, to: usize, stats: &Stats, momentum: f64,
                obstacle: f64) -> Option<MoveKind> {
        if from >= self.nodes.len() || to >= self.nodes.len() {
            return None;
        }
        let delta = self.nodes[to].pos.sub(self.nodes[from].pos);
        let horizontal = (delta.x * delta.x + delta.z * delta.z).sqrt();
        let kind = classify(horizontal, delta.y, obstacle, momentum, stats)?;
        if !can_afford(stats.stamina, kind) { return None; }
        self.edges[from].push(Edge {
            from,
            to,
            kind,
            stamina: stamina_cost(kind),
            length: delta.length(),
        });
        Some(kind)
    }

    fn costs(&self, start: usize, budget: f64) -> Vec<f64> {
        let n = self.nodes.len();
        let mut best = vec![f64::INFINITY; n];
        let mut done = vec![false; n];
        if start >= n {
            return best;
        }
        best[start] = 0.0;
        loop {
            let mut current = None;
            let mut cost = f64::INFINITY;
            for i in 0..n {
                if !done[i] && best[i] < cost {
                    cost = best[i];
                    current = Some(i);
                }
            }
            let Some(u) = current else { break };
            done[u] = true;
            for edge in &self.edges[u] {
                let next = best[u] + edge.stamina;
                if next <= budget + 1e-9 && next < best[edge.to] - 1e-12 {
                    best[edge.to] = next;
                }
            }
        }
        best
    }

    pub fn reachable(&self, start: usize, budget: f64) -> Vec<usize> {
        self.costs(start, budget)
            .iter()
            .enumerate()
            .filter(|(_, cost)| cost.is_finite() && **cost <= budget + 1e-9)
            .map(|(id, _)| id)
            .collect()
    }

    /// Cheapest-stamina path under the budget. Returns `(node ids, stamina)`.
    pub fn cheapest_path(&self, start: usize, goal: usize, budget: f64) -> Option<(Vec<usize>, f64)> {
        let n = self.nodes.len();
        if start >= n || goal >= n {
            return None;
        }
        let costs = self.costs(start, budget);
        let total = costs[goal];
        if !total.is_finite() {
            return None;
        }
        let mut path = vec![goal];
        let mut cur = goal;
        while cur != start {
            let mut previous = None;
            for from in 0..n {
                if !costs[from].is_finite() {
                    continue;
                }
                if let Some(edge) = self.edges[from].iter().find(|e| e.to == cur) {
                    if (costs[from] + edge.stamina - costs[cur]).abs() < 1e-9 {
                        previous = Some(from);
                        break;
                    }
                }
            }
            cur = previous?;
            path.push(cur);
            if path.len() > n {
                return None;
            }
        }
        path.reverse();
        Some((path, total))
    }
}
pub struct ParkourFeature;

impl Feature for ParkourFeature {
    fn key(&self) -> &'static str {
        "studio.p7.parkour"
    }
    fn name(&self) -> &'static str {
        "Parkour"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        let stats = Stats::default();
        c.eq_str(
            "small steps are walked",
            match classify(0.4, 0.1, 0.1, 0.0, &stats) { Some(MoveKind::Walk) => "walk", _ => "other" },
            "walk",
        );
        c.eq_str(
            "waist-high obstacles are vaulted",
            match classify(1.0, 0.2, 0.8, 0.0, &stats) { Some(MoveKind::Vault) => "vault", _ => "other" },
            "vault",
        );
        c.eq_str(
            "high ledges need a grab",
            match classify(0.6, 1.8, 1.8, 0.0, &stats) { Some(MoveKind::LedgeGrab) => "grab", _ => "other" },
            "grab",
        );
        c.ok("ledges beyond reach are rejected", classify(0.6, 3.0, 3.0, 0.0, &stats).is_none());
        c.ok(
            "momentum extends a jump",
            jump_range(&stats, 4.0) > jump_range(&stats, 0.0),
        );
        c.ok(
            "a wide gap needs a run-up",
            classify(3.2, 0.0, 0.0, 0.0, &stats).is_none()
                && classify(3.2, 0.0, 0.0, 2.0, &stats) == Some(MoveKind::Jump),
        );
        c.ok(
            "drops are allowed below the jump arc",
            classify(1.0, -2.0, 0.0, 0.0, &stats) == Some(MoveKind::Drop),
        );
        c.ok(
            "ledge scans stop at the first grabbable rise",
            detect_ledge(&[(0.4, 0.2), (0.9, 0.8), (1.4, 1.7)], 0.45, 2.0) == Some((0.9, 0.8)),
        );
        c.ok("a climb costs more stamina than a vault",
            stamina_cost(MoveKind::Climb) > stamina_cost(MoveKind::Vault));
        c.ok("an exhausted mover cannot vault", !can_afford(2.0, MoveKind::Vault));
        c.close("momentum decays over a frame", decay_momentum(4.0, 0.1), 3.2, 1e-12);

        let mut graph = TraversalGraph::new();
        let a = graph.add_node(Vec3::new(0.0, 0.0, 0.0));
        let b = graph.add_node(Vec3::new(1.2, 0.0, 0.0));
        let climb = graph.add_node(Vec3::new(0.0, 1.8, 1.2));
        let goal = graph.add_node(Vec3::new(2.2, 0.0, 1.2));
        graph.link(a, b, &stats, 0.0, 0.0);
        graph.link(a, climb, &stats, 0.0, 0.0);
        graph.link(b, goal, &stats, 0.0, 0.0);
        graph.link(climb, goal, &stats, 0.0, 0.0);
        c.eq_usize("the graph links every reachable node", graph.reachable(a, 100.0).len(), 4);
        let (path, cost) = graph.cheapest_path(a, goal, 100.0).expect("a path exists");
        c.eq_str("the cheaper path wins", &format!("{path:?}"), "[0, 2, 3]");
        c.close("path cost is the sum of edges", cost, stamina_cost(MoveKind::LedgeGrab), 1e-9);
        c.eq_usize("a stamina budget limits reachability", graph.reachable(a, 10.0).len(), 2);
        c.ok(
            "an impossible goal has no path",
            graph.cheapest_path(goal, a, 100.0).is_none(),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&ParkourFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn classification_covers_the_vertical_axis() {
        let stats = Stats::default();
        assert_eq!(classify(0.8, 0.0, 0.0, 0.0, &stats), Some(MoveKind::Jump));
        assert_eq!(classify(0.5, -1.0, 0.0, 0.0, &stats), Some(MoveKind::Drop));
        assert_eq!(classify(4.0, 0.0, 0.0, 0.0, &stats), None);
        assert_eq!(classify(4.0, 0.0, 0.0, 4.0, &stats), Some(MoveKind::Jump));
        assert_eq!(classify(0.4, 0.1, 0.1, 0.0, &stats), Some(MoveKind::Walk));
        assert_eq!(classify(0.65, 0.0, 0.0, 0.0, &stats), Some(MoveKind::Jump));
    }

    #[test]
    fn ledge_detection_is_ordered_and_bounded() {
        let profile = [(0.5, 0.1), (1.0, 0.3), (1.5, 1.4)];
        assert_eq!(detect_ledge(&profile, 0.45, 1.5), Some((1.5, 1.4)));
        assert_eq!(detect_ledge(&profile, 0.45, 1.0), None);
        assert_eq!(detect_ledge(&[], 0.45, 2.0), None);
    }

    #[test]
    fn dijkstra_prefers_stamina_over_geometry() {
        let stats = Stats::default();
        let mut g = TraversalGraph::new();
        let a = g.add_node(Vec3::new(0.0, 0.0, 0.0));
        let b = g.add_node(Vec3::new(1.0, 0.0, 0.0));
        let high = g.add_node(Vec3::new(0.0, 1.8, 1.0));
        let goal = g.add_node(Vec3::new(2.0, 0.0, 1.0));
        g.link(a, b, &stats, 0.0, 0.0);
        g.link(a, high, &stats, 0.0, 0.0);
        g.link(b, goal, &stats, 0.0, 0.0);
        g.link(high, goal, &stats, 0.0, 0.0);
        let (path, cost) = g.cheapest_path(a, goal, 100.0).unwrap();
        assert_eq!(path, vec![a, high, goal]);
        assert_eq!(cost, 14.0);
    }
}
