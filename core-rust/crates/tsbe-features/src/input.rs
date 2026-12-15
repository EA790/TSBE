//! Input manager, ported from `games/core/input.ts`.
//!
//! One action map for keyboard, pointer and gamepad. Gameplay asks `held`,
//! `pressed` or `axis`; it never asks which device was used. Edge state is
//! cleared by `end_frame`, which the host calls once per rendered frame.

use std::collections::{HashMap, HashSet};
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, Default)]
pub struct GamepadState {
    pub buttons: HashMap<String, bool>,
    pub axes: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stick {
    X,
    Y,
}

pub struct InputManager {
    bindings: Vec<(String, Vec<String>)>,
    down: HashSet<String>,
    pressed_this_frame: HashSet<String>,
    virtual_down: HashSet<String>,
    virtual_pressed: HashSet<String>,
    pad: GamepadState,
    /// Radial deadzone for analog sticks.
    pub deadzone: f64,
}

impl Default for InputManager {
    fn default() -> Self {
        InputManager::new()
    }
}

impl InputManager {
    pub fn new() -> Self {
        InputManager {
            bindings: Vec::new(),
            down: HashSet::new(),
            pressed_this_frame: HashSet::new(),
            virtual_down: HashSet::new(),
            virtual_pressed: HashSet::new(),
            pad: GamepadState::default(),
            deadzone: 0.22,
        }
    }

    pub fn bind(&mut self, action: &str, codes: &[&str]) {
        if let Some((_, set)) = self.bindings.iter_mut().find(|(name, _)| name == action) {
            for code in codes {
                if !set.iter().any(|seen| seen == code) {
                    set.push((*code).to_string());
                }
            }
        } else {
            self.bindings.push((
                action.to_string(),
                codes.iter().map(|code| (*code).to_string()).collect(),
            ));
        }
    }

    /// Key down/up from the host's keyboard listener.
    pub fn key(&mut self, code: &str, down: bool) {
        if down {
            if !self.down.contains(code) {
                self.pressed_this_frame.insert(code.to_string());
            }
            self.down.insert(code.to_string());
        } else {
            self.down.remove(code);
        }
    }

    /// A virtual on-screen button (touch controls) by action name.
    pub fn virtual_button(&mut self, action: &str, down: bool) {
        if down {
            if !self.virtual_down.contains(action) {
                self.virtual_pressed.insert(action.to_string());
            }
            self.virtual_down.insert(action.to_string());
        } else {
            self.virtual_down.remove(action);
        }
    }

    /// Replaces the pad snapshot; the host polls `navigator.getGamepads`.
    pub fn gamepad(&mut self, state: GamepadState) {
        for (button, is_down) in &state.buttons {
            if *is_down && !self.pad.buttons.get(button).copied().unwrap_or(false) {
                self.virtual_pressed.insert(format!("pad:{button}"));
            }
        }
        self.pad = state;
    }

    pub fn held(&self, action_or_code: &str) -> bool {
        if self.virtual_down.contains(action_or_code) {
            return true;
        }
        if self.pad.buttons.get(action_or_code).copied().unwrap_or(false) {
            return true;
        }
        self.bindings
            .iter()
            .find(|(name, _)| name == action_or_code)
            .map(|(_, codes)| codes.iter().any(|code| self.down.contains(code)))
            .unwrap_or(false)
    }

    pub fn pressed(&self, action_or_code: &str) -> bool {
        if self.virtual_pressed.contains(action_or_code)
            || self
                .virtual_pressed
                .contains(&format!("pad:{action_or_code}"))
        {
            return true;
        }
        self.bindings
            .iter()
            .find(|(name, _)| name == action_or_code)
            .map(|(_, codes)| codes.iter().any(|code| self.pressed_this_frame.contains(code)))
            .unwrap_or(false)
    }

    /// Analog value in `[-1, 1]`: stick first, then opposing keys.
    pub fn axis(&self, negative: &str, positive: &str, stick: Stick) -> f64 {
        let raw = match stick {
            Stick::X => self.pad.axes.0,
            Stick::Y => self.pad.axes.1,
        };
        if raw.abs() > self.deadzone {
            return self.apply_deadzone(raw);
        }
        (if self.held(positive) { 1.0 } else { 0.0 }) - (if self.held(negative) { 1.0 } else { 0.0 })
    }

    fn apply_deadzone(&self, value: f64) -> f64 {
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        sign * ((value.abs() - self.deadzone) / (1.0 - self.deadzone)).min(1.0)
    }

    /// Clears one-frame state. Call after the scene has read input.
    pub fn end_frame(&mut self) {
        self.pressed_this_frame.clear();
        self.virtual_pressed.clear();
    }

    /// Drops every held key, e.g. when the window loses focus.
    pub fn release_all(&mut self) {
        self.down.clear();
        self.virtual_down.clear();
        self.pad = GamepadState::default();
    }
}

pub struct InputFeature;

impl Feature for InputFeature {
    fn key(&self) -> &'static str {
        "input"
    }

    fn name(&self) -> &'static str {
        "Input manager (touch, keyboard, gamepad)"
    }

    fn id(&self) -> u32 {
        2
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "InputManager.bind",
            "key",
            "virtual",
            "gamepad",
            "held",
            "pressed",
            "axis",
            "endFrame",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut input = InputManager::new();
        input.bind("left", &["ArrowLeft", "KeyA"]);
        input.bind("right", &["ArrowRight", "KeyD"]);

        c.ok("starts released", !input.held("left"));
        input.key("KeyA", true);
        c.ok("second binding holds", input.held("left"));
        c.ok("press edge is visible", input.pressed("left"));
        input.end_frame();
        c.ok("hold survives the frame", input.held("left"));
        c.ok("press edge clears", !input.pressed("left"));
        input.key("KeyA", false);
        c.ok("release clears hold", !input.held("left"));

        input.virtual_button("right", true);
        c.ok("virtual button presses", input.held("right") && input.pressed("right"));
        input.end_frame();
        c.ok(
            "virtual press edge clears",
            input.held("right") && !input.pressed("right"),
        );

        input.release_all();
        let mut buttons = HashMap::new();
        buttons.insert("jump".to_string(), true);
        input.gamepad(GamepadState {
            buttons,
            axes: (0.62, 0.0),
        });
        c.ok("gamepad button maps to action", input.held("jump"));
        c.ok("gamepad press edge", input.pressed("jump"));
        c.close(
            "stick rescales past deadzone",
            input.axis("left", "right", Stick::X),
            (0.62 - 0.22) / 0.78,
            1e-9,
        );
        input.gamepad(GamepadState {
            buttons: HashMap::new(),
            axes: (0.1, 0.0),
        });
        c.close("inside deadzone reads zero", input.axis("left", "right", Stick::X), 0.0, 1e-9);
        input.key("KeyD", true);
        c.close("keyboard fallback", input.axis("left", "right", Stick::X), 1.0, 1e-9);
        input.gamepad(GamepadState {
            buttons: HashMap::new(),
            axes: (0.0, -0.7),
        });
        c.close(
            "vertical stick",
            input.axis("down", "up", Stick::Y),
            (-0.7 + 0.22) / 0.78,
            1e-9,
        );

        input.release_all();
        c.ok("releaseAll drops everything", !input.held("right"));
    }
}
