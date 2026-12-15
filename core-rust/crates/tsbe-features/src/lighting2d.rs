//! 2D lighting, ported from `games/render/lighting2d.ts`.
//!
//! Lights are radial with a squared falloff and a hard cut-off at their radius.
//! A segment list provides occlusion by line-of-sight, so a wall casts a shadow
//! without a full shadow-volume pass. The output is a sampled intensity, which
//! the renderer turns into a multiply or additive layer.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug)]
pub struct Light2D {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub intensity: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

fn segment_hits(ax: f64, ay: f64, bx: f64, by: f64, s: &Segment) -> bool {
    let r1x = bx - ax;
    let r1y = by - ay;
    let r2x = s.x2 - s.x1;
    let r2y = s.y2 - s.y1;
    let denom = r1x * r2y - r1y * r2x;
    if denom.abs() < 1e-9 {
        return false;
    }
    let t = ((s.x1 - ax) * r2y - (s.y1 - ay) * r2x) / denom;
    let u = ((s.x1 - ax) * r1y - (s.y1 - ay) * r1x) / denom;
    t > 0.0 && t < 1.0 && (0.0..=1.0).contains(&u)
}

pub fn is_visible(lx: f64, ly: f64, px: f64, py: f64, walls: &[Segment]) -> bool {
    !walls.iter().any(|wall| segment_hits(lx, ly, px, py, wall))
}

/// Falloff shaped so the light fades near the rim instead of ending abruptly.
pub fn falloff(distance: f64, radius: f64) -> f64 {
    if radius <= 0.0 || distance >= radius {
        return 0.0;
    }
    let t = clamp01(distance / radius);
    (1.0 - t) * (1.0 - t)
}

pub struct Lighting2D {
    pub lights: Vec<Light2D>,
    pub walls: Vec<Segment>,
    pub ambient: Rgb,
}

impl Default for Lighting2D {
    fn default() -> Self {
        Lighting2D::new()
    }
}

impl Lighting2D {
    pub fn new() -> Self {
        Lighting2D {
            lights: Vec::new(),
            walls: Vec::new(),
            ambient: Rgb {
                r: 0.06,
                g: 0.08,
                b: 0.12,
            },
        }
    }

    pub fn add(&mut self, light: Light2D) -> usize {
        self.lights.push(light);
        self.lights.len() - 1
    }

    pub fn wall(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        self.walls.push(Segment { x1, y1, x2, y2 });
    }

    /// Accumulated colour at a point, clamped per channel.
    pub fn sample(&self, px: f64, py: f64) -> Rgb {
        let (mut r, mut g, mut b) = (self.ambient.r, self.ambient.g, self.ambient.b);
        for light in &self.lights {
            let d = (px - light.x).hypot(py - light.y);
            if d >= light.radius {
                continue;
            }
            if !is_visible(light.x, light.y, px, py, &self.walls) {
                continue;
            }
            let k = falloff(d, light.radius) * light.intensity;
            r += light.r * k;
            g += light.g * k;
            b += light.b * k;
        }
        Rgb {
            r: clamp01(r),
            g: clamp01(g),
            b: clamp01(b),
        }
    }

    /// Total luminance, handy for shader-free tinting.
    pub fn brightness(&self, px: f64, py: f64) -> f64 {
        let c = self.sample(px, py);
        c.r * 0.299 + c.g * 0.587 + c.b * 0.114
    }
}

pub struct Lighting2dFeature;

impl Feature for Lighting2dFeature {
    fn key(&self) -> &'static str {
        "lighting2d"
    }

    fn name(&self) -> &'static str {
        "Lighting system (2D)"
    }

    fn id(&self) -> u32 {
        9
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Lighting2D.add",
            "wall",
            "sample",
            "brightness",
            "falloff",
            "isVisible",
        ]
    }

    fn run(&self, c: &mut Checks) {
        c.close("light is full strength at the source", falloff(0.0, 100.0), 1.0, 1e-12);
        c.ok(
            "falloff decreases with distance",
            falloff(50.0, 100.0) > falloff(90.0, 100.0),
        );
        c.close("light ends at its radius", falloff(100.0, 100.0), 0.0, 1e-12);
        c.close("beyond the radius is dark", falloff(150.0, 100.0), 0.0, 1e-12);

        let mut scene = Lighting2D::new();
        let torch = scene.add(Light2D {
            x: 0.0,
            y: 0.0,
            radius: 100.0,
            r: 1.0,
            g: 0.9,
            b: 0.6,
            intensity: 1.0,
        });
        c.ok("light is registered", scene.lights[torch].intensity == 1.0);

        let near_sample = scene.sample(10.0, 0.0);
        let far_sample = scene.sample(80.0, 0.0);
        c.ok("near the light is brighter", near_sample.r > far_sample.r);
        c.ok("light adds to ambient", near_sample.r > scene.ambient.r);
        c.ok(
            "channels clamp to 1",
            near_sample.r <= 1.0 && near_sample.g <= 1.0,
        );

        scene.wall(20.0, -50.0, 20.0, 50.0);
        c.ok(
            "wall blocks line of sight",
            !is_visible(0.0, 0.0, 50.0, 0.0, &scene.walls),
        );
        c.ok(
            "wall does not block nearby points",
            is_visible(0.0, 0.0, 10.0, 0.0, &scene.walls),
        );
        let shadowed = scene.sample(50.0, 0.0);
        let mut open = Lighting2D::new();
        open.add(Light2D {
            x: 0.0,
            y: 0.0,
            radius: 100.0,
            r: 1.0,
            g: 0.9,
            b: 0.6,
            intensity: 1.0,
        });
        c.ok("occluded point is darker", shadowed.r < open.sample(50.0, 0.0).r);

        let dark = Lighting2D::new();
        c.close(
            "ambient only",
            dark.brightness(5.0, 5.0),
            0.06 * 0.299 + 0.08 * 0.587 + 0.12 * 0.114,
            1e-6,
        );
        c.ok(
            "brightness follows light",
            scene.brightness(10.0, 0.0) > scene.brightness(50.0, 0.0),
        );
    }
}
