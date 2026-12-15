//! gp_dialogue — a choice graph with conditions, effects and visited counts.
//!
//! Nodes carry a speaker and a line of text. Text supports `{name}` tokens
//! resolved from a variable map; unknown tokens are left visible rather than
//! erased, so a missing variable shows up in review instead of silently
//! producing a gap. Choices may carry a [`Condition`] (a flag, or a numeric
//! variable comparison) and a list of [`Effect`]s (set flag, add gold, start
//! quest) that are applied when the choice is taken.
//!
//! Simplified: variables are authored strings, not live gameplay stats, so
//! `{gold}` does not update when an AddGold effect fires. Conditions are a
//! fixed handful rather than a scripting expression, and there is no
//! localisation, voice or camera layer. Those are Designed rows.

use std::collections::{BTreeMap, BTreeSet};

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// The named flag is set.
    Flag(String),
    /// The named flag is not set.
    NotFlag(String),
    /// `var >= value`; a missing or non-numeric variable is false.
    AtLeast { var: String, value: i64 },
    /// `var <= value`; a missing or non-numeric variable is false.
    AtMost { var: String, value: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    SetFlag(String),
    AddGold(i64),
    StartQuest(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub text: String,
    pub condition: Option<Condition>,
    pub effects: Vec<Effect>,
    /// Node reached when the choice is taken.
    pub next: usize,
}

impl Choice {
    pub fn new(text: &str, next: usize) -> Choice {
        Choice { text: text.to_string(), condition: None, effects: Vec::new(), next }
    }

    pub fn when(mut self, condition: Condition) -> Choice {
        self.condition = Some(condition);
        self
    }

    pub fn effect(mut self, effect: Effect) -> Choice {
        self.effects.push(effect);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: usize,
    pub speaker: String,
    pub text: String,
    pub choices: Vec<Choice>,
    /// Number of times the node has been entered, via `visit` or `choose`.
    pub visits: u32,
}

impl Node {
    pub fn new(id: usize, speaker: &str, text: &str, choices: Vec<Choice>) -> Node {
        Node { id, speaker: speaker.to_string(), text: text.to_string(), choices, visits: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogueError {
    UnknownNode(usize),
    /// `index` is past the end of the condition-filtered choice list.
    UnavailableChoice { node: usize, index: usize },
}

impl std::fmt::Display for DialogueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DialogueError::UnknownNode(id) => write!(f, "no dialogue node {id}"),
            DialogueError::UnavailableChoice { node, index } => {
                write!(f, "choice {index} is unavailable at node {node}")
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Dialogue {
    nodes: BTreeMap<usize, Node>,
    flags: BTreeSet<String>,
    vars: BTreeMap<String, String>,
    started_quests: Vec<String>,
    gold: i64,
}

impl Dialogue {
    pub fn new() -> Dialogue {
        Dialogue::default()
    }

    pub fn add(&mut self, node: Node) {
        self.nodes.insert(node.id, node);
    }

    pub fn set_var(&mut self, name: &str, value: &str) {
        self.vars.insert(name.to_string(), value.to_string());
    }

    pub fn set_flag(&mut self, flag: &str) {
        self.flags.insert(flag.to_string());
    }

    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    pub fn variables(&self) -> &BTreeMap<String, String> {
        &self.vars
    }

    pub fn gold(&self) -> i64 {
        self.gold
    }

    pub fn started_quests(&self) -> &[String] {
        &self.started_quests
    }

    /// Pure lookup for editors and tests; it does not count as a visit.
    pub fn node(&self, id: usize) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub fn visits(&self, id: usize) -> u32 {
        self.nodes.get(&id).map(|n| n.visits).unwrap_or(0)
    }

    /// Stateful entry point: records the visit and returns the node.
    pub fn visit(&mut self, id: usize) -> Result<&Node, DialogueError> {
        let node = self.nodes.get_mut(&id).ok_or(DialogueError::UnknownNode(id))?;
        node.visits = node.visits.saturating_add(1);
        Ok(node)
    }

    /// Choices whose condition passes, in author order. An unknown node yields
    /// an empty list; callers that need the error use `visit` or `choose`.
    pub fn available_choices(&self, node: usize) -> Vec<&Choice> {
        match self.nodes.get(&node) {
            Some(entry) => entry
                .choices
                .iter()
                .filter(|choice| self.condition_met(choice.condition.as_ref()))
                .collect(),
            None => Vec::new(),
        }
    }

    fn condition_met(&self, condition: Option<&Condition>) -> bool {
        match condition {
            None => true,
            Some(Condition::Flag(flag)) => self.flags.contains(flag),
            Some(Condition::NotFlag(flag)) => !self.flags.contains(flag),
            Some(Condition::AtLeast { var, value }) => {
                self.number(var).map(|n| n >= *value).unwrap_or(false)
            }
            Some(Condition::AtMost { var, value }) => {
                self.number(var).map(|n| n <= *value).unwrap_or(false)
            }
        }
    }

    fn number(&self, var: &str) -> Option<i64> {
        self.vars.get(var).and_then(|raw| raw.trim().parse().ok())
    }

    /// Takes the choice at `index` in the filtered list, applies its effects,
    /// counts a visit to the destination and returns that destination id.
    pub fn choose(&mut self, node: usize, index: usize) -> Result<usize, DialogueError> {
        let available = self.available_choices(node);
        let choice = match available.get(index) {
            Some(choice) => (*choice).clone(),
            None => {
                if self.nodes.contains_key(&node) {
                    return Err(DialogueError::UnavailableChoice { node, index });
                }
                return Err(DialogueError::UnknownNode(node));
            }
        };
        if !self.nodes.contains_key(&choice.next) {
            return Err(DialogueError::UnknownNode(choice.next));
        }
        for effect in &choice.effects {
            self.apply(effect);
        }
        self.visit(choice.next)?;
        Ok(choice.next)
    }

    fn apply(&mut self, effect: &Effect) {
        match effect {
            Effect::SetFlag(flag) => {
                self.flags.insert(flag.clone());
            }
            Effect::AddGold(amount) => {
                self.gold += *amount;
            }
            Effect::StartQuest(quest) => {
                // Starting the same quest twice is idempotent: the log is a
                // request, and the quest system owns the actual state.
                if !self.started_quests.iter().any(|q| q == quest) {
                    self.started_quests.push(quest.clone());
                }
            }
        }
    }

    /// Renders a node's text with the dialogue's own variables.
    pub fn rendered(&self, id: usize) -> Option<String> {
        self.node(id).map(|node| substitute(&node.text, &self.vars))
    }
}

/// Replaces `{key}` for every key present in `vars`. Unknown keys keep their
/// braces so the gap is visible; a stray `{` with no closing brace is copied
/// through unchanged.
pub fn substitute(text: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('}') {
            let key = &after[..close];
            match vars.get(key) {
                Some(value) => out.push_str(value),
                None => {
                    out.push('{');
                    out.push_str(key);
                    out.push('}');
                }
            }
            rest = &after[close + 1..];
        } else {
            // No closer: emit the remainder verbatim and stop.
            out.push_str(&rest[open..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// The graph shared by the feature run and the tests: a guarded gate, a market
/// line, and a steward who pays out and starts a quest.
pub fn sample_dialogue() -> Dialogue {
    let mut dialogue = Dialogue::new();
    dialogue.set_var("player", "Ada");
    dialogue.set_var("gold", "25");
    dialogue.set_var("level", "3");
    dialogue.add(Node::new(
        0,
        "Guard",
        "Halt, {player}. Entry is {gold} gold.",
        vec![
            Choice::new("What is this place?", 1),
            Choice::new("I am expected.", 2)
                .when(Condition::Flag("invited".into()))
                .effect(Effect::SetFlag("entered".into())),
            Choice::new("Never mind.", 1)
                .when(Condition::AtLeast { var: "level".into(), value: 2 }),
        ],
    ));
    dialogue.add(Node::new(
        1,
        "Guard",
        "The market. Mind your purse.",
        vec![Choice::new("Back to the gate.", 0)],
    ));
    dialogue.add(Node::new(
        2,
        "Steward",
        "Welcome, {player}.",
        vec![Choice::new("Take the reward.", 3)
            .effect(Effect::AddGold(10))
            .effect(Effect::StartQuest("gather_wood".into()))],
    ));
    dialogue.add(Node::new(3, "Steward", "Good luck out there.", Vec::new()));
    dialogue
}

pub struct GpDialogueFeature;

impl Feature for GpDialogueFeature {
    fn key(&self) -> &'static str { "studio.p7.gp_dialogue" }
    fn name(&self) -> &'static str { "gp_dialogue" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Dialogue::node",
            "Dialogue::available_choices",
            "Dialogue::choose",
            "Dialogue::visit",
            "substitute",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut dialogue = sample_dialogue();
        c.ok("a known node exists", dialogue.node(0).is_some());
        c.ok("an unknown node is absent", dialogue.node(99).is_none());

        // A false condition hides its choice; a true one shows it.
        c.eq_usize("two of three choices are visible", dialogue.available_choices(0).len(), 2);
        c.eq_str("the stock line is first", &dialogue.available_choices(0)[0].text, "What is this place?");
        c.ok("the uninvited choice is hidden", !dialogue.available_choices(0).iter().any(|ch| ch.text == "I am expected."));
        dialogue.set_flag("invited");
        c.eq_usize("the flag reveals the choice", dialogue.available_choices(0).len(), 3);

        // Taking it applies the flag and moves to the steward.
        let next = dialogue.choose(0, 1).expect("the invited choice is available");
        c.eq_usize("choose returns the next node", next, 2);
        c.ok("the effect set the flag", dialogue.has_flag("entered"));

        // Gold and quest effects.
        let next = dialogue.choose(2, 0).expect("the reward choice has no condition");
        c.eq_usize("the reward leads onward", next, 3);
        c.eq_usize("gold is credited", dialogue.gold() as usize, 10);
        c.eq_usize("the quest was started once", dialogue.started_quests().len(), 1);
        c.eq_str("with its id", &dialogue.started_quests()[0], "gather_wood");

        // Visits accumulate per node, not globally.
        let mut counter = sample_dialogue();
        counter.visit(2).unwrap();
        counter.visit(2).unwrap();
        c.eq_usize("two visits are counted", counter.visits(2) as usize, 2);
        c.eq_usize("other nodes are untouched", counter.visits(0) as usize, 0);
        counter.choose(0, 0).unwrap();
        c.eq_usize("choose counts the destination visit", counter.visits(1) as usize, 1);

        // Substitution: known keys resolve, unknown keys stay visible.
        let vars = dialogue.variables().clone();
        let rendered = substitute("Hi {player}, {gold}g, level {level}.", &vars);
        c.eq_str("known keys are replaced", &rendered, "Hi Ada, 25g, level 3.");
        c.eq_str("unknown keys stay visible", &substitute("{player} owes {debt}", &vars), "Ada owes {debt}");
        c.eq_str("stray braces pass through", &substitute("open {only", &vars), "open {only");
        c.eq_str("node text renders", &dialogue.rendered(0).unwrap(), "Halt, Ada. Entry is 25 gold.");

        // Out-of-range and hidden choices are errors.
        let mut errors = sample_dialogue();
        c.ok("an out-of-range index is an error", errors.choose(0, 9) == Err(DialogueError::UnavailableChoice { node: 0, index: 9 }));
        c.ok("the hidden choice is not in the filtered list", errors.choose(0, 2) == Err(DialogueError::UnavailableChoice { node: 0, index: 2 }));
        c.ok("an unknown node is an error", errors.choose(99, 0) == Err(DialogueError::UnknownNode(99)));
        errors.set_var("level", "1");
        c.eq_usize("a level below the gate hides its choice", errors.available_choices(0).len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GpDialogueFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn a_false_flag_condition_hides_only_its_choice() {
        let dialogue = sample_dialogue();
        let texts: Vec<&str> = dialogue.available_choices(0).iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec!["What is this place?", "Never mind."]);
        assert_eq!(dialogue.available_choices(99).len(), 0);
    }

    #[test]
    fn variable_comparisons_need_a_number() {
        let mut dialogue = sample_dialogue();
        assert_eq!(dialogue.available_choices(0).len(), 2);
        dialogue.set_var("level", "1");
        assert_eq!(dialogue.available_choices(0).len(), 1);
        dialogue.set_var("level", "ten");
        assert_eq!(dialogue.available_choices(0).len(), 1);
        dialogue.set_var("level", "2");
        assert_eq!(dialogue.available_choices(0).len(), 2);
    }

    #[test]
    fn effects_are_applied_in_order_and_once() {
        let mut dialogue = sample_dialogue();
        dialogue.choose(2, 0).unwrap();
        dialogue.choose(2, 0).unwrap();
        assert_eq!(dialogue.gold(), 20);
        assert_eq!(dialogue.started_quests(), &["gather_wood".to_string()]);
    }

    #[test]
    fn choose_refuses_a_missing_destination() {
        let mut dialogue = Dialogue::new();
        dialogue.add(Node::new(0, "Nobody", "Hi", vec![Choice::new("Leave", 7)]));
        assert_eq!(dialogue.choose(0, 0), Err(DialogueError::UnknownNode(7)));
    }
}
