//! machines — mechanical power, transport and hydraulic invariants.
//!
//! Gears are closed-form: ratio is `driven/driver`, output speed `input/ratio`,
//! and compound trains multiply their stage ratios. Belts move items at
//! `speed/spacing` items per second; overloading a belt jams it deterministically
//! instead of randomly, and clearing resumes the same throughput. Hydraulics use
//! `pressure = force/area`, `flow = velocity*area` and `power = pressure*flow`,
//! with a relief valve capping pressure. Power grids settle generation against
//! demand through a battery in kWh over hours.
//!
//! Simplified: no friction losses, no belt slip, no fluid compressibility, no
//! thermal model, and jams are driven by load rather than a probability roll.

use tsbe_core::feature::{Checks, Feature};

/// `driven / driver`; a 10-tooth driver turning a 20-tooth gear gives 2.0.
pub fn gear_ratio(driver: u32, driven: u32) -> Option<f64> {
    if driver == 0 || driven == 0 {
        return None;
    }
    Some(driven as f64 / driver as f64)
}

/// Output speed after one mesh: `input * driver/driven`.
pub fn output_rpm(input_rpm: f64, driver: u32, driven: u32) -> Option<f64> {
    gear_ratio(driver, driven).map(|ratio| input_rpm / ratio)
}

/// Product of stage ratios, `(driver, driven)` per stage. Idlers do not change
/// magnitude; a 2:1 followed by 3:1 is 6:1 overall.
pub fn compound_ratio(stages: &[(u32, u32)]) -> Option<f64> {
    let mut total = 1.0;
    for (driver, driven) in stages {
        total *= gear_ratio(*driver, *driven)?;
    }
    Some(total)
}

#[derive(Clone, Debug)]
pub struct Belt {
    /// Metres per second.
    pub speed: f64,
    /// Metres between item centres.
    pub spacing: f64,
    pub capacity: usize,
    pub items: usize,
    /// Fractional item carried between ticks.
    pub progress: f64,
    pub jammed: bool,
    /// Load fraction at which the belt jams; 1.0 disables load jams.
    pub jam_threshold: f64,
}

impl Belt {
    pub fn new(speed: f64, spacing: f64, capacity: usize) -> Self {
        Belt {
            speed: speed.max(0.0),
            spacing: spacing.max(1e-6),
            capacity,
            items: 0,
            progress: 0.0,
            jammed: false,
            jam_threshold: 0.9,
        }
    }

    /// Items per second while running.
    pub fn throughput(&self) -> f64 {
        if self.jammed {
            0.0
        } else {
            self.speed / self.spacing
        }
    }

    pub fn load(&self) -> f64 {
        if self.capacity == 0 {
            0.0
        } else {
            self.items as f64 / self.capacity as f64
        }
    }

    /// Accepts up to the free capacity, then delivers whole items. Returns the
    /// number delivered. Reaching `jam_threshold` of capacity jams the belt.
    pub fn advance(&mut self, dt: f64, inflow: usize) -> usize {
        let room = self.capacity.saturating_sub(self.items);
        let accepted = inflow.min(room);
        self.items += accepted;

        let mut delivered = 0;
        if !self.jammed && self.items > 0 {
            self.progress += self.throughput() * dt.max(0.0);
            delivered = (self.progress.floor() as usize).min(self.items);
            self.progress = (self.progress - delivered as f64).min(self.items as f64);
            self.items -= delivered;
        }
        if !self.jammed && self.load() >= self.jam_threshold {
            self.jammed = true;
        }
        delivered
    }

    /// Clearing keeps items in place; the belt resumes at nominal throughput.
    pub fn clear_jam(&mut self) {
        self.jammed = false;
    }
}

/// A single-acting cylinder with a relief valve.
#[derive(Clone, Debug)]
pub struct HydraulicCircuit {
    /// Piston area in m^2.
    pub bore_area: f64,
    /// Relief setting in kPa; pressure above this is dumped.
    pub relief_pressure: f64,
}

impl HydraulicCircuit {
    pub fn new(bore_area: f64, relief_pressure: f64) -> Self {
        HydraulicCircuit {
            bore_area: bore_area.max(1e-9),
            relief_pressure: relief_pressure.max(0.0),
        }
    }

    /// Pressure produced by a force, after the relief valve.
    pub fn pressure_for(&self, force: f64) -> f64 {
        (force.max(0.0) / self.bore_area).min(self.relief_pressure)
    }

    /// Volumetric flow for a piston velocity (m^3/s).
    pub fn flow(&self, velocity: f64) -> f64 {
        self.bore_area * velocity.max(0.0)
    }

    /// Hydraulic power in kW (kPa * m^3/s = kW).
    pub fn power(&self, force: f64, velocity: f64) -> f64 {
        self.pressure_for(force) * self.flow(velocity)
    }

    /// True when the demanded force would exceed the relief setting.
    pub fn relieving(&self, force: f64) -> bool {
        force.max(0.0) / self.bore_area > self.relief_pressure + 1e-9
    }
}

/// Energy storage and dispatch. Battery is kWh, powers are kW, `dt` is hours.
#[derive(Clone, Debug)]
pub struct PowerGrid {
    pub generation: f64,
    pub demand: f64,
    pub battery: f64,
    pub battery_cap: f64,
    /// Maximum charging power in kW.
    pub charge_rate: f64,
}

impl PowerGrid {
    pub fn new(generation: f64, demand: f64, battery_cap: f64, charge_rate: f64) -> Self {
        PowerGrid {
            generation: generation.max(0.0),
            demand: demand.max(0.0),
            battery: 0.0,
            battery_cap: battery_cap.max(0.0),
            charge_rate: charge_rate.max(0.0),
        }
    }

    /// Settles one interval and returns unmet demand in kW (0 when satisfied).
    pub fn step(&mut self, dt: f64) -> f64 {
        let dt = dt.max(0.0);
        let net = self.generation - self.demand;
        if net >= 0.0 {
            let charge_kw = net.min(self.charge_rate);
            self.battery = (self.battery + charge_kw * dt).min(self.battery_cap);
            0.0
        } else {
            let deficit_kw = -net;
            let stored_kw = if dt > 0.0 { self.battery / dt } else { 0.0 };
            let supplied = stored_kw.min(deficit_kw);
            self.battery = (self.battery - supplied * dt).max(0.0);
            deficit_kw - supplied
        }
    }

    pub fn charge_fraction(&self) -> f64 {
        if self.battery_cap <= 0.0 {
            0.0
        } else {
            (self.battery / self.battery_cap).clamp(0.0, 1.0)
        }
    }
}

pub struct MachinesFeature;

impl Feature for MachinesFeature {
    fn key(&self) -> &'static str {
        "studio.p7.machines"
    }
    fn name(&self) -> &'static str {
        "Machines"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        c.close("20 teeth on 10 gives ratio 2", gear_ratio(10, 20).unwrap(), 2.0, 1e-12);
        c.close(
            "a 2:1 mesh halves the output speed",
            output_rpm(1500.0, 10, 20).unwrap(),
            750.0,
            1e-9,
        );
        c.close(
            "compound stages multiply",
            compound_ratio(&[(10, 20), (10, 30)]).unwrap(),
            6.0,
            1e-12,
        );
        c.ok("zero teeth is rejected", gear_ratio(0, 20).is_none());
        c.ok(
            "an empty train is identity",
            (compound_ratio(&[]).unwrap() - 1.0).abs() < 1e-12,
        );

        let mut belt = Belt::new(2.0, 0.5, 10);
        c.close("belt moves speed/spacing items per second", belt.throughput(), 4.0, 1e-12);
        let delivered = belt.advance(1.0, 10);
        c.eq_usize("one second delivers four items", delivered, 4);
        c.eq_usize("accepted items stay on the belt", belt.items, 6);
        c.ok("capacity is respected", belt.items <= belt.capacity);

        let mut jammed = Belt::new(1.0, 0.25, 4);
        jammed.advance(0.1, 4);
        c.ok("a full belt jams", jammed.jammed);
        c.close("a jam stops throughput", jammed.throughput(), 0.0, 1e-12);
        c.eq_usize("a jam delivers nothing", jammed.advance(1.0, 0), 0);
        jammed.clear_jam();
        c.close("clearing restores throughput", jammed.throughput(), 4.0, 1e-12);

        let circuit = HydraulicCircuit::new(0.01, 20_000.0);
        c.close("pressure is force over area", circuit.pressure_for(100.0), 10_000.0, 1e-9);
        c.close(
            "relief caps pressure",
            circuit.pressure_for(1_000.0),
            20_000.0,
            1e-9,
        );
        c.ok("over-pressure is reported", circuit.relieving(1_000.0));
        c.close("flow is velocity times area", circuit.flow(0.5), 0.005, 1e-12);
        c.close(
            "hydraulic power is pressure times flow",
            circuit.power(100.0, 0.5),
            50.0,
            1e-9,
        );

        let mut grid = PowerGrid::new(5.0, 10.0, 2.0, 5.0);
        grid.battery = 1.0;
        c.close("battery covers a short deficit", grid.step(0.1), 0.0, 1e-9);
        c.close("battery is drawn down", grid.battery, 0.5, 1e-9);
        let mut drained = PowerGrid::new(5.0, 10.0, 2.0, 5.0);
        drained.battery = 0.2;
        c.close("a small battery leaves unmet demand", drained.step(0.1), 3.0, 1e-9);
        grid.generation = 20.0;
        grid.demand = 5.0;
        grid.step(0.2);
        c.close("surplus charges at the charge rate", grid.battery, 1.5, 1e-9);
        grid.step(10.0);
        c.close("charge is capped by capacity", grid.battery, 2.0, 1e-9);
        c.close("charge fraction saturates", grid.charge_fraction(), 1.0, 1e-12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&MachinesFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn compound_train_matches_the_product_of_stages() {
        assert_eq!(compound_ratio(&[(10, 20), (10, 20), (10, 20)]), Some(8.0));
        assert_eq!(output_rpm(1000.0, 10, 40), Some(250.0));
        assert_eq!(compound_ratio(&[(10, 20), (0, 20)]), None);
    }

    #[test]
    fn belt_jam_is_load_driven_and_recoverable() {
        let mut belt = Belt::new(1.0, 0.5, 10);
        assert_eq!(belt.advance(1.0, 0), 0);
        belt.advance(0.1, 9);
        assert!(belt.jammed);
        assert_eq!(belt.advance(1.0, 0), 0);
        belt.clear_jam();
        assert_eq!(belt.advance(1.0, 0), 2);
    }

    #[test]
    fn power_balance_never_invents_energy() {
        let mut grid = PowerGrid::new(0.0, 4.0, 5.0, 2.0);
        grid.battery = 1.0;
        assert!((grid.step(0.2) - 0.0).abs() < 1e-9);
        assert!((grid.battery - 0.2).abs() < 1e-9);
        assert!((grid.step(1.0) - 3.8).abs() < 1e-9);
    }
}
