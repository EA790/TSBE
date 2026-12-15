//! Hex grid, ported from `games/world/hex.ts`.
//!
//! Axial coordinates (q, r), cube distance, pixel conversion for pointy and flat
//! layouts, and a line drawing that rounds through cube space. Axial is used
//! because it stores two integers and derives the third: saves stay small.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axial {
    pub q: i32,
    pub r: i32,
}

pub const HEX_DIRS: [Axial; 6] = [
    Axial { q: 1, r: 0 },
    Axial { q: 1, r: -1 },
    Axial { q: 0, r: -1 },
    Axial { q: -1, r: 0 },
    Axial { q: -1, r: 1 },
    Axial { q: 0, r: 1 },
];

pub fn hex_add(a: Axial, b: Axial) -> Axial {
    Axial {
        q: a.q + b.q,
        r: a.r + b.r,
    }
}

pub fn hex_equals(a: Axial, b: Axial) -> bool {
    a.q == b.q && a.r == b.r
}

pub fn hex_distance(a: Axial, b: Axial) -> i32 {
    ((a.q - b.q).abs() + (a.r - b.r).abs() + (a.q + a.r - b.q - b.r).abs()) / 2
}

pub fn hex_neighbors(h: Axial) -> Vec<Axial> {
    HEX_DIRS.iter().map(|dir| hex_add(h, *dir)).collect()
}

/// Cubically-rounded fractional axial coordinates.
pub fn hex_round(qf: f64, rf: f64) -> Axial {
    let sf = -qf - rf;
    let mut q = qf.round();
    let mut r = rf.round();
    let s = sf.round();
    let dq = (q - qf).abs();
    let dr = (r - rf).abs();
    let ds = (s - sf).abs();
    if dq > dr && dq > ds {
        q = -r - s;
    } else if dr > ds {
        r = -q - s;
    }
    Axial {
        q: q as i32,
        r: r as i32,
    }
}

pub fn hex_to_pixel(h: Axial, size: f64, pointy: bool) -> (f64, f64) {
    if pointy {
        (
            size * 3.0_f64.sqrt() * (h.q as f64 + h.r as f64 / 2.0),
            size * 1.5 * h.r as f64,
        )
    } else {
        (
            size * 1.5 * h.q as f64,
            size * 3.0_f64.sqrt() * (h.r as f64 + h.q as f64 / 2.0),
        )
    }
}

pub fn pixel_to_hex(x: f64, y: f64, size: f64, pointy: bool) -> Axial {
    if pointy {
        hex_round(
            (3.0_f64.sqrt() / 3.0) * x / size - y / (3.0 * size),
            (2.0 / 3.0) * y / size,
        )
    } else {
        hex_round(
            (2.0 / 3.0) * x / size,
            (3.0_f64.sqrt() / 3.0) * y / size - x / (3.0 * size),
        )
    }
}

/// Every hex exactly `radius` away.
pub fn hex_ring(center: Axial, radius: i32) -> Vec<Axial> {
    if radius <= 0 {
        return vec![center];
    }
    let mut out = Vec::new();
    let start = HEX_DIRS[4];
    let mut h = Axial {
        q: center.q + start.q * radius,
        r: center.r + start.r * radius,
    };
    for side in 0..6 {
        let dir = HEX_DIRS[side];
        for _ in 0..radius {
            out.push(h);
            h = hex_add(h, dir);
        }
    }
    out
}

/// All hexes within `radius`, centre first, then ring by ring.
pub fn hex_spiral(center: Axial, radius: i32) -> Vec<Axial> {
    let mut out = vec![center];
    for r in 1..=radius {
        out.extend(hex_ring(center, r));
    }
    out
}

/// Hexes on the straight line between two hexes.
pub fn hex_line(a: Axial, b: Axial) -> Vec<Axial> {
    let n = hex_distance(a, b);
    if n == 0 {
        return vec![a];
    }
    let mut out = Vec::new();
    for i in 0..=n {
        let t = i as f64 / n as f64;
        out.push(hex_round(
            a.q as f64 + (b.q - a.q) as f64 * t,
            a.r as f64 + (b.r - a.r) as f64 * t,
        ));
    }
    out
}

fn key(h: Axial) -> String {
    format!("{},{}", h.q, h.r)
}

pub struct HexFeature;

impl Feature for HexFeature {
    fn key(&self) -> &'static str {
        "hex"
    }

    fn name(&self) -> &'static str {
        "Hex grid"
    }

    fn id(&self) -> u32 {
        24
    }

    fn group(&self) -> &'static str {
        "world"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "hexDistance",
            "hexNeighbors",
            "hexRing",
            "hexSpiral",
            "hexLine",
            "hexToPixel",
            "pixelToHex",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let origin = Axial { q: 0, r: 0 };
        c.eq_usize("distance along q", hex_distance(origin, Axial { q: 3, r: 0 }) as usize, 3);
        c.eq_usize(
            "distance uses cube coordinates",
            hex_distance(origin, Axial { q: 2, r: -4 }) as usize,
            4,
        );
        c.eq_usize(
            "distance to self is zero",
            hex_distance(Axial { q: 1, r: 1 }, Axial { q: 1, r: 1 }) as usize,
            0,
        );

        let n = hex_neighbors(origin);
        c.eq_usize("six neighbours", n.len(), 6);
        c.ok("neighbours are adjacent", n.iter().all(|h| hex_distance(origin, *h) == 1));
        let distinct: std::collections::HashSet<String> = n.iter().map(|h| key(*h)).collect();
        c.eq_usize("neighbours are distinct", distinct.len(), 6);

        c.ok("ring zero is the centre", hex_ring(origin, 0) == vec![origin]);
        c.eq_usize("ring has 6r cells", hex_ring(origin, 2).len(), 12);
        c.ok(
            "ring cells sit on the radius",
            hex_ring(origin, 2)
                .iter()
                .all(|h| hex_distance(origin, *h) == 2),
        );
        c.eq_usize("spiral covers 1 + 6 + 12", hex_spiral(origin, 2).len(), 19);

        let line = hex_line(origin, Axial { q: 3, r: 0 });
        c.eq_usize("line includes both ends", line.len(), 4);
        c.ok(
            "line is contiguous",
            line.iter()
                .enumerate()
                .all(|(i, h)| i == 0 || hex_distance(line[i - 1], *h) == 1),
        );

        // Pixel conversion round-trips for pointy and flat layouts.
        for pointy in [true, false] {
            for hex in [
                Axial { q: 0, r: 0 },
                Axial { q: 2, r: -1 },
                Axial { q: -3, r: 4 },
            ] {
                let (x, y) = hex_to_pixel(hex, 32.0, pointy);
                let back = pixel_to_hex(x, y, 32.0, pointy);
                c.ok(
                    &format!("round trip {} {},{}", if pointy { "pointy" } else { "flat" }, hex.q, hex.r),
                    hex_equals(back, hex),
                );
            }
        }
        c.close(
            "pointy row spacing",
            hex_to_pixel(Axial { q: 0, r: 2 }, 10.0, true).1,
            30.0,
            1e-9,
        );
        c.close(
            "flat column spacing",
            hex_to_pixel(Axial { q: 2, r: 0 }, 10.0, false).0,
            30.0,
            1e-9,
        );
    }
}
