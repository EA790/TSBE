//! gp_crafting — recipes, stations, deterministic success rolls and byproducts.
//!
//! A recipe lists typed ingredients (item id plus quantity), the minimum
//! station tier, one output stack and an optional byproduct. Ingredients are
//! consumed exactly once and only after every check passes; a failed roll still
//! consumes them, because the attempt is the cost. The success roll comes from
//! a seeded xorshift64 generator owned by the caller, so a replay with the same
//! seed produces the same sequence of outcomes.
//!
//! Simplified: recipes have no time cost, tool wear or quality bands, and a
//! failure yields nothing rather than a damaged output. Discovery is a set of
//! ids, not a research tree. Those are Designed rows.

use std::collections::{BTreeMap, BTreeSet};

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingredient {
    pub item: String,
    pub qty: u32,
}

impl Ingredient {
    pub fn new(item: &str, qty: u32) -> Ingredient {
        Ingredient { item: item.to_string(), qty }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: String,
    pub ingredients: Vec<Ingredient>,
    pub station_tier: u32,
    pub output: Ingredient,
    pub byproduct: Option<Ingredient>,
    /// Rolled in `[0, 1)`; a roll strictly below this succeeds.
    pub success_chance: f64,
}

impl Recipe {
    pub fn new(id: &str, ingredients: Vec<Ingredient>, station_tier: u32, output: Ingredient) -> Recipe {
        Recipe {
            id: id.to_string(),
            ingredients,
            station_tier,
            output,
            byproduct: None,
            success_chance: 1.0,
        }
    }

    pub fn with_byproduct(mut self, byproduct: Ingredient) -> Recipe {
        self.byproduct = Some(byproduct);
        self
    }

    pub fn with_chance(mut self, chance: f64) -> Recipe {
        self.success_chance = chance.clamp(0.0, 1.0);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// Xorshift64 cannot leave zero, so a zero seed is replaced with the
    /// golden-ratio constant rather than silently producing a constant stream.
    pub fn new(seed: u64) -> Rng {
        Rng { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Uniform in `[0, 1)` using the top 53 bits.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    pub fn roll(&mut self, chance: f64) -> bool {
        self.next_f64() < chance.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CraftError {
    UnknownRecipe(String),
    /// `(item, needed, have)`.
    MissingIngredient(String, u32, u32),
    /// `(required, have)`.
    StationTooLow(u32, u32),
    NotDiscovered(String),
}

impl std::fmt::Display for CraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CraftError::UnknownRecipe(id) => write!(f, "no recipe {id:?}"),
            CraftError::MissingIngredient(item, needed, have) => {
                write!(f, "need {needed} {item:?}, have {have}")
            }
            CraftError::StationTooLow(required, have) => {
                write!(f, "station tier {required} required, have {have}")
            }
            CraftError::NotDiscovered(id) => write!(f, "recipe {id:?} is not discovered"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftOutcome {
    pub recipe: String,
    pub success: bool,
    pub consumed: Vec<Ingredient>,
    /// Empty on failure.
    pub produced: Vec<Ingredient>,
    pub byproduct: Option<Ingredient>,
}

#[derive(Clone, Debug, Default)]
pub struct Crafting {
    /// Sorted by recipe id.
    recipes: BTreeMap<String, Recipe>,
    known: BTreeSet<String>,
}

impl Crafting {
    pub fn new() -> Crafting {
        Crafting::default()
    }

    /// Adds a recipe without discovering it. Discovery is a separate step so a
    /// save can register content but keep progression locked.
    pub fn register(&mut self, recipe: Recipe) {
        self.recipes.insert(recipe.id.clone(), recipe);
    }

    pub fn discover(&mut self, recipe: &str) -> Result<(), CraftError> {
        if !self.recipes.contains_key(recipe) {
            return Err(CraftError::UnknownRecipe(recipe.to_string()));
        }
        self.known.insert(recipe.to_string());
        Ok(())
    }

    pub fn is_known(&self, recipe: &str) -> bool {
        self.known.contains(recipe)
    }

    /// Recipes in id order; deterministic for the UI and for tests.
    pub fn known_recipes(&self) -> Vec<&Recipe> {
        self.known.iter().filter_map(|id| self.recipes.get(id)).collect()
    }

    pub fn recipe(&self, recipe: &str) -> Option<&Recipe> {
        self.recipes.get(recipe)
    }

    /// Checks recipe existence, discovery, station tier and every ingredient,
    /// in that order. Never mutates.
    pub fn can_craft(&self, recipe: &str, inventory: &BTreeMap<String, u32>, station_tier: u32) -> Result<(), CraftError> {
        let entry = self
            .recipes
            .get(recipe)
            .ok_or_else(|| CraftError::UnknownRecipe(recipe.to_string()))?;
        if !self.known.contains(recipe) {
            return Err(CraftError::NotDiscovered(recipe.to_string()));
        }
        if station_tier < entry.station_tier {
            return Err(CraftError::StationTooLow(entry.station_tier, station_tier));
        }
        for ingredient in &entry.ingredients {
            let have = inventory.get(&ingredient.item).copied().unwrap_or(0);
            if have < ingredient.qty {
                return Err(CraftError::MissingIngredient(
                    ingredient.item.clone(),
                    ingredient.qty,
                    have,
                ));
            }
        }
        Ok(())
    }

    /// Runs the recipe. All checks happen before any mutation, so a rejected
    /// attempt leaves the inventory untouched. A failed roll consumes the
    /// ingredients and produces nothing.
    pub fn craft(&mut self, recipe: &str, inventory: &mut BTreeMap<String, u32>, station_tier: u32, rng: &mut Rng) -> Result<CraftOutcome, CraftError> {
        self.can_craft(recipe, inventory, station_tier)?;
        let entry = self
            .recipes
            .get(recipe)
            .cloned()
            .ok_or_else(|| CraftError::UnknownRecipe(recipe.to_string()))?;

        for ingredient in &entry.ingredients {
            let slot = inventory.entry(ingredient.item.clone()).or_insert(0);
            *slot = slot.saturating_sub(ingredient.qty);
        }

        let success = rng.roll(entry.success_chance);
        let mut produced = Vec::new();
        let mut byproduct = None;
        if success {
            *inventory.entry(entry.output.item.clone()).or_insert(0) += entry.output.qty;
            produced.push(entry.output.clone());
            if let Some(extra) = &entry.byproduct {
                *inventory.entry(extra.item.clone()).or_insert(0) += extra.qty;
                byproduct = Some(extra.clone());
            }
        }

        Ok(CraftOutcome {
            recipe: entry.id,
            success,
            consumed: entry.ingredients,
            produced,
            byproduct,
        })
    }
}

fn inventory(pairs: &[(&str, u32)]) -> BTreeMap<String, u32> {
    pairs.iter().map(|(item, qty)| ((*item).to_string(), *qty)).collect()
}

fn count(inventory: &BTreeMap<String, u32>, item: &str) -> usize {
    inventory.get(item).copied().unwrap_or(0) as usize
}

/// The recipe book shared by the feature run and the tests. Only smelting is
/// discovered at the start.
pub fn sample_crafting() -> Crafting {
    let mut crafting = Crafting::new();
    let smelt = Recipe::new("smelt_iron", vec![Ingredient::new("ore", 2), Ingredient::new("coal", 1)], 1, Ingredient::new("ingot", 1))
        .with_byproduct(Ingredient::new("slag", 1));
    crafting.register(smelt);
    crafting.register(
        Recipe::new("forge_blade", vec![Ingredient::new("ingot", 2)], 2, Ingredient::new("blade", 1)).with_chance(0.75),
    );
    let unstable = Recipe::new("unstable", vec![Ingredient::new("ore", 1)], 1, Ingredient::new("spark", 1))
        .with_byproduct(Ingredient::new("ash", 1))
        .with_chance(0.0);
    crafting.register(unstable);
    crafting.discover("smelt_iron").expect("smelting is registered");
    crafting
}

pub struct GpCraftingFeature;

impl Feature for GpCraftingFeature {
    fn key(&self) -> &'static str { "studio.p7.gp_crafting" }
    fn name(&self) -> &'static str { "gp_crafting" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Crafting::can_craft", "Crafting::craft", "Crafting::discover", "Crafting::known_recipes"]
    }
    fn run(&self, c: &mut Checks) {
        let mut crafting = sample_crafting();
        c.eq_usize("one recipe is known at the start", crafting.known_recipes().len(), 1);

        let stocked = inventory(&[("ore", 4), ("coal", 2)]);
        c.ok("a stocked, known recipe passes", crafting.can_craft("smelt_iron", &stocked, 1).is_ok());
        c.ok("an unknown recipe is refused", crafting.can_craft("nope", &stocked, 1) == Err(CraftError::UnknownRecipe("nope".into())));
        c.ok("an undiscovered recipe is refused", crafting.can_craft("forge_blade", &stocked, 2) == Err(CraftError::NotDiscovered("forge_blade".into())));
        c.ok("a low station is refused", crafting.can_craft("smelt_iron", &stocked, 0) == Err(CraftError::StationTooLow(1, 0)));
        let short = inventory(&[("ore", 2)]);
        c.ok("a missing ingredient names all three numbers", crafting.can_craft("smelt_iron", &short, 1) == Err(CraftError::MissingIngredient("coal".into(), 1, 0)));
        c.eq_usize("checking does not consume", count(&short, "ore"), 2);

        // A guaranteed recipe consumes exactly and yields output plus byproduct.
        let mut stock = inventory(&[("ore", 4), ("coal", 2)]);
        let mut rng = Rng::new(7);
        let outcome = crafting
            .craft("smelt_iron", &mut stock, 1, &mut rng)
            .expect("smelting is available");
        c.ok("the guaranteed recipe succeeds", outcome.success);
        c.eq_usize("ore is consumed exactly", count(&stock, "ore"), 2);
        c.eq_usize("coal is consumed exactly", count(&stock, "coal"), 1);
        c.eq_usize("the output is added", count(&stock, "ingot"), 1);
        c.eq_usize("the consumed list is complete", outcome.consumed.len(), 2);
        c.ok("the byproduct appears on success", outcome.byproduct.as_ref().map(|i| i.item.as_str()) == Some("slag"));
        c.eq_usize("the byproduct is added", count(&stock, "slag"), 1);

        // Rejected attempts leave the inventory untouched.
        let mut poor = inventory(&[("ore", 2)]);
        let before = poor.clone();
        c.ok(
            "crafting without coal is refused",
            crafting.craft("smelt_iron", &mut poor, 1, &mut rng)
                == Err(CraftError::MissingIngredient("coal".into(), 1, 0)),
        );
        c.ok("the refused inventory is unchanged", poor == before);
        let mut cold = inventory(&[("ore", 4), ("coal", 2)]);
        let before_cold = cold.clone();
        c.ok(
            "a cold station refuses the craft",
            crafting.craft("smelt_iron", &mut cold, 0, &mut rng)
                == Err(CraftError::StationTooLow(1, 0)),
        );
        c.ok("the cold inventory is unchanged", cold == before_cold);

        // Discovery unlocks a recipe; unknown discovery ids are errors.
        crafting.discover("forge_blade").expect("blade recipe exists");
        c.eq_usize("discovery grows the known list", crafting.known_recipes().len(), 2);
        c.ok(
            "the discovered recipe now passes",
            crafting.can_craft("forge_blade", &inventory(&[("ingot", 2)]), 2).is_ok(),
        );
        c.ok(
            "discovering an unknown id is an error",
            crafting.discover("nope") == Err(CraftError::UnknownRecipe("nope".into())),
        );

        // A failed roll still consumes, but yields no output or byproduct.
        crafting.discover("unstable").expect("unstable recipe exists");
        let mut volatile = inventory(&[("ore", 1)]);
        let outcome = crafting
            .craft("unstable", &mut volatile, 1, &mut rng)
            .expect("the unstable recipe was just discovered");
        c.ok("the zero-chance recipe fails", !outcome.success);
        c.eq_usize("failure consumes the ingredient", count(&volatile, "ore"), 0);
        c.eq_usize("failure produces no output", count(&volatile, "spark"), 0);
        c.ok("failure has no byproduct", outcome.byproduct.is_none());
        c.eq_usize("the failed attempt still reports its input", outcome.consumed.len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GpCraftingFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn xorshift_is_reproducible_and_never_zero() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..8 { assert_eq!(a.next_u64(), b.next_u64()); }
        let mut zero = Rng::new(0);
        for _ in 0..4 { assert_ne!(zero.next_u64(), 0); }
        let mut rng = Rng::new(1);
        for _ in 0..1000 {
            let value = rng.next_f64();
            assert!((0.0..1.0).contains(&value));
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_outcome_sequence() {
        let run = |seed: u64| {
            let mut crafting = sample_crafting();
            crafting.discover("forge_blade").unwrap();
            let mut inventory = inventory(&[("ingot", 16)]);
            let mut rng = Rng::new(seed);
            let mut outcomes = Vec::new();
            for _ in 0..8 {
                outcomes.push(crafting.craft("forge_blade", &mut inventory, 2, &mut rng).unwrap().success);
            }
            outcomes
        };
        assert_eq!(run(2026), run(2026));
        assert_ne!(run(1), run(2));
    }

    #[test]
    fn a_failed_roll_consumes_but_produces_nothing() {
        let mut crafting = sample_crafting();
        crafting.discover("unstable").unwrap();
        let mut inventory = inventory(&[("ore", 2)]);
        let mut rng = Rng::new(5);
        let outcome = crafting.craft("unstable", &mut inventory, 1, &mut rng).unwrap();
        assert!(!outcome.success);
        assert!(outcome.produced.is_empty());
        assert!(outcome.byproduct.is_none());
        assert_eq!(count(&inventory, "ore"), 1);
    }

    #[test]
    fn byproduct_only_arrives_on_success() {
        let mut crafting = Crafting::new();
        let recipe = Recipe::new("test", vec![Ingredient::new("a", 1)], 0, Ingredient::new("b", 1))
            .with_byproduct(Ingredient::new("c", 2))
            .with_chance(1.0);
        crafting.register(recipe);
        crafting.discover("test").unwrap();
        let mut inventory = inventory(&[("a", 2)]);
        let mut rng = Rng::new(9);
        let good = crafting.craft("test", &mut inventory, 0, &mut rng).unwrap();
        assert!(good.success);
        assert_eq!(count(&inventory, "c"), 2);
    }

    #[test]
    fn discovery_gates_the_recipe() {
        let mut crafting = sample_crafting();
        let inventory = inventory(&[("ingot", 2)]);
        assert_eq!(crafting.can_craft("forge_blade", &inventory, 2), Err(CraftError::NotDiscovered("forge_blade".into())));
        crafting.discover("forge_blade").unwrap();
        assert!(crafting.can_craft("forge_blade", &inventory, 2).is_ok());
        assert_eq!(crafting.known_recipes().len(), 2);
    }
}
