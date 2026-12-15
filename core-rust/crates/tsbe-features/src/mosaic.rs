//! Mosaic narrative, ported from `games/narrative/mosaic.ts`.
//!
//! A scene is assembled from fragments rather than written as one block: each
//! fragment carries era, motifs and prerequisites, and composition picks a
//! coherent set — no repeated motif, prerequisites satisfied by what is already
//! chosen, and output in era order. Seeded, so the same run reads the same.

use crate::rng::Rng;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Fragment {
    pub id: String,
    pub era: u32,
    pub text: String,
    pub motifs: Vec<String>,
    pub requires: Vec<String>,
    /// Relative chance of being chosen.
    pub weight: Option<f64>,
}

impl Fragment {
    pub fn new(id: &str, era: u32, text: &str, motifs: &[&str]) -> Self {
        Fragment {
            id: id.to_string(),
            era,
            text: text.to_string(),
            motifs: motifs.iter().map(|motif| (*motif).to_string()).collect(),
            requires: Vec::new(),
            weight: None,
        }
    }

    pub fn requires(mut self, ids: &[&str]) -> Self {
        self.requires = ids.iter().map(|id| (*id).to_string()).collect();
        self
    }

    pub fn weight(mut self, weight: f64) -> Self {
        self.weight = Some(weight);
        self
    }
}

pub struct Mosaic {
    fragments: Vec<Fragment>,
}

impl Mosaic {
    pub fn new(fragments: Vec<Fragment>) -> Result<Self, String> {
        for (index, fragment) in fragments.iter().enumerate() {
            if fragments[..index].iter().any(|seen| seen.id == fragment.id) {
                return Err(format!("duplicate fragment {}", fragment.id));
            }
        }
        Ok(Mosaic { fragments })
    }

    pub fn size(&self) -> usize {
        self.fragments.len()
    }

    fn find(&self, id: &str) -> Option<Fragment> {
        self.fragments.iter().find(|fragment| fragment.id == id).cloned()
    }

    /// Picks a coherent sequence of fragments.
    pub fn compose(
        &self,
        rng: &mut Rng,
        count: usize,
        anchor: &[&str],
    ) -> Result<Vec<Fragment>, String> {
        let mut chosen: Vec<Fragment> = Vec::new();
        let mut used_motifs: Vec<String> = Vec::new();
        let mut chosen_ids: Vec<String> = Vec::new();

        fn accept(
            chosen: &mut Vec<Fragment>,
            used_motifs: &mut Vec<String>,
            chosen_ids: &mut Vec<String>,
            fragment: Fragment,
            override_requires: bool,
        ) -> bool {
            if chosen_ids.iter().any(|id| id == &fragment.id) {
                return false;
            }
            if fragment
                .motifs
                .iter()
                .any(|motif| used_motifs.iter().any(|used| used == motif))
            {
                return false;
            }
            if !override_requires
                && fragment
                    .requires
                    .iter()
                    .any(|need| !chosen_ids.iter().any(|id| id == need))
            {
                return false;
            }
            for motif in &fragment.motifs {
                used_motifs.push(motif.clone());
            }
            chosen_ids.push(fragment.id.clone());
            chosen.push(fragment);
            true
        }

        for id in anchor {
            let fragment = self
                .find(id)
                .ok_or_else(|| format!("unknown anchor {id}"))?;
            if !accept(&mut chosen, &mut used_motifs, &mut chosen_ids, fragment, true) {
                return Err(format!("anchor {id} conflicts with an earlier anchor"));
            }
        }

        let mut pool: Vec<Fragment> = self.fragments.clone();
        pool.sort_by(|a, b| a.id.cmp(&b.id));
        let weighted: Vec<(usize, f64)> = pool
            .iter()
            .enumerate()
            .filter(|(_, fragment)| fragment.weight.map(|weight| weight > 0.0).unwrap_or(true))
            .map(|(index, fragment)| (index, fragment.weight.unwrap_or(1.0)))
            .collect();

        let mut guard = 0;
        while chosen.len() < count && guard < count * 30 {
            guard += 1;
            let candidates: Vec<(usize, f64)> = weighted
                .iter()
                .copied()
                .filter(|(index, _)| !chosen_ids.iter().any(|id| id == &pool[*index].id))
                .filter(|(index, _)| {
                    !pool[*index]
                        .motifs
                        .iter()
                        .any(|motif| used_motifs.iter().any(|used| used == motif))
                })
                .filter(|(index, _)| {
                    pool[*index]
                        .requires
                        .iter()
                        .all(|need| chosen_ids.iter().any(|id| id == need))
                })
                .collect();
            if candidates.is_empty() {
                break;
            }
            let Some(pick) = rng.weighted(&candidates) else { break };
            let fragment = pool[pick].clone();
            accept(&mut chosen, &mut used_motifs, &mut chosen_ids, fragment, false);
        }

        chosen.sort_by(|a, b| a.era.cmp(&b.era).then_with(|| a.id.cmp(&b.id)));
        Ok(chosen)
    }

    /// The composed text, joined with paragraph breaks.
    pub fn render(&self, fragments: &[Fragment]) -> String {
        fragments
            .iter()
            .map(|fragment| fragment.text.clone())
            .collect::<Vec<String>>()
            .join("\n\n")
    }
}

fn fragments() -> Vec<Fragment> {
    vec![
        Fragment::new("a1", 1, "A city wakes under a thin sun.", &["dawn"]),
        Fragment::new("a2", 1, "The market fills before the bells.", &["market"]),
        Fragment::new("b1", 2, "A courier arrives with a sealed claim.", &["claim"]).requires(&["a1"]),
        Fragment::new("b2", 2, "The council argues until the lamps burn low.", &["council"])
            .requires(&["a2"]),
        Fragment::new("c1", 3, "The border is drawn in blood and ink.", &["border"]).requires(&["b1"]),
        Fragment::new("c2", 3, "A child inherits a quarrel older than herself.", &["heir"])
            .requires(&["b2"]),
    ]
}

pub struct MosaicFeature;

impl Feature for MosaicFeature {
    fn key(&self) -> &'static str {
        "mosaic"
    }

    fn name(&self) -> &'static str {
        "Mosaic narrative"
    }

    fn id(&self) -> u32 {
        16
    }

    fn group(&self) -> &'static str {
        "narrative"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Mosaic.compose", "render"]
    }

    fn run(&self, c: &mut Checks) {
        let mosaic = Mosaic::new(fragments()).unwrap();
        c.eq_usize("fragments are registered", mosaic.size(), 6);

        let first = mosaic.compose(&mut Rng::new(5), 4, &[]).unwrap();
        let second = mosaic.compose(&mut Rng::new(5), 4, &[]).unwrap();
        let first_ids: Vec<&str> = first.iter().map(|fragment| fragment.id.as_str()).collect();
        let second_ids: Vec<&str> = second.iter().map(|fragment| fragment.id.as_str()).collect();
        c.eq_str(
            "composition is reproducible",
            &first_ids.join(","),
            &second_ids.join(","),
        );
        c.ok(
            "respects the requested count",
            !first.is_empty() && first.len() <= 4,
        );

        let motifs: Vec<&str> = first
            .iter()
            .flat_map(|fragment| fragment.motifs.iter().map(String::as_str))
            .collect();
        let unique: std::collections::HashSet<&str> = motifs.iter().copied().collect();
        c.eq_usize("no motif repeats", unique.len(), motifs.len());

        let ids: Vec<&str> = first.iter().map(|fragment| fragment.id.as_str()).collect();
        for fragment in &first {
            for need in &fragment.requires {
                c.ok(
                    &format!("requirement {} precedes {}", need, fragment.id),
                    ids.contains(&need.as_str()),
                );
            }
        }
        let mut eras: Vec<u32> = first.iter().map(|fragment| fragment.era).collect();
        let ordered = eras.clone();
        eras.sort_unstable();
        c.ok("chapters are in era order", eras == ordered);

        // An anchor is an author override: it may appear before its prerequisites.
        let anchored = mosaic.compose(&mut Rng::new(1), 3, &["b1"]).unwrap();
        c.ok(
            "anchor is included",
            anchored.iter().any(|fragment| fragment.id == "b1"),
        );
        c.ok("anchor composes", !anchored.is_empty());

        c.ok(
            "unknown anchor is rejected",
            mosaic.compose(&mut Rng::new(1), 2, &["nope"]).is_err(),
        );

        c.ok(
            "render joins the text",
            mosaic
                .render(&first)
                .contains(first.first().map(|fragment| fragment.text.as_str()).unwrap_or("x")),
        );
        c.eq_usize(
            "stops when the pool is exhausted",
            mosaic.compose(&mut Rng::new(3), 99, &[]).unwrap().len(),
            6,
        );

        let all = fragments();
        c.ok(
            "duplicate fragment ids are rejected",
            Mosaic::new(vec![all[0].clone(), all[0].clone()]).is_err(),
        );
    }
}
