//! addons — a gated registry of fifteen built-in addon behaviours.
//!
//! Each addon has metadata and one small, real algorithm: a damped spring step,
//! seeded scatter, an easing curve, a socket-matching rule, a kit slot insert,
//! a Verlet cloth step, an area-based light count, shelf packing, chamfer point
//! generation, a Bézier tube sweep, grid snapping, a ray/plane decal projection,
//! seeded fur roots, a boolean recipe, and a local asset search.
//!
//! None is a port of the named third-party addon; the names label the slot each
//! one fills. HardOps returns a recipe, not a boolean, UVPackmaster delegates to
//! a simple shelf packer, and decals hit a flat plane only.
//!
//! Simplified: no file/network access, no UI, no threads; the registry is built
//! in memory and "disabling" only gates execution.

use std::collections::BTreeSet;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self { Vec3 { x, y, z } }
    pub fn length(self) -> f32 { (self.x * self.x + self.y * self.y + self.z * self.z).sqrt() }
    pub fn normalized(self) -> Self { self * (1.0 / self.length().max(1e-9)) }
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;
    fn add(self, r: Vec3) -> Vec3 { Vec3::new(self.x + r.x, self.y + r.y, self.z + r.z) }
}
impl std::ops::Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, r: Vec3) -> Vec3 { Vec3::new(self.x - r.x, self.y - r.y, self.z - r.z) }
}
impl std::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, r: f32) -> Vec3 { Vec3::new(self.x * r, self.y * r, self.z * r) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Float, Vec3, Geometry }

#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    Spring { pos: Vec3, vel: Vec3, rest: Vec3, k: f32, damping: f32, dt: f32 },
    Disarray { count: usize, seed: u64, extent: f32, jitter: f32 }, Ease { t: f32, power: f32 },
    Connect { source: Vec<Kind>, target: Vec<Kind> }, Kit { slots: Vec<String>, index: usize, asset: String },
    Cloth { points: Vec<Vec3>, pinned: Vec<usize>, dt: f32 }, Lights { area: f32, coverage: f32 },
    Pack { sizes: Vec<(f32, f32)>, width: f32 }, Chamfer { width: f32, segments: usize },
    Tube { radius: f32, samples: usize, sides: usize }, Align { point: Vec3, grid: f32 },
    Decal { origin: Vec3, dir: Vec3, height: f32 }, Fur { faces: usize, strands: usize, seed: u64 },
    Boolean { a: String, b: String, cut: bool }, Search { query: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome { Point(Vec3), Points(Vec<Vec3>), Float(f32), Pairs(Vec<(usize, usize)>),
    Slots(Vec<String>), Count(usize), Plan(String) }

/// Seeded xorshift64, shared by the scatter-style addons.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self { Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed }) }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn unit(&mut self) -> f32 { ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32) }
    pub fn signed(&mut self) -> f32 { self.unit() * 2.0 - 1.0 }
}

/// One damped spring step; returns the new position and velocity.
pub fn spring_step(pos: Vec3, vel: Vec3, rest: Vec3, k: f32, damping: f32, dt: f32) -> (Vec3, Vec3) {
    let v = vel + ((rest - pos) * k - vel * damping) * dt;
    (pos + v * dt, v)
}

pub fn disarray(count: usize, seed: u64, extent: f32, jitter: f32) -> Vec<Vec3> {
    let mut rng = Rng::new(seed);
    (0..count).map(|_| Vec3::new(rng.signed() * extent + rng.signed() * jitter, 0.0,
        rng.signed() * extent + rng.signed() * jitter)).collect()
}

pub fn ease(t: f32, power: f32) -> f32 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(power.max(1.0)) }

pub fn auto_connect(source: &[Kind], target: &[Kind]) -> Vec<(usize, usize)> {
    let mut used = vec![false; target.len()];
    let mut pairs = Vec::new();
    for (i, s) in source.iter().enumerate() {
        if let Some(j) = (0..target.len()).find(|&j| !used[j] && target[j] == *s) {
            used[j] = true;
            pairs.push((i, j));
        }
    }
    pairs
}

pub fn insert_slot(slots: &mut Vec<String>, index: usize, asset: &str) -> usize {
    let at = index.min(slots.len());
    slots.insert(at, asset.to_string());
    at
}

fn relax(points: &mut [Vec3], pinned: &[usize], a: usize, b: usize, rest: f32) {
    let (pa, pb) = (pinned.contains(&a), pinned.contains(&b));
    if pa && pb { return; }
    let delta = points[b] - points[a];
    let len = delta.length().max(1e-6);
    let corr = delta * ((1.0 - rest / len) * 0.5);
    if !pa { points[a] = points[a] + corr; }
    if !pb { points[b] = points[b] - corr; }
}

/// Verlet integration over a grid, then one structural-constraint pass.
pub fn cloth_step(points: &mut [Vec3], prev: &mut [Vec3], cols: usize, pinned: &[usize], rest: f32, gravity: f32, dt: f32) {
    for i in 0..points.len() {
        if pinned.contains(&i) { prev[i] = points[i]; continue; }
        let velocity = points[i] - prev[i];
        let next = points[i] + velocity + Vec3::new(0.0, -gravity * dt * dt, 0.0);
        prev[i] = points[i];
        points[i] = next;
    }
    if cols == 0 { return; }
    let rows = points.len() / cols;
    for r in 0..rows {
        for c in 0..cols {
            let i = r * cols + c;
            if c + 1 < cols { relax(points, pinned, i, i + 1, rest); }
            if r + 1 < rows { relax(points, pinned, i, i + cols, rest); }
        }
    }
}

pub fn light_count(area: f32, coverage: f32) -> usize {
    if area <= 0.0 || coverage <= 0.0 { 0 } else { (area / coverage).ceil() as usize }
}

/// Shelf packer: left to right, wrapping when the row is full.
pub fn shelf_pack(sizes: &[(f32, f32)], width: f32) -> (Vec<(f32, f32)>, f32) {
    let (mut x, mut y, mut shelf): (f32, f32, f32) = (0.0, 0.0, 0.0);
    let mut offsets = Vec::with_capacity(sizes.len());
    for (w, h) in sizes {
        if x + w > width && x > 0.0 { x = 0.0; y += shelf; shelf = 0.0; }
        offsets.push((x, y));
        x += w;
        shelf = shelf.max(*h);
    }
    (offsets, y + shelf)
}

/// Chamfer `b` by cutting back along `ba` and `bc`, interpolated into segments.
pub fn chamfer(a: Vec3, b: Vec3, c: Vec3, width: f32, segments: usize) -> Vec<Vec3> {
    let p = b + (a - b).normalized() * width;
    let q = b + (c - b).normalized() * width;
    let n = segments.max(1);
    (0..=n).map(|i| p + (q - p) * (i as f32 / n as f32)).collect()
}

pub fn bezier(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let (u, t) = (1.0 - t, t.clamp(0.0, 1.0));
    p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
}

/// Sweeps a fixed YZ ring along a cubic Bézier. The frame is not parallel-
/// transported, so a strongly twisting curve would need more than this.
pub fn sweep_tube(radius: f32, samples: usize, sides: usize) -> Vec<Vec3> {
    let (p0, p1, p2, p3) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.33, 0.4, 0.0),
                            Vec3::new(0.66, -0.4, 0.0), Vec3::new(1.0, 0.0, 0.0));
    let (mut out, n) = (Vec::new(), samples.max(2) - 1);
    for i in 0..=n {
        let centre = bezier(p0, p1, p2, p3, i as f32 / n as f32);
        for j in 0..sides.max(3) {
            let a = j as f32 / sides as f32 * std::f32::consts::TAU;
            out.push(centre + Vec3::new(0.0, a.cos() * radius, a.sin() * radius));
        }
    }
    out
}

pub fn snap(point: Vec3, grid: f32) -> Vec3 {
    if grid <= 0.0 { return point; }
    Vec3::new((point.x / grid).round() * grid, (point.y / grid).round() * grid, (point.z / grid).round() * grid)
}

/// Ray/plane projection onto the horizontal plane `y = height`.
pub fn decal_project(origin: Vec3, dir: Vec3, height: f32) -> Option<Vec3> {
    if dir.y.abs() <= 1e-6 { return None; }
    let t = (height - origin.y) / dir.y;
    if t < 0.0 { None } else { Some(origin + dir * t) }
}

pub fn fur_roots(faces: usize, strands: usize, seed: u64) -> Vec<Vec3> {
    let mut rng = Rng::new(seed);
    (0..strands)
        .map(|_| Vec3::new((rng.next_u64() % faces.max(1) as u64) as f32, rng.unit(), rng.unit()))
        .collect()
}

pub fn boolean_plan(a: &str, b: &str, cut: bool) -> String {
    let op = if cut { "difference" } else { "union" };
    format!("{op}({a}, {b}); solver=exact; dissolve=true; apply=false")
}

const ASSETS: [&str; 6] = ["armchair", "brass vase", "chair oak", "desk lamp", "stool", "walnut table"];

pub fn search_assets(query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    ASSETS.iter().filter(|a| a.to_lowercase().contains(&q)).map(|a| a.to_string()).collect()
}

#[derive(Clone, Debug)]
pub struct Addon {
    pub id: &'static str,
    pub name: &'static str,
    pub author: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    pub enabled: bool,
}

impl Addon {
    fn new(id: &'static str, name: &'static str, version: &'static str, description: &'static str) -> Self {
        Addon { id, name, author: "built-in", version, description, enabled: true }
    }
}

#[derive(Clone, Debug)]
pub struct Registry { pub addons: Vec<Addon> }

impl Default for Registry {
    fn default() -> Self { Registry::builtin() }
}

impl Registry {
    pub fn builtin() -> Self {
        Registry { addons: vec![
            Addon::new("springbones", "SpringBones", "1.2.0", "Damped spring step for bone chains."),
            Addon::new("disarray", "Disarray", "0.9.1", "Seeded scatter inside jitter bounds."),
            Addon::new("animax", "Animax", "2.0.3", "Keyframe easing helper."),
            Addon::new("nodewrangler", "NodeWrangler", "1.4.0", "Auto-connect sockets of matching type."),
            Addon::new("kitops", "KitOps", "1.1.2", "Insert an asset into a kit slot."),
            Addon::new("simplycloth", "SimplyCloth", "1.3.0", "Verlet cloth step on a grid."),
            Addon::new("lighter", "Lighter", "0.6.4", "Point-light count from surface area."),
            Addon::new("uvpackmaster", "UVPackmaster", "3.0.0", "Shelf packing for UV islands."),
            Addon::new("meshmachine", "MeshMachine", "1.5.1", "Bevel and chamfer point generation."),
            Addon::new("curvy3d", "Curvy3D", "1.0.5", "Sweep a Bézier curve into a tube."),
            Addon::new("machin3tools", "Machin3Tools", "1.8.0", "Transform align and grid snap."),
            Addon::new("decalmachine", "DecalMachine", "2.2.1", "Project a decal ray onto a plane."),
            Addon::new("quickfur", "QuickFur", "0.8.0", "Scatter fur roots across faces."),
            Addon::new("hardops", "HardOps", "1.7.3", "Boolean source recipe; does not evaluate."),
            Addon::new("blenderkit", "BlenderKit", "3.4.0", "Search a local asset index."),
        ] }
    }

    pub fn get(&self, id: &str) -> Option<&Addon> { self.addons.iter().find(|a| a.id == id) }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self.addons.iter_mut().find(|a| a.id == id) {
            Some(a) => { a.enabled = enabled; true }
            None => false,
        }
    }

    pub fn run(&self, id: &str, task: &Task) -> Result<Outcome, String> {
        let addon = self.get(id).ok_or_else(|| format!("unknown addon {id}"))?;
        if !addon.enabled { return Err(format!("{id} is disabled")); }
        let wrong = || format!("{id} received the wrong task");
        Ok(match (id, task) {
            ("springbones", Task::Spring { pos, vel, rest, k, damping, dt }) => Outcome::Point(spring_step(*pos, *vel, *rest, *k, *damping, *dt).0),
            ("disarray", Task::Disarray { count, seed, extent, jitter }) => Outcome::Points(disarray(*count, *seed, *extent, *jitter)),
            ("animax", Task::Ease { t, power }) => Outcome::Float(ease(*t, *power)),
            ("nodewrangler", Task::Connect { source, target }) => Outcome::Pairs(auto_connect(source, target)),
            ("kitops", Task::Kit { slots, index, asset }) => {
                let mut copy = slots.clone();
                Outcome::Count(insert_slot(&mut copy, *index, asset))
            }
            ("simplycloth", Task::Cloth { points, pinned, dt }) => {
                let (mut p, mut prev) = (points.clone(), points.clone());
                cloth_step(&mut p, &mut prev, 2, pinned, 1.0, 9.81, *dt);
                Outcome::Points(p)
            }
            ("lighter", Task::Lights { area, coverage }) => Outcome::Count(light_count(*area, *coverage)),
            ("uvpackmaster", Task::Pack { sizes, width }) => Outcome::Points(shelf_pack(sizes, *width).0.into_iter().map(|(x, y)| Vec3::new(x, y, 0.0)).collect()),
            ("meshmachine", Task::Chamfer { width, segments }) => Outcome::Points(chamfer(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), *width, *segments)),
            ("curvy3d", Task::Tube { radius, samples, sides }) => Outcome::Points(sweep_tube(*radius, *samples, *sides)),
            ("machin3tools", Task::Align { point, grid }) => Outcome::Point(snap(*point, *grid)),
            ("decalmachine", Task::Decal { origin, dir, height }) => Outcome::Points(decal_project(*origin, *dir, *height).into_iter().collect()),
            ("quickfur", Task::Fur { faces, strands, seed }) => Outcome::Points(fur_roots(*faces, *strands, *seed)),
            ("hardops", Task::Boolean { a, b, cut }) => Outcome::Plan(boolean_plan(a, b, *cut)),
            ("blenderkit", Task::Search { query }) => Outcome::Slots(search_assets(query)),
            _ => return Err(wrong()),
        })
    }
}

/// Canonical task per addon, shared by the checks and the tests.
pub fn demo_tasks() -> Vec<(&'static str, Task)> {
    vec![
        ("springbones", Task::Spring { pos: Vec3::new(1.0, 0.0, 0.0), vel: Vec3::default(), rest: Vec3::default(), k: 10.0, damping: 1.0, dt: 0.1 }),
        ("disarray", Task::Disarray { count: 8, seed: 3, extent: 2.0, jitter: 0.2 }),
        ("animax", Task::Ease { t: 0.5, power: 2.0 }),
        ("nodewrangler", Task::Connect { source: vec![Kind::Float, Kind::Geometry], target: vec![Kind::Geometry, Kind::Float] }),
        ("kitops", Task::Kit { slots: vec!["a".into()], index: 1, asset: "b".into() }),
        ("simplycloth", Task::Cloth { points: vec![Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)], pinned: vec![0], dt: 0.1 }),
        ("lighter", Task::Lights { area: 100.0, coverage: 25.0 }),
        ("uvpackmaster", Task::Pack { sizes: vec![(2.0, 1.0), (1.0, 1.0)], width: 4.0 }),
        ("meshmachine", Task::Chamfer { width: 0.25, segments: 2 }),
        ("curvy3d", Task::Tube { radius: 0.1, samples: 8, sides: 6 }),
        ("machin3tools", Task::Align { point: Vec3::new(1.2, 3.7, -0.2), grid: 0.5 }),
        ("decalmachine", Task::Decal { origin: Vec3::new(0.0, 5.0, 0.0), dir: Vec3::new(0.0, -1.0, 0.0), height: 0.0 }),
        ("quickfur", Task::Fur { faces: 2, strands: 10, seed: 1 }),
        ("hardops", Task::Boolean { a: "wall".into(), b: "window".into(), cut: true }),
        ("blenderkit", Task::Search { query: "oak".into() }),
    ]
}

pub struct AddonsFeature;

impl Feature for AddonsFeature {
    fn key(&self) -> &'static str { "studio.p1.addons" }
    fn name(&self) -> &'static str { "Addons" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Registry::builtin", "Registry::run", "Registry::set_enabled", "demo_tasks"]
    }
    fn run(&self, c: &mut Checks) {
        let mut reg = Registry::builtin();
        c.eq_usize("the registry ships fifteen addons", reg.addons.len(), 15);
        let ids: BTreeSet<&str> = reg.addons.iter().map(|a| a.id).collect();
        c.eq_usize("every addon id is unique", ids.len(), 15);
        c.ok("metadata is filled in", reg.addons.iter().all(|a| !a.id.is_empty() && !a.name.is_empty() && !a.version.is_empty() && !a.description.is_empty()));
        c.eq_str("addons are labelled built-in", reg.addons[0].author, "built-in");
        c.ok("every addon starts enabled", reg.addons.iter().all(|a| a.enabled));

        let tasks = demo_tasks();
        c.eq_usize("there is a demo task per addon", tasks.len(), 15);
        let mut ran = 0;
        for (id, task) in &tasks {
            if reg.run(id, task).is_ok() { ran += 1; }
        }
        c.eq_usize("every addon runs its documented task", ran, 15);
        c.ok("a task type mismatch is rejected", reg.run("animax", &Task::Ease { t: 0.0, power: 1.0 }).is_ok() && reg.run("animax", &Task::Disarray { count: 1, seed: 1, extent: 1.0, jitter: 0.0 }).is_err());
        c.ok("an unknown id is rejected", reg.run("missing", &Task::Ease { t: 0.5, power: 2.0 }).is_err());

        c.ok("disabling an addon is reported", reg.set_enabled("hardops", false));
        c.ok("a disabled addon refuses to run", reg.run("hardops", &tasks[13].1).is_err());
        c.ok("re-enabling restores execution", reg.set_enabled("hardops", true) && reg.run("hardops", &tasks[13].1).is_ok());

        c.close("easing reaches three quarters at the midpoint", match reg.run("animax", &tasks[2].1) {
            Ok(Outcome::Float(v)) => v.into(), _ => f64::NAN,
        }, 0.75, 1e-6);
        c.eq_usize("area 100 at 25 per light needs four", match reg.run("lighter", &tasks[6].1) {
            Ok(Outcome::Count(n)) => n, _ => 0,
        }, 4);
        c.ok("a downward decal ray hits the plane", matches!(reg.run("decalmachine", &tasks[11].1), Ok(Outcome::Points(p)) if p.len() == 1 && p[0].y.abs() < 1e-6));
        c.ok("the boolean addon returns a recipe", matches!(reg.run("hardops", &tasks[13].1), Ok(Outcome::Plan(p)) if p.contains("difference")));
        c.ok("asset search finds the oak chair", matches!(reg.run("blenderkit", &tasks[14].1), Ok(Outcome::Slots(s)) if s.len() == 1 && s[0] == "chair oak"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&AddonsFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 10);
    }

    #[test]
    fn registry_is_complete_unique_and_gated() {
        let mut reg = Registry::builtin();
        assert_eq!(reg.addons.len(), 15);
        let ids: BTreeSet<&str> = reg.addons.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), 15);
        assert!(reg.get("quickfur").is_some());
        assert!(reg.set_enabled("quickfur", false));
        assert!(reg.run("quickfur", &Task::Fur { faces: 2, strands: 4, seed: 1 }).is_err());
        assert!(reg.set_enabled("quickfur", true));
        assert!(reg.run("quickfur", &Task::Fur { faces: 2, strands: 4, seed: 1 }).is_ok());
        assert!(!reg.set_enabled("nope", false));
    }

    #[test]
    fn every_addon_run_has_a_documented_effect() {
        let reg = Registry::builtin();
        for (id, task) in demo_tasks() {
            let out = reg.run(id, &task).unwrap_or_else(|e| panic!("{id}: {e}"));
            let has_effect = match &out {
                Outcome::Point(p) => p.length().is_finite(),
                Outcome::Points(p) => !p.is_empty(),
                Outcome::Float(v) => v.is_finite(),
                Outcome::Pairs(p) => !p.is_empty(),
                Outcome::Slots(s) => !s.is_empty(),
                Outcome::Count(n) => *n > 0,
                Outcome::Plan(s) => !s.is_empty(),
            };
            assert!(has_effect, "{id} produced no effect");
        }
    }

    #[test]
    fn behaviours_are_real_and_deterministic() {
        let (p, v) = spring_step(Vec3::new(1.0, 0.0, 0.0), Vec3::default(), Vec3::default(), 10.0, 1.0, 0.1);
        assert!(p.x < 1.0 && v.x < 0.0);
        assert_eq!(disarray(5, 9, 1.0, 0.1), disarray(5, 9, 1.0, 0.1));
        assert_ne!(disarray(5, 9, 1.0, 0.1), disarray(5, 10, 1.0, 0.1));
        assert_eq!(auto_connect(&[Kind::Float, Kind::Geometry], &[Kind::Geometry, Kind::Float]), vec![(0, 1), (1, 0)]);
        assert_eq!(light_count(100.0, 25.0), 4);
        let (packed, height) = shelf_pack(&[(3.0, 2.0), (3.0, 2.0)], 4.0);
        assert_eq!(packed[1], (0.0, 2.0));
        assert_eq!(height, 4.0);
        assert_eq!(chamfer(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 0.25, 1).len(), 2);
        assert_eq!(sweep_tube(0.1, 8, 6).len(), 8 * 6);
        assert_eq!(snap(Vec3::new(1.2, 3.7, -0.2), 0.5), Vec3::new(1.0, 3.5, 0.0));
        assert!(decal_project(Vec3::new(0.0, 5.0, 0.0), Vec3::new(0.0, -1.0, 0.0), 0.0).is_some());
        assert!(decal_project(Vec3::new(0.0, -5.0, 0.0), Vec3::new(0.0, -1.0, 0.0), 0.0).is_none());
        assert_eq!(fur_roots(4, 12, 2), fur_roots(4, 12, 2));
    }

    #[test]
    fn cloth_holds_pins_and_falls() {
        let mut p = vec![Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let mut prev = p.clone();
        cloth_step(&mut p, &mut prev, 2, &[0], 1.0, 9.81, 0.1);
        assert_eq!(p[0], Vec3::new(0.0, 1.0, 0.0));
        assert!(p[3].y < 0.0);
        let d = (p[1] - p[0]).length();
        assert!((d - 1.0).abs() < 0.2, "constraint pulled too far: {d}");
    }
}
