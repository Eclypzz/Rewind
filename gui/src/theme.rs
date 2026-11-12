//! Les couleurs et le style de l'application : un thème sombre et doux.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const BACKGROUND: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x2e);
pub const PANEL: Color32 = Color32::from_rgb(0x18, 0x18, 0x25);
pub const SURFACE: Color32 = Color32::from_rgb(0x31, 0x32, 0x44);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x45, 0x47, 0x5a);
pub const TEXT: Color32 = Color32::from_rgb(0xcd, 0xd6, 0xf4);
pub const DIM: Color32 = Color32::from_rgb(0x7f, 0x84, 0x9c);
pub const BLUE: Color32 = Color32::from_rgb(0x89, 0xb4, 0xfa);
pub const GREEN: Color32 = Color32::from_rgb(0xa6, 0xe3, 0xa1);
pub const YELLOW: Color32 = Color32::from_rgb(0xf9, 0xe2, 0xaf);
pub const RED: Color32 = Color32::from_rgb(0xf3, 0x8b, 0xa8);
pub const MAUVE: Color32 = Color32::from_rgb(0xcb, 0xa6, 0xf7);
pub const TEAL: Color32 = Color32::from_rgb(0x94, 0xe2, 0xd5);

/// Applique le thème à toute l'application.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = PANEL;
    visuals.override_text_color = Some(TEXT);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0_f32, SURFACE_HOVER);
    visuals.selection.bg_fill = BLUE.gamma_multiply(0.35);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.corner_radius = CornerRadius::same(8);
    }
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        // Les transitions intégrées d'egui (survol des boutons, menus) un peu plus
        // lentes que par défaut (1/12 s) : plus douces à l'œil.
        style.animation_time = 0.15;
    });
}
