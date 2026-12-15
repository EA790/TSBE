//! Espionage, ported from `games/sim/espionage.ts`.
//!
//! Missions draw two rolls from the supplied stream (success, then detection), in
//! that order, so the deterministic outcomes match the TypeScript check exactly.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

use crate::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionKind {
    Scout,
    Steal,
    Sabotage,
    Incite,
    Assassinate,
}

impl MissionKind {
    pub fn difficulty(self) -> f64 {
        match self {
            MissionKind::Scout => 0.25,
            MissionKind::Steal => 0.45,
            MissionKind::Sabotage => 0.6,
            MissionKind::Incite => 0.65,
            MissionKind::Assassinate => 0.85,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub skill: f64,
    pub cover: f64,
    pub cooldown: i64,
    pub burned: bool,
}

#[derive(Clone, Debug)]
pub struct MissionResult {
    pub success: bool,
    pub detected: bool,
    pub gained: i64,
    pub damage: i64,
    pub reason: String,
}

#[derive(Default)]
pub struct Espionage {
    agents: Vec<Agent>,
    next: u32,
}

impl Espionage {
    pub fn new() -> Espionage {
        Espionage {
            next: 1,
            ..Espionage::default()
        }
    }

    pub fn recruit(&mut self, name: &str, skill: f64, cover: f64, id: Option<&str>) -> Agent {
        let agent = Agent {
            id: id.map(str::to_string).unwrap_or_else(|| {
                let id = format!("a{}", self.next);
                self.next += 1;
                id
            }),
            name: name.to_string(),
            skill: clamp(skill, 0.0, 1.0),
            cover: clamp(cover, 0.0, 1.0),
            cooldown: 0,
            burned: false,
        };
        self.agents.retain(|existing| existing.id != agent.id);
        self.agents.push(agent.clone());
        agent
    }

    pub fn get(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.agents.iter().position(|agent| agent.id == id)
    }

    pub fn roster(&self) -> &[Agent] {
        &self.agents
    }

    pub fn end_turn(&mut self) {
        for agent in &mut self.agents {
            agent.cooldown = (agent.cooldown - 1).max(0);
        }
    }

    pub fn mission(
        &mut self,
        agent_id: &str,
        kind: MissionKind,
        target: &str,
        rng: &mut Rng,
        target_difficulty: f64,
    ) -> Result<MissionResult, String> {
        let index = self
            .index_of(agent_id)
            .ok_or_else(|| format!("unknown agent {agent_id}"))?;
        if target.is_empty() {
            return Err("mission needs a target".into());
        }
        let agent = self.agents[index].clone();
        if agent.burned {
            return Ok(MissionResult {
                success: false,
                detected: false,
                gained: 0,
                damage: 0,
                reason: "agent is burned".into(),
            });
        }
        if agent.cooldown > 0 {
            return Ok(MissionResult {
                success: false,
                detected: false,
                gained: 0,
                damage: 0,
                reason: format!("cooling down ({})", agent.cooldown),
            });
        }
        self.agents[index].cooldown = 2;

        let difficulty = clamp(kind.difficulty() + target_difficulty, 0.0, 1.0);
        let attack = agent.skill * 0.75 + agent.cover * 0.25;
        let success = rng.float() < clamp(0.9 - difficulty + attack * 0.6, 0.02, 0.95);
        let detection_chance = if success {
            0.08 + difficulty * 0.2 * (1.0 - agent.cover)
        } else {
            0.35 + difficulty * 0.4 * (1.0 - agent.cover)
        };
        let detected = rng.float() < detection_chance;
        if detected {
            self.agents[index].burned = true;
            self.agents[index].cover = 0.0;
        }
        let gained = if success && kind == MissionKind::Steal {
            40 + (agent.skill * 60.0).round() as i64
        } else {
            0
        };
        let damage = if success
            && matches!(
                kind,
                MissionKind::Sabotage | MissionKind::Incite | MissionKind::Assassinate
            )
        {
            (20.0 + agent.skill * 50.0).round() as i64
        } else {
            0
        };
        Ok(MissionResult {
            success,
            detected,
            gained,
            damage,
            reason: if success { "mission succeeded" } else { "mission failed" }.into(),
        })
    }

    pub fn estimate(&self, agent_id: &str, kind: MissionKind, target_difficulty: f64) -> Result<f64, String> {
        let agent = self
            .get(agent_id)
            .ok_or_else(|| format!("unknown agent {agent_id}"))?;
        if agent.burned {
            return Ok(0.0);
        }
        let attack = agent.skill * 0.75 + agent.cover * 0.25;
        Ok((clamp(
            0.9 - (kind.difficulty() + target_difficulty) + attack * 0.6,
            0.02,
            0.95,
        ) * 100.0)
            .round()
            / 100.0)
    }

    pub fn purge_burned(&mut self) -> usize {
        let before = self.agents.len();
        self.agents.retain(|agent| !agent.burned);
        before - self.agents.len()
    }
}

pub struct EspionageFeature;

impl Feature for EspionageFeature {
    fn key(&self) -> &'static str {
        "espionage"
    }

    fn name(&self) -> &'static str {
        "Espionage system"
    }

    fn id(&self) -> u32 {
        43
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Espionage.recruit",
            "mission",
            "estimate",
            "endTurn",
            "purgeBurned",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut spy = Espionage::new();
        let master = spy.recruit("Nabu", 0.95, 0.9, None);
        let novice = spy.recruit("Kidinnu", 0.1, 0.1, None);
        c.close("agents are recruited", spy.roster().len() as f64, 2.0, 0.0);

        c.ok(
            "skill improves the odds",
            spy.estimate(&master.id, MissionKind::Scout, 0.0).unwrap()
                > spy.estimate(&novice.id, MissionKind::Scout, 0.0).unwrap(),
        );
        c.ok(
            "harder missions are riskier",
            spy.estimate(&master.id, MissionKind::Assassinate, 0.0).unwrap()
                < spy.estimate(&master.id, MissionKind::Scout, 0.0).unwrap(),
        );

        let first = spy
            .mission(&master.id, MissionKind::Steal, "uruk", &mut Rng::new(5), 0.0)
            .unwrap();
        c.ok("a master thief succeeds", first.success);
        c.ok("stealing pays", first.gained >= 40);
        c.close(
            "mission starts a cooldown",
            spy.get(&master.id).unwrap().cooldown as f64,
            2.0,
            0.0,
        );

        let blocked = spy
            .mission(&master.id, MissionKind::Scout, "uruk", &mut Rng::new(5), 0.0)
            .unwrap();
        c.ok("cooldown blocks another mission", blocked.reason.starts_with("cooling"));
        spy.end_turn();
        spy.end_turn();
        c.close(
            "cooldown clears",
            spy.get(&master.id).unwrap().cooldown as f64,
            0.0,
            0.0,
        );

        // A hopeless agent is very likely to fail, and failure risks exposure.
        let mut failures = 0;
        let mut burns = 0;
        for i in 0..20 {
            let result = spy
                .mission(
                    &novice.id,
                    MissionKind::Assassinate,
                    "tyr",
                    &mut Rng::new(100 + i),
                    0.5,
                )
                .unwrap();
            if !result.success {
                failures += 1;
            }
            if result.detected {
                burns += 1;
            }
            spy.end_turn();
            spy.end_turn();
            if spy.get(&novice.id).unwrap().burned {
                break;
            }
        }
        c.ok("a novice can fail", failures > 0);
        c.ok("failure can burn an agent", burns > 0);
        c.ok("burned agent is flagged", spy.get(&novice.id).unwrap().burned);
        c.close(
            "burned agent has no odds",
            spy.estimate(&novice.id, MissionKind::Scout, 0.0).unwrap(),
            0.0,
            0.0,
        );
        c.eq_str(
            "burned agent cannot act",
            &spy
                .mission(&novice.id, MissionKind::Scout, "x", &mut Rng::new(1), 0.0)
                .unwrap()
                .reason,
            "agent is burned",
        );

        let before = spy.roster().len();
        c.close("burned agents are purged", spy.purge_burned() as f64, 1.0, 0.0);
        c.close("roster shrinks", spy.roster().len() as f64, (before - 1) as f64, 0.0);

        c.ok(
            "unknown agent is rejected",
            spy.mission("ghost", MissionKind::Scout, "x", &mut Rng::new(1), 0.0)
                .is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_is_two_turns() {
        let mut spy = Espionage::new();
        let agent = spy.recruit("a", 0.5, 0.5, None);
        spy.mission(&agent.id, MissionKind::Scout, "x", &mut Rng::new(2), 0.0)
            .unwrap();
        assert_eq!(spy.get(&agent.id).unwrap().cooldown, 2);
        spy.end_turn();
        assert_eq!(spy.get(&agent.id).unwrap().cooldown, 1);
    }
}
