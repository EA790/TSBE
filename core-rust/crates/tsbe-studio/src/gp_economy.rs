//! gp_economy — a per-item market with stock, demand and elasticity.
//!
//! The price of an item is `base * (demand / stock)^elasticity`, clamped to
//! between half and four times the base. Buying removes stock and adds demand,
//! which pushes the price up; selling does the reverse and pays the seller the
//! current price minus a fixed spread. Restocking adds stock without touching
//! demand, so it pulls the price back down toward the base. Demand starts equal
//! to stock, which makes the first price exactly the base price.
//!
//! Simplified: one market, no regional price differences, no haggling skill,
//! no faction taxes, and demand is a scalar rather than a schedule of buyer
//! preferences. The player's purse and holdings live in the market so the
//! two-argument `sell` has something to check against. Those are Designed rows.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

pub const MIN_MULTIPLIER: f64 = 0.5;
pub const MAX_MULTIPLIER: f64 = 4.0;
/// Fraction of the market price the seller receives.
pub const SELL_SPREAD: f64 = 0.8;

#[derive(Clone, Debug, PartialEq)]
pub struct ItemMarket {
    pub item: String,
    pub stock: u32,
    /// Reference price at parity between demand and stock.
    pub base: f64,
    /// Buyer pressure. Initialised to the opening stock.
    pub demand: f64,
    pub elasticity: f64,
}

impl ItemMarket {
    pub fn new(item: &str, stock: u32, base: f64, elasticity: f64) -> ItemMarket {
        ItemMarket {
            item: item.to_string(),
            stock,
            base,
            demand: stock as f64,
            elasticity,
        }
    }

    /// Current price with the clamp applied. A stock of zero is priced at the
    /// ceiling rather than dividing by zero.
    pub fn price(&self) -> f64 {
        let stock = self.stock.max(1) as f64;
        let demand = self.demand.max(0.25);
        let raw = self.base * (demand / stock).powf(self.elasticity);
        raw.clamp(self.base * MIN_MULTIPLIER, self.base * MAX_MULTIPLIER)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trend {
    Up,
    Down,
    Flat,
}

impl Trend {
    pub fn label(self) -> &'static str {
        match self {
            Trend::Up => "up",
            Trend::Down => "down",
            Trend::Flat => "flat",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TradeError {
    UnknownItem(String),
    OutOfStock(String),
    Unaffordable,
    NotEnoughOwned(String),
    InvalidQuantity,
}

impl std::fmt::Display for TradeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TradeError::UnknownItem(item) => write!(f, "no market for {item:?}"),
            TradeError::OutOfStock(item) => write!(f, "{item:?} is out of stock"),
            TradeError::Unaffordable => write!(f, "not enough gold"),
            TradeError::NotEnoughOwned(item) => write!(f, "not enough {item:?} to sell"),
            TradeError::InvalidQuantity => write!(f, "quantity must be positive"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub item: String,
    pub qty: u32,
    pub unit_price: f64,
    pub total: f64,
    pub gold_after: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Market {
    /// Sorted by item id.
    items: BTreeMap<String, ItemMarket>,
    /// What the player is carrying, for `sell` to check.
    holdings: BTreeMap<String, u32>,
    /// The player's purse, updated by both sides of a trade.
    gold: f64,
}

impl Market {
    pub fn new() -> Market {
        Market::default()
    }

    pub fn add(&mut self, item: ItemMarket) {
        self.holdings.entry(item.item.clone()).or_insert(0);
        self.items.insert(item.item.clone(), item);
    }

    pub fn gold(&self) -> f64 {
        self.gold
    }

    pub fn price(&self, item: &str) -> f64 {
        self.items.get(item).map(ItemMarket::price).unwrap_or(0.0)
    }

    pub fn stock(&self, item: &str) -> usize {
        self.items.get(item).map(|entry| entry.stock as usize).unwrap_or(0)
    }

    pub fn holdings(&self, item: &str) -> usize {
        self.holdings.get(item).map(|qty| *qty as usize).unwrap_or(0)
    }

    /// Buys `qty` at the current price. `gold` is the purse the caller is
    /// spending from; it is only committed when the trade succeeds.
    pub fn buy(&mut self, item: &str, qty: u32, gold: f64) -> Result<Transaction, TradeError> {
        if qty == 0 {
            return Err(TradeError::InvalidQuantity);
        }
        let entry = self
            .items
            .get_mut(item)
            .ok_or_else(|| TradeError::UnknownItem(item.to_string()))?;
        if entry.stock < qty {
            return Err(TradeError::OutOfStock(item.to_string()));
        }
        let unit_price = entry.price();
        let total = unit_price * f64::from(qty);
        if total > gold + 1e-9 {
            return Err(TradeError::Unaffordable);
        }
        entry.stock -= qty;
        entry.demand += f64::from(qty);
        *self.holdings.entry(item.to_string()).or_insert(0) += qty;
        self.gold = gold - total;
        Ok(Transaction {
            item: item.to_string(),
            qty,
            unit_price,
            total,
            gold_after: self.gold,
        })
    }

    /// Sells `qty` from the player's holdings at the market price minus the
    /// spread. The price is read before the sale moves stock.
    pub fn sell(&mut self, item: &str, qty: u32) -> Result<Transaction, TradeError> {
        if qty == 0 {
            return Err(TradeError::InvalidQuantity);
        }
        if !self.items.contains_key(item) {
            return Err(TradeError::UnknownItem(item.to_string()));
        }
        let owned = self.holdings.get(item).copied().unwrap_or(0);
        if owned < qty {
            return Err(TradeError::NotEnoughOwned(item.to_string()));
        }
        let entry = self.items.get_mut(item).expect("presence checked above");
        let unit_price = entry.price() * SELL_SPREAD;
        let total = unit_price * f64::from(qty);
        entry.stock += qty;
        entry.demand = (entry.demand - f64::from(qty)).max(0.25);
        *self.holdings.entry(item.to_string()).or_insert(0) -= qty;
        self.gold += total;
        Ok(Transaction {
            item: item.to_string(),
            qty,
            unit_price,
            total,
            gold_after: self.gold,
        })
    }

    /// Adds shop stock without adding demand, which moves the price back
    /// toward the base (and possibly to the floor).
    pub fn restock(&mut self, item: &str, qty: u32) -> Result<(), TradeError> {
        let entry = self
            .items
            .get_mut(item)
            .ok_or_else(|| TradeError::UnknownItem(item.to_string()))?;
        entry.stock = entry.stock.saturating_add(qty);
        Ok(())
    }

    /// Price movement relative to the base, used by the trade UI's arrow.
    pub fn trend(&self, item: &str) -> Trend {
        let entry = match self.items.get(item) {
            Some(entry) => entry,
            None => return Trend::Flat,
        };
        let price = entry.price();
        let epsilon = entry.base.abs().max(1.0) * 1e-9;
        if price > entry.base + epsilon {
            Trend::Up
        } else if price < entry.base - epsilon {
            Trend::Down
        } else {
            Trend::Flat
        }
    }
}

/// A two-item market for the feature run and the tests: ore is deep stock and
/// inelastic, herbs are shallow and elastic.
pub fn sample_market() -> Market {
    let mut market = Market::new();
    market.add(ItemMarket::new("ore", 20, 10.0, 1.5));
    market.add(ItemMarket::new("herb", 5, 4.0, 1.0));
    market
}

pub struct GpEconomyFeature;

impl Feature for GpEconomyFeature {
    fn key(&self) -> &'static str {
        "studio.p7.gp_economy"
    }
    fn name(&self) -> &'static str {
        "gp_economy"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Market::price",
            "Market::buy",
            "Market::sell",
            "Market::restock",
            "Market::trend",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut market = sample_market();
        c.close("price starts at the base", market.price("ore"), 10.0, 1e-9);
        c.eq_str("a fresh item trends flat", market.trend("ore").label(), "flat");
        c.eq_usize("stock opens at twenty", market.stock("ore"), 20);
        c.eq_usize("the player owns nothing", market.holdings("ore"), 0);

        // Buying charges, moves stock and pushes the price up.
        let bought = market.buy("ore", 5, 200.0).expect("five ore are affordable");
        c.close("the buy charges the unit price", bought.unit_price, 10.0, 1e-9);
        c.close("the buy total is qty times price", bought.total, 50.0, 1e-9);
        c.close("gold is deducted", bought.gold_after, 150.0, 1e-9);
        c.eq_usize("stock falls by the quantity", market.stock("ore"), 15);
        c.eq_usize("holdings rise by the quantity", market.holdings("ore"), 5);
        let raised = market.price("ore");
        c.ok("buying raises the price", raised > 10.0);
        c.eq_str("the price is now trending up", market.trend("ore").label(), "up");

        // Selling returns goods at the spread and lowers the price.
        let before_sale = market.price("ore");
        let sold = market.sell("ore", 5).expect("the player owns five ore");
        c.ok("selling lowers the price", market.price("ore") < before_sale);
        c.close(
            "the seller receives the spread",
            sold.total,
            before_sale * SELL_SPREAD * 5.0,
            1e-9,
        );
        c.close("gold is credited", sold.gold_after, 150.0 + sold.total, 1e-9);
        c.eq_usize("holdings return to zero", market.holdings("ore"), 0);

        // Refusals do not move stock or gold.
        let mut strict = sample_market();
        c.ok(
            "an unaffordable buy is refused",
            strict.buy("ore", 2, 1.0) == Err(TradeError::Unaffordable),
        );
        c.eq_usize("a refused buy keeps the stock", strict.stock("ore"), 20);
        c.close("a refused buy keeps the gold", strict.gold(), 0.0, 1e-9);
        c.ok(
            "buying beyond stock is refused",
            strict.buy("ore", 21, 10_000.0) == Err(TradeError::OutOfStock("ore".into())),
        );
        c.ok(
            "selling more than owned is refused",
            strict.sell("ore", 1) == Err(TradeError::NotEnoughOwned("ore".into())),
        );
        c.ok(
            "unknown items have no market",
            strict.price("nope") == 0.0
                && strict.buy("nope", 1, 10.0) == Err(TradeError::UnknownItem("nope".into())),
        );

        // The clamp holds at both ends of the demand curve.
        let mut clamped = sample_market();
        clamped.buy("herb", 4, 100.0).expect("four herbs fit the stock");
        c.eq_usize("the last herb leaves stock at one", clamped.stock("herb"), 1);
        c.close("the price clamps at four times base", clamped.price("herb"), 16.0, 1e-9);
        clamped.restock("herb", 1000).expect("the herb stall restocks");
        c.close("the price clamps at half of base", clamped.price("herb"), 2.0, 1e-9);

        // Restock moves a live price back toward the base.
        let mut restocked = sample_market();
        restocked.buy("ore", 10, 500.0).expect("ten ore are affordable");
        let squeezed = restocked.price("ore");
        restocked.restock("ore", 10).expect("ore restocks");
        c.ok(
            "restock lowers the price",
            restocked.price("ore") < squeezed,
        );
        c.eq_str("and the trend points up", restocked.trend("ore").label(), "up");

        // The buy/sell round trip restores stock and demand.
        c.eq_usize("a matched round trip restores stock", market.stock("ore"), 20);
        c.close("and returns the price to base", market.price("ore"), 10.0, 1e-9);
        c.eq_str("the trend settles flat", market.trend("ore").label(), "flat");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GpEconomyFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn price_formula_matches_the_definition() {
        let mut item = ItemMarket::new("ore", 10, 8.0, 2.0);
        assert!((item.price() - 8.0).abs() < 1e-9);
        item.stock = 5;
        item.demand = 20.0;
        // 8 * (20/5)^2 = 8 * 16 = 128 -> clamped to 32.
        assert!((item.price() - 32.0).abs() < 1e-9);
    }

    #[test]
    fn buy_then_sell_moves_price_in_both_directions() {
        let mut market = sample_market();
        let start = market.price("ore");
        market.buy("ore", 5, 100.0).unwrap();
        let high = market.price("ore");
        assert!(high > start);
        market.sell("ore", 5).unwrap();
        assert!(market.price("ore") < high);
        assert_eq!(market.stock("ore"), 20);
    }

    #[test]
    fn a_refused_trade_changes_nothing() {
        let mut market = sample_market();
        assert_eq!(market.buy("ore", 1, 0.0), Err(TradeError::Unaffordable));
        assert_eq!(market.stock("ore"), 20);
        assert_eq!(market.holdings("ore"), 0);
        assert_eq!(market.gold(), 0.0);
        assert_eq!(market.sell("ore", 1), Err(TradeError::NotEnoughOwned("ore".into())));
    }

    #[test]
    fn restock_pulls_the_price_down() {
        let mut market = sample_market();
        market.buy("herb", 1, 100.0).unwrap();
        let scarce = market.price("herb");
        market.restock("herb", 100).unwrap();
        assert!(market.price("herb") < scarce);
        assert_eq!(market.trend("herb"), Trend::Down);
    }
}
