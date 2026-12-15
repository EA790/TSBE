//! mixer — an audio bus tree with faders, sends, ducking and snapshots.
//!
//! Buses form a tree: a child's gain multiplies its parent's, so pulling the
//! master down pulls everything with it. Gains are linear internally and shown
//! in decibels, because that is how a mix engineer thinks, but the conversion is
//! done once at the boundary rather than sprinkled through the code.
//!
//! Simplified: no filters, no 3D panning, no resampling, no compressor curve.
//! Ducking is a pure gain envelope in dB, and snapshots store the fader values
//! rather than the full plugin state. Those are Designed rows.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

/// Linear gain to decibels. Zero is negative infinity.
pub fn to_db(gain: f32) -> f32 {
    if gain <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * gain.log10()
    }
}

/// Decibels to linear gain. Negative infinity becomes silence.
pub fn from_db(db: f32) -> f32 {
    if !db.is_finite() || db <= -120.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bus {
    pub name: String,
    pub parent: Option<String>,
    /// Linear fader gain; 1.0 is unity.
    pub gain: f32,
    pub muted: bool,
    /// Extra gain reduction from ducking, in dB (positive means quieter).
    pub duck_db: f32,
    /// Sends to aux buses: `(destination, linear send level)`.
    pub sends: Vec<(String, f32)>,
}

impl Bus {
    pub fn new(name: &str, parent: Option<&str>) -> Bus {
        Bus {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            gain: 1.0,
            muted: false,
            duck_db: 0.0,
            sends: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixError {
    DuplicateBus(String),
    UnknownBus(String),
    WouldCycle(String),
    UnknownSnapshot(String),
}

impl std::fmt::Display for MixError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MixError::DuplicateBus(n) => write!(f, "bus {n:?} already exists"),
            MixError::UnknownBus(n) => write!(f, "no bus {n:?}"),
            MixError::WouldCycle(n) => write!(f, "adding {n:?} would create a cycle"),
            MixError::UnknownSnapshot(n) => write!(f, "no snapshot {n:?}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mixer {
    /// Sorted by name so iteration and output are deterministic.
    pub buses: BTreeMap<String, Bus>,
    /// Saved fader values by snapshot name.
    pub snapshots: BTreeMap<String, BTreeMap<String, f32>>,
}

impl Mixer {
    pub fn new() -> Mixer {
        Mixer { buses: BTreeMap::new(), snapshots: BTreeMap::new() }
    }

    /// A new mixer with the conventional master/music/sfx tree.
    pub fn standard() -> Mixer {
        let mut m = Mixer::new();
        m.buses.insert("master".into(), Bus::new("master", None));
        m.buses.insert("music".into(), Bus::new("music", Some("master")));
        m.buses.insert("sfx".into(), Bus::new("sfx", Some("master")));
        m.buses.insert("ui".into(), Bus::new("ui", Some("sfx")));
        m.buses.insert("ambience".into(), Bus::new("ambience", Some("master")));
        m
    }

    pub fn add(&mut self, bus: Bus) -> Result<(), MixError> {
        if self.buses.contains_key(&bus.name) {
            return Err(MixError::DuplicateBus(bus.name.clone()));
        }
        if let Some(parent) = &bus.parent {
            if !self.buses.contains_key(parent) {
                return Err(MixError::UnknownBus(parent.clone()));
            }
            if self.chain_contains(parent, &bus.name) {
                return Err(MixError::WouldCycle(bus.name.clone()));
            }
        }
        self.buses.insert(bus.name.clone(), bus);
        Ok(())
    }

    fn chain_contains(&self, start: &str, needle: &str) -> bool {
        let mut cursor = Some(start.to_string());
        let mut guard = 0;
        while let Some(name) = cursor {
            if name == needle {
                return true;
            }
            cursor = self.buses.get(&name).and_then(|b| b.parent.clone());
            guard += 1;
            if guard > self.buses.len() + 1 {
                return true;
            }
        }
        false
    }

    /// Effective linear gain: own fader, parent chain, mute and duck.
    pub fn effective_gain(&self, name: &str) -> f32 {
        let Some(bus) = self.buses.get(name) else {
            return 0.0;
        };
        if bus.muted {
            return 0.0;
        }
        let mut gain = bus.gain * from_db(-bus.duck_db);
        let mut cursor = bus.parent.clone();
        let mut guard = 0;
        while let Some(parent) = cursor {
            let Some(p) = self.buses.get(&parent) else {
                break;
            };
            if p.muted {
                return 0.0;
            }
            gain *= p.gain * from_db(-p.duck_db);
            cursor = p.parent.clone();
            guard += 1;
            if guard > self.buses.len() + 1 {
                break;
            }
        }
        gain
    }

    pub fn effective_db(&self, name: &str) -> f32 {
        to_db(self.effective_gain(name))
    }

    /// Duck every bus that sends to `target`, by `db`, in one snapshot.
    pub fn duck(&mut self, target: &str, db: f32) -> usize {
        if !self.buses.contains_key(target) {
            return 0;
        }
        let mut touched = 0;
        for bus in self.buses.values_mut() {
            if bus.sends.iter().any(|(dest, _)| dest == target) {
                bus.duck_db = db.max(0.0);
                touched += 1;
            }
        }
        touched
    }

    pub fn clear_duck(&mut self) {
        for bus in self.buses.values_mut() {
            bus.duck_db = 0.0;
        }
    }

    /// Send level actually delivered to `dest` from `source`, including the
    /// source's own gain (a send is post-fader here, which is the simpler and
    /// more predictable rule).
    pub fn send_level(&self, source: &str, dest: &str) -> f32 {
        let Some(bus) = self.buses.get(source) else {
            return 0.0;
        };
        bus.sends
            .iter()
            .filter(|(d, _)| d == dest)
            .map(|(_, level)| level * self.effective_gain(source))
            .sum()
    }

    pub fn save_snapshot(&mut self, name: &str) {
        let values = self.buses.iter().map(|(k, b)| (k.clone(), b.gain)).collect();
        self.snapshots.insert(name.to_string(), values);
    }

    pub fn apply_snapshot(&mut self, name: &str) -> Result<usize, MixError> {
        let values = self
            .snapshots
            .get(name)
            .ok_or_else(|| MixError::UnknownSnapshot(name.to_string()))?
            .clone();
        let mut applied = 0;
        for (bus, gain) in values {
            if let Some(slot) = self.buses.get_mut(&bus) {
                slot.gain = gain;
                applied += 1;
            }
        }
        Ok(applied)
    }

    /// Render one sample of a bus's output given its own input, summing sends
    /// into the destination. Returns the destination contributions.
    pub fn route(&self, source: &str) -> Vec<(String, f32)> {
        self.buses
            .get(source)
            .map(|bus| {
                bus.sends
                    .iter()
                    .map(|(dest, level)| (dest.clone(), level * self.effective_gain(source)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

pub struct MixerFeature;

impl Feature for MixerFeature {
    fn key(&self) -> &'static str {
        "studio.p2.mixer"
    }
    fn name(&self) -> &'static str {
        "Audio mixer"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["to_db", "from_db", "Mixer::effective_gain", "Mixer::duck", "Mixer::apply_snapshot"]
    }
    fn run(&self, c: &mut Checks) {
        // dB round-trips, and 0 gain is negative infinity.
        c.close("unity is 0 dB", to_db(1.0) as f64, 0.0, 1e-5);
        c.close("half is about -6 dB", to_db(0.5) as f64, -6.0206, 1e-3);
        c.ok("silence is -inf", to_db(0.0).is_infinite() && to_db(0.0) < 0.0);
        c.close("from_db of 0 is unity", from_db(0.0) as f64, 1.0, 1e-6);
        c.close("db round trip", to_db(from_db(-12.0)) as f64, -12.0, 1e-4);
        c.ok("from_db of -inf is silence", from_db(f32::NEG_INFINITY) == 0.0);

        // Child inherits the parent's gain.
        let mut mixer = Mixer::standard();
        c.eq_usize("standard tree", mixer.buses.len(), 5);
        mixer.buses.get_mut("master").unwrap().gain = 0.5;
        mixer.buses.get_mut("music").unwrap().gain = 0.5;
        c.close("gain multiplies down the tree", mixer.effective_gain("music") as f64, 0.25, 1e-6);
        c.close("ui inherits sfx and master", mixer.effective_gain("ui") as f64, 0.5, 1e-6);
        c.close("music is -12 dB", mixer.effective_db("music") as f64, -12.04, 0.05);

        // Muting a parent silences the subtree.
        mixer.buses.get_mut("sfx").unwrap().muted = true;
        c.ok("muted parent silences child", mixer.effective_gain("ui") == 0.0);
        mixer.buses.get_mut("sfx").unwrap().muted = false;

        // Duplicates and unknown parents are rejected.
        c.ok("duplicate rejected", mixer.add(Bus::new("music", Some("master"))) == Err(MixError::DuplicateBus("music".into())));
        c.ok("unknown parent rejected", mixer.add(Bus::new("drums", Some("nope"))) == Err(MixError::UnknownBus("nope".into())));

        // Cycles are refused.
        mixer.buses.get_mut("master").unwrap().parent = Some("ui".into());
        c.ok("cycle detected", mixer.chain_contains("master", "ui"));
        mixer.buses.get_mut("master").unwrap().parent = None;

        // Ducking lowers the target's senders by the requested dB.
        let mut ducked = Mixer::standard();
        ducked.buses.get_mut("music").unwrap().sends.push(("sfx".into(), 1.0));
        let before = ducked.effective_gain("music");
        let touched = ducked.duck("sfx", 6.0);
        c.eq_usize("one sender ducked", touched, 1);
        let after = ducked.effective_gain("music");
        c.ok("duck lowers gain", after < before);
        c.close("duck is 6 dB", to_db(after / before) as f64, -6.0, 0.01);
        ducked.clear_duck();
        c.close("unduck restores", ducked.effective_gain("music") as f64, before as f64, 1e-6);

        // Sends deliver post-fader level to the destination.
        let mut sent = Mixer::standard();
        sent.buses.get_mut("music").unwrap().gain = 0.5;
        sent.buses.get_mut("music").unwrap().sends.push(("ambience".into(), 0.5));
        c.close("send level", sent.send_level("music", "ambience") as f64, 0.25, 1e-6);
        c.eq_usize("route lists the send", sent.route("music").len(), 1);
        c.ok("route names destination", sent.route("music")[0].0 == "ambience");
        c.ok("unknown bus routes nothing", sent.route("nope").is_empty());

        // Snapshot applies and restores.
        let mut snap = Mixer::standard();
        snap.buses.get_mut("music").unwrap().gain = 0.2;
        snap.save_snapshot("quiet");
        snap.buses.get_mut("music").unwrap().gain = 1.0;
        c.eq_usize("snapshot applied", snap.apply_snapshot("quiet").unwrap(), 5);
        c.close("snapshot restored gain", snap.effective_gain("music") as f64, 0.2, 1e-6);
        c.ok("unknown snapshot rejected", snap.apply_snapshot("nope") == Err(MixError::UnknownSnapshot("nope".into())));

        // Deterministic iteration order.
        let names: Vec<&String> = mixer.buses.keys().collect();
        c.ok("buses sorted", names.windows(2).all(|w| w[0] < w[1]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        MixerFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn db_conversion_matches_the_definition() {
        assert!((to_db(10.0) - 20.0).abs() < 1e-4);
        assert!((to_db(0.1) + 20.0).abs() < 1e-4);
        assert!((from_db(20.0) - 10.0).abs() < 1e-4);
    }

    #[test]
    fn three_deep_chain_multiplies_every_fader() {
        let mut m = Mixer::new();
        m.add(Bus::new("a", None)).unwrap();
        m.add(Bus::new("b", Some("a"))).unwrap();
        m.add(Bus::new("c", Some("b"))).unwrap();
        for name in ["a", "b", "c"] {
            m.buses.get_mut(name).unwrap().gain = 0.5;
        }
        assert!((m.effective_gain("c") - 0.125).abs() < 1e-6);
    }

    #[test]
    fn ducking_ignores_buses_that_do_not_send() {
        let mut m = Mixer::standard();
        m.buses.get_mut("music").unwrap().sends.push(("sfx".into(), 1.0));
        assert_eq!(m.duck("sfx", 3.0), 1);
        assert_eq!(m.buses["ambience"].duck_db, 0.0);
    }
}
