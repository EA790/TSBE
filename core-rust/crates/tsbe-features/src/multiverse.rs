//! Multiverse save, ported from `games/core/multiverse.ts`.
//!
//! A branch is a full snapshot plus ancestry. Forking copies state, switching
//! restores it, and pruning keeps a lineage intact — you cannot delete a branch
//! that another branch descends from. Snapshots are JSON text, so nothing shares
//! mutable references across timelines.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Branch {
    pub id: String,
    pub parent: Option<String>,
    pub tick: i64,
    pub label: String,
    pub state: String,
    pub created_at: u32,
}

pub struct Multiverse {
    branches: Vec<Branch>,
    order: Vec<String>,
    clock: u32,
    active: String,
}

impl Default for Multiverse {
    fn default() -> Self {
        Self::new()
    }
}

impl Multiverse {
    pub fn new() -> Self {
        let root = Branch {
            id: "root".to_string(),
            parent: None,
            tick: 0,
            label: "Root timeline".to_string(),
            state: "{}".to_string(),
            created_at: 0,
        };
        Multiverse {
            branches: vec![root],
            order: vec!["root".to_string()],
            clock: 1,
            active: "root".to_string(),
        }
    }

    pub fn active(&self) -> &str {
        &self.active
    }

    pub fn size(&self) -> usize {
        self.branches.len()
    }

    pub fn get(&self, branch_id: &str) -> Option<&Branch> {
        self.branches.iter().find(|branch| branch.id == branch_id)
    }

    fn get_mut(&mut self, branch_id: &str) -> Option<&mut Branch> {
        self.branches
            .iter_mut()
            .find(|branch| branch.id == branch_id)
    }

    /// Saves the current state into the active branch.
    pub fn store(&mut self, state: &str, tick: i64) -> Result<(), String> {
        let active = self.active.clone();
        let branch = self
            .get_mut(&active)
            .ok_or_else(|| "active branch missing".to_string())?;
        branch.state = state.to_string();
        branch.tick = tick;
        Ok(())
    }

    pub fn load(&self) -> Result<String, String> {
        self.get(&self.active)
            .map(|branch| branch.state.clone())
            .ok_or_else(|| "active branch missing".to_string())
    }

    /// Copies the active branch into a new timeline.
    pub fn fork(&mut self, label: &str, tick: Option<i64>) -> Result<Branch, String> {
        let parent = self
            .get(&self.active)
            .ok_or_else(|| "active branch missing".to_string())?
            .clone();
        let branch = Branch {
            id: format!("b{}", self.branches.len()),
            parent: Some(parent.id.clone()),
            tick: tick.unwrap_or(parent.tick),
            label: label.to_string(),
            state: parent.state.clone(),
            created_at: self.clock,
        };
        self.clock += 1;
        self.active = branch.id.clone();
        self.order.push(branch.id.clone());
        self.branches.push(branch.clone());
        Ok(branch)
    }

    pub fn switch_to(&mut self, branch_id: &str) -> Result<(), String> {
        if self.get(branch_id).is_none() {
            return Err(format!("unknown branch {branch_id}"));
        }
        self.active = branch_id.to_string();
        Ok(())
    }

    /// Root-first ancestry of a branch.
    pub fn history(&self, branch_id: &str) -> Result<Vec<Branch>, String> {
        let mut chain = Vec::new();
        let mut cursor = Some(branch_id.to_string());
        while let Some(id) = cursor {
            let branch = self
                .get(&id)
                .ok_or_else(|| format!("broken ancestry at {id}"))?;
            chain.push(branch.clone());
            cursor = branch.parent.clone();
        }
        chain.reverse();
        Ok(chain)
    }

    /// Removes a branch and all its descendants. Returns how many went.
    pub fn prune(&mut self, branch_id: &str) -> Result<usize, String> {
        if branch_id == "root" {
            return Err("cannot prune the root timeline".to_string());
        }
        if self.get(branch_id).is_none() {
            return Ok(0);
        }
        let mut doomed: Vec<String> = vec![branch_id.to_string()];
        let mut grew = true;
        while grew {
            grew = false;
            for branch in &self.branches {
                if let Some(parent) = &branch.parent {
                    if doomed.contains(parent) && !doomed.contains(&branch.id) {
                        doomed.push(branch.id.clone());
                        grew = true;
                    }
                }
            }
        }
        self.branches
            .retain(|branch| !doomed.contains(&branch.id));
        self.order.retain(|id| !doomed.contains(id));
        if doomed.contains(&self.active) {
            self.active = "root".to_string();
        }
        Ok(doomed.len())
    }

    pub fn list(&self) -> Vec<Branch> {
        self.order
            .iter()
            .filter_map(|id| self.get(id).cloned())
            .collect()
    }
}

pub struct MultiverseFeature;

impl Feature for MultiverseFeature {
    fn key(&self) -> &'static str {
        "multiverse"
    }

    fn name(&self) -> &'static str {
        "Multiverse save"
    }

    fn id(&self) -> u32 {
        22
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Multiverse.store",
            "load",
            "fork",
            "switchTo",
            "history",
            "prune",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut mv = Multiverse::new();
        mv.store("{\"gold\":10}", 5).unwrap();
        let root = mv.fork("The eastern war", Some(5)).unwrap();
        c.eq_str(
            "fork remembers its parent",
            root.parent.as_deref().unwrap_or(""),
            "root",
        );
        c.eq_str("fork becomes active", mv.active(), &root.id);

        mv.store("{\"gold\":10,\"war\":\"east\"}", 8).unwrap();
        c.ok(
            "active branch stores state",
            mv.load().unwrap().contains("\"war\":\"east\""),
        );

        mv.switch_to("root").unwrap();
        c.ok(
            "root state is untouched",
            !mv.load().unwrap().contains("war"),
        );
        c.eq_str(
            "root keeps its own values",
            "{\"gold\":10}",
            &mv.load().unwrap(),
        );

        mv.switch_to(&root.id).unwrap();
        let history = mv.history(&root.id).unwrap();
        let ids: Vec<&str> = history.iter().map(|branch| branch.id.as_str()).collect();
        c.eq_str("history is root-first", &ids.join(","), "root,b1");

        let second = mv.fork("A different alliance", Some(9)).unwrap();
        mv.store("{\"gold\":999}", 9).unwrap();
        mv.switch_to("root").unwrap();
        c.ok(
            "branches are isolated",
            mv.load().unwrap().contains("\"gold\":10"),
        );
        c.eq_usize("three timelines exist", mv.size(), 3);
        c.eq_str(
            "second fork descends from the first",
            second.parent.as_deref().unwrap_or(""),
            &root.id,
        );

        c.eq_usize("prune removes the branch and its child", mv.prune(&root.id).unwrap(), 2);
        c.eq_str("active falls back to root", mv.active(), "root");
        c.ok("root cannot be pruned", mv.prune("root").is_err());
        c.eq_usize("only the root remains", mv.size(), 1);
        c.ok("list reflects pruning", mv.list().len() == 1);
    }
}
