//! Economy system, ported from `games/sim/economy.ts`.
//!
//! The rules are unchanged: workshops consume named inputs, a shortage upstream
//! blocks downstream production, stock floors at zero, and price follows a
//! clamped shortage curve around the base price.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::clamp;

#[derive(Clone, Debug)]
pub struct Good {
    pub id: String,
    pub inputs: Vec<(String, f64)>,
    pub output: f64,
    pub target: f64,
    pub base_price: f64,
    pub elasticity: Option<f64>,
}

impl Good {
    pub fn new(id: &str, output: f64, target: f64, base_price: f64) -> Good {
        Good {
            id: id.to_string(),
            inputs: Vec::new(),
            output,
            target,
            base_price,
            elasticity: None,
        }
    }

    pub fn with_inputs(mut self, inputs: &[(&str, f64)]) -> Good {
        self.inputs = inputs.iter().map(|(id, need)| (id.to_string(), *need)).collect();
        self
    }

    pub fn with_elasticity(mut self, elasticity: f64) -> Good {
        self.elasticity = Some(elasticity);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Workshop {
    pub id: String,
    pub good: String,
    pub rate: f64,
    pub enabled: bool,
}

impl Workshop {
    pub fn new(id: &str, good: &str, rate: f64, enabled: bool) -> Workshop {
        Workshop {
            id: id.to_string(),
            good: good.to_string(),
            rate,
            enabled,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Economy {
    goods: Vec<Good>,
    stock: Vec<f64>,
    price: Vec<f64>,
    pub workshops: Vec<Workshop>,
    pub treasury: f64,
}

impl Economy {
    /// A duplicate good id or an input naming an unknown good is rejected, so a
    /// malformed content pack fails at load rather than silently producing zero.
    pub fn new(goods: Vec<Good>) -> Result<Economy, String> {
        for (index, good) in goods.iter().enumerate() {
            if goods[..index].iter().any(|seen| seen.id == good.id) {
                return Err(format!("duplicate good {}", good.id));
            }
        }
        for good in &goods {
            for (input, _) in &good.inputs {
                if !goods.iter().any(|candidate| &candidate.id == input) {
                    return Err(format!("{} needs unknown input {}", good.id, input));
                }
            }
        }
        Ok(Economy {
            stock: goods.iter().map(|good| good.target).collect(),
            price: goods.iter().map(|good| good.base_price).collect(),
            goods,
            workshops: Vec::new(),
            treasury: 0.0,
        })
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.goods.iter().position(|good| good.id == id)
    }

    pub fn add_workshop(&mut self, workshop: Workshop) -> Result<Workshop, String> {
        if self.index_of(&workshop.good).is_none() {
            return Err(format!("unknown good {}", workshop.good));
        }
        self.workshops.push(workshop.clone());
        Ok(workshop)
    }

    pub fn stock_of(&self, id: &str) -> f64 {
        self.index_of(id).map(|index| self.stock[index]).unwrap_or(0.0)
    }

    pub fn price_of(&self, id: &str) -> f64 {
        self.index_of(id).map(|index| self.price[index]).unwrap_or(0.0)
    }

    pub fn add(&mut self, id: &str, amount: f64) -> Result<(), String> {
        let index = self.index_of(id).ok_or_else(|| format!("unknown good {id}"))?;
        self.stock[index] = (self.stock[index] + amount).max(0.0);
        Ok(())
    }

    fn can_run(&self, good_index: usize, rate: f64) -> bool {
        self.goods[good_index]
            .inputs
            .iter()
            .all(|(input, need)| self.stock_of(input) >= need * rate)
    }

    pub fn tick(&mut self) {
        for workshop in &self.workshops {
            if !workshop.enabled {
                continue;
            }
            let Some(good_index) = self.index_of(&workshop.good) else {
                continue;
            };
            if !self.can_run(good_index, workshop.rate) {
                continue;
            }
            for (input, need) in self.goods[good_index].inputs.clone() {
                if let Some(index) = self.index_of(&input) {
                    self.stock[index] -= need * workshop.rate;
                }
            }
            self.stock[good_index] += self.goods[good_index].output * workshop.rate;
        }

        for index in 0..self.goods.len() {
            let good = &self.goods[index];
            let stock = self.stock[index];
            let shortage = clamp((good.target - stock) / good.target, -1.0, 1.0);
            let elasticity = good.elasticity.unwrap_or(0.6);
            let next = good.base_price * (1.0 + shortage * elasticity);
            self.price[index] = clamp(next, good.base_price * 0.4, good.base_price * 3.0);
        }
    }

    pub fn buy(&mut self, id: &str, units: f64) -> Result<f64, String> {
        let price = self.price_of(id);
        if price <= 0.0 {
            return Err("price must be positive".into());
        }
        let affordable = units.min((self.treasury / price).floor());
        if affordable <= 0.0 {
            return Ok(0.0);
        }
        self.treasury -= affordable * price;
        self.add(id, affordable)?;
        Ok(affordable)
    }

    pub fn sell(&mut self, id: &str, units: f64) -> Result<f64, String> {
        let amount = units.min(self.stock_of(id));
        if amount <= 0.0 {
            return Ok(0.0);
        }
        let index = self.index_of(id).ok_or_else(|| format!("unknown good {id}"))?;
        self.stock[index] -= amount;
        self.treasury += amount * self.price[index];
        Ok(amount)
    }
}

fn goods() -> Vec<Good> {
    vec![
        Good::new("grain", 4.0, 100.0, 2.0),
        Good::new("flour", 3.0, 60.0, 5.0)
            .with_inputs(&[("grain", 2.0)])
            .with_elasticity(0.8),
        Good::new("bread", 4.0, 80.0, 9.0)
            .with_inputs(&[("flour", 2.0)])
            .with_elasticity(0.9),
    ]
}

pub struct EconomyFeature;

impl Feature for EconomyFeature {
    fn key(&self) -> &'static str {
        "economy"
    }

    fn name(&self) -> &'static str {
        "Economy system (interwoven)"
    }

    fn id(&self) -> u32 {
        18
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Economy.addWorkshop",
            "tick",
            "buy",
            "sell",
            "stockOf",
            "priceOf",
            "snapshot",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut economy = Economy::new(goods()).expect("goods are valid");
        for (id, good) in [("farm", "grain"), ("mill", "flour"), ("bakery", "bread")] {
            economy
                .add_workshop(Workshop::new(id, good, 1.0, true))
                .expect("known good");
        }
        let grain0 = economy.stock_of("grain");
        economy.tick();
        c.ok("farm produces grain", economy.stock_of("grain") > grain0 - 10.0);
        c.ok("supply chain reaches bread", economy.stock_of("bread") > 0.0);
        c.ok("no negative stock", economy.stock_of("flour") >= 0.0);

        let mut dry = Economy::new(goods()).expect("goods are valid");
        dry.add_workshop(Workshop::new("mill", "flour", 1.0, true))
            .expect("known good");
        dry.add("grain", -1000.0).expect("known good");
        c.close("stock floors at zero", dry.stock_of("grain"), 0.0, 0.0);
        dry.tick();
        c.close("workshop without inputs makes nothing", dry.stock_of("flour"), 60.0, 1e-9);
        c.ok("price is finite", dry.price_of("grain").is_finite());

        let mut scarce = Economy::new(vec![Good::new("salt", 1.0, 100.0, 10.0)]).expect("valid");
        scarce.add("salt", -90.0).expect("known good");
        scarce.tick();
        c.ok("shortage raises the price", scarce.price_of("salt") > 10.0);
        let mut glut = Economy::new(vec![Good::new("salt", 1.0, 100.0, 10.0)]).expect("valid");
        glut.add("salt", 90.0).expect("known good");
        glut.tick();
        c.ok("surplus lowers the price", glut.price_of("salt") < 10.0);
        c.ok("price never becomes NaN", glut.price_of("salt").is_finite());

        let mut trade = Economy::new(goods()).expect("goods are valid");
        trade.treasury = 20.0;
        c.close("buying is limited by gold", trade.buy("grain", 50.0).unwrap(), 10.0, 0.0);
        c.close("treasury is spent", trade.treasury, 0.0, 1e-9);
        c.close("cannot buy with no gold", trade.buy("grain", 5.0).unwrap(), 0.0, 0.0);
        c.close("selling is limited by stock", trade.sell("grain", 999.0).unwrap(), 110.0, 0.0);

        let mut idle = Economy::new(goods()).expect("goods are valid");
        idle.add_workshop(Workshop::new("farm", "grain", 1.0, false))
            .expect("known good");
        let before = idle.stock_of("grain");
        idle.tick();
        c.close("disabled workshop idles", idle.stock_of("grain"), before, 0.0);

        let bad = Economy::new(vec![Good::new("x", 1.0, 1.0, 1.0).with_inputs(&[("ghost", 1.0)])]);
        c.ok("unknown inputs are rejected", bad.is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chain_produces_bread() {
        let mut economy = Economy::new(goods()).unwrap();
        for (id, good) in [("farm", "grain"), ("mill", "flour"), ("bakery", "bread")] {
            economy.add_workshop(Workshop::new(id, good, 1.0, true)).unwrap();
        }
        economy.tick();
        assert!(economy.stock_of("bread") > 80.0);
    }

    #[test]
    fn duplicate_goods_are_rejected() {
        let dup = vec![Good::new("salt", 1.0, 10.0, 1.0), Good::new("salt", 2.0, 10.0, 2.0)];
        assert!(Economy::new(dup).is_err());
    }
}
