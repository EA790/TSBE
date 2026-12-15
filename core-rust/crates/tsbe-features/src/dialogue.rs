//! Dialogue system, ported from `games/ui/dialogue.ts`.
//!
//! Nodes, conditional choices and effects. Choices are filtered by the current
//! variables, choosing applies its effects and moves to the next node. The
//! runner keeps history for a transcript and refuses to loop without an explicit
//! revisit, so a bad node graph cannot hang the UI.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub enum Var {
    Num(f64),
    Str(String),
    Bool(bool),
}

impl Var {
    pub fn num(value: f64) -> Self {
        Var::Num(value)
    }

    pub fn text(value: &str) -> Self {
        Var::Str(value.to_string())
    }

    pub fn flag(value: bool) -> Self {
        Var::Bool(value)
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub to: String,
    pub when: Vec<(String, Var)>,
    pub effects: Vec<(String, Var)>,
}

impl Choice {
    pub fn new(label: &str, to: &str) -> Self {
        Choice {
            label: label.to_string(),
            to: to.to_string(),
            when: Vec::new(),
            effects: Vec::new(),
        }
    }

    pub fn when(mut self, conditions: Vec<(&str, Var)>) -> Self {
        self.when = conditions
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        self
    }

    pub fn effects(mut self, effects: Vec<(&str, Var)>) -> Self {
        self.effects = effects
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        self
    }
}

#[derive(Clone, Debug)]
pub struct DialogueNode {
    pub id: String,
    pub speaker: String,
    pub text: String,
    pub choices: Vec<Choice>,
    /// Advance target when there are no choices.
    pub next: Option<String>,
    /// Ends the conversation.
    pub end: bool,
}

impl DialogueNode {
    pub fn new(id: &str, speaker: &str, text: &str) -> Self {
        DialogueNode {
            id: id.to_string(),
            speaker: speaker.to_string(),
            text: text.to_string(),
            choices: Vec::new(),
            next: None,
            end: false,
        }
    }

    pub fn choices(mut self, choices: Vec<Choice>) -> Self {
        self.choices = choices;
        self
    }

    pub fn next(mut self, next: &str) -> Self {
        self.next = Some(next.to_string());
        self
    }

    pub fn end(mut self) -> Self {
        self.end = true;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptLine {
    pub speaker: String,
    pub text: String,
}

pub struct DialogueRunner {
    nodes: Vec<DialogueNode>,
    vars: Vec<(String, Var)>,
    current: Option<String>,
    visited: Vec<String>,
    transcript: Vec<TranscriptLine>,
}

impl DialogueRunner {
    pub fn new(nodes: Vec<DialogueNode>, start: &str, vars: Vec<(&str, Var)>) -> Result<Self, String> {
        for (index, node) in nodes.iter().enumerate() {
            if nodes[..index].iter().any(|seen| seen.id == node.id) {
                return Err(format!("duplicate dialogue node {}", node.id));
            }
        }
        if !nodes.iter().any(|node| node.id == start) {
            return Err(format!("unknown start node {start}"));
        }
        let mut runner = DialogueRunner {
            nodes,
            vars: vars
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
            current: None,
            visited: Vec::new(),
            transcript: Vec::new(),
        };
        runner.enter(start)?;
        Ok(runner)
    }

    fn enter(&mut self, id: &str) -> Result<(), String> {
        let node = self
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| format!("broken dialogue link {id}"))?;
        self.current = Some(id.to_string());
        if !self.visited.iter().any(|seen| seen == id) {
            self.visited.push(id.to_string());
        }
        self.transcript.push(TranscriptLine {
            speaker: node.speaker.clone(),
            text: node.text.clone(),
        });
        Ok(())
    }

    pub fn current(&self) -> Option<&DialogueNode> {
        self.current
            .as_ref()
            .and_then(|id| self.nodes.iter().find(|node| &node.id == id))
    }

    pub fn done(&self) -> bool {
        let Some(node) = self.current() else {
            return true;
        };
        node.end || (node.next.is_none() && node.choices.is_empty())
    }

    pub fn variables(&self) -> &[(String, Var)] {
        &self.vars
    }

    pub fn var(&self, key: &str) -> Option<&Var> {
        self.vars.iter().find(|(name, _)| name == key).map(|(_, value)| value)
    }

    pub fn history(&self) -> Vec<TranscriptLine> {
        self.transcript.clone()
    }

    /// Choices whose conditions pass right now.
    pub fn available(&self) -> Vec<&Choice> {
        let Some(node) = self.current() else {
            return Vec::new();
        };
        node.choices
            .iter()
            .filter(|choice| {
                choice
                    .when
                    .iter()
                    .all(|(key, value)| self.var(key) == Some(value))
            })
            .collect()
    }

    pub fn choose(&mut self, index: usize) -> Result<Option<DialogueNode>, String> {
        let choice = {
            let available = self.available();
            let choice = available
                .get(index)
                .ok_or_else(|| format!("choice {index} is not available"))?;
            (*choice).clone()
        };
        for (key, value) in &choice.effects {
            let combined = match (self.var(key), value) {
                (Some(Var::Num(existing)), Var::Num(delta)) => Some(Var::Num(existing + delta)),
                _ => Some(value.clone()),
            };
            if let Some(next) = combined {
                if let Some(slot) = self.vars.iter_mut().find(|(name, _)| name == key) {
                    slot.1 = next;
                } else {
                    self.vars.push((key.clone(), next));
                }
            }
        }
        if choice.to == "__end__" {
            self.current = None;
            return Ok(None);
        }
        if self.visited.iter().any(|seen| seen == &choice.to) {
            return Err(format!("dialogue loop at {}", choice.to));
        }
        self.enter(&choice.to)?;
        Ok(self.current().cloned())
    }

    /// Advances a linear node.
    pub fn advance(&mut self) -> Result<Option<DialogueNode>, String> {
        let (end, next) = {
            let Some(node) = self.current() else {
                return Ok(None);
            };
            (node.end, node.next.clone())
        };
        if end {
            self.current = None;
            return Ok(None);
        }
        let Some(next) = next else {
            self.current = None;
            return Ok(None);
        };
        if self.visited.iter().any(|seen| seen == &next) {
            return Err(format!("dialogue loop at {next}"));
        }
        self.enter(&next)?;
        Ok(self.current().cloned())
    }
}

fn nodes() -> Vec<DialogueNode> {
    vec![
        DialogueNode::new("gate", "Guard", "The gate is closed after dusk.").choices(vec![
            Choice::new("Offer a coin", "bribe").effects(vec![
                ("gold", Var::num(-5.0)),
                ("trusted", Var::flag(true)),
            ]),
            Choice::new("Show the seal", "seal").when(vec![("hasSeal", Var::flag(true))]),
        ]),
        DialogueNode::new("bribe", "Guard", "Go on, then. Quickly.").next("inside"),
        DialogueNode::new("seal", "Guard", "My apologies, my lord.").next("inside"),
        DialogueNode::new("inside", "Narrator", "The courtyard smells of rain.").end(),
    ]
}

pub struct DialogueFeature;

impl Feature for DialogueFeature {
    fn key(&self) -> &'static str {
        "dialogue"
    }

    fn name(&self) -> &'static str {
        "Dialogue system"
    }

    fn id(&self) -> u32 {
        30
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["DialogueRunner.available", "choose", "advance", "history", "done"]
    }

    fn run(&self, c: &mut Checks) {
        let mut run = DialogueRunner::new(
            nodes(),
            "gate",
            vec![("gold", Var::num(20.0)), ("hasSeal", Var::flag(false))],
        )
        .unwrap();
        c.eq_str(
            "opens on the start node",
            run.current().map(|node| node.speaker.as_str()).unwrap_or(""),
            "Guard",
        );
        let labels: Vec<&str> = run.available().iter().map(|choice| choice.label.as_str()).collect();
        c.eq_str("conditions filter choices", &labels.join(","), "Offer a coin");
        c.ok(
            "locked choice is hidden",
            !labels.contains(&"Show the seal"),
        );

        run.choose(0).unwrap();
        c.close("numeric effects apply", match run.var("gold") { Some(Var::Num(v)) => *v, _ => -1.0 }, 15.0, 1e-9);
        c.ok(
            "flag effects apply",
            matches!(run.var("trusted"), Some(Var::Bool(true))),
        );
        c.eq_str(
            "choice moves to its target",
            run.current().map(|node| node.id.as_str()).unwrap_or(""),
            "bribe",
        );
        c.eq_usize("transcript grows", run.history().len(), 2);

        run.advance().unwrap();
        c.eq_str(
            "linear advance works",
            run.current().map(|node| node.id.as_str()).unwrap_or(""),
            "inside",
        );
        c.ok("end node is done", run.done());
        c.ok("advancing past the end stops", run.advance().unwrap().is_none());

        // A sealed character sees the second option.
        let mut sealed =
            DialogueRunner::new(nodes(), "gate", vec![("hasSeal", Var::flag(true))]).unwrap();
        c.eq_usize("seal unlocks the second choice", sealed.available().len(), 2);
        sealed.choose(1).unwrap();
        c.eq_str(
            "second choice routes correctly",
            sealed.current().map(|node| node.id.as_str()).unwrap_or(""),
            "seal",
        );

        // Bad graphs fail loudly.
        let looping = vec![
            DialogueNode::new("a", "x", "a").next("b"),
            DialogueNode::new("b", "x", "b").next("a"),
        ];
        let mut runner = DialogueRunner::new(looping, "a", vec![]).unwrap();
        let mut looped = false;
        if runner.advance().is_ok() && runner.advance().is_err() {
            looped = true;
        }
        c.ok("a cycle is reported rather than hung", looped);
        c.ok(
            "unknown start node is rejected",
            DialogueRunner::new(nodes(), "nowhere", vec![]).is_err(),
        );
    }
}
