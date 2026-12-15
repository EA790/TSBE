//! Procedural quests, ported from `games/narrative/quests.ts`.
//!
//! Templates plus seeded parameters. Difficulty scales objective counts and
//! rewards, regions supply flavour, and a batch avoids repeating a template or a
//! place until the pool is exhausted. Quest progress is a pure function, so the
//! UI and the simulation agree on completion.

use crate::rng::Rng;
use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestKind {
    Fetch,
    Escort,
    Slay,
    Investigate,
    Build,
}

impl QuestKind {
    pub fn key(self) -> &'static str {
        match self {
            QuestKind::Fetch => "fetch",
            QuestKind::Escort => "escort",
            QuestKind::Slay => "slay",
            QuestKind::Investigate => "investigate",
            QuestKind::Build => "build",
        }
    }
}

#[derive(Clone, Debug)]
pub struct QuestTemplate {
    pub kind: QuestKind,
    pub title: String,
    pub places: Vec<String>,
    pub objective: String,
    /// Base count at difficulty 1.
    pub base: f64,
    /// Payoff at difficulty 1.
    pub reward: f64,
    pub min_level: u32,
}

impl QuestTemplate {
    pub fn new(
        kind: QuestKind,
        title: &str,
        places: &[&str],
        objective: &str,
        base: f64,
        reward: f64,
        min_level: u32,
    ) -> Self {
        QuestTemplate {
            kind,
            title: title.to_string(),
            places: places.iter().map(|place| (*place).to_string()).collect(),
            objective: objective.to_string(),
            base,
            reward,
            min_level,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub id: String,
    pub kind: QuestKind,
    pub title: String,
    pub place: String,
    pub objective: String,
    pub required: u32,
    pub reward: u32,
    pub level: u32,
}

pub struct QuestGenerator {
    templates: Vec<QuestTemplate>,
    generated: u32,
    recent: Vec<String>,
}

impl QuestGenerator {
    pub fn new(templates: Vec<QuestTemplate>) -> Result<Self, String> {
        if templates.is_empty() {
            return Err("quest templates are required".into());
        }
        Ok(QuestGenerator {
            templates,
            generated: 0,
            recent: Vec::new(),
        })
    }

    pub fn generate(&mut self, rng: &mut Rng, level: f64, region: Option<&str>) -> Quest {
        let level = clamp(level.round(), 1.0, 20.0) as u32;
        let eligible: Vec<QuestTemplate> = self
            .templates
            .iter()
            .filter(|template| template.min_level <= level)
            .cloned()
            .collect();
        let pool = if eligible.is_empty() {
            vec![self.templates[0].clone()]
        } else {
            eligible
        };
        let mut ordered = pool;
        ordered.sort_by(|a, b| a.kind.key().cmp(b.kind.key()));
        let stamp = |template: &QuestTemplate| {
            format!("{}:{}", template.kind.key(), region.unwrap_or(""))
        };
        let fresh: Vec<QuestTemplate> = ordered
            .iter()
            .filter(|template| !self.recent.contains(&stamp(template)))
            .cloned()
            .collect();
        let pick_from = if fresh.is_empty() { ordered.clone() } else { fresh };
        let index = rng.int(0, pick_from.len() as i64 - 1) as usize;
        let template = pick_from[index.min(pick_from.len() - 1)].clone();

        let place = match region {
            Some(region) => region.to_string(),
            None => {
                let index = rng.int(0, template.places.len() as i64 - 1) as usize;
                template
                    .places
                    .get(index.min(template.places.len().saturating_sub(1)))
                    .cloned()
                    .unwrap_or_else(|| "nowhere".to_string())
            }
        };
        let scale = 1.0 + (level as f64 - 1.0) * 0.18;
        self.generated += 1;
        let quest = Quest {
            id: format!("q{}", self.generated),
            kind: template.kind,
            title: template.title.replace("{place}", &place),
            place,
            objective: template.objective.clone(),
            required: ((template.base * scale).round() as u32).max(1),
            reward: ((template.reward * scale).round() as u32).max(1),
            level,
        };
        self.recent.push(stamp(&template));
        if self.recent.len() > 3 {
            self.recent.remove(0);
        }
        quest
    }

    pub fn generate_batch(
        &mut self,
        rng: &mut Rng,
        count: usize,
        level: f64,
        region: Option<&str>,
    ) -> Vec<Quest> {
        (0..count).map(|_| self.generate(rng, level, region)).collect()
    }
}

/// Progress is clamped, so overshooting does not report more than complete.
pub fn quest_progress(quest: &Quest, amount: f64) -> (bool, f64) {
    let fraction = clamp(amount / quest.required as f64, 0.0, 1.0);
    (amount >= quest.required as f64, fraction)
}

fn templates() -> Vec<QuestTemplate> {
    vec![
        QuestTemplate::new(QuestKind::Fetch, "Bring salt to {place}", &["Ashur", "Nippur"], "salt", 4.0, 30.0, 1),
        QuestTemplate::new(QuestKind::Escort, "Escort the envoy to {place}", &["Uruk", "Damascus"], "travel", 1.0, 45.0, 2),
        QuestTemplate::new(QuestKind::Slay, "Clear raiders from {place}", &["Nineveh", "Tyre"], "raiders", 6.0, 60.0, 3),
        QuestTemplate::new(QuestKind::Investigate, "Search the ruins of {place}", &["Ebla", "Mari"], "clues", 3.0, 55.0, 4),
        QuestTemplate::new(QuestKind::Build, "Raise a granary in {place}", &["Kish", "Lagash"], "stone", 10.0, 70.0, 5),
    ]
}

pub struct QuestsFeature;

impl Feature for QuestsFeature {
    fn key(&self) -> &'static str {
        "procedural-quests"
    }

    fn name(&self) -> &'static str {
        "Procedural quests"
    }

    fn id(&self) -> u32 {
        17
    }

    fn group(&self) -> &'static str {
        "narrative"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "QuestGenerator.generate",
            "generateBatch",
            "questProgress",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut gen = QuestGenerator::new(templates()).unwrap();
        let a = gen.generate(&mut Rng::new(17), 3.0, None);
        let b = QuestGenerator::new(templates())
            .unwrap()
            .generate(&mut Rng::new(17), 3.0, None);
        c.eq_str(
            "same seed and level produce the same quest",
            &format!("{:?}", a),
            &format!("{:?}", b),
        );
        c.ok(
            "quest has a real objective and payoff",
            a.required >= 1 && a.reward >= 1,
        );
        c.ok("title names the place", a.title.contains(&a.place));
        c.eq_usize("level is recorded", a.level as usize, 3);

        let low = QuestGenerator::new(templates())
            .unwrap()
            .generate(&mut Rng::new(2), 1.0, None);
        let high = QuestGenerator::new(templates())
            .unwrap()
            .generate(&mut Rng::new(2), 8.0, None);
        c.ok("higher level asks for more", high.required > low.required);
        c.ok("higher level pays more", high.reward > low.reward);

        let mut batch_gen = QuestGenerator::new(templates()).unwrap();
        let batch = batch_gen.generate_batch(&mut Rng::new(5), 4, 6.0, Some("Ashur"));
        c.eq_usize("batch size is honoured", batch.len(), 4);
        let kinds: std::collections::HashSet<&str> =
            batch.iter().map(|quest| quest.kind.key()).collect();
        c.eq_usize("batch varies the template", kinds.len(), 4);
        c.ok(
            "region overrides the place",
            batch.iter().all(|quest| quest.place == "Ashur"),
        );

        c.eq_usize(
            "level clamps",
            QuestGenerator::new(templates())
                .unwrap()
                .generate(&mut Rng::new(1), 99.0, None)
                .level as usize,
            20,
        );

        let mut quest = a.clone();
        quest.required = 4;
        let (done, fraction) = quest_progress(&quest, 2.0);
        c.ok("half progress reports half", !done && fraction == 0.5);
        let (done, fraction) = quest_progress(&quest, 9.0);
        c.ok("overshoot clamps to complete", done && fraction == 1.0);
        c.close(
            "negative progress clamps",
            quest_progress(&quest, -3.0).1,
            0.0,
            1e-12,
        );

        c.ok(
            "an empty template list is rejected",
            QuestGenerator::new(Vec::new()).is_err(),
        );
    }
}
