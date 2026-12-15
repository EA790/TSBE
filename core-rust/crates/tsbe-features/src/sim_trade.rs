//! Trade routes, ported from `games/sim/trade.ts`.
//!
//! City order is insertion order, not sorted: `bestOpportunity` breaks ties by
//! the first city and first good it saw, and the TS map does the same.

use std::collections::{BTreeMap, VecDeque};

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

use crate::rng::Rng;

#[derive(Clone, Debug)]
pub struct TradeCity {
    pub id: String,
    pub prices: Vec<(String, f64)>,
}

impl TradeCity {
    pub fn new(id: &str, prices: &[(&str, f64)]) -> TradeCity {
        TradeCity {
            id: id.to_string(),
            prices: prices.iter().map(|(good, price)| (good.to_string(), *price)).collect(),
        }
    }

    pub fn price(&self, good: &str) -> f64 {
        self.prices
            .iter()
            .find(|(id, _)| id == good)
            .map(|(_, price)| *price)
            .unwrap_or(0.0)
    }
}

#[derive(Clone, Debug)]
pub struct Route {
    pub id: String,
    pub from: String,
    pub to: String,
    pub good: String,
    pub capacity: f64,
    pub risk: f64,
    pub blockaded: bool,
    pub active: bool,
    pub last_profit: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Opportunity {
    pub good: String,
    pub from: String,
    pub to: String,
    pub gap: f64,
}

#[derive(Default)]
pub struct TradeNetwork {
    cities: Vec<TradeCity>,
    edges: BTreeMap<String, Vec<String>>,
    routes: Vec<Route>,
    next: u32,
}

impl TradeNetwork {
    pub fn new() -> TradeNetwork {
        TradeNetwork {
            next: 1,
            ..TradeNetwork::default()
        }
    }

    fn city(&self, id: &str) -> Option<&TradeCity> {
        self.cities.iter().find(|city| city.id == id)
    }

    pub fn add_city(&mut self, city: TradeCity) -> Result<TradeCity, String> {
        if self.city(&city.id).is_some() {
            return Err(format!("duplicate city {}", city.id));
        }
        self.cities.push(city.clone());
        Ok(city)
    }

    pub fn connect(&mut self, a: &str, b: &str) -> Result<(), String> {
        if self.city(a).is_none() || self.city(b).is_none() {
            return Err("connect needs two known cities".into());
        }
        self.edges.entry(a.to_string()).or_default().push(b.to_string());
        self.edges.entry(b.to_string()).or_default().push(a.to_string());
        Ok(())
    }

    /// Breadth-first, so the route returned is the shortest in edges.
    pub fn path(&self, a: &str, b: &str) -> Option<Vec<String>> {
        if a == b {
            return Some(vec![a.to_string()]);
        }
        let mut queue = VecDeque::from([a.to_string()]);
        let mut came_from: BTreeMap<String, String> = BTreeMap::new();
        let mut seen = vec![a.to_string()];
        while let Some(current) = queue.pop_front() {
            for next in self.edges.get(&current).cloned().unwrap_or_default() {
                if seen.contains(&next) {
                    continue;
                }
                seen.push(next.clone());
                came_from.insert(next.clone(), current.clone());
                if next == b {
                    let mut out = vec![b.to_string()];
                    let mut cursor = b.to_string();
                    while cursor != a {
                        cursor = came_from.get(&cursor).cloned().unwrap_or_default();
                        out.push(cursor.clone());
                    }
                    out.reverse();
                    return Some(out);
                }
                queue.push_back(next);
            }
        }
        None
    }

    pub fn add_route(
        &mut self,
        from: &str,
        to: &str,
        good: &str,
        capacity: f64,
        risk: f64,
    ) -> Result<Route, String> {
        if self.city(from).is_none() || self.city(to).is_none() {
            return Err("route needs two known cities".into());
        }
        if capacity <= 0.0 {
            return Err("route capacity must be positive".into());
        }
        if self.path(from, to).is_none() {
            return Err("cities are not connected".into());
        }
        let route = Route {
            id: format!("r{}", self.next),
            from: from.to_string(),
            to: to.to_string(),
            good: good.to_string(),
            capacity,
            risk: clamp(risk, 0.0, 1.0),
            blockaded: false,
            active: true,
            last_profit: 0,
        };
        self.next += 1;
        self.routes.push(route.clone());
        Ok(route)
    }

    /// Advances one month and returns total profit. One RNG draw per open route,
    /// so piracy stays reproducible for a seed.
    pub fn tick(&mut self, rng: &mut Rng) -> i64 {
        let mut total = 0;
        for index in 0..self.routes.len() {
            self.routes[index].last_profit = 0;
            let route = self.routes[index].clone();
            if !route.active || route.blockaded {
                continue;
            }
            let (Some(from), Some(to)) = (self.city(&route.from), self.city(&route.to)) else {
                continue;
            };
            let buy = from.price(&route.good);
            let sell = to.price(&route.good);
            if sell <= buy {
                continue;
            }
            let lost = if rng.float() < route.risk {
                route.capacity
            } else {
                0.0
            };
            let shipped = (route.capacity - lost).max(0.0);
            let margin = (sell - buy - 1.0) * shipped;
            let profit = margin.round().max(0.0) as i64;
            self.routes[index].last_profit = profit;
            total += profit;
        }
        total
    }

    pub fn all(&self) -> &[Route] {
        &self.routes
    }

    pub fn set_blockade(&mut self, route_id: &str, blockaded: bool) -> Result<(), String> {
        let route = self
            .routes
            .iter_mut()
            .find(|route| route.id == route_id)
            .ok_or_else(|| format!("unknown route {route_id}"))?;
        route.blockaded = blockaded;
        Ok(())
    }

    /// Total capacity of active, unblocked routes.
    pub fn capacity(&self) -> f64 {
        self.routes
            .iter()
            .filter(|route| route.active && !route.blockaded)
            .map(|route| route.capacity)
            .sum()
    }

    /// Best price gap currently available, ignoring risk.
    pub fn best_opportunity(&self) -> Option<Opportunity> {
        let mut best: Option<Opportunity> = None;
        for from in &self.cities {
            for to in &self.cities {
                if from.id == to.id {
                    continue;
                }
                for (good, buy) in &from.prices {
                    let gap = to.price(good) - buy;
                    if gap > 0.0 && best.as_ref().is_none_or(|current| gap > current.gap) {
                        best = Some(Opportunity {
                            good: good.clone(),
                            from: from.id.clone(),
                            to: to.id.clone(),
                            gap,
                        });
                    }
                }
            }
        }
        best
    }
}

fn cities() -> Vec<TradeCity> {
    vec![
        TradeCity::new("ashur", &[("salt", 4.0), ("grain", 6.0)]),
        TradeCity::new("uruk", &[("salt", 9.0), ("grain", 3.0)]),
        TradeCity::new("tyre", &[("salt", 7.0), ("grain", 8.0)]),
        TradeCity::new("island", &[("salt", 20.0), ("grain", 20.0)]),
    ]
}

pub struct TradeFeature;

impl Feature for TradeFeature {
    fn key(&self) -> &'static str {
        "trade"
    }

    fn name(&self) -> &'static str {
        "Trade routes"
    }

    fn id(&self) -> u32 {
        42
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "TradeNetwork.addCity",
            "connect",
            "addRoute",
            "tick",
            "path",
            "setBlockade",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut net = TradeNetwork::new();
        for city in cities() {
            net.add_city(city).expect("unique city");
        }
        net.connect("ashur", "uruk").unwrap();
        net.connect("uruk", "tyre").unwrap();

        c.ok(
            "path follows the graph",
            net.path("ashur", "tyre")
                == Some(vec!["ashur".into(), "uruk".into(), "tyre".into()]),
        );
        c.ok(
            "disconnected cities have no path",
            net.path("ashur", "island").is_none(),
        );

        let salt = net.add_route("ashur", "uruk", "salt", 10.0, 0.0).unwrap();
        c.ok("route gets an id", salt.id.starts_with('r'));
        c.close("capacity is tracked", net.capacity(), 10.0, 1e-9);

        let profit = net.tick(&mut Rng::new(1));
        c.close("route earns the margin", profit as f64, 40.0, 0.0);
        c.close(
            "route records its profit",
            net.all().iter().find(|route| route.id == salt.id).unwrap().last_profit as f64,
            40.0,
            0.0,
        );

        let grain = net.add_route("tyre", "uruk", "grain", 5.0, 0.0).unwrap();
        net.tick(&mut Rng::new(2));
        c.close(
            "a bad price gap earns nothing",
            net.all().iter().find(|route| route.id == grain.id).unwrap().last_profit as f64,
            0.0,
            0.0,
        );

        c.ok(
            "unreachable routes are rejected",
            net.add_route("ashur", "island", "salt", 1.0, 0.05).is_err(),
        );

        net.set_blockade(&salt.id, true).unwrap();
        c.close("blockade stops trade", net.tick(&mut Rng::new(3)) as f64, 0.0, 0.0);
        c.close("blocked capacity is excluded", net.capacity(), 5.0, 1e-9);
        net.set_blockade(&salt.id, false).unwrap();

        let mut risky = TradeNetwork::new();
        for city in cities() {
            risky.add_city(city).unwrap();
        }
        risky.connect("ashur", "uruk").unwrap();
        risky.add_route("ashur", "uruk", "salt", 10.0, 1.0).unwrap();
        c.close("total risk loses the whole shipment", risky.tick(&mut Rng::new(4)) as f64, 0.0, 0.0);
        c.close(
            "no profit when everything is lost",
            risky.all()[0].last_profit as f64,
            0.0,
            0.0,
        );

        let opportunity = net.best_opportunity().expect("there is a gap");
        c.eq_str("best opportunity is grain", &opportunity.good, "grain");
        c.ok("gap is positive", opportunity.gap > 0.0);

        let duplicate = net.add_city(TradeCity::new("ashur", &[("salt", 1.0)]));
        c.ok("duplicate cities are rejected", duplicate.is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortest_route_is_returned() {
        let mut net = TradeNetwork::new();
        for city in cities() {
            net.add_city(city).unwrap();
        }
        net.connect("ashur", "uruk").unwrap();
        net.connect("uruk", "tyre").unwrap();
        net.connect("ashur", "tyre").unwrap();
        assert_eq!(net.path("ashur", "tyre"), Some(vec!["ashur".into(), "tyre".into()]));
    }
}
