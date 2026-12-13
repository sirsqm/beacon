//! Visual theme and shared colours.

use eframe::egui::{self, Color32};

/// Primary accent colour.
pub(crate) const ACCENT: Color32 = Color32::from_rgb(94, 156, 255);
/// Timeline background.
pub(crate) const TIMELINE_BG: Color32 = Color32::from_rgb(18, 19, 23);
/// Timeline ruler background.
pub(crate) const RULER_BG: Color32 = Color32::from_rgb(27, 29, 35);
/// Alternating track row colours.
pub(crate) const TRACK_ROW_A: Color32 = Color32::from_rgb(23, 25, 30);
pub(crate) const TRACK_ROW_B: Color32 = Color32::from_rgb(27, 29, 35);
/// Track label gutter.
pub(crate) const LABEL_BG: Color32 = Color32::from_rgb(33, 36, 44);
/// Grid lines.
pub(crate) const GRID: Color32 = Color32::from_rgb(48, 52, 62);
/// Primary text.
pub(crate) const TEXT: Color32 = Color32::from_rgb(226, 230, 238);
/// Dimmed text.
pub(crate) const TEXT_DIM: Color32 = Color32::from_rgb(146, 153, 168);
/// Video clip colour.
pub(crate) const VIDEO_CLIP: Color32 = Color32::from_rgb(55, 110, 190);
/// Audio clip colour.
pub(crate) const AUDIO_CLIP: Color32 = Color32::from_rgb(42, 150, 120);
/// Subtitle clip colour.
pub(crate) const SUBTITLE_CLIP: Color32 = Color32::from_rgb(150, 112, 210);

/// Applies the Beacon dark theme.
pub(crate) fn apply(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(20, 21, 25);
    visuals.window_fill = Color32::from_rgb(28, 30, 36);
    visuals.extreme_bg_color = Color32::from_rgb(14, 15, 18);
    visuals.faint_bg_color = Color32::from_rgb(31, 33, 40);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.hyperlink_color = ACCENT;

    let mut style = egui::Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    ctx.set_global_style(style);
}
