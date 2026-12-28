//! The puzzle menu: the puzzle, how it is solved and what scrambles it gets.
use crate::icon;
use crate::kit::{self, phone, tool_size};
use crate::press::{Bit, Look, W, press};
use crate::theme::*;
use egui::Ui;
use qbix_core::puzzles::{self, Context};
use qbix_core::t;

/// The button that opens the menu, naming what is chosen; true when pressed.
pub fn button(ui: &mut Ui, label: String, open: bool, a: f32) -> bool { button_of(ui, label, open, a, phone()) }

/// The same in the title's place, on a phone too.
pub fn title(ui: &mut Ui, label: String, open: bool, a: f32) -> bool { button_of(ui, label, open, a, false) }

fn button_of(ui: &mut Ui, label: String, open: bool, a: f32, phone: bool) -> bool {
    // On a phone it sits under the thumb and its menu rises: a filled chip, its chevron pointing up.
    let bits = vec![Bit::Text(label, if phone { 14.0 } else { 16.0 }, 600, fade(ink(), a)), Bit::Icon(if open != phone { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 15.0, fade(ink3(), a))];
    press(if phone { Look::Soft } else { Look::Ghost }, bits).height(tool_size().min(if phone { 44.0 } else { 40.0 })).padding(if phone { 16.0 } else { 8.0 }, 0.0).spacing(6.0).opacity(a).show(ui).clicked()
}

/// The menu, `width` wide (all the room given when `None`); the context chosen, if one was.
pub fn menu(ui: &mut Ui, current: &Context, width: Option<f32>) -> Option<Context> {
    let mut picked = None;
    egui::Frame::new().inner_margin(8).show(ui, |ui| {
        if let Some(w) = width { ui.set_width(w) }
        ui.spacing_mut().item_spacing.y = 10.0;
        kit::label(ui, t("Puzzle"));
        let all: Vec<&puzzles::Puzzle> = puzzles::puzzles().iter().collect();
        let cols = 3;
        let per = all.len().div_ceil(cols);
        ui.columns(cols, |columns| {
            for (c, col) in columns.iter_mut().enumerate() {
                col.spacing_mut().item_spacing.y = 2.0;
                for p in all.iter().skip(c * per).take(per) {
                    let on = p.id == current.puzzle;
                    let mut bits = vec![Bit::Text(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill];
                    // Its fill tells it already: a name too long for both has the room of the mark.
                    if crate::press::width(col, &t(&p.label), 14.0, 600) + 43.0 <= col.available_width() { bits.push(Bit::Icon(icon::CHECK, 15.0, if on { ink() } else { fade(ink(), 0.0) })) }
                    if press(Look::Tab { on }, bits).width(W::Fill).height(36.0).padding(10.0, 0.0).show(col).clicked() {
                        let mut next = current.clone();
                        next.puzzle = p.id.clone();
                        if !puzzles::modes_of(&p.id).contains(&next.solve_mode.as_str()) { next.solve_mode = "standard".into() }
                        if !qbix_core::scramble::timer_types(&p.id, &next.solve_mode).contains(&next.scramble_type) { next.scramble_type = "normal".into() }
                        picked = Some(next);
                    }
                }
            }
        });
        // Those of another puzzle take the place of its own, the menu as tall as it needs all along.
        let modes = puzzles::modes_of(&current.puzzle);
        crate::swap::fold(ui, "picker-ways", &current.puzzle, |ui| if modes.len() > 1 {
            ui.spacing_mut().item_spacing.y = 10.0;
            kit::label(ui, t("Way of solving"));
            let items: Vec<(String, bool)> = modes.iter().map(|m| (t(puzzles::mode_label(m)), *m == current.solve_mode)).collect();
            if let Some(i) = kit::pills(ui, &items) {
                let mut next = current.clone();
                next.solve_mode = modes[i].to_string();
                if !qbix_core::scramble::timer_types(&next.puzzle, modes[i]).contains(&next.scramble_type) { next.scramble_type = "normal".into() }
                picked = Some(next);
            }
        });
        let types = qbix_core::scramble::timer_types(&current.puzzle, &current.solve_mode);
        crate::swap::fold(ui, "picker-scrambles", (&current.puzzle, &current.solve_mode), |ui| if types.len() > 1 {
            ui.spacing_mut().item_spacing.y = 10.0;
            kit::label(ui, t("Scrambles"));
            let items: Vec<(String, bool)> = types.iter().map(|s| (puzzles::scramble_label(s), *s == current.scramble_type)).collect();
            if let Some(i) = kit::pills(ui, &items) {
                let mut next = current.clone();
                next.scramble_type = types[i].clone();
                picked = Some(next);
            }
        });
    });
    picked
}
