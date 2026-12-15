//! The realm screen's data model.
//!
//! React renders this state; it never computes it. Every number the interface
//! shows — turn, treasury, unrest — is produced here, and every control sends a
//! command back through `apply`. That is the whole UI contract: a JSON surface
//! out, a command name in.
//!
//! The model is deliberately small but real: levying tax fills the treasury and
//! raises unrest, relief spends gold to calm the provinces, and ending a turn
//! collects each province's income.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub struct Province {
    pub id: String,
    pub name: String,
    pub unrest: f64,
    pub income: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    pub turn: u32,
    pub gold: i64,
    pub selected: Option<String>,
    pub menu_open: bool,
    pub provinces: Vec<Province>,
    pub log: Vec<String>,
}

impl Default for UiState {
    fn default() -> Self {
        UiState::new()
    }
}

impl UiState {
    pub fn new() -> UiState {
        UiState {
            turn: 1,
            gold: 180,
            selected: Some("ashur".into()),
            menu_open: false,
            provinces: vec![
                Province { id: "ashur".into(), name: "Ashur".into(), unrest: 8.0, income: 40 },
                Province { id: "uruk".into(), name: "Uruk".into(), unrest: 22.0, income: 30 },
                Province { id: "nineveh".into(), name: "Nineveh".into(), unrest: 41.0, income: 35 },
            ],
            log: vec!["The court assembles.".into()],
        }
    }

    fn find(&self, id: &str) -> Option<&Province> {
        self.provinces.iter().find(|province| province.id == id)
    }

    /// Applies one command from the interface.
    ///
    /// `arg` is the command's payload: a province id, a number as text, or empty.
    /// An unknown id is an error rather than a silent no-op, because a stale
    /// interface should be told its data moved.
    pub fn apply(&mut self, command: &str, arg: &str) -> Result<(), String> {
        match command {
            "end-turn" => {
                self.turn += 1;
                let income: i64 = self.provinces.iter().map(|province| province.income).sum();
                self.gold += income;
                for province in &mut self.provinces {
                    province.unrest = (province.unrest + 1.5).min(100.0);
                }
                self.push(format!("Turn {}: the harvest yields {income} gold.", self.turn));
            }
            "levy" => {
                self.gold += 60;
                for province in &mut self.provinces {
                    province.unrest = (province.unrest + 8.0).min(100.0);
                }
                self.push("A levy is collected; the provinces murmur.".into());
            }
            "relieve" => {
                if self.gold < 40 {
                    return Err("relief needs 40 gold".into());
                }
                self.gold -= 40;
                for province in &mut self.provinces {
                    province.unrest = (province.unrest - 10.0).max(0.0);
                }
                self.push("Grain is distributed; unrest falls.".into());
            }
            "select" => {
                let province = self
                    .find(arg)
                    .ok_or_else(|| format!("unknown province {arg}"))?;
                let (id, name) = (province.id.clone(), province.name.clone());
                self.selected = Some(id);
                self.push(format!("The court turns to {name}."));
            }
            "menu" => {
                self.menu_open = !self.menu_open;
                self.push(if self.menu_open {
                    "The menu opens.".into()
                } else {
                    "The menu closes.".into()
                });
            }
            other => return Err(format!("unknown command {other}")),
        }
        Ok(())
    }

    fn push(&mut self, message: String) {
        self.log.push(message);
        if self.log.len() > 8 {
            self.log.remove(0);
        }
    }

    /// The complete surface, as JSON. No serde, so the wasm bundle stays small.
    pub fn surface_json(&self) -> String {
        let mut out = String::with_capacity(512);
        let _ = write!(
            out,
            "{{\"turn\":{},\"gold\":{},\"menu\":{},\"selected\":{},\"provinces\":[",
            self.turn,
            self.gold,
            self.menu_open,
            match &self.selected {
                Some(id) => json_string(id),
                None => "null".into(),
            }
        );
        for (index, province) in self.provinces.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"id\":{},\"name\":{},\"unrest\":{:.1},\"income\":{}}}",
                json_string(&province.id),
                json_string(&province.name),
                province.unrest,
                province.income
            );
        }
        out.push_str("],\"log\":[");
        for (index, line) in self.log.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(line));
        }
        out.push_str("]}");
        out
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_collects_income_and_raises_unrest() {
        let mut state = UiState::new();
        let before = state.gold;
        state.apply("end-turn", "").unwrap();
        assert_eq!(state.turn, 2);
        assert_eq!(state.gold, before + 105);
        assert!(state.provinces[0].unrest > 8.0);
    }

    #[test]
    fn relief_needs_gold_and_calms_the_realm() {
        let mut state = UiState::new();
        state.apply("relieve", "").unwrap();
        assert_eq!(state.gold, 140);
        assert!(state.provinces[1].unrest < 22.0);
        state.gold = 0;
        assert!(state.apply("relieve", "").is_err());
    }

    #[test]
    fn selecting_an_unknown_province_is_an_error() {
        let mut state = UiState::new();
        assert!(state.apply("select", "nowhere").is_err());
        state.apply("select", "uruk").unwrap();
        assert_eq!(state.selected.as_deref(), Some("uruk"));
    }

    #[test]
    fn the_surface_carries_every_field_the_react_view_needs() {
        let json = UiState::new().surface_json();
        assert!(json.contains("\"turn\":1"));
        assert!(json.contains("\"provinces\":[{"));
        assert!(json.contains("\"name\":\"Ashur\""));
        assert!(json.contains("\"log\":["));
        assert!(json.ends_with("]}"));
    }
}
