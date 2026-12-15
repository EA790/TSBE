//! Tech tree, ported from `games/ui/techTree.ts`.
//!
//! Nodes with costs and prerequisites. Research is all-or-nothing, points are
//! spent once, and construction rejects cycles so no node can be unreachable by
//! accident. `available` is the only list the UI should show.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Tech {
    pub id: String,
    pub name: String,
    pub cost: i32,
    pub requires: Vec<String>,
    /// Era or branch label, for grouping.
    pub branch: Option<String>,
}

impl Tech {
    pub fn new(id: &str, name: &str, cost: i32, requires: &[&str]) -> Self {
        Tech {
            id: id.to_string(),
            name: name.to_string(),
            cost,
            requires: requires.iter().map(|req| (*req).to_string()).collect(),
            branch: None,
        }
    }

    pub fn branch(mut self, branch: &str) -> Self {
        self.branch = Some(branch.to_string());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Research {
    pub spent: i32,
    pub unlocked: Vec<String>,
}

pub struct TechTree {
    techs: Vec<Tech>,
    unlocked: Vec<String>,
    spent: i32,
}

impl TechTree {
    pub fn new(techs: Vec<Tech>) -> Result<Self, String> {
        for (index, tech) in techs.iter().enumerate() {
            if techs[..index].iter().any(|seen| seen.id == tech.id) {
                return Err(format!("duplicate tech {}", tech.id));
            }
            if tech.cost < 0 {
                return Err(format!("tech {} has a negative cost", tech.id));
            }
        }
        for tech in &techs {
            for req in &tech.requires {
                if !techs.iter().any(|seen| &seen.id == req) {
                    return Err(format!("tech {} requires unknown {req}", tech.id));
                }
            }
        }
        let tree = TechTree {
            techs,
            unlocked: Vec::new(),
            spent: 0,
        };
        tree.assert_acyclic()?;
        Ok(tree)
    }

    fn assert_acyclic(&self) -> Result<(), String> {
        let mut visiting: Vec<&str> = Vec::new();
        let mut done: Vec<&str> = Vec::new();
        for tech in &self.techs {
            self.visit(&tech.id, &mut visiting, &mut done)?;
        }
        Ok(())
    }

    fn visit<'a>(
        &'a self,
        id: &'a str,
        visiting: &mut Vec<&'a str>,
        done: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        if done.contains(&id) {
            return Ok(());
        }
        if visiting.contains(&id) {
            return Err(format!("tech cycle at {id}"));
        }
        visiting.push(id);
        if let Some(tech) = self.get(id) {
            for req in &tech.requires {
                self.visit(req, visiting, done)?;
            }
        }
        visiting.retain(|seen| *seen != id);
        done.push(id);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Tech> {
        self.techs.iter().find(|tech| tech.id == id)
    }

    pub fn unlocked(&self) -> Vec<String> {
        let mut out = self.unlocked.clone();
        out.sort();
        out
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.unlocked.iter().any(|seen| seen == id)
    }

    /// Techs whose prerequisites are all met and that are not yet researched.
    pub fn available(&self) -> Vec<&Tech> {
        let mut out: Vec<&Tech> = self
            .techs
            .iter()
            .filter(|tech| !self.is_unlocked(&tech.id))
            .filter(|tech| {
                tech.requires
                    .iter()
                    .all(|req| self.is_unlocked(req))
            })
            .collect();
        out.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Researches one tech; returns the techs newly made available.
    pub fn research(&mut self, id: &str, points: i32) -> Result<Research, String> {
        let tech = self
            .get(id)
            .ok_or_else(|| format!("unknown tech {id}"))?
            .clone();
        if self.is_unlocked(id) {
            return Err(format!("tech {id} is already known"));
        }
        for req in &tech.requires {
            if !self.is_unlocked(req) {
                return Err(format!("tech {id} needs {req} first"));
            }
        }
        if points < tech.cost {
            return Err(format!("not enough points for {id}"));
        }
        let before: Vec<String> = self.available().iter().map(|tech| tech.id.clone()).collect();
        self.unlocked.push(id.to_string());
        self.spent += tech.cost;
        let opened: Vec<String> = self
            .available()
            .iter()
            .map(|tech| tech.id.clone())
            .filter(|candidate| !before.contains(candidate) && candidate != id)
            .collect();
        Ok(Research {
            spent: tech.cost,
            unlocked: opened,
        })
    }

    pub fn total_spent(&self) -> i32 {
        self.spent
    }

    /// Prerequisite chain, root first.
    pub fn path(&self, id: &str) -> Result<Vec<String>, String> {
        if self.get(id).is_none() {
            return Err(format!("unknown tech {id}"));
        }
        let mut out = Vec::new();
        self.walk(id, &mut out);
        Ok(out)
    }

    fn walk(&self, current: &str, out: &mut Vec<String>) {
        if let Some(tech) = self.get(current) {
            for req in &tech.requires {
                self.walk(req, out);
            }
        }
        if !out.iter().any(|seen| seen == current) {
            out.push(current.to_string());
        }
    }

    /// Cheapest route cost from the current state to a tech, including itself.
    pub fn remaining_cost(&self, id: &str) -> Result<i32, String> {
        Ok(self
            .path(id)?
            .iter()
            .filter(|tech| !self.is_unlocked(tech))
            .map(|tech| self.get(tech).map(|tech| tech.cost).unwrap_or(0))
            .sum())
    }
}

fn tree() -> TechTree {
    TechTree::new(vec![
        Tech::new("fire", "Fire", 5, &[]).branch("survival"),
        Tech::new("pottery", "Pottery", 10, &["fire"]),
        Tech::new("bronze", "Bronze", 20, &["pottery"]),
        Tech::new("writing", "Writing", 15, &["pottery"]),
        Tech::new("wheel", "Wheel", 8, &["fire"]),
    ])
    .unwrap()
}

pub struct TechTreeFeature;

impl Feature for TechTreeFeature {
    fn key(&self) -> &'static str {
        "tech-tree"
    }

    fn name(&self) -> &'static str {
        "Tech tree"
    }

    fn id(&self) -> u32 {
        34
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["TechTree.available", "research", "isUnlocked", "path", "remainingCost"]
    }

    fn run(&self, c: &mut Checks) {
        let mut tree = tree();
        let available: Vec<&str> = tree.available().iter().map(|tech| tech.id.as_str()).collect();
        c.eq_str("only the root is available", &available.join(","), "fire");
        c.eq_str(
            "path is root first",
            &tree.path("bronze").unwrap().join(","),
            "fire,pottery,bronze",
        );
        c.eq_usize(
            "remaining cost includes prerequisites",
            tree.remaining_cost("writing").unwrap() as usize,
            30,
        );

        let mut gated = false;
        if tree.research("pottery", 99).is_err() {
            gated = true;
        }
        c.ok("prerequisites gate research", gated);

        let first = tree.research("fire", 5).unwrap();
        c.eq_usize("spends the cost", first.spent as usize, 5);
        c.eq_str(
            "newly available techs are reported",
            &first.unlocked.join(","),
            "wheel,pottery",
        );
        c.ok("tech is known", tree.is_unlocked("fire"));
        c.eq_usize("spend accumulates", tree.total_spent() as usize, 5);

        c.ok("insufficient points are rejected", tree.research("wheel", 7).is_err());
        c.ok(
            "a known tech cannot be researched twice",
            tree.research("fire", 99).is_err(),
        );

        tree.research("wheel", 8).unwrap();
        c.eq_str(
            "unlocked list is sorted",
            &tree.unlocked().join(","),
            "fire,wheel",
        );
        c.eq_usize(
            "wheel does not reduce the bronze path",
            tree.remaining_cost("bronze").unwrap() as usize,
            30,
        );

        let cycle = TechTree::new(vec![
            Tech::new("a", "A", 1, &["b"]),
            Tech::new("b", "B", 1, &["a"]),
        ]);
        c.ok("cycles are rejected", cycle.is_err());
        c.ok(
            "unknown prerequisites are rejected",
            TechTree::new(vec![Tech::new("a", "A", 1, &["ghost"])]).is_err(),
        );
    }
}
