//! stealth — visibility, vision cones, occlusion and a per-guard detection meter.
//!
//! Visibility combines ambient + lamp light, stance exposure and cover:
//! `stance * (0.2 + 0.8*light) * (1-cover)`. A guard only accumulates detection
//! when the target is inside its cone, within range and has grid line of sight;
//! otherwise the meter decays. Noise bypasses the cone but adds a fixed amount.
//! States are thresholds on the meter: Unaware <0.05 <= Curious <0.45 <=
//! Suspicious <0.9 <= Alerted. Fully deterministic, no randomness or pathfinding.
//!
//! Simplified: 2D grid occlusion (no per-pixel shadow), no peripheral vision
//! decay, no hearing direction, and guards do not move or share suspicion.

use tsbe_core::feature::{Checks, Feature};

pub const DETECTION_MAX: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}
impl Vec2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Vec2 { x, y }
    }
    pub fn sub(self, other: Vec2) -> Vec2 {
        Vec2::new(self.x - other.x, self.y - other.y)
    }
    pub fn add(self, other: Vec2) -> Vec2 {
        Vec2::new(self.x + other.x, self.y + other.y)
    }
    pub fn scale(self, k: f64) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
    pub fn dot(self, other: Vec2) -> f64 {
        self.x * other.x + self.y * other.y
    }
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn normalized(self) -> Vec2 {
        let len = self.length();
        if len < 1e-9 {
            Vec2::new(1.0, 0.0)
        } else {
            self.scale(1.0 / len)
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stance {
    Crouch,
    Stand,
    Sprint,
}

impl Stance {
    pub fn visibility(self) -> f64 {
        match self {
            Stance::Crouch => 0.45,
            Stance::Stand => 1.0,
            Stance::Sprint => 1.4,
        }
    }
    /// Noise radius in metres; used by `Guard::hear`.
    pub fn noise_radius(self) -> f64 {
        match self {
            Stance::Crouch => 1.5,
            Stance::Stand => 4.0,
            Stance::Sprint => 9.0,
        }
    }
}

/// Combined exposure of a target, clamped to 0..=1.
pub fn target_visibility(light: f64, stance: Stance, cover: f64) -> f64 {
    let ambient = 0.2;
    let light_factor = ambient + (1.0 - ambient) * light.clamp(0.0, 1.0);
    let cover = cover.clamp(0.0, 0.9);
    (stance.visibility() * light_factor * (1.0 - cover)).clamp(0.0, 1.0)
}
/// Bool wall grid, row-major. Out-of-bounds counts as wall.
#[derive(Clone, Debug)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    walls: Vec<bool>,
}

impl Grid {
    pub fn new(width: usize, height: usize) -> Self {
        Grid { width, height, walls: vec![false; width * height] }
    }

    pub fn set_wall(&mut self, x: usize, y: usize, wall: bool) {
        if x < self.width && y < self.height {
            self.walls[y * self.width + x] = wall;
        }
    }

    pub fn is_wall(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return true;
        }
        self.walls[y as usize * self.width + x as usize]
    }

    /// Samples the segment at 0.1 m spacing. Endpoints are ignored so an actor
    /// standing on a floor tile does not block its own sight.
    pub fn line_of_sight(&self, from: Vec2, to: Vec2) -> bool {
        let delta = to.sub(from);
        let length = delta.length();
        if length < 1e-9 {
            return true;
        }
        let steps = (length / 0.1).ceil() as usize;
        for i in 1..steps {
            let t = i as f64 / steps as f64;
            let p = from.add(delta.scale(t));
            if self.is_wall(p.x.floor() as i32, p.y.floor() as i32) {
                return false;
            }
        }
        true
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suspicion {
    Unaware,
    Curious,
    Suspicious,
    Alerted,
}

impl Suspicion {
    pub fn label(self) -> &'static str {
        match self {
            Suspicion::Unaware => "unaware",
            Suspicion::Curious => "curious",
            Suspicion::Suspicious => "suspicious",
            Suspicion::Alerted => "alerted",
        }
    }
}

/// Meter thresholds, kept public so the host UI can mirror them.
pub fn suspicion_for(detection: f64) -> Suspicion {
    if detection >= 0.9 {
        Suspicion::Alerted
    } else if detection >= 0.45 {
        Suspicion::Suspicious
    } else if detection > 0.05 {
        Suspicion::Curious
    } else {
        Suspicion::Unaware
    }
}
#[derive(Clone, Debug)]
pub struct Guard {
    pub pos: Vec2,
    pub facing: Vec2,
    /// Cosine of the half-angle, e.g. 0.5 for a 120 degree cone.
    pub fov_cos: f64,
    pub range: f64,
    pub detection: f64,
    pub state: Suspicion,
}

impl Guard {
    pub fn new(pos: Vec2, facing: Vec2, fov_degrees: f64, range: f64) -> Self {
        let half = (fov_degrees.clamp(1.0, 360.0) * 0.5).to_radians();
        Guard {
            pos,
            facing: facing.normalized(),
            fov_cos: half.cos(),
            range: range.max(0.0),
            detection: 0.0,
            state: Suspicion::Unaware,
        }
    }

    pub fn in_cone(&self, target: Vec2) -> bool {
        let to = target.sub(self.pos);
        let distance = to.length();
        if distance > self.range || distance < 1e-9 {
            return false;
        }
        to.normalized().dot(self.facing) >= self.fov_cos - 1e-12
    }

    fn refresh(&mut self) {
        self.detection = self.detection.clamp(0.0, DETECTION_MAX);
        self.state = suspicion_for(self.detection);
    }

    /// Advances the meter by `dt`. Visibility scales the build-up, distance
    /// attenuates it (1.0 close, 0.4 at max range), and hiding decays at 0.45/s.
    pub fn sense(
        &mut self,
        grid: &Grid,
        target: Vec2,
        light: f64,
        stance: Stance,
        cover: f64,
        dt: f64,
    ) -> f64 {
        let dt = dt.max(0.0);
        let visible = self.in_cone(target) && grid.line_of_sight(self.pos, target);
        if visible {
            let distance = target.sub(self.pos).length();
            let closeness = 1.0 - (distance / self.range.max(1e-9)).clamp(0.0, 1.0) * 0.6;
            let exposure = target_visibility(light, stance, cover);
            self.detection += (0.7 + 2.0 * exposure) * closeness * dt;
        } else {
            self.detection -= 0.45 * dt;
        }
        self.refresh();
        self.detection
    }

    /// Hearing ignores the cone and occlusion; a noise inside `radius` adds a
    /// flat 0.15 to the meter. Returns the new meter value.
    pub fn hear(&mut self, distance: f64, radius: f64) -> f64 {
        if distance >= 0.0 && distance <= radius.max(0.0) {
            self.detection += 0.15;
        }
        self.refresh();
        self.detection
    }

    /// True when the guard can currently see the target.
    pub fn has_eye_contact(&self, grid: &Grid, target: Vec2) -> bool {
        self.in_cone(target) && grid.line_of_sight(self.pos, target)
    }
}
pub struct StealthFeature;

impl Feature for StealthFeature {
    fn key(&self) -> &'static str {
        "studio.p7.stealth"
    }
    fn name(&self) -> &'static str {
        "Stealth"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        let lit = target_visibility(1.0, Stance::Stand, 0.0);
        let dark_crouch = target_visibility(0.0, Stance::Crouch, 0.0);
        c.close("a lit standing target is fully exposed", lit, 1.0, 1e-9);
        c.ok("darkness and crouching hide a target", dark_crouch < 0.2);
        c.ok(
            "cover reduces visibility further",
            target_visibility(1.0, Stance::Stand, 0.6) < lit,
        );
        c.ok(
            "sprinting is louder than standing",
            Stance::Sprint.noise_radius() > Stance::Stand.noise_radius(),
        );

        let mut grid = Grid::new(20, 20);
        for y in 0..20 {
            grid.set_wall(10, y, true);
        }
        let guard_pos = Vec2::new(2.5, 5.5);
        let near = Vec2::new(8.5, 5.5);
        let hidden = Vec2::new(12.5, 5.5);
        let behind = Vec2::new(0.5, 5.5);

        c.ok("open ground has line of sight", grid.line_of_sight(guard_pos, near));
        c.ok("a wall blocks line of sight", !grid.line_of_sight(guard_pos, hidden));
        c.ok("out of bounds counts as wall", grid.is_wall(-1, 3));

        let mut guard = Guard::new(guard_pos, Vec2::new(1.0, 0.0), 120.0, 12.0);
        c.ok("a target ahead is in the cone", guard.in_cone(near));
        c.ok("a target behind is outside the cone", !guard.in_cone(behind));
        c.eq_str("a fresh guard is unaware", guard.state.label(), "unaware");

        guard.sense(&grid, near, 1.0, Stance::Stand, 0.0, 0.5);
        c.ok("seeing a target builds detection", guard.detection > 0.5);
        c.eq_str("sustained sight alerts the guard", guard.state.label(), "alerted");
        c.ok(
            "eye contact requires both cone and occlusion",
            guard.has_eye_contact(&grid, near) && !guard.has_eye_contact(&grid, hidden),
        );

        guard.sense(&grid, hidden, 1.0, Stance::Stand, 0.0, 0.5);
        c.ok("hiding decays the meter", guard.detection < 1.0);
        guard.sense(&grid, hidden, 0.0, Stance::Crouch, 0.0, 2.0);
        c.ok("decay eventually relaxes the guard", guard.state == Suspicion::Unaware);
        c.close("the meter never goes negative", guard.detection, 0.0, 1e-9);

        let mut listener = Guard::new(Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 90.0, 10.0);
        listener.hear(3.0, Stance::Sprint.noise_radius());
        c.close("noise inside the radius adds suspicion", listener.detection, 0.15, 1e-9);
        listener.hear(20.0, 9.0);
        c.close("noise outside the radius is ignored", listener.detection, 0.15, 1e-9);
        c.eq_str("noise makes the guard curious", listener.state.label(), "curious");

        let mut blinded = Guard::new(guard_pos, Vec2::new(1.0, 0.0), 60.0, 4.0);
        blinded.sense(&grid, hidden, 1.0, Stance::Sprint, 0.0, 1.0);
        c.close("targets beyond range are not seen", blinded.detection, 0.0, 1e-9);
        c.eq_str("thresholds map the meter", suspicion_for(0.9).label(), "alerted");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&StealthFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn sight_needs_cone_range_and_clear_line() {
        let mut grid = Grid::new(8, 8);
        grid.set_wall(4, 3, true);
        let guard = Guard::new(Vec2::new(1.5, 3.5), Vec2::new(1.0, 0.0), 90.0, 6.0);
        assert!(guard.in_cone(Vec2::new(3.5, 3.5)));
        assert!(!guard.in_cone(Vec2::new(1.5, 1.5)));
        assert!(!grid.line_of_sight(Vec2::new(1.5, 3.5), Vec2::new(6.5, 3.5)));
        assert!(grid.line_of_sight(Vec2::new(1.5, 3.5), Vec2::new(3.5, 3.5)));
        assert!(!guard.has_eye_contact(&grid, Vec2::new(6.5, 3.5)));
    }

    #[test]
    fn detection_rises_fast_and_decays_slower() {
        let grid = Grid::new(10, 10);
        let target = Vec2::new(4.5, 4.5);
        let mut guard = Guard::new(Vec2::new(1.5, 4.5), Vec2::new(1.0, 0.0), 90.0, 10.0);
        guard.sense(&grid, target, 1.0, Stance::Stand, 0.0, 0.4);
        assert!(guard.detection > 0.5);
        let peak = guard.detection;
        guard.sense(&grid, Vec2::new(1.5, 9.5), 1.0, Stance::Stand, 0.0, 0.4);
        assert!(guard.detection < peak);
    }

    #[test]
    fn thresholds_are_ordered() {
        assert_eq!(suspicion_for(0.0), Suspicion::Unaware);
        assert_eq!(suspicion_for(0.2), Suspicion::Curious);
        assert_eq!(suspicion_for(0.5), Suspicion::Suspicious);
        assert_eq!(suspicion_for(1.0), Suspicion::Alerted);
    }
}
