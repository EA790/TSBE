//! Inventory, ported from `games/ui/inventory.ts`.
//!
//! Stack-based with a weight cap and a slot cap. `add` returns how many were
//! accepted, so a pickup never silently vanishes; `remove` reports what it took.
//! Transferring between containers is just remove + add, with the leftover
//! returned to the source.

use tsbe_core::feature::{Checks, Feature};

/// Minimal stock interface, so crafting can run against an inventory or a stub.
pub trait Stock {
    fn count_of(&self, id: &str) -> i32;
    fn remove(&mut self, id: &str, count: i32) -> i32;
    fn add(&mut self, id: &str, count: i32) -> i32;
}

#[derive(Clone, Debug)]
pub struct ItemDef {
    pub id: String,
    pub weight: f64,
    pub max_stack: i32,
}

impl ItemDef {
    pub fn new(id: &str, weight: f64, max_stack: i32) -> Self {
        ItemDef {
            id: id.to_string(),
            weight,
            max_stack,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub count: i32,
}

pub struct Inventory {
    pub slots: Vec<Slot>,
    catalog: Vec<ItemDef>,
    pub max_weight: f64,
    pub slot_limit: usize,
}

impl Inventory {
    pub fn new(catalog: Vec<ItemDef>, max_weight: f64, slot_limit: usize) -> Self {
        Inventory {
            slots: Vec::new(),
            catalog,
            max_weight,
            slot_limit,
        }
    }

    fn def(&self, id: &str) -> Result<&ItemDef, String> {
        self.catalog
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| format!("unknown item {id}"))
    }

    pub fn count_of(&self, id: &str) -> i32 {
        self.slots
            .iter()
            .filter(|slot| slot.id == id)
            .map(|slot| slot.count)
            .sum()
    }

    pub fn total_weight(&self) -> f64 {
        let mut weight = 0.0;
        for slot in &self.slots {
            if let Some(def) = self.catalog.iter().find(|item| item.id == slot.id) {
                weight += def.weight * slot.count as f64;
            }
        }
        (weight * 1000.0).round() / 1000.0
    }

    pub fn free_slots(&self) -> usize {
        self.slot_limit.saturating_sub(self.slots.len())
    }

    /// Adds up to `count`; returns how many were accepted.
    pub fn add(&mut self, id: &str, count: i32) -> Result<i32, String> {
        if count <= 0 {
            return Ok(0);
        }
        let def = self.def(id)?.clone();
        let mut left = count;
        let room = ((self.max_weight - self.total_weight()) / def.weight.max(1e-9)).floor();
        left = left.min(room.max(0.0) as i32);
        // What the weight cap allows, before stack and slot limits.
        let accepted_limit = left;

        for slot in self.slots.iter_mut() {
            if left <= 0 {
                break;
            }
            if slot.id != id || slot.count >= def.max_stack {
                continue;
            }
            let take = (def.max_stack - slot.count).min(left);
            slot.count += take;
            left -= take;
        }
        while left > 0 {
            if self.slots.len() >= self.slot_limit {
                break;
            }
            let take = def.max_stack.min(left);
            self.slots.push(Slot {
                id: id.to_string(),
                count: take,
            });
            left -= take;
        }
        Ok(accepted_limit - left)
    }

    /// Removes up to `count`; returns how many were removed.
    pub fn remove(&mut self, id: &str, count: i32) -> i32 {
        if count <= 0 {
            return 0;
        }
        let mut left = count;
        let mut index = self.slots.len();
        while index > 0 && left > 0 {
            index -= 1;
            let slot = &mut self.slots[index];
            if slot.id != id {
                continue;
            }
            let take = slot.count.min(left);
            slot.count -= take;
            left -= take;
            if slot.count == 0 {
                self.slots.remove(index);
            }
        }
        count - left
    }

    pub fn has(&self, id: &str, count: i32) -> bool {
        self.count_of(id) >= count
    }

    /// Moves items to another container; returns the amount actually moved.
    pub fn transfer_to(&mut self, other: &mut Inventory, id: &str, count: i32) -> i32 {
        let removed = self.remove(id, count);
        let accepted = other.add(id, removed).unwrap_or(0);
        if accepted < removed {
            let _ = self.add(id, removed - accepted);
        }
        accepted
    }

    /// Merges partial stacks; useful after loading a save.
    pub fn compact(&mut self) -> Result<(), String> {
        let mut totals: Vec<(String, i32)> = Vec::new();
        for slot in &self.slots {
            if let Some(entry) = totals.iter_mut().find(|(id, _)| id == &slot.id) {
                entry.1 += slot.count;
            } else {
                totals.push((slot.id.clone(), slot.count));
            }
        }
        self.slots.clear();
        for (id, count) in totals {
            let def = self.def(&id)?.clone();
            let mut left = count;
            while left > 0 {
                let take = def.max_stack.min(left);
                self.slots.push(Slot {
                    id: id.clone(),
                    count: take,
                });
                left -= take;
            }
        }
        Ok(())
    }

    pub fn is_full(&self) -> bool {
        self.slots.len() >= self.slot_limit
            && self.slots.iter().all(|slot| {
                self.catalog
                    .iter()
                    .find(|item| item.id == slot.id)
                    .map(|def| slot.count >= def.max_stack)
                    .unwrap_or(true)
            })
    }
}

impl Stock for Inventory {
    fn count_of(&self, id: &str) -> i32 {
        self.count_of(id)
    }

    fn remove(&mut self, id: &str, count: i32) -> i32 {
        Inventory::remove(self, id, count)
    }

    fn add(&mut self, id: &str, count: i32) -> i32 {
        Inventory::add(self, id, count).unwrap_or(0)
    }
}

fn catalog() -> Vec<ItemDef> {
    vec![
        ItemDef::new("grain", 0.2, 10),
        ItemDef::new("sword", 2.0, 1),
        ItemDef::new("stone", 1.5, 5),
    ]
}

pub struct InventoryFeature;

impl Feature for InventoryFeature {
    fn key(&self) -> &'static str {
        "inventory"
    }

    fn name(&self) -> &'static str {
        "Inventory system"
    }

    fn id(&self) -> u32 {
        32
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Inventory.add", "remove", "transferTo", "countOf", "totalWeight", "compact"]
    }

    fn run(&self, c: &mut Checks) {
        let mut bag = Inventory::new(catalog(), 100.0, 4);
        c.eq_usize("adds an item", bag.add("grain", 7).unwrap() as usize, 7);
        c.eq_usize("counts the item", bag.count_of("grain") as usize, 7);
        c.close("weight is tracked", bag.total_weight(), 1.4, 1e-9);

        c.eq_usize("adds into free stacks", bag.add("grain", 5).unwrap() as usize, 5);
        c.eq_usize("stack splits at maxStack", bag.slots.len(), 2);
        c.eq_usize("total across stacks", bag.count_of("grain") as usize, 12);

        // Weight cap rejects the excess rather than dropping it.
        let mut heavy = Inventory::new(catalog(), 5.0, 4);
        c.eq_usize("weight cap limits the add", heavy.add("stone", 10).unwrap() as usize, 3);
        c.close("weight stays under the cap", heavy.total_weight(), 4.5, 1e-9);
        c.eq_usize("cannot exceed the cap", heavy.add("stone", 1).unwrap() as usize, 0);

        // Slot cap.
        let mut tiny = Inventory::new(catalog(), 100.0, 1);
        c.eq_usize("slot cap limits unique stacks", tiny.add("sword", 2).unwrap() as usize, 1);

        c.eq_usize("removes from stacks", bag.remove("grain", 4) as usize, 4);
        c.eq_usize("count drops", bag.count_of("grain") as usize, 8);
        c.eq_usize("remove is bounded by stock", bag.remove("grain", 999) as usize, 8);
        c.eq_usize("empty item is gone", bag.count_of("grain") as usize, 0);
        c.ok("has reflects removal", !bag.has("grain", 1));

        let mut chest = Inventory::new(catalog(), 100.0, 10);
        bag.add("grain", 5).unwrap();
        c.eq_usize(
            "transfer moves items",
            bag.transfer_to(&mut chest, "grain", 3) as usize,
            3,
        );
        c.eq_usize("source loses the items", bag.count_of("grain") as usize, 2);
        c.eq_usize("destination gains the items", chest.count_of("grain") as usize, 3);
        let mut full = Inventory::new(catalog(), 0.0, 10);
        c.eq_usize(
            "a full destination returns nothing",
            bag.transfer_to(&mut full, "grain", 2) as usize,
            0,
        );
        c.eq_usize("failed transfer refunds the source", bag.count_of("grain") as usize, 2);

        let mut fragmented = Inventory::new(catalog(), 100.0, 10);
        fragmented.add("grain", 6).unwrap();
        fragmented.slots.push(Slot {
            id: "grain".to_string(),
            count: 3,
        });
        fragmented.compact().unwrap();
        c.eq_usize(
            "compact preserves totals",
            fragmented.count_of("grain") as usize,
            9,
        );
        c.ok("compact merges stacks", fragmented.slots.len() < 3);
        c.ok("unknown items are rejected", bag.add("ghost", 1).is_err());
    }
}
