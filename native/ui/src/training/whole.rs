//! A phone's training pressed anywhere, a recognition or an algorithm done again and again: all of it lies on the ground.
//! A block of colour under the time would look like what there is to press. The time stands low, and the room under it is
//! never left empty: the last times while one runs, then the case, its algorithm and what is next.
use super::evolution::{Stood, stand};
use super::*;

/// The room under the time, down to the page's foot: what is told, then a line of what is next.
const UNDER: f32 = 148.0;
const ROW: f32 = 44.0;
/// A line of what to do, with what keeps it from the last times.
const LINE: f32 = 34.0;
/// How tall digits are, of their size.
const TALL: f32 = 0.74;

/// The time of a training pressed anywhere, and what stands at the right of its line.
pub(super) struct Time {
    pub digits: String,
    pub running: bool,
    /// Out of how many, beside it.
    pub of: Option<String>,
    pub change: Option<(String, fn() -> Color)>,
    /// What all of it is about: another one, and it changes whole.
    pub key: u64,
}

impl Page {
    /// Whether what runs is pressed anywhere and has nothing else to press, on a phone, upright or on its side.
    pub(super) fn whole(&self, ctx: &Ctx) -> bool { (ctx.phone || Self::low(ctx)) && !self.recap && matches!(self.acts(ctx), Kind::Recognition | Kind::CatchUp) }

    /// The bar that says when the next case comes, where it comes by itself.
    fn whole_bar(&self, ctx: &Ctx) -> f32 { if self.acts(ctx) == Kind::Recognition && Self::seconds(ctx) > 0 { 14.0 } else { 0.0 } }

    /// How high the time's head stands over the page's foot.
    pub(super) fn whole_rest(&self, ctx: &Ctx) -> f32 { self.whole_bar(ctx) + UNDER + self.digits(ctx) * TALL }

    /// Where its case is drawn in `room`, over the time at `edge`, and where the rest stands: on a phone on its side, the one
    /// beside the other.
    pub(super) fn whole_rooms(&self, ctx: &Ctx, room: Rect, edge: f32) -> (Rect, Rect) {
        if ctx.phone { return (Rect::from_min_max(pos2(room.left(), room.top() + 8.0), pos2(room.right(), edge - 14.0)), room) }
        let (left, right) = room.split_left_right_at_fraction(0.5);
        (left.with_max_x(left.right() - 20.0), Rect::from_center_size(right.center(), vec2(right.width(), self.whole_rest(ctx).min(right.height()))))
    }

    /// Draws the time, and answers the rooms under it: what is told, then what is next.
    fn whole_time(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, time: Time) -> (Rect, Rect) {
        let (full, foot) = (self.digits(ctx), room.bottom() - self.whole_bar(ctx));
        let size = full.min(100.0 * room.width() / kit::digits_width(ui, &time.digits, 100.0, time.running).max(1.0));
        let y = foot - UNDER - full * TALL / 2.0;
        swap(ui, "digits", time.key, y, self.cuts(), |ui| {
            kit::digits(ui, pos2(room.left(), y), &time.digits, size, time.running, ink);
            let (end, line) = (room.left() + kit::digits_width(ui, &time.digits, size, time.running), y + size * TALL / 2.0 + 4.0);
            if let Some(of) = &time.of { crate::press::label_at(ui.painter(), pos2(end + 10.0, line), egui::Align2::LEFT_BOTTOM, of, 28.0, 600, ink3()); }
            if let Some((by, colour)) = time.change.as_ref().filter(|_| end + 120.0 < room.right()) { crate::press::label_at(ui.painter(), pos2(room.right(), line), egui::Align2::RIGHT_BOTTOM, by, 21.0, 600, colour()); }
        });
        let row = Rect::from_min_max(pos2(room.left(), foot - ROW), pos2(room.right(), foot));
        (Rect::from_min_max(pos2(room.left(), foot - UNDER + 12.0), pos2(room.right(), row.top() - 8.0)), row)
    }

    /// A case told in the middle of `r`: its name, and its algorithm on two lines at most.
    fn whole_named(ui: &mut Ui, r: Rect, name: String, alg: String) {
        let laid = |size: f32| crate::press::galley(ui, alg.clone(), size, 600, ink(), r.width());
        let size = (15..=22).rev().map(|n| n as f32).find(|n| laid(*n).rows.len() <= 2).unwrap_or(15.0);
        let tall = crate::press::galley(ui, name.clone(), 18.0, 600, ink(), r.width()).size().y + 4.0 + laid(size).size().y;
        let at = Rect::from_min_max(pos2(r.left(), (r.center().y - tall / 2.0).max(r.top())), r.max);
        kit::place(ui, at, Align::Min, |ui| Self::named_in(ui, name, alg, size));
    }

    /// Recognition: under the time that runs, the last cases recognised; once answered, or from the start where that is asked
    /// for, the case, and what says it missed.
    pub(super) fn whole_recog(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, c: &Case, time: Time, hint: Option<String>, out: &mut Vec<Msg>) {
        let (key, check) = (time.key, Self::check(ctx));
        let (told, row) = self.whole_time(ui, ctx, room, time);
        swap(ui, "words", key, told.top(), self.cuts(), |ui| {
            if self.revealed || (check == Check::Before && hint.is_some()) {
                Self::whole_named(ui, told, format!("{}{}", c.said(), c.detail().map_or_else(String::new, |d| format!(" · {}", qbix_core::i18n::said(d)))), Self::alg_of(ctx, c));
                self.whole_next(ui, row, hint, out);
            } else if let Some(hint) = hint {
                crate::press::label_at(ui.painter(), told.min, egui::Align2::LEFT_TOP, hint, 15.0, 500, ink2());
                // Nothing shows after it: what says it missed is there as it runs.
                let end = if check == Check::Never { self.whole_missed(ui, row, out).left() - 12.0 } else { row.right() };
                self.lately(ui, ctx, Rect::from_min_max(pos2(told.left(), told.top() + LINE), pos2(end, row.bottom())), false);
            } else {
                kit::place(ui, told, Align::Min, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    tx(ui, t("Set the case up on your cube"), 15.0, 500, ink2());
                    tx(ui, self.scramble.clone(), 20.0, 600, ink());
                });
            }
        });
        // The next one comes by itself, once this has run out.
        if self.revealed && self.whole_bar(ctx) > 0.0 {
            let left = 1.0 - (self.now - self.answered_at).as_secs_f32() / Self::pause(ctx).as_secs_f32().max(0.01);
            let bar = Rect::from_min_max(pos2(room.left(), room.bottom() - 4.0), room.max);
            crate::surface::fill(ui.painter(), bar, 2.0, track());
            crate::surface::fill(ui.painter(), bar.with_max_x(bar.left() + bar.width() * left.clamp(0.0, 1.0)), 2.0, acc());
        }
    }

    /// What a press anywhere does now and, at the end of its line, what says the case was missed.
    fn whole_next(&self, ui: &mut Ui, row: Rect, hint: Option<String>, out: &mut Vec<Msg>) {
        let button = self.whole_missed(ui, row, out);
        if let Some(hint) = hint {
            let g = crate::press::galley(ui, hint, 15.0, 600, acc_ink(), button.left() - 12.0 - row.left());
            ui.painter().galley(pos2(row.left(), row.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
        }
    }

    fn whole_missed(&self, ui: &mut Ui, row: Rect, out: &mut Vec<Msg>) -> Rect {
        let missed = self.tried.and_then(|i| self.tries.get(i)).is_some_and(|x| x.2);
        let size = vec2((crate::press::width(ui, &t("Missed"), 14.0, 600) + 36.0).max(88.0), ROW);
        let button = Rect::from_min_size(row.max - size, size);
        if press(if missed { Look::Primary } else { Look::Soft }, vec![Bit::Text(t("Missed"), 14.0, 600, if missed { on_acc() } else { ink() })]).padding(0.0, 0.0).id("missed").show_at(ui, button).clicked() { out.push(Msg::Missed) }
        button
    }

    /// The last cases recognised, those of the trainings before too: how long each took, and which it was. `lying` on the
    /// page's colour, they are in its shades.
    pub(super) fn lately(&self, ui: &Ui, ctx: &Ctx, r: Rect, lying: bool) {
        // The first one begins on the margin.
        let r = r.with_min_x(r.left() - 8.0);
        let n = (r.width() / 64.0).floor().clamp(4.0, 8.0) as usize;
        let mut last: Vec<Stood> = ctx.store.recognition.iter().rev().flat_map(|s| s.tries.iter().rev()).take(n).map(|x| {
            let value = (!x.2).then_some(x.1 as f64);
            Stood { value, time: value.map_or_else(|| "–".into(), |v| fmt_time(Some(v))), by: catalog().case(&x.0).map(Case::said) }
        }).collect();
        last.reverse();
        stand(ui.painter(), r, n, r.bottom(), &last, |age, k| evolution::shades(lying, age, k), 1.0, 1.0);
    }

    /// An algorithm to do again and again: how many times it was done, what it is, and a mark for each time.
    pub(super) fn whole_algs(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, c: &Case, (n, times): (u32, u32), time: Time, hint: String) {
        let key = time.key;
        let (told, row) = self.whole_time(ui, ctx, room, time);
        swap(ui, "words", key, told.top(), false, |ui| {
            Self::whole_named(ui, told, c.said(), Self::alg_of(ctx, c));
            crate::press::label_at(ui.painter(), row.min, egui::Align2::LEFT_TOP, hint, 15.0, 600, acc_ink());
        });
        let gap = if times > 10 { 4.0 } else { 6.0 };
        let wide = (row.width() - gap * (times - 1) as f32) / times as f32;
        for i in 0..times {
            let at = Rect::from_min_size(pos2(row.left() + i as f32 * (wide + gap), row.bottom() - 12.0), vec2(wide, 12.0));
            crate::surface::fill(ui.painter(), at, 6.0_f32.min(wide / 2.0), if i < n { acc() } else { track() });
        }
    }
}
