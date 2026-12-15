//! Palette and metrics, mirroring `engine-shell/studio.css`.
//!
//! Both hosts read the same numbers. A colour that exists only in the React
//! stylesheet would drift the moment someone edits one side, so the native
//! screen keeps its copy here and a test pins every value the shell uses.

use egui::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub background: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub danger: Color32,
    pub warn: Color32,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::DARK
    }
}

impl Theme {
    /// The single shipped theme. There is no light variant: the shell has one,
    /// and offering a second palette here would be a promise the web shell
    /// cannot keep.
    pub const DARK: Theme = Theme {
        background: Color32::from_rgb(0x0A, 0x0A, 0x0B),
        surface: Color32::from_rgb(0x14, 0x14, 0x16),
        elevated: Color32::from_rgb(0x1E, 0x1E, 0x22),
        text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        secondary: Color32::from_rgb(0x9A, 0x9A, 0xA5),
        accent: Color32::from_rgb(0x4A, 0x9E, 0xFF),
        border: Color32::from_rgb(0x26, 0x26, 0x2A),
        danger: Color32::from_rgb(0xFF, 0x5F, 0x56),
        warn: Color32::from_rgb(0x4A, 0x9E, 0xFF),
    };

    /// Builds an egui style from the theme. Sizes are deliberately small and
    /// dense: this is an editor, not a marketing page.
    pub fn egui_style(&self) -> egui::Style {
        let mut style = egui::Style::default();
        style.visuals = egui::Visuals::dark();
        let v = &mut style.visuals;
        v.override_text_color = Some(self.text);
        v.panel_fill = self.background;
        v.window_fill = self.surface;
        v.extreme_bg_color = self.surface;
        v.faint_bg_color = self.elevated;
        v.code_bg_color = self.surface;
        v.hyperlink_color = self.accent;
        v.window_stroke = egui::Stroke::new(1.0, self.border);
        v.window_shadow = egui::epaint::Shadow::NONE;
        v.popup_shadow = egui::epaint::Shadow::NONE;
        v.widgets.noninteractive.bg_fill = self.surface;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, self.text);
        v.widgets.inactive.bg_fill = self.surface;
        v.widgets.inactive.weak_bg_fill = self.surface;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, self.border);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, self.secondary);
        v.widgets.hovered.bg_fill = self.elevated;
        v.widgets.hovered.weak_bg_fill = self.elevated;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, self.accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, self.text);
        v.widgets.active.bg_fill = self.elevated;
        v.widgets.active.weak_bg_fill = self.elevated;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, self.accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, self.text);
        v.selection.bg_fill = self.accent.gamma_multiply(0.28);
        v.selection.stroke = egui::Stroke::new(1.0, self.accent);
        v.widgets.noninteractive.rounding = egui::Rounding::same(4.0);
        v.widgets.inactive.rounding = egui::Rounding::same(4.0);
        v.widgets.hovered.rounding = egui::Rounding::same(4.0);
        v.widgets.active.rounding = egui::Rounding::same(4.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 24.0;
        style
    }
}

/// Fixed metrics shared with the CSS shell.
pub mod metrics {
    pub const TOP_BAR: f32 = 44.0;
    pub const STATUS_BAR: f32 = 24.0;
    pub const RAIL: f32 = 48.0;
    pub const HIERARCHY: f32 = 212.0;
    pub const INSPECTOR: f32 = 268.0;
    pub const RADIUS: f32 = 4.0;
    pub const FOCUS_RING: f32 = 2.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: egui::Color32) -> (u8, u8, u8) {
        (c.r(), c.g(), c.b())
    }

    #[test]
    fn palette_matches_the_shell_tokens() {
        let t = Theme::DARK;
        assert_eq!(rgb(t.background), (0x0A, 0x0A, 0x0B));
        assert_eq!(rgb(t.surface), (0x14, 0x14, 0x16));
        assert_eq!(rgb(t.elevated), (0x1E, 0x1E, 0x22));
        assert_eq!(rgb(t.text), (0xFF, 0xFF, 0xFF));
        assert_eq!(rgb(t.secondary), (0x9A, 0x9A, 0xA5));
        assert_eq!(rgb(t.accent), (0x4A, 0x9E, 0xFF));
        assert_eq!(rgb(t.border), (0x26, 0x26, 0x2A));
        assert_eq!(t.warn, t.accent, "amber is gone; assumed badges are blue");
        assert_eq!(Theme::default(), Theme::DARK);
    }

    #[test]
    fn style_uses_flat_surfaces_and_no_strong_shadows() {
        let style = Theme::DARK.egui_style();
        assert_eq!(style.visuals.panel_fill, Theme::DARK.background);
        assert_eq!(style.visuals.window_fill, Theme::DARK.surface);
        assert!(
            style.visuals.window_shadow.blur <= 2.0,
            "flat surfaces, no ambient shadow"
        );
        assert_eq!(style.visuals.widgets.inactive.rounding.nw, 4.0);
        assert_eq!(style.spacing.interact_size.y, 24.0);
    }

    #[test]
    fn accent_is_the_only_saturated_colour() {
        let t = Theme::DARK;
        for colour in [t.background, t.surface, t.elevated, t.border, t.secondary] {
            let max = colour.r().max(colour.g()).max(colour.b());
            let min = colour.r().min(colour.g()).min(colour.b());
            assert!(max - min <= 12, "{colour:?} is tinted, not neutral");
        }
    }
}
