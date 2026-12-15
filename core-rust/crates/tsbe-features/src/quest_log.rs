//! Quest log, ported from `games/ui/questLog.ts`.
//!
//! The player-facing view of quest state: active, complete, failed, tracked.
//! Sorting puts the tracked quest first, then active by priority, then distance,
//! then title — so the list is stable rather than jittering as objectives tick.

use std::cmp::Ordering;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestStatus {
    Active,
    Complete,
    Failed,
}

impl QuestStatus {
    pub fn key(self) -> &'static str {
        match self {
            QuestStatus::Active => "active",
            QuestStatus::Complete => "complete",
            QuestStatus::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Objective {
    pub text: String,
    pub done: i32,
    pub required: i32,
}

impl Objective {
    pub fn new(text: &str, done: i32, required: i32) -> Self {
        Objective {
            text: text.to_string(),
            done,
            required,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoggedQuest {
    pub id: String,
    pub title: String,
    pub status: QuestStatus,
    pub priority: i32,
    pub distance: f64,
    pub objectives: Vec<Objective>,
}

impl LoggedQuest {
    pub fn new(id: &str, title: &str, priority: i32, distance: f64, objectives: Vec<Objective>) -> Self {
        LoggedQuest {
            id: id.to_string(),
            title: title.to_string(),
            status: QuestStatus::Active,
            priority,
            distance,
            objectives,
        }
    }

    pub fn complete(mut self) -> Self {
        self.status = QuestStatus::Complete;
        self
    }
}

pub struct QuestLog {
    quests: Vec<LoggedQuest>,
    tracked_id: Option<String>,
}

impl Default for QuestLog {
    fn default() -> Self {
        Self::new()
    }
}

impl QuestLog {
    pub fn new() -> Self {
        QuestLog {
            quests: Vec::new(),
            tracked_id: None,
        }
    }

    pub fn add(&mut self, quest: LoggedQuest) -> Result<(), String> {
        if self.quests.iter().any(|seen| seen.id == quest.id) {
            return Err(format!("duplicate quest {}", quest.id));
        }
        self.quests.push(quest);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&LoggedQuest> {
        self.quests.iter().find(|quest| quest.id == id)
    }

    /// Adds progress to one objective and completes the quest when all are done.
    pub fn progress(&mut self, quest_id: &str, objective_index: usize, amount: i32) -> Result<(), String> {
        let quest = self
            .quests
            .iter_mut()
            .find(|quest| quest.id == quest_id)
            .ok_or_else(|| format!("unknown quest {quest_id}"))?;
        let objective = quest
            .objectives
            .get_mut(objective_index)
            .ok_or_else(|| format!("quest {quest_id} has no objective {objective_index}"))?;
        objective.done = objective.required.min(objective.done + amount);
        if quest
            .objectives
            .iter()
            .all(|objective| objective.done >= objective.required)
        {
            quest.status = QuestStatus::Complete;
        }
        Ok(())
    }

    pub fn fail(&mut self, id: &str) {
        if let Some(quest) = self.quests.iter_mut().find(|quest| quest.id == id) {
            quest.status = QuestStatus::Failed;
        }
    }

    pub fn track(&mut self, id: Option<&str>) -> Result<(), String> {
        if let Some(id) = id {
            if self.get(id).is_none() {
                return Err(format!("unknown quest {id}"));
            }
        }
        self.tracked_id = id.map(str::to_string);
        Ok(())
    }

    pub fn tracked(&self) -> Option<&LoggedQuest> {
        self.tracked_id.as_ref().and_then(|id| self.get(id))
    }

    /// Visible entries in display order.
    pub fn list(&self, filter: &str) -> Vec<&LoggedQuest> {
        let mut out: Vec<&LoggedQuest> = self
            .quests
            .iter()
            .filter(|quest| match filter {
                "active" => quest.status == QuestStatus::Active,
                "complete" => quest.status == QuestStatus::Complete,
                _ => true,
            })
            .collect();
        let tracked = self.tracked_id.as_deref();
        out.sort_by(|a, b| {
            if Some(a.id.as_str()) == tracked {
                return Ordering::Less;
            }
            if Some(b.id.as_str()) == tracked {
                return Ordering::Greater;
            }
            let active_a = a.status == QuestStatus::Active;
            let active_b = b.status == QuestStatus::Active;
            let active_delta = (!active_a as i32).cmp(&(!active_b as i32));
            if active_delta != Ordering::Equal {
                return active_delta;
            }
            if a.priority != b.priority {
                return b.priority.cmp(&a.priority);
            }
            if a.distance != b.distance {
                return a
                    .distance
                    .partial_cmp(&b.distance)
                    .unwrap_or(Ordering::Equal);
            }
            a.title.cmp(&b.title)
        });
        out
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let mut active = 0;
        let mut complete = 0;
        let mut failed = 0;
        for quest in &self.quests {
            match quest.status {
                QuestStatus::Active => active += 1,
                QuestStatus::Complete => complete += 1,
                QuestStatus::Failed => failed += 1,
            }
        }
        (active, complete, failed)
    }

    /// 0..1 completion across every objective in a quest.
    pub fn completion(&self, id: &str) -> f64 {
        let Some(quest) = self.get(id) else {
            return 0.0;
        };
        let total: i32 = quest.objectives.iter().map(|objective| objective.required).sum();
        let done: i32 = quest
            .objectives
            .iter()
            .map(|objective| objective.done.min(objective.required))
            .sum();
        if total == 0 {
            1.0
        } else {
            done as f64 / total as f64
        }
    }
}

pub struct QuestLogFeature;

impl Feature for QuestLogFeature {
    fn key(&self) -> &'static str {
        "quest-log"
    }

    fn name(&self) -> &'static str {
        "Quest log"
    }

    fn id(&self) -> u32 {
        31
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["QuestLog.add", "progress", "track", "list", "counts", "completion"]
    }

    fn run(&self, c: &mut Checks) {
        let mut log = QuestLog::new();
        log.add(LoggedQuest::new(
            "salt",
            "Salt for the garrison",
            2,
            400.0,
            vec![Objective::new("Collect salt", 0, 5)],
        ))
        .unwrap();
        log.add(LoggedQuest::new(
            "envoy",
            "Escort the envoy",
            5,
            900.0,
            vec![Objective::new("Reach the border", 0, 1)],
        ))
        .unwrap();
        log.add(
            LoggedQuest::new(
                "ruins",
                "Search the ruins",
                1,
                100.0,
                vec![Objective::new("Find clues", 1, 1)],
            )
            .complete(),
        )
        .unwrap();

        let (active, complete, failed) = log.counts();
        c.eq_usize("counts active", active, 2);
        c.eq_usize("counts complete", complete, 1);
        c.eq_usize("counts failed", failed, 0);
        let ids: Vec<&str> = log.list("all").iter().map(|quest| quest.id.as_str()).collect();
        c.eq_str(
            "active first, then priority",
            &ids.join(","),
            "envoy,salt,ruins",
        );
        c.eq_usize("filter by completion", log.list("complete").len(), 1);

        log.track(Some("salt")).unwrap();
        c.eq_str(
            "tracked quest floats to the top",
            log.list("all")[0].id.as_str(),
            "salt",
        );
        c.eq_str(
            "tracked quest is exposed",
            log.tracked().map(|quest| quest.title.as_str()).unwrap_or(""),
            "Salt for the garrison",
        );

        log.progress("salt", 0, 2).unwrap();
        c.close("progress fraction", log.completion("salt"), 0.4, 1e-9);
        c.eq_str(
            "incomplete quest stays active",
            log.get("salt").map(|quest| quest.status.key()).unwrap_or(""),
            "active",
        );
        log.progress("salt", 0, 99).unwrap();
        c.eq_str(
            "all objectives complete the quest",
            log.get("salt").map(|quest| quest.status.key()).unwrap_or(""),
            "complete",
        );
        c.close("completion clamps at one", log.completion("salt"), 1.0, 1e-9);

        log.fail("envoy");
        c.eq_usize("failure is counted", log.counts().2, 1);
        c.ok(
            "failed quests leave the active list",
            log.list("active")
                .iter()
                .all(|quest| quest.status == QuestStatus::Active),
        );

        log.track(None).unwrap();
        c.ok("untracking works", log.tracked().is_none());

        c.ok("unknown quest is rejected", log.progress("ghost", 0, 1).is_err());
        c.ok(
            "duplicate quest ids are rejected",
            log.add(LoggedQuest::new("salt", "x", 0, 0.0, Vec::new())).is_err(),
        );
    }
}
