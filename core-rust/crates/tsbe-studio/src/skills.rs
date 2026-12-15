//! skills — a small ranked skill tree with prerequisites and derived stats.
//!
//! Each node has a maximum rank, a per-rank point cost and a list of
//! prerequisites that must all be at rank 1 or better. Buying a rank spends
//! points from the caller's pool; the pool itself is passed in rather than
//! stored, so the tree only owns what it has committed. Derived stats are a
//! pure fold over the current ranks, which keeps them impossible to desync
//! from the ranks themselves.
//!
//! Simplified: stats are flat additive numbers, there are no capstones,
//! respec costs or level requirements, and prerequisites are all-or-nothing
//! rather than rank-gated. A real tree would also have per-node curve data and
//! UI metadata; those are Designed rows.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct SkillNode {
    pub id: String,
    pub name: String,
    pub max_rank: u32,
    pub cost_per_rank: u32,
    /// Every listed skill must be at rank >= 1 before this one can be bought.
    pub prerequisites: Vec<String>,
    /// Stat granted per rank, e.g. `("hp", 10.0)`.
    pub bonus: (String, f64),
}

impl SkillNode {
    pub fn new(
        id: &str,
        name: &str,
        max_rank: u32,
        cost_per_rank: u32,
        prerequisites: &[&str],
        bonus: (&str, f64),
    ) -> SkillNode {
        SkillNode {
            id: id.to_string(),
            name: name.to_string(),
            max_rank,
            cost_per_rank,
            prerequisites: prerequisites.iter().map(|p| p.to_string()).collect(),
            bonus: (bonus.0.to_string(), bonus.1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillError {
    UnknownSkill(String),
    /// The named prerequisite is not yet at rank 1.
    MissingPrerequisite(String),
    MaxRank(String),
    NotEnoughPoints,
    /// `validate` found a loop in the prerequisite graph.
    Cycle(String),
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkillError::UnknownSkill(id) => write!(f, "no skill {id:?}"),
            SkillError::MissingPrerequisite(id) => write!(f, "prerequisite {id:?} is unranked"),
            SkillError::MaxRank(id) => write!(f, "{id:?} is already at max rank"),
            SkillError::NotEnoughPoints => write!(f, "not enough points"),
            SkillError::Cycle(id) => write!(f, "prerequisite cycle through {id:?}"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SkillTree {
    /// Sorted by id so validation and stat folds are deterministic.
    nodes: BTreeMap<String, SkillNode>,
    ranks: BTreeMap<String, u32>,
    spent: u32,
}

impl SkillTree {
    pub fn new() -> SkillTree {
        SkillTree::default()
    }

    /// Registers a node. Later definitions of the same id replace earlier ones,
    /// which is what lets an authoring tool reload a tree without restarting.
    pub fn add(&mut self, node: SkillNode) {
        self.ranks.entry(node.id.clone()).or_insert(0);
        self.nodes.insert(node.id.clone(), node);
    }

    pub fn node(&self, id: &str) -> Option<&SkillNode> {
        self.nodes.get(id)
    }

    /// Current rank, 0 for an unknown or unranked skill.
    pub fn rank(&self, id: &str) -> u32 {
        self.ranks.get(id).copied().unwrap_or(0)
    }

    pub fn total_points_spent(&self) -> u32 {
        self.spent
    }

    /// Buys one rank. `points_available` is the caller's unspent pool; the
    /// return value is what remains after the purchase.
    ///
    /// Nothing is mutated on an error, so a rejected purchase cannot partially
    /// spend points.
    pub fn unlock(&mut self, id: &str, points_available: u32) -> Result<u32, SkillError> {
        let node = self
            .nodes
            .get(id)
            .cloned()
            .ok_or_else(|| SkillError::UnknownSkill(id.to_string()))?;
        let current = self.rank(id);
        if current >= node.max_rank {
            return Err(SkillError::MaxRank(id.to_string()));
        }
        for prerequisite in &node.prerequisites {
            if !self.nodes.contains_key(prerequisite) {
                return Err(SkillError::MissingPrerequisite(prerequisite.clone()));
            }
            if self.rank(prerequisite) == 0 {
                return Err(SkillError::MissingPrerequisite(prerequisite.clone()));
            }
        }
        if node.cost_per_rank > points_available {
            return Err(SkillError::NotEnoughPoints);
        }
        self.ranks.insert(id.to_string(), current + 1);
        self.spent += node.cost_per_rank;
        Ok(points_available - node.cost_per_rank)
    }

    /// Refunds every spent point and clears all ranks. Returns the refund.
    pub fn respec(&mut self) -> u32 {
        let refund = self.spent;
        self.spent = 0;
        for rank in self.ranks.values_mut() {
            *rank = 0;
        }
        refund
    }

    /// A derived stat, summed over every node whose bonus shares the name.
    pub fn stat(&self, name: &str) -> f64 {
        let mut total = 0.0;
        for (id, rank) in &self.ranks {
            if *rank == 0 {
                continue;
            }
            if let Some(node) = self.nodes.get(id) {
                if node.bonus.0 == name {
                    total += node.bonus.1 * f64::from(*rank);
                }
            }
        }
        total
    }

    /// Checks the prerequisite graph for missing links and cycles.
    ///
    /// Iteration is over the sorted node map and each dependency list in
    /// declaration order, so the first cycle found is stable.
    pub fn validate(&self) -> Result<(), SkillError> {
        for node in self.nodes.values() {
            for prerequisite in &node.prerequisites {
                if !self.nodes.contains_key(prerequisite) {
                    return Err(SkillError::MissingPrerequisite(prerequisite.clone()));
                }
            }
        }
        // 0 = unvisited, 1 = on the current stack, 2 = proven acyclic.
        let mut marks: BTreeMap<&str, u8> = BTreeMap::new();
        for id in self.nodes.keys() {
            self.visit(id, &mut marks)?;
        }
        Ok(())
    }

    fn visit<'a>(
        &'a self,
        id: &'a str,
        marks: &mut BTreeMap<&'a str, u8>,
    ) -> Result<(), SkillError> {
        match marks.get(id).copied().unwrap_or(0) {
            2 => return Ok(()),
            1 => return Err(SkillError::Cycle(id.to_string())),
            _ => {}
        }
        marks.insert(id, 1);
        let node = self
            .nodes
            .get(id)
            .ok_or_else(|| SkillError::UnknownSkill(id.to_string()))?;
        for prerequisite in &node.prerequisites {
            self.visit(prerequisite, marks)?;
        }
        marks.insert(id, 2);
        Ok(())
    }
}

/// The tree the feature run and the tests share: two branches, one gate with
/// two prerequisites, and a node with several ranks.
pub fn sample_tree() -> SkillTree {
    let mut tree = SkillTree::new();
    tree.add(SkillNode::new("toughness", "Toughness", 5, 1, &[], ("hp", 10.0)));
    tree.add(SkillNode::new(
        "iron_skin",
        "Iron Skin",
        2,
        2,
        &["toughness"],
        ("armor", 5.0),
    ));
    tree.add(SkillNode::new("power", "Power", 3, 1, &[], ("damage", 2.0)));
    tree.add(SkillNode::new(
        "cleave",
        "Cleave",
        1,
        3,
        &["power", "toughness"],
        ("damage", 5.0),
    ));
    tree
}

pub struct SkillsFeature;

impl Feature for SkillsFeature {
    fn key(&self) -> &'static str {
        "studio.p7.skills"
    }
    fn name(&self) -> &'static str {
        "skills"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "SkillTree::unlock",
            "SkillTree::rank",
            "SkillTree::total_points_spent",
            "SkillTree::respec",
            "SkillTree::stat",
            "SkillTree::validate",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut tree = sample_tree();
        c.eq_usize("a fresh tree has spent nothing", tree.total_points_spent() as usize, 0);
        c.eq_usize("unknown skills read as rank zero", tree.rank("toughness") as usize, 0);

        // Prerequisites are enforced, and a failed attempt is free.
        c.ok(
            "cannot unlock without its prerequisite",
            tree.unlock("iron_skin", 10)
                == Err(SkillError::MissingPrerequisite("toughness".to_string())),
        );
        c.eq_usize("a refused unlock spends nothing", tree.total_points_spent() as usize, 0);

        // A purchase deducts exactly its cost and returns the remainder.
        let left = tree.unlock("toughness", 10).expect("root skill has no prerequisites");
        c.eq_usize("unlock returns remaining points", left as usize, 9);
        c.eq_usize("unlock raises the rank", tree.rank("toughness") as usize, 1);
        c.eq_usize("unlock deducts its cost", tree.total_points_spent() as usize, 1);
        c.close("one rank gives +10 hp", tree.stat("hp"), 10.0, 1e-9);

        // A second rank stacks, and the gate now opens.
        tree.unlock("toughness", left).expect("rank 2 is below the cap");
        c.close("two ranks give +20 hp", tree.stat("hp"), 20.0, 1e-9);
        c.ok("a met prerequisite allows the gate", tree.unlock("iron_skin", 5).is_ok());
        c.close("gate grants its own stat", tree.stat("armor"), 5.0, 1e-9);
        c.close("unrelated stats stay zero", tree.stat("stealth"), 0.0, 1e-9);

        // The cap refuses further ranks without spending.
        let mut capped = sample_tree();
        for _ in 0..5 {
            capped.unlock("toughness", 100).expect("five ranks are allowed");
        }
        c.eq_usize("rank stops at the cap", capped.rank("toughness") as usize, 5);
        c.ok(
            "max rank is refused",
            capped.unlock("toughness", 100) == Err(SkillError::MaxRank("toughness".into())),
        );
        c.eq_usize("refusal keeps the cap", capped.rank("toughness") as usize, 5);
        c.ok(
            "an empty pool refuses a purchase",
            capped.unlock("power", 0) == Err(SkillError::NotEnoughPoints),
        );
        c.ok(
            "unknown ids are refused",
            capped.unlock("nope", 10) == Err(SkillError::UnknownSkill("nope".into())),
        );

        // Respec is exact: it returns the ledger and clears the ranks.
        let spent = tree.total_points_spent();
        let refund = tree.respec();
        c.eq_usize("respec refunds exactly what was spent", refund as usize, spent as usize);
        c.eq_usize("respec zeroes the rank", tree.rank("toughness") as usize, 0);
        c.close("respec zeroes the derived stat", tree.stat("hp"), 0.0, 1e-9);
        c.eq_usize("a second respec refunds nothing", tree.respec() as usize, 0);

        // Cycles are caught before they can be played.
        c.ok("the sample tree validates", tree.validate().is_ok());
        let mut cyclic = sample_tree();
        cyclic.add(SkillNode::new("alpha", "Alpha", 1, 1, &["beta"], ("hp", 1.0)));
        cyclic.add(SkillNode::new("beta", "Beta", 1, 1, &["alpha"], ("hp", 1.0)));
        c.ok(
            "a prerequisite cycle is rejected",
            cyclic.validate() == Err(SkillError::Cycle("alpha".into())),
        );
        c.ok(
            "a cycle cannot be unlocked",
            cyclic.unlock("alpha", 10).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SkillsFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn two_prerequisites_must_both_be_ranked() {
        let mut tree = sample_tree();
        assert_eq!(
            tree.unlock("cleave", 10),
            Err(SkillError::MissingPrerequisite("power".into()))
        );
        tree.unlock("power", 10).unwrap();
        assert_eq!(
            tree.unlock("cleave", 10),
            Err(SkillError::MissingPrerequisite("toughness".into()))
        );
        tree.unlock("toughness", 10).unwrap();
        assert!(tree.unlock("cleave", 10).is_ok());
    }

    #[test]
    fn points_are_per_rank_not_per_skill() {
        let mut tree = sample_tree();
        // iron_skin costs 2 per rank and has a cap of 2.
        tree.unlock("toughness", 10).unwrap();
        assert_eq!(tree.unlock("iron_skin", 10).unwrap(), 8);
        assert_eq!(tree.unlock("iron_skin", 8).unwrap(), 6);
        assert_eq!(tree.unlock("iron_skin", 6), Err(SkillError::MaxRank("iron_skin".into())));
        assert_eq!(tree.total_points_spent(), 5);
    }

    #[test]
    fn respec_restores_the_exact_ledger() {
        let mut tree = sample_tree();
        tree.unlock("toughness", 10).unwrap();
        tree.unlock("power", 9).unwrap();
        tree.unlock("toughness", 8).unwrap();
        assert_eq!(tree.total_points_spent(), 3);
        assert_eq!(tree.respec(), 3);
        assert_eq!(tree.total_points_spent(), 0);
        assert_eq!(tree.rank("toughness"), 0);
        assert_eq!(tree.rank("power"), 0);
        // Ranks can be bought again after a respec.
        assert_eq!(tree.unlock("toughness", 4).unwrap(), 3);
    }

    #[test]
    fn self_dependency_is_a_cycle() {
        let mut tree = SkillTree::new();
        tree.add(SkillNode::new("loop", "Loop", 1, 1, &["loop"], ("hp", 1.0)));
        assert_eq!(tree.validate(), Err(SkillError::Cycle("loop".into())));
    }
}
