//! The texts, laid out once and kept from a frame to the next, whatever their colour. egui keeps them too, but its key is
//! the whole text with its colour in it: asking costs several allocations a text, and a text that fades or lights up
//! under the pointer is laid out again at every frame of its motion. Here a text is found by what it is without being
//! copied, and its colour is only said as it is painted.
use crate::theme::Color;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, Context, FontId, Galley, Painter, Pos2, Response, Sense, Ui};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// How a text is laid in the room it has: on one line however long, wrapped in a width, or cut with an ellipsis past it.
#[derive(Clone, Copy)]
pub enum Fit {
    Line,
    Wrap(f32),
    Cut(f32),
    /// Cut too, a line break in it left as any letter.
    Single(f32),
}

/// A face's place for its weight, past which stand the icons.
const ICONS: u16 = 9999;

pub fn family(weight: u16) -> egui::FontFamily { if weight == ICONS { crate::theme::icons() } else { crate::theme::text(weight) } }

/// Everything of a text but its words and its colour.
#[derive(Clone, Copy)]
struct Style {
    size: f32,
    weight: u16,
    fit: Fit,
    halign: Align,
    valign: Align,
}

#[derive(Default)]
struct Kept {
    /// The texts laid out, by what they are, and the pass each was last asked for in.
    laid: HashMap<u64, (u64, Arc<Galley>)>,
    /// Those written in a colour, for who paints them as they are.
    inked: HashMap<u64, (u64, Arc<Galley>)>,
    pass: u64,
    /// A text egui itself keeps: laid out anew, its fonts or their picture have changed, and all that is kept is stale.
    mark: Option<Arc<Galley>>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// Past how many texts only those asked for in the last passes stay. To lay one out is most of what a page costs as it
/// comes: every page seen is found as it was left, for a few MB at most.
const MANY: usize = 1500;
const STAY: u64 = 240;

/// A pass begins: what egui forgot is forgotten, and what was not asked for in a while.
pub fn begin(ctx: &Context) {
    let mark = ctx.fonts_mut(|f| f.layout_no_wrap(String::from("0"), FontId::new(13.0, crate::theme::text(400)), Color32::PLACEHOLDER));
    KEPT.with_borrow_mut(|k| {
        if k.mark.as_ref().is_none_or(|m| !Arc::ptr_eq(m, &mark)) {
            k.laid.clear();
            k.inked.clear();
            k.mark = Some(mark);
            crate::letters::lost();
        }
        k.pass += 1;
        let pass = k.pass;
        k.inked.retain(|_, v| v.0 + 1 >= pass);
        if pass % 64 == 0 && k.laid.len() > MANY { k.laid.retain(|_, v| v.0 + STAY >= pass) }
    })
}

fn key(s: &str, style: Style) -> u64 {
    let (how, width) = match style.fit { Fit::Line => (0u8, 0.0), Fit::Wrap(w) if w == f32::INFINITY => (0, 0.0), Fit::Wrap(w) => (1, w.round()), Fit::Cut(w) => (2, w.round()), Fit::Single(w) => (3, w.round()) };
    egui::epaint::util::hash((s, style.size.to_bits(), style.weight, how, width.to_bits(), style.halign as u8, style.valign as u8))
}

/// The text laid out under `key`, if it is kept.
fn kept(key: u64) -> Option<Arc<Galley>> {
    KEPT.with_borrow_mut(|k| {
        let pass = k.pass;
        k.laid.get_mut(&key).map(|v| {
            v.0 = pass;
            v.1.clone()
        })
    })
}

/// Lays a text out in several manners, unless it is kept: `what` is all it is made of, its colours too.
pub fn made(ctx: &Context, what: impl std::hash::Hash, job: impl FnOnce() -> LayoutJob) -> Arc<Galley> {
    let key = egui::epaint::util::hash(("made", what));
    if let Some(g) = kept(key) { return g }
    let job = job();
    for s in &job.sections {
        let font = &s.format.font_id;
        if let Some(weight) = [400, 500, 600, 700].into_iter().find(|w| crate::theme::text(*w) == font.family) { crate::letters::used(&job.text[s.byte_range.start.0..s.byte_range.end.0], font.size, weight) }
    }
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    KEPT.with_borrow_mut(|k| k.laid.insert(key, (k.pass, g.clone())));
    g
}

fn find(ctx: &Context, s: &str, style: Style) -> (u64, Arc<Galley>) {
    let key = key(s, style);
    if let Some(g) = kept(key) { return (key, g) }
    crate::letters::used(s, style.size, style.weight);
    let format = TextFormat { font_id: FontId::new(style.size, family(style.weight)), color: Color32::PLACEHOLDER, valign: style.valign, ..Default::default() };
    let mut job = LayoutJob::single_section(s.to_string(), format);
    job.halign = style.halign;
    job.break_on_newline = !matches!(style.fit, Fit::Single(_));
    match style.fit {
        Fit::Line => {}
        Fit::Wrap(w) => job.wrap.max_width = w,
        Fit::Cut(w) | Fit::Single(w) => job.wrap = TextWrapping::truncate_at_width(w),
    }
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    KEPT.with_borrow_mut(|k| k.laid.insert(key, (k.pass, g.clone())));
    (key, g)
}

/// A text laid out, without its colour: `paint` says it.
pub fn laid(ctx: &Context, s: &str, size: f32, weight: u16, fit: Fit) -> Arc<Galley> { find(ctx, s, Style { size, weight, fit, halign: Align::LEFT, valign: Align::BOTTOM }).1 }

/// An icon of Lucide's font laid out, without its colour.
pub fn icon(ctx: &Context, g: char, size: f32) -> Arc<Galley> { laid(ctx, g.encode_utf8(&mut [0; 4]), size, ICONS, Fit::Line) }

/// A text laid out with its colour in it, for who paints it as it is.
pub fn inked(ctx: &Context, s: &str, size: f32, weight: u16, fit: Fit, colour: Color) -> Arc<Galley> {
    let (key, plain) = find(ctx, s, Style { size, weight, fit, halign: Align::LEFT, valign: Align::BOTTOM });
    let colour = Color32::from(colour);
    let key = egui::epaint::util::hash((key, colour));
    KEPT.with_borrow_mut(|k| {
        let pass = k.pass;
        let kept = k.inked.entry(key).or_insert_with(|| {
            let mut g = Galley::clone(&plain);
            for row in &mut g.rows {
                for v in &mut Arc::make_mut(&mut row.row).visuals.mesh.vertices { if v.color == Color32::PLACEHOLDER { v.color = colour } }
            }
            (pass, Arc::new(g))
        });
        kept.0 = pass;
        kept.1.clone()
    })
}

/// Paints a text laid out, in its colour. What fades with all that is around it says so to the triangles: left to egui,
/// every letter would be copied to be made paler.
pub fn paint(painter: &Painter, at: Pos2, g: Arc<Galley>, colour: Color) {
    if g.is_empty() { return }
    let mut shape = egui::epaint::TextShape::new(at, g, colour.into());
    let faded = painter.opacity();
    if faded >= 1.0 {
        painter.add(shape);
    } else if faded > 0.0 {
        shape.opacity_factor = faded;
        let mut whole = painter.clone();
        whole.set_opacity(1.0);
        whole.add(shape);
    }
}

/// A text as the next widget: what `egui::Label` does, with a text that is kept. `cut`, on one line, the whole of it told
/// under the pointer where it did not fit; else wrapped in the room there is.
pub fn label(ui: &mut Ui, s: &str, size: f32, weight: u16, colour: Color, cut: bool) -> Response {
    let layout = *ui.layout();
    if layout.horizontal_justify() || (!cut && layout.main_wrap() && layout.main_dir() == egui::Direction::LeftToRight) {
        // Among others on a line that wraps, a text begins where the last one ends: egui knows how.
        let l = egui::Label::new(crate::kit::rich(s, size, weight, colour)).selectable(false);
        return ui.add(if cut { l.truncate() } else { l.wrap() });
    }
    let w = ui.available_width();
    let halign = layout.horizontal_placement();
    let (_, g) = find(ui.ctx(), s, Style { size, weight, fit: if cut { Fit::Cut(w) } else { Fit::Wrap(w) }, halign, valign: ui.text_valign() });
    put(ui, s, size, weight, colour, g, halign)
}

/// A text as the next widget, on one line as long as it is.
pub fn line(ui: &mut Ui, s: &str, size: f32, weight: u16, colour: Color) -> Response {
    let halign = ui.layout().horizontal_placement();
    let (_, g) = find(ui.ctx(), s, Style { size, weight, fit: Fit::Line, halign, valign: ui.text_valign() });
    put(ui, s, size, weight, colour, g, halign)
}

fn put(ui: &mut Ui, s: &str, size: f32, weight: u16, colour: Color, g: Arc<Galley>, halign: Align) -> Response {
    let sense = if ui.memory(|m| m.options.screen_reader) { Sense::focusable_noninteractive() } else { Sense::hover() };
    let (rect, mut response) = ui.allocate_exact_size(g.size(), sense);
    response.set_intrinsic_size(g.intrinsic_size());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), s));
    if !ui.is_rect_visible(response.rect) { return response }
    if g.elided && response.hovered() { response = response.on_hover_text(crate::kit::rich(s, size, weight, colour)) }
    let at = match halign { Align::LEFT => rect.left_top(), Align::Center => rect.center_top(), Align::RIGHT => rect.right_top() };
    paint(ui.painter(), at, g, colour);
    response
}

/// The picture that keeps every letter drawn doubles once it is full: a frame that takes four times as long as another and
/// sends it whole to the card, most often as a page arrives. Nearly full, it is made to double now, by a letter as tall
/// as what is left of it. Past half its width it stays as it is: the next size would take 64 MB, for what few reach.
pub fn room(ctx: &egui::Context) {
    let scale = ctx.pixels_per_point();
    ctx.fonts_mut(|f| {
        let [w, h] = f.font_image_resolution();
        let left = h as f32 - f.font_atlas_fill_ratio() * w.max(h) as f32;
        if left > 100.0 + h as f32 / 20.0 || h >= w / 2 { return }
        let mut tall = left.max(16.0);
        while f.font_image_resolution()[1] == h && tall < h as f32 {
            f.layout_no_wrap("|".into(), egui::FontId::new(tall / scale, crate::theme::text(400)), egui::Color32::PLACEHOLDER);
            tall *= 1.25;
        }
    });
}
