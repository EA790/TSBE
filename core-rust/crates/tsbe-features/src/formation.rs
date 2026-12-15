//! Formation system, ported from `games/battle/formation.ts`.
//!
//! Places a group into a grid of slots around an origin and returns the bonuses
//! that shape grants. Width matters: a line fights better but moves slower, a
//! column moves fast and fights worse. A disrupted formation loses its bonus.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormationBonus {
    pub attack: f64,
    pub defense: f64,
    pub speed: f64,
}

const fn bonus(attack: f64, defense: f64, speed: f64) -> FormationBonus {
    FormationBonus {
        attack,
        defense,
        speed,
    }
}

pub fn formations(kind: &str) -> FormationBonus {
    match kind {
        "line" => bonus(1.1, 0.9, 0.85),
        "column" => bonus(0.9, 0.95, 1.25),
        "wedge" => bonus(1.2, 0.85, 1.0),
        _ => bonus(1.0, 1.25, 0.8),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotPosition {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct FormationOptions {
    pub origin_x: f64,
    pub origin_y: f64,
    pub spacing_x: f64,
    pub spacing_y: f64,
    pub columns: Option<usize>,
    /// Local x direction, for a formation facing east or west.
    pub facing: f64,
}

impl Default for FormationOptions {
    fn default() -> Self {
        FormationOptions {
            origin_x: 0.0,
            origin_y: 0.0,
            spacing_x: 32.0,
            spacing_y: 40.0,
            columns: None,
            facing: 1.0,
        }
    }
}

/// Slot positions in a block, front row first.
pub fn place_formation(count: usize, kind: &str, options: FormationOptions) -> Vec<SlotPosition> {
    if count == 0 {
        return Vec::new();
    }
    let columns = match kind {
        "column" => 1,
        "line" => count,
        _ => options
            .columns
            .unwrap_or_else(|| (count as f64).sqrt().ceil() as usize),
    };
    let columns = columns.max(1);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let row = i / columns;
        let col = i % columns;
        // Centre each rank around the origin, then step backwards by row.
        let width = columns.min(count - row * columns);
        let lateral =
            (col as f64 - (width as f64 - 1.0) / 2.0) * options.spacing_x * options.facing;
        let depth = row as f64 * options.spacing_y;
        out.push(SlotPosition {
            index: i,
            x: options.origin_x + lateral,
            y: options.origin_y + depth,
            row,
            col,
        });
    }
    out
}

/// Applies morale and disruption to the formation bonus.
pub fn effective_bonus(kind: &str, morale: f64, disrupted: bool) -> FormationBonus {
    if disrupted {
        return bonus(1.0, 1.0, 1.0);
    }
    let base = formations(kind);
    let confidence = clamp(morale / 100.0, 0.0, 1.0);
    FormationBonus {
        attack: 1.0 + (base.attack - 1.0) * confidence,
        defense: 1.0 + (base.defense - 1.0) * confidence,
        speed: 1.0 + (base.speed - 1.0) * confidence,
    }
}

/// True when another unit is close enough to threaten the flank.
pub fn is_flanked(slot: SlotPosition, others: &[SlotPosition], kind: &str, distance: f64) -> bool {
    if kind == "square" {
        return false;
    }
    others.iter().any(|other| {
        other.index != slot.index
            && (other.x - slot.x).abs() <= distance
            && other.y > slot.y
    })
}

/// The formation a commander should pick for the ground.
pub fn suggest_formation(open_ground: bool, under_missiles: bool) -> &'static str {
    if under_missiles {
        return "line";
    }
    if open_ground {
        "wedge"
    } else {
        "column"
    }
}

pub struct FormationFeature;

impl Feature for FormationFeature {
    fn key(&self) -> &'static str {
        "formation"
    }

    fn name(&self) -> &'static str {
        "Formation system"
    }

    fn id(&self) -> u32 {
        36
    }

    fn group(&self) -> &'static str {
        "battle"
    }

    fn api(&self) -> &'static [&'static str] {
        &["placeFormation", "effectiveBonus", "isFlanked", "suggestFormation"]
    }

    fn run(&self, c: &mut Checks) {
        let line = place_formation(6, "line", FormationOptions::default());
        c.eq_usize("every unit gets a slot", line.len(), 6);
        let ranks: std::collections::HashSet<String> =
            line.iter().map(|slot| slot.y.to_string()).collect();
        c.eq_usize("a line is one rank deep", ranks.len(), 1);
        c.close("line is centred on the origin", line[0].x, -80.0, 1e-9);
        c.close("line ends at the far edge", line[5].x, 80.0, 1e-9);

        let column = place_formation(4, "column", FormationOptions::default());
        let files: std::collections::HashSet<String> =
            column.iter().map(|slot| slot.x.to_string()).collect();
        c.eq_usize("a column is one file wide", files.len(), 1);
        c.ok("column steps backward", column[3].y > column[0].y);

        let square = place_formation(
            9,
            "square",
            FormationOptions {
                columns: Some(3),
                ..Default::default()
            },
        );
        c.eq_usize(
            "square front rank",
            square.iter().filter(|slot| slot.row == 0).count(),
            3,
        );
        c.eq_usize(
            "square second rank",
            square.iter().filter(|slot| slot.row == 1).count(),
            3,
        );

        c.eq_usize(
            "no units, no slots",
            place_formation(0, "line", FormationOptions::default()).len(),
            0,
        );
        c.close(
            "facing mirrors the lateral offset",
            place_formation(
                2,
                "wedge",
                FormationOptions {
                    facing: -1.0,
                    ..Default::default()
                },
            )[0]
            .x,
            16.0,
            1e-9,
        );

        let confident = effective_bonus("wedge", 100.0, false);
        c.close("full morale applies the full bonus", confident.attack, 1.2, 1e-9);
        let shaken = effective_bonus("wedge", 40.0, false);
        c.ok("low morale weakens the bonus", shaken.attack < confident.attack);
        c.ok("some bonus survives", shaken.attack > 1.0);
        let broken = effective_bonus("wedge", 100.0, true);
        c.ok(
            "disruption removes all bonuses",
            broken == bonus(1.0, 1.0, 1.0),
        );
        c.ok(
            "column is faster",
            formations("column").speed > formations("line").speed,
        );
        c.ok(
            "square is tougher",
            formations("square").defense > formations("line").defense,
        );

        let slots = place_formation(
            4,
            "line",
            FormationOptions {
                spacing_x: 20.0,
                ..Default::default()
            },
        );
        c.ok(
            "front rank is not flanked by its own line",
            !is_flanked(slots[0], &slots, "line", 36.0),
        );
        let behind = vec![SlotPosition {
            index: 9,
            x: slots[0].x,
            y: 40.0,
            row: 0,
            col: 0,
        }];
        c.ok(
            "a unit behind threatens the flank",
            is_flanked(slots[0], &behind, "line", 36.0),
        );
        c.ok(
            "square cannot be flanked",
            !is_flanked(slots[0], &behind, "square", 36.0),
        );

        c.eq_str(
            "open ground suggests the wedge",
            suggest_formation(true, false),
            "wedge",
        );
        c.eq_str(
            "broken ground suggests the column",
            suggest_formation(false, false),
            "column",
        );
        c.eq_str(
            "missile fire suggests spreading out",
            suggest_formation(true, true),
            "line",
        );
    }
}
