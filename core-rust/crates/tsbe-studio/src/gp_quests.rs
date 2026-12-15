//! gp_quests — staged quests driven by typed gameplay events.
//!
//! A quest owns stages; each stage is a set of objectives that must all be met.
//! Objectives are counters keyed by target name. When a stage fills, the journal
//! moves to the next stage and resets the counters, capping each event at the
//! remaining room so one large event cannot spill forward. A quest may also
//! carry a fail condition: an in-game timer or one specific event.
//!
//! Simplified: one active stage at a time, no branching, no quest items or
//! party state, and failure is final for the run. Timers accumulate from
//! `TimePassed` events rather than wall-clock time, which keeps them testable.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Objective {
    Kill { target: String, needed: u32 },
    Collect { item: String, needed: u32 },
    Reach { zone: String },
}

impl Objective {
    pub fn kill(target: &str, needed: u32) -> Objective {
        Objective::Kill { target: target.to_string(), needed }
    }
    pub fn collect(item: &str, needed: u32) -> Objective {
        Objective::Collect { item: item.to_string(), needed }
    }
    pub fn reach(zone: &str) -> Objective {
        Objective::Reach { zone: zone.to_string() }
    }
    pub fn needed(&self) -> u32 {
        match self {
            Objective::Kill { needed, .. } | Objective::Collect { needed, .. } => *needed,
            Objective::Reach { .. } => 1,
        }
    }
    /// Contribution of one event; the caller caps it at the remaining room.
    fn progress_from(&self, event: &GameEvent) -> u32 {
        match (self, event) {
            (Objective::Kill { target, .. }, GameEvent::Killed(name)) => u32::from(target == name),
            (Objective::Collect { item, .. }, GameEvent::Collected { item: got, qty }) => {
                if item == got { *qty } else { 0 }
            }
            (Objective::Reach { zone }, GameEvent::Reached(place)) => u32::from(zone == place),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameEvent {
    Killed(String),
    Collected { item: String, qty: u32 },
    Reached(String),
    /// In-game seconds elapsed. Only timers consume it.
    TimePassed(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailCondition {
    /// Fails once the accumulated in-game seconds exceed the limit.
    Timer(u32),
    /// Fails as soon as an event matching the pattern is recorded.
    Event(GameEvent),
}

fn events_match(pattern: &GameEvent, event: &GameEvent) -> bool {
    match (pattern, event) {
        (GameEvent::Killed(a), GameEvent::Killed(b)) => a == b,
        (GameEvent::Collected { item: a, .. }, GameEvent::Collected { item: b, .. }) => a == b,
        (GameEvent::Reached(a), GameEvent::Reached(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct Quest {
    pub id: String,
    /// Every listed quest must be Complete before this one can start.
    pub prerequisites: Vec<String>,
    pub stages: Vec<Vec<Objective>>,
    pub fail: Option<FailCondition>,
}

impl Quest {
    pub fn new(id: &str, prerequisites: &[&str], stages: Vec<Vec<Objective>>) -> Quest {
        Quest {
            id: id.to_string(),
            prerequisites: prerequisites.iter().map(|p| p.to_string()).collect(),
            stages,
            fail: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestState {
    Available,
    Active,
    Complete,
    Failed,
}

impl QuestState {
    pub fn label(self) -> &'static str {
        match self {
            QuestState::Available => "available",
            QuestState::Active => "active",
            QuestState::Complete => "complete",
            QuestState::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestError {
    UnknownQuest(String),
    PrerequisiteIncomplete(String),
    AlreadyStarted(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestUpdate {
    ObjectiveProgress { quest: String, stage: usize, objective: usize, progress: u32, needed: u32 },
    StageCleared { quest: String, stage: usize },
    Completed { quest: String },
    Failed { quest: String, reason: String },
}

#[derive(Clone, Debug)]
struct Progress {
    stage: usize,
    counters: Vec<u32>,
    elapsed: u32,
}

#[derive(Clone, Debug, Default)]
pub struct QuestLog {
    /// Sorted by id, so event fan-out and journals are deterministic.
    quests: BTreeMap<String, Quest>,
    states: BTreeMap<String, QuestState>,
    progress: BTreeMap<String, Progress>,
}

impl QuestLog {
    pub fn new() -> QuestLog {
        QuestLog::default()
    }
    pub fn add(&mut self, quest: Quest) {
        self.states.entry(quest.id.clone()).or_insert(QuestState::Available);
        self.quests.insert(quest.id.clone(), quest);
    }
    pub fn state(&self, id: &str) -> Option<QuestState> {
        self.states.get(id).copied()
    }
    /// Zero-based stage index, or `None` when not active.
    pub fn stage(&self, id: &str) -> Option<usize> {
        self.progress.get(id).map(|p| p.stage)
    }
    pub fn counters(&self, id: &str) -> Option<Vec<u32>> {
        self.progress.get(id).map(|p| p.counters.clone())
    }

    pub fn start(&mut self, id: &str) -> Result<(), QuestError> {
        let quest = self.quests.get(id).ok_or(QuestError::UnknownQuest(id.to_string()))?;
        match self.state(id) {
            Some(QuestState::Available) => {}
            Some(_) => return Err(QuestError::AlreadyStarted(id.to_string())),
            None => return Err(QuestError::UnknownQuest(id.to_string())),
        }
        for prerequisite in &quest.prerequisites {
            if self.state(prerequisite) != Some(QuestState::Complete) {
                return Err(QuestError::PrerequisiteIncomplete(prerequisite.clone()));
            }
        }
        if quest.stages.is_empty() {
            self.states.insert(id.to_string(), QuestState::Complete);
            return Ok(());
        }
        let counters = vec![0; quest.stages[0].len()];
        self.states.insert(id.to_string(), QuestState::Active);
        self.progress.insert(id.to_string(), Progress { stage: 0, counters, elapsed: 0 });
        Ok(())
    }

    /// Applies one event to every active quest, in quest-id order.
    pub fn record(&mut self, event: GameEvent) -> Vec<QuestUpdate> {
        let active: Vec<String> = self
            .states
            .iter()
            .filter(|(_, state)| **state == QuestState::Active)
            .map(|(id, _)| id.clone())
            .collect();
        let mut updates = Vec::new();
        for id in active {
            updates.extend(self.advance(&id, &event));
        }
        updates
    }

    fn advance(&mut self, id: &str, event: &GameEvent) -> Vec<QuestUpdate> {
        // Fail conditions run first: a fatal event cannot also score.
        if let Some(fail) = self.quests.get(id).and_then(|q| q.fail.clone()) {
            let failed = match (&fail, event) {
                (FailCondition::Timer(limit), GameEvent::TimePassed(seconds)) => {
                    match self.progress.get_mut(id) {
                        Some(p) => {
                            p.elapsed = p.elapsed.saturating_add(*seconds);
                            p.elapsed > *limit
                        }
                        None => false,
                    }
                }
                (FailCondition::Event(pattern), _) => events_match(pattern, event),
                _ => false,
            };
            if failed {
                self.states.insert(id.to_string(), QuestState::Failed);
                self.progress.remove(id);
                let reason = match &fail {
                    FailCondition::Timer(limit) => format!("timer of {limit}s exceeded"),
                    FailCondition::Event(_) => "fail event recorded".to_string(),
                };
                return vec![QuestUpdate::Failed { quest: id.to_string(), reason }];
            }
        }

        let Some(quest) = self.quests.get(id) else { return Vec::new() };
        let stage_index = self.progress.get(id).map(|p| p.stage).unwrap_or(0);
        let Some(stage) = quest.stages.get(stage_index).cloned() else { return Vec::new() };
        let stage_count = quest.stages.len();
        let next_len = quest.stages.get(stage_index + 1).map(|s| s.len()).unwrap_or(0);
        let mut counters = match self.progress.get(id) {
            Some(p) => p.counters.clone(),
            None => return Vec::new(),
        };
        let mut updates = Vec::new();

        for (index, objective) in stage.iter().enumerate() {
            let needed = objective.needed();
            let room = needed.saturating_sub(counters.get(index).copied().unwrap_or(0));
            let added = objective.progress_from(event).min(room);
            if added > 0 {
                if let Some(slot) = counters.get_mut(index) { *slot += added; }
                updates.push(QuestUpdate::ObjectiveProgress { quest: id.to_string(), stage: stage_index, objective: index, progress: counters[index], needed });
            }
        }
        if let Some(progress) = self.progress.get_mut(id) {
            progress.counters = counters.clone();
        }
        let filled = stage
            .iter()
            .enumerate()
            .all(|(index, objective)| counters[index] >= objective.needed());
        if !filled {
            return updates;
        }

        updates.push(QuestUpdate::StageCleared { quest: id.to_string(), stage: stage_index });
        if stage_index + 1 >= stage_count {
            self.states.insert(id.to_string(), QuestState::Complete);
            self.progress.remove(id);
            updates.push(QuestUpdate::Completed { quest: id.to_string() });
        } else if let Some(progress) = self.progress.get_mut(id) {
            progress.stage = stage_index + 1;
            progress.counters = vec![0; next_len];
        }
        updates
    }

    /// One line per registered quest, sorted by id.
    pub fn journal(&self) -> Vec<String> {
        self.quests
            .iter()
            .map(|(id, quest)| {
                let state = self.state(id).unwrap_or(QuestState::Available);
                if state == QuestState::Active {
                    format!("{id} [active] stage {}/{}", self.stage(id).unwrap_or(0) + 1, quest.stages.len())
                } else {
                    format!("{id} [{}]", state.label())
                }
            })
            .collect()
    }
}

/// One staged quest, one gated on it, and a hunt that fails on the wrong kill.
pub fn sample_log() -> QuestLog {
    let mut log = QuestLog::new();
    let mut gather =
        Quest::new("gather_wood", &[], vec![vec![Objective::collect("wood", 3)], vec![Objective::reach("mill")]]);
    gather.fail = Some(FailCondition::Timer(600));
    log.add(gather);
    log.add(Quest::new(
        "deliver",
        &["gather_wood"],
        vec![vec![Objective::kill("bandit", 2), Objective::collect("letter", 1)]],
    ));
    let mut hunt = Quest::new("hunt", &[], vec![vec![Objective::kill("wolf", 3)]]);
    hunt.fail = Some(FailCondition::Event(GameEvent::Killed("villager".into())));
    log.add(hunt);
    log
}

pub struct GpQuestsFeature;

impl Feature for GpQuestsFeature {
    fn key(&self) -> &'static str { "studio.p7.gp_quests" }
    fn name(&self) -> &'static str { "gp_quests" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["QuestLog::start", "QuestLog::record", "QuestLog::state", "QuestLog::journal"]
    }
    fn run(&self, c: &mut Checks) {
        let mut log = sample_log();
        c.ok("unknown quests have no state", log.state("nope").is_none());
        c.eq_usize("three quests are registered", log.journal().len(), 3);
        c.ok("a gated quest refuses to start", log.start("deliver") == Err(QuestError::PrerequisiteIncomplete("gather_wood".into())));
        c.ok("the refused quest stays available", log.state("deliver") == Some(QuestState::Available));
        c.ok("the root quest starts", log.start("gather_wood").is_ok());
        c.ok("starting twice is refused", log.start("gather_wood") == Err(QuestError::AlreadyStarted("gather_wood".into())));

        // Two of three collectibles is progress, not completion.
        let updates = log.record(GameEvent::Collected { item: "wood".into(), qty: 2 });
        c.eq_usize("one objective reports", updates.len(), 1);
        c.eq_usize("the counter records both", log.counters("gather_wood").unwrap()[0] as usize, 2);
        c.eq_usize("the stage has not advanced", log.stage("gather_wood").unwrap(), 0);

        // Over-counting is capped, so the stage advances exactly once.
        let updates = log.record(GameEvent::Collected { item: "wood".into(), qty: 10 });
        c.ok("the stage cleared", updates.iter().any(|u| matches!(u, QuestUpdate::StageCleared { .. })));
        c.eq_usize("the stage advanced once", log.stage("gather_wood").unwrap(), 1);
        c.eq_usize("no overflow into the next stage", log.counters("gather_wood").unwrap()[0] as usize, 0);

        // Reaching the zone finishes the quest; completion unlocks the gate.
        log.record(GameEvent::Reached("mill".into()));
        c.ok("the quest completed", log.state("gather_wood") == Some(QuestState::Complete));
        c.ok("the dependent quest now starts", log.start("deliver").is_ok());

        // A timer past its limit fails the quest; failure is terminal.
        let mut timed = sample_log();
        timed.start("gather_wood").unwrap();
        timed.record(GameEvent::TimePassed(600));
        c.ok("a timer at the limit is alive", timed.state("gather_wood") == Some(QuestState::Active));
        timed.record(GameEvent::TimePassed(1));
        c.ok("a timer past the limit fails", timed.state("gather_wood") == Some(QuestState::Failed));
        c.ok("a failed quest cannot restart", timed.start("gather_wood").is_err());

        // A fail-on event is separate from objective progress.
        let mut hunt = sample_log();
        hunt.start("hunt").unwrap();
        hunt.record(GameEvent::Killed("villager".into()));
        c.ok("the wrong kill fails the hunt", hunt.state("hunt") == Some(QuestState::Failed));

        // Journal lines are sorted and show active stage numbers.
        let mut ordered = sample_log();
        ordered.start("gather_wood").unwrap();
        let journal = ordered.journal();
        c.ok("journal is sorted by id", journal.windows(2).all(|w| w[0] < w[1]));
        c.ok("active line shows the stage", journal[1].contains("stage 1/2"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GpQuestsFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn a_single_event_never_advances_two_stages() {
        let mut log = QuestLog::new();
        log.add(Quest::new(
            "chain",
            &[],
            vec![vec![Objective::collect("ore", 2)], vec![Objective::collect("ore", 2)]],
        ));
        log.start("chain").unwrap();
        log.record(GameEvent::Collected { item: "ore".into(), qty: 99 });
        assert_eq!(log.stage("chain"), Some(1));
        assert_eq!(log.counters("chain"), Some(vec![0]));
        log.record(GameEvent::Collected { item: "ore".into(), qty: 1 });
        assert_eq!(log.counters("chain"), Some(vec![1]));
    }

    #[test]
    fn completion_order_unlocks_the_dependent_quest() {
        let mut log = sample_log();
        log.start("gather_wood").unwrap();
        log.record(GameEvent::Collected { item: "wood".into(), qty: 3 });
        log.record(GameEvent::Reached("mill".into()));
        assert_eq!(log.state("gather_wood"), Some(QuestState::Complete));
        assert!(log.start("deliver").is_ok());
        assert_eq!(log.start("deliver"), Err(QuestError::AlreadyStarted("deliver".into())));
    }

    #[test]
    fn timers_accumulate_only_in_game_seconds() {
        let mut log = sample_log();
        log.start("gather_wood").unwrap();
        log.record(GameEvent::TimePassed(300));
        log.record(GameEvent::TimePassed(300));
        assert_eq!(log.state("gather_wood"), Some(QuestState::Active));
        log.record(GameEvent::TimePassed(1));
        assert_eq!(log.state("gather_wood"), Some(QuestState::Failed));
        assert_eq!(log.counters("gather_wood"), None);
    }
}
