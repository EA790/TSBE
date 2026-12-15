//! Animation state machine, ported from `games/core/animationState.ts`.
//!
//! States own a clip length and loop flag; transitions carry named conditions
//! and a priority. The machine advances on a delta, fires clip events once per
//! pass, and refuses transitions it cannot satisfy instead of freezing.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Str(String),
    Num(f64),
    Bool(bool),
}

impl ParamValue {
    pub fn str(value: &str) -> Self {
        ParamValue::Str(value.to_string())
    }
}

#[derive(Clone, Debug)]
pub struct ClipEvent {
    /// Normalised position in the clip, 0..1.
    pub at: f64,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct StateDef {
    pub name: String,
    pub duration: f64,
    pub looped: bool,
    pub events: Vec<ClipEvent>,
}

impl StateDef {
    pub fn new(name: &str, duration: f64, looped: bool, events: &[(f64, &str)]) -> Self {
        StateDef {
            name: name.to_string(),
            duration,
            looped,
            events: events
                .iter()
                .map(|(at, name)| ClipEvent {
                    at: *at,
                    name: (*name).to_string(),
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TransitionDef {
    /// `"*"` matches any state.
    pub from: String,
    pub to: String,
    /// Every condition must match.
    pub when: Vec<(String, ParamValue)>,
    pub priority: f64,
}

impl TransitionDef {
    pub fn new(from: &str, to: &str, when: &[(&str, ParamValue)], priority: f64) -> Self {
        TransitionDef {
            from: from.to_string(),
            to: to.to_string(),
            when: when
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
            priority,
        }
    }
}

pub struct AnimationStateMachine {
    states: Vec<StateDef>,
    transitions: Vec<TransitionDef>,
    params: Vec<(String, ParamValue)>,
    time: f64,
    current: String,
    fired: Vec<String>,
    pending: Vec<String>,
}

impl AnimationStateMachine {
    pub fn new(
        states: Vec<StateDef>,
        transitions: Vec<TransitionDef>,
    ) -> Result<Self, String> {
        let first = states.first().ok_or("a state machine needs states")?.name.clone();
        Ok(AnimationStateMachine {
            states,
            transitions,
            params: Vec::new(),
            time: 0.0,
            current: first,
            fired: Vec::new(),
            pending: Vec::new(),
        })
    }

    pub fn set(&mut self, name: &str, value: ParamValue) {
        if let Some(entry) = self.params.iter_mut().find(|(key, _)| key == name) {
            entry.1 = value;
        } else {
            self.params.push((name.to_string(), value));
        }
    }

    pub fn state(&self) -> &str {
        &self.current
    }

    pub fn progress(&self) -> f64 {
        let Some(def) = self.def(&self.current) else { return 1.0 };
        if def.duration <= 0.0 {
            1.0
        } else {
            (self.time / def.duration).min(1.0)
        }
    }

    fn def(&self, name: &str) -> Option<&StateDef> {
        self.states.iter().find(|state| state.name == name)
    }

    fn matches(&self, when: &[(String, ParamValue)]) -> bool {
        when.iter().all(|(key, want)| {
            self.params
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value == want)
                .unwrap_or(false)
        })
    }

    /// Applies the highest-priority valid transition, if any.
    fn evaluate(&mut self) {
        let mut valid: Vec<(usize, f64)> = self
            .transitions
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                (t.from == "*" || t.from == self.current)
                    && t.to != self.current
                    && self.def(&t.to).is_some()
                    && self.matches(&t.when)
            })
            .map(|(index, t)| (index, t.priority))
            .collect();
        // Stable: keep authored order when priorities tie.
        valid.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some((index, _)) = valid.first() {
            let next = self.transitions[*index].to.clone();
            self.enter(&next);
        }
    }

    fn enter(&mut self, name: &str) {
        self.current = name.to_string();
        self.time = 0.0;
        self.fired.clear();
    }

    /// Advances and returns clip events that fired this step.
    pub fn update(&mut self, dt: f64) -> Vec<String> {
        self.pending.clear();
        self.evaluate();
        let Some(def) = self.def(&self.current).cloned() else {
            return Vec::new();
        };
        let before = self.progress();
        self.time += dt.max(0.0);

        if !def.looped && self.time >= def.duration {
            self.time = def.duration;
            for event in &def.events {
                let key = format!("{}@{}", self.current, event.name);
                if !self.fired.contains(&key) && event.at >= before {
                    self.fired.push(key);
                    self.pending.push(event.name.clone());
                }
            }
            return self.pending.clone();
        }

        if def.looped && def.duration > 0.0 {
            let loops = (self.time / def.duration).floor();
            self.time %= def.duration;
            if loops > 0.0 {
                self.fired.clear();
            }
        }

        let after = self.progress();
        for event in &def.events {
            let key = format!("{}@{}", self.current, event.name);
            if self.fired.contains(&key) {
                continue;
            }
            let crossed = before <= event.at
                && after >= event.at
                && (before < event.at || after > event.at);
            if crossed {
                self.fired.push(key);
                self.pending.push(event.name.clone());
            }
        }
        // A held condition may allow a transition the moment the clip completes.
        if !def.looped {
            self.evaluate();
        }
        self.pending.clone()
    }

    /// Forces a state, e.g. from a cutscene.
    pub fn force(&mut self, name: &str) -> Result<(), String> {
        if self.def(name).is_none() {
            return Err(format!("unknown state {name}"));
        }
        self.enter(name);
        Ok(())
    }
}

pub struct AnimationFeature;

impl Feature for AnimationFeature {
    fn key(&self) -> &'static str {
        "animation-sm"
    }

    fn name(&self) -> &'static str {
        "Animation state machine"
    }

    fn id(&self) -> u32 {
        7
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "AnimationStateMachine.update",
            "set",
            "force",
            "progress",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut sm = AnimationStateMachine::new(
            vec![
                StateDef::new("idle", 1.0, true, &[]),
                StateDef::new("run", 0.5, true, &[(0.5, "footstep")]),
                StateDef::new("attack", 0.3, false, &[(0.6, "hit")]),
            ],
            vec![
                TransitionDef::new("idle", "run", &[("moving", ParamValue::Bool(true))], 1.0),
                TransitionDef::new("run", "idle", &[("moving", ParamValue::Bool(false))], 0.0),
                TransitionDef::new("*", "attack", &[("attacking", ParamValue::Bool(true))], 5.0),
            ],
        )
        .unwrap();

        c.eq_str("starts in the first state", sm.state(), "idle");
        sm.set("moving", ParamValue::Bool(true));
        sm.update(0.001);
        c.eq_str("condition triggers a transition", sm.state(), "run");
        c.ok("transition resets time", sm.progress() < 0.1);

        c.ok("event has not fired early", sm.update(0.15).is_empty());
        c.eq_str(
            "event fires at the clip position",
            &sm.update(0.15).join(","),
            "footstep",
        );
        c.ok("event does not repeat in the same pass", sm.update(0.1).is_empty());

        sm.set("attacking", ParamValue::Bool(true));
        sm.update(1.0 / 60.0);
        c.eq_str("priority any-state transition wins", sm.state(), "attack");
        sm.set("attacking", ParamValue::Bool(false));
        c.eq_str(
            "non-looping clip fires its event",
            &sm.update(0.4).join(","),
            "hit",
        );
        c.ok("non-looping clip clamps at the end", sm.progress() >= 1.0);

        sm.force("idle").unwrap();
        c.eq_str("force enters a state", sm.state(), "idle");
        c.close("force resets progress", sm.progress(), 0.0, 1e-12);

        c.ok("unknown state is rejected", sm.force("nope").is_err());
    }
}
