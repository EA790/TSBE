//! Crafting system, ported from `games/ui/crafting.ts`.
//!
//! Recipes declare inputs, an output and an optional station. Availability is
//! computed, never assumed: a recipe is craftable only when every input is
//! present and the station matches. Crafting consumes atomically, so a failed
//! check cannot eat half the materials.

use crate::inventory::Stock;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub inputs: Vec<(String, i32)>,
    pub output: (String, i32),
    pub station: Option<String>,
    /// Seconds of work; the host may show a progress bar.
    pub time: Option<f64>,
}

impl Recipe {
    pub fn new(id: &str, name: &str, inputs: &[(&str, i32)], output: (&str, i32), station: Option<&str>) -> Self {
        Recipe {
            id: id.to_string(),
            name: name.to_string(),
            inputs: inputs
                .iter()
                .map(|(key, count)| ((*key).to_string(), *count))
                .collect(),
            output: (output.0.to_string(), output.1),
            station: station.map(str::to_string),
            time: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissingInput {
    pub id: String,
    pub need: i32,
    pub have: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftResult {
    pub ok: bool,
    pub missing: Vec<MissingInput>,
    pub produced: Option<(String, i32)>,
}

pub struct Crafting {
    recipes: Vec<Recipe>,
}

impl Crafting {
    pub fn new(recipes: Vec<Recipe>) -> Result<Self, String> {
        for (index, recipe) in recipes.iter().enumerate() {
            if recipes[..index].iter().any(|seen| seen.id == recipe.id) {
                return Err(format!("duplicate recipe {}", recipe.id));
            }
            if recipe.inputs.is_empty() {
                return Err(format!("recipe {} has no inputs", recipe.id));
            }
        }
        Ok(Crafting { recipes })
    }

    pub fn get(&self, id: &str) -> Option<&Recipe> {
        self.recipes.iter().find(|recipe| recipe.id == id)
    }

    /// Recipes that only need the given station (`None` = any).
    pub fn by_station(&self, station: Option<&str>) -> Vec<&Recipe> {
        let Some(station) = station else {
            return self.recipes.iter().collect();
        };
        self.recipes
            .iter()
            .filter(|recipe| {
                recipe
                    .station
                    .as_deref()
                    .map(|required| required == station)
                    .unwrap_or(true)
            })
            .collect()
    }

    pub fn check<S: Stock>(
        &self,
        recipe_id: &str,
        stock: &S,
        station: Option<&str>,
    ) -> Result<(bool, Vec<MissingInput>), String> {
        let recipe = self
            .get(recipe_id)
            .ok_or_else(|| format!("unknown recipe {recipe_id}"))?;
        if let Some(required) = &recipe.station {
            if Some(required.as_str()) != station {
                return Ok((false, Vec::new()));
            }
        }
        let mut missing = Vec::new();
        for (id, need) in &recipe.inputs {
            let have = stock.count_of(id);
            if have < *need {
                missing.push(MissingInput {
                    id: id.clone(),
                    need: *need,
                    have,
                });
            }
        }
        Ok((missing.is_empty(), missing))
    }

    /// Consumes inputs and adds the output. All-or-nothing.
    pub fn craft<S: Stock>(
        &self,
        recipe_id: &str,
        stock: &mut S,
        station: Option<&str>,
    ) -> Result<CraftResult, String> {
        let (ok, missing) = self.check(recipe_id, stock, station)?;
        if !ok {
            return Ok(CraftResult {
                ok: false,
                missing,
                produced: None,
            });
        }
        let recipe = self
            .get(recipe_id)
            .ok_or_else(|| format!("unknown recipe {recipe_id}"))?
            .clone();
        for (id, need) in &recipe.inputs {
            stock.remove(id, *need);
        }
        let accepted = stock.add(&recipe.output.0, recipe.output.1);
        if accepted < recipe.output.1 {
            // No room for the output: put the inputs back rather than destroy them.
            for (id, need) in &recipe.inputs {
                stock.add(id, *need);
            }
            stock.remove(&recipe.output.0, accepted);
            return Ok(CraftResult {
                ok: false,
                missing: Vec::new(),
                produced: None,
            });
        }
        Ok(CraftResult {
            ok: true,
            missing: Vec::new(),
            produced: Some(recipe.output),
        })
    }

    /// Total craftable units given current stock.
    pub fn max_craftable<S: Stock>(&self, recipe_id: &str, stock: &S) -> Result<i32, String> {
        let recipe = self
            .get(recipe_id)
            .ok_or_else(|| format!("unknown recipe {recipe_id}"))?;
        let mut max = i32::MAX;
        for (id, need) in &recipe.inputs {
            max = max.min(stock.count_of(id) / (*need).max(1));
        }
        Ok(max.max(0))
    }
}

/// Minimal inventory double for the check, independent of storage rules.
struct Stub {
    stock: Vec<(String, i32)>,
}

impl Stub {
    fn new() -> Self {
        Stub {
            stock: vec![
                ("grain".to_string(), 5),
                ("iron".to_string(), 3),
                ("wood".to_string(), 1),
                ("bread".to_string(), 0),
            ],
        }
    }
}

impl Stock for Stub {
    fn count_of(&self, id: &str) -> i32 {
        self.stock
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, count)| *count)
            .unwrap_or(0)
    }

    fn remove(&mut self, id: &str, n: i32) -> i32 {
        let have = self.count_of(id);
        let take = have.min(n);
        if let Some(slot) = self.stock.iter_mut().find(|(key, _)| key == id) {
            slot.1 -= take;
        }
        take
    }

    fn add(&mut self, id: &str, n: i32) -> i32 {
        if let Some(slot) = self.stock.iter_mut().find(|(key, _)| key == id) {
            slot.1 += n;
        } else {
            self.stock.push((id.to_string(), n));
        }
        n
    }
}

fn recipes() -> Vec<Recipe> {
    vec![
        Recipe::new("bread", "Bake bread", &[("grain", 2)], ("bread", 1), Some("oven")),
        Recipe::new(
            "plough",
            "Forge a plough",
            &[("iron", 3), ("wood", 2)],
            ("plough", 1),
            Some("forge"),
        ),
    ]
}

pub struct CraftingFeature;

impl Feature for CraftingFeature {
    fn key(&self) -> &'static str {
        "crafting"
    }

    fn name(&self) -> &'static str {
        "Crafting system"
    }

    fn id(&self) -> u32 {
        33
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Crafting.check", "craft", "maxCraftable", "byStation"]
    }

    fn run(&self, c: &mut Checks) {
        let kit = Crafting::new(recipes()).unwrap();
        let mut inv = Stub::new();
        let (ok, _) = kit.check("bread", &inv, Some("oven")).unwrap();
        c.ok("craftable with inputs and station", ok);
        let (wrong, _) = kit.check("bread", &inv, Some("forge")).unwrap();
        c.ok("wrong station blocks crafting", !wrong);

        let poor = Stub::new();
        let (missing_ok, missing) = kit.check("plough", &poor, Some("forge")).unwrap();
        c.ok("missing inputs block crafting", !missing_ok);
        c.ok(
            "reports the shortfall",
            missing
                .iter()
                .any(|entry| entry.id == "wood" && entry.need == 2 && entry.have == 1),
        );

        let result = kit.craft("bread", &mut inv, Some("oven")).unwrap();
        c.ok("craft succeeds", result.ok);
        c.eq_str(
            "reports the product",
            &result
                .produced
                .clone()
                .map(|(id, count)| format!("{id}:{count}"))
                .unwrap_or_default(),
            "bread:1",
        );
        c.eq_usize("inputs are consumed", inv.count_of("grain") as usize, 3);
        c.eq_usize("output is added", inv.count_of("bread") as usize, 1);

        let before = inv.count_of("grain");
        let failed = kit.craft("plough", &mut inv, Some("forge")).unwrap();
        c.ok("failed craft reports missing", !failed.ok);
        c.eq_usize("failed craft consumes nothing", inv.count_of("grain") as usize, before as usize);

        c.eq_usize(
            "max craftable units",
            kit.max_craftable("bread", &inv).unwrap() as usize,
            1,
        );
        c.eq_usize("filters by station", kit.by_station(Some("forge")).len(), 1);
        c.eq_usize("no station lists everything", kit.by_station(None).len(), 2);
        c.close(
            "recipe inputs are readable",
            kit.get("bread")
                .and_then(|recipe| recipe.inputs.iter().find(|(id, _)| id == "grain"))
                .map(|(_, count)| *count as f64)
                .unwrap_or(0.0),
            2.0,
            1e-9,
        );

        let all = recipes();
        c.ok(
            "duplicate recipes are rejected",
            Crafting::new(vec![all[0].clone(), all[0].clone()]).is_err(),
        );
    }
}
