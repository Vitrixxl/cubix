//! The surfaces over the ground (the panels, the bars, the drawers, menus and dialogs): plain, their colour, a
//! hairline, a short shadow.
use crate::theme::{Color, fade, is_dark, shade};
use egui::epaint::{CornerRadius, Shadow, Stroke, StrokeKind};
use egui::{Painter, Rect};

/// How a surface looks: its colour, its corners, and how high it floats (its shadow's strength and blur).
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub fill: Color,
    pub radius: f32,
    pub shadow: f32,
    pub blur: f32,
}

pub fn radius(r: f32) -> CornerRadius { CornerRadius::same(r.round().clamp(0.0, 255.0) as u8) }

/// Draws a surface of `material` at `rect`, faded by `opacity`: its shadow under it, its fill, a hairline around it.
pub fn draw_surface(painter: &Painter, material: &Material, rect: Rect, opacity: f32) {
    if opacity <= 0.001 { return }
    let (edge, strength) = (crate::theme::glass_edge(), material.shadow * if is_dark() { 1.5 } else { 0.4 });
    let r = radius(material.radius.min(rect.height() / 2.0));
    let shadow = Shadow { offset: [0, (material.blur * 0.25).max(1.0) as i8], blur: material.blur.min(255.0) as u8, spread: 0, color: fade(shade(), strength.min(0.5) * opacity).into() };
    painter.add(shadow.as_shape(rect, r));
    painter.rect(rect, r, fade(material.fill, opacity), Stroke::new(if edge.a > 0.0 { 1.0 } else { 0.0 }, fade(edge, opacity)), StrokeKind::Inside);
}

/// A rounded fill, the one shape most of the app is made of.
pub fn fill(painter: &Painter, rect: Rect, r: f32, colour: Color) {
    if colour.a > 0.001 { painter.rect_filled(rect, radius(r.min(rect.height() / 2.0).min(rect.width() / 2.0)), colour); }
}

/// A rounded fill with a hairline around it.
pub fn boxed(painter: &Painter, rect: Rect, r: f32, colour: Color, edge: Color) {
    painter.rect(rect, radius(r.min(rect.height() / 2.0)), colour, Stroke::new(1.0, edge), StrokeKind::Inside);
}
