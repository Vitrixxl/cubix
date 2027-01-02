//! One of several tiles is chosen, and the colour is a liquid that stands in it: another one chosen, it is drawn to it,
//! goes through what lies between them by a neck that thins and breaks, leaves a drop behind that catches up, and fills it.
//! It has weight: the faster it goes the longer its tail is drawn and the heavier its head, and it swings back and forth in
//! its tile before it rests. Nothing else of the tiles moves. A finger draws it along, as far as it goes itself (`choose`).
//! Two drops that come close melt into one (the smooth least of their distances); what they make is cut out of a grid
//! each frame, for as long as it flows.
use crate::spring::Spring;
use crate::theme::*;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::layers::ShapeIdx;
use egui::{Color32, Id, Painter, Pos2, Rect, Shape, Ui, Vec2, vec2};
use std::cell::RefCell;

/// From how far two drops are drawn to each other.
const DRAWN: f32 = 20.0;
/// The same for the drop left behind, which breaks off and is caught again.
const LAST: f32 = 9.0;
/// How far it swings in its tile at the most.
const SWINGS: f32 = 6.0;
/// The speed, in ways a second, at which it is drawn out as much as it can be.
const FAST: f32 = 3.2;

/// What takes it from one tile to the other, from none of the way to all.
fn way(e: f32) -> Spring { Spring::with(e, 66.0, 0.7) }
/// What brings it back to rest in its tile, in points: four swings a second, each a good deal less than the one before.
fn swing(by: f32) -> Spring {
    let mut s = Spring::with(by, 690.0, 0.2);
    s.to(0.0);
    s
}

/// Where it stands, kept from a frame to the next.
#[derive(Clone, Copy)]
struct Kept {
    frame: u64,
    /// The tile it goes to, and the one it comes from: which, and where.
    to: (u64, Rect),
    from: (u64, Rect),
    /// How far on its way it is, from none to all.
    e: Spring,
    /// Where that was a frame ago, and how fast it goes, in ways a second.
    last: f32,
    v: f32,
    /// How far ahead of its rest its weight carries it, the way it goes.
    swings: Spring,
    /// Until which frame it goes where a finger takes it, whatever is chosen.
    led: u64,
}

impl Kept {
    fn rests(frame: u64, at: (u64, Rect)) -> Self { Self { frame, to: at, from: at, e: way(1.0), last: 1.0, v: 0.0, swings: swing(0.0), led: 0 } }

    /// It sets out for another tile, with what it still has of its swing.
    fn leaves(self, to: (u64, Rect)) -> Self {
        let mut e = way(0.0);
        e.to(1.0);
        Self { to, from: self.to, e, last: 0.0, v: 0.0, swings: swing(0.0), ..self }
    }

    fn flows(&self) -> bool { !self.e.settled() || self.e.value != 1.0 || !self.swings.settled() }

    /// It goes back where it comes from, from where it is.
    fn turned(self) -> Self { Self { to: self.from, from: self.to, e: self.e.turned(), last: 1.0 - self.last, v: -self.v, swings: self.swings.opposite(), ..self } }

    /// A frame more, of `dt` seconds: its way, unless it is `led`, and what its weight does of it.
    fn step(&mut self, dt: f32, led: bool) {
        /// How much of a change of speed it is thrown by.
        const THROWN: f32 = 200.0;
        if !led { self.e.step(dt); }
        // All there, it is stopped by the far side, and thrown against it.
        if self.e.value >= 1.0 { self.e.set(1.0) }
        let (now, was) = (((self.e.value - self.last) / dt.max(0.001)).clamp(-12.0, 12.0), self.v);
        self.last = self.e.value;
        self.v += (now - was) * (1.0 - (-26.0 * dt).exp());
        self.swings.kick((was - self.v) * THROWN);
        self.swings.step(dt);
        if self.e.settled() && self.v.abs() < 0.02 && self.swings.still(0.06) { (self.v, self.swings) = (0.0, swing(0.0)) }
    }
}

/// A group of tiles of which one is chosen, being drawn: `begin`, its tiles, `end`.
pub struct Flow {
    id: Id,
    painter: Painter,
    /// The places kept under what is written on the tiles: for the tiles, then for the liquid.
    under: [ShapeIdx; 2],
    was: Option<Kept>,
    tiles: RefCell<Vec<(u64, Rect, bool)>>,
}

impl Flow {
    pub fn begin(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        let id = Id::unique(id).with("flow");
        let (painter, frame) = (ui.painter().clone(), ui.ctx().cumulative_frame_nr());
        let mut was = ui.data(|d| d.get_temp::<Kept>(id)).filter(|k| k.frame + 1 >= frame && !crate::turn::arrives());
        // On its way before anything is written: the words are cut where it is now. A frame laid out twice is one frame.
        if let Some(k) = was.as_mut().filter(|k| k.flows() && k.frame != frame) { k.step(ui.input(|i| i.stable_dt).min(1.0 / 30.0), k.led >= frame) }
        Self { id, under: [painter.add(Shape::Noop), painter.add(Shape::Noop)], painter, was, tiles: RefCell::default() }
    }

    pub fn id(&self) -> Id { self.id }

    /// One of its tiles, and what to write on it with.
    pub fn tile(&self, key: impl std::hash::Hash, at: Rect, on: bool) -> Ink {
        let key = egui::util::hash(key);
        self.tiles.borrow_mut().push((key, at, on));
        match &self.was {
            Some(k) if k.flows() => Ink { on, liquid: Some(Liquid::new(k)) },
            Some(k) => Ink { on: k.to.0 == key, liquid: None },
            None => Ink { on, liquid: None },
        }
    }

    pub fn end(self, ui: &Ui) {
        let (tiles, frame) = (self.tiles.into_inner(), ui.ctx().cumulative_frame_nr());
        self.painter.set(self.under[0], Shape::Vec(tiles.iter().map(|(_, at, _)| pebble(*at, track())).collect()));
        let Some(&(key, at, _)) = tiles.iter().find(|t| t.2) else { return ui.data_mut(|d| { d.remove::<Kept>(self.id); }) };
        // Scrolled, or the window resized: both tiles are where they are now.
        let place = |(key, at): (u64, Rect)| (key, tiles.iter().find(|t| t.0 == key).map_or(at, |t| t.1));
        let mut k = match self.was {
            None => Kept::rests(frame, (key, at)),
            Some(k) if k.led >= frame => k,
            // Taken back on its way: it goes back from where it is.
            Some(k) if k.to.0 != key && k.from.0 == key && k.flows() => k.turned(),
            Some(k) if k.to.0 != key => k.leaves((key, at)),
            Some(k) => k,
        };
        (k.to, k.from) = (place(k.to), place(k.from));
        k.frame = frame;
        if k.flows() { ui.ctx().request_repaint() }
        self.painter.set(self.under[1], if k.flows() { Liquid::new(&k).mesh(1.0 / ui.ctx().pixels_per_point(), acc().into()).into() } else { pebble(k.to.1, acc()) });
        ui.data_mut(|d| d.insert_temp(self.id, k));
    }

    /// A finger draws it `far` of the way to the tile `to`, from `from`: it is there in the next frames, until it is let go.
    fn lead(&mut self, ui: &Ui, from: (u64, Rect), to: (u64, Rect), far: f32) {
        let frame = ui.ctx().cumulative_frame_nr();
        // Its weight is the same from a frame to the next.
        let k = self.was.filter(|k| (k.from.0, k.to.0) == (from.0, to.0)).unwrap_or_else(|| Kept::rests(frame, from).leaves(to));
        self.was = Some(Kept { frame, from, to, e: way(far.clamp(0.0, 0.999)), led: frame + 1, ..k });
    }

    /// Let go: on to the tile it was drawn to, at `speed` of the way a second, or back.
    fn let_go(&mut self, ui: &Ui, on: bool, speed: f32) {
        let Some(k) = self.was.as_mut() else { return };
        k.e.fling(1.0, speed.clamp(-9.0, 9.0));
        // What it is for is chosen by the next frame.
        k.led = if on { ui.ctx().cumulative_frame_nr() } else { 0 };
    }
}

/// Choices side by side, each a pebble of `at`, the colour in the one chosen: pressed, another has it; a finger takes it
/// along to the one beside. The one chosen now, if it is another.
pub fn choose(ui: &mut Ui, at: Rect, id: &str, names: &[(String, bool)]) -> Option<usize> {
    const GAP: f32 = 8.0;
    const PAD: f32 = 14.0;
    let (n, chosen) = (names.len().max(1), names.iter().position(|x| x.1)?);
    let w = (at.width() - GAP * (n - 1) as f32) / n as f32;
    let tiles: Vec<(u64, Rect)> = (0..n).map(|i| (egui::util::hash(i), Rect::from_min_size(at.min + vec2((w + GAP) * i as f32, 0.0), vec2(w, at.height())))).collect();
    // All as large, the longest in its tile.
    let long = names.iter().map(|x| crate::press::width(ui, &x.0, 16.0, 600)).fold(1.0, f32::max);
    let size = (16.0 * (w - 2.0 * PAD) / long).clamp(11.0, 16.0);
    let mut flow = Flow::begin(ui, ("choose", id));
    let under: Vec<egui::Response> = tiles.iter().enumerate().map(|(i, t)| {
        let r = ui.interact(t.1, flow.id.with(i), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == chosen, &names[i].0));
        r
    }).collect();
    let mut picked = under.iter().position(egui::Response::clicked).filter(|i| *i != chosen);
    let (key, pitch) = (flow.id.with("along"), w + GAP);
    let mut along = ui.data(|d| d.get_temp::<crate::kit::Along>(key)).or_else(|| crate::kit::Along::begun(ui, &under));
    if let Some(a) = &mut along {
        use crate::kit::Went;
        let to = |by: f32| chosen.checked_add_signed(by.signum() as isize).filter(|i| *i < n);
        match a.follow(ui) {
            Went::Nowhere => {}
            // None beyond the last: it stays where it is.
            Went::By(by) => match to(by) {
                Some(i) => flow.lead(ui, tiles[chosen], tiles[i], by.abs() / pitch),
                None => flow.lead(ui, tiles[chosen], tiles[if chosen == 0 { n - 1 } else { 0 }], 0.0),
            },
            Went::Off { by, speed } => {
                let (far, fast) = (by.abs() / pitch, speed * by.signum() / pitch);
                let on = to(by).filter(|_| far + fast * 0.12 > 0.5);
                flow.let_go(ui, on.is_some(), fast);
                picked = picked.or(on);
                along = None;
            }
            Went::Away => {
                flow.let_go(ui, false, 0.0);
                along = None;
            }
        }
    }
    ui.data_mut(|d| if let Some(a) = along { d.insert_temp(key, a); } else { d.remove::<crate::kit::Along>(key); });
    for (i, ((_, tile), r)) in tiles.iter().zip(&under).enumerate() {
        let words = flow.tile(i, *tile, i == chosen);
        let (over, _) = crate::press::springs(ui, r.id, r.hovered() && !crate::system::android() || r.has_focus(), r.is_pointer_button_down_on());
        let g = crate::words::laid(ui.ctx(), &names[i].0, size, 600, crate::words::Fit::Line);
        words.write(ui.painter(), tile.center() - g.size() / 2.0, g, mix(ink2(), ink(), over), on_acc());
    }
    flow.end(ui);
    picked
}

/// What is written on a tile is read on its ground and on the colour, each letter by what is under it as that goes by.
pub struct Ink {
    on: bool,
    liquid: Option<Liquid>,
}

impl Ink {
    /// Writes `words` at `at`, in `off` on the ground and in `on` on the colour.
    pub fn write(&self, painter: &Painter, at: Pos2, words: std::sync::Arc<egui::Galley>, off: Color, on: Color) {
        let Some(liquid) = &self.liquid else { return crate::words::paint(painter, at, words, if self.on { on } else { off }) };
        const STRIP: f32 = 2.0;
        let (size, clip) = (words.size(), painter.clip_rect());
        let under = |i: usize| ((0.5 - liquid.far(at + vec2((i as f32 + 0.5) * STRIP, size.y / 2.0)) / STRIP).clamp(0.0, 1.0) * 4.0).round() / 4.0;
        let strips = (size.x / STRIP).ceil() as usize;
        let mut from = 0;
        for i in 1..=strips {
            // Those alike go together.
            if i < strips && under(i) == under(from) { continue }
            let (left, right) = (if from == 0 { clip.left() } else { at.x + from as f32 * STRIP }, if i == strips { clip.right() } else { at.x + i as f32 * STRIP });
            let strip = Rect::from_min_max(egui::pos2(left, clip.top()), egui::pos2(right, clip.bottom())).intersect(clip);
            crate::words::paint(&painter.with_clip_rect(strip), at, words.clone(), mix(off, on, under(from)));
            from = i;
        }
    }
}

fn pebble(at: Rect, colour: Color) -> Shape { egui::epaint::RectShape::filled(at, crate::surface::radius(crate::shape::round(at.height().min(at.width()))), colour).into() }

/// A drop: a round rectangle.
#[derive(Clone, Copy)]
struct Drop {
    at: Rect,
    r: f32,
}

impl Drop {
    /// How far `p` is from its edge, less than nothing inside.
    fn far(&self, p: Pos2) -> f32 {
        let q = (p - self.at.center()).abs() - self.at.size() / 2.0 + Vec2::splat(self.r);
        q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - self.r
    }
}

fn ease(x: f32) -> f32 { let x = x.clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) }
fn part(e: f32, from: f32, to: f32) -> f32 { ((e - from) / (to - from)).clamp(0.0, 1.0) }

/// What is in a tile: a round end where it comes in or goes out, another at each end of what it covers of the tile, and a
/// tile's own corners where those are less than round, the more of them the fuller it is.
struct Body {
    ends: [(Pos2, f32); 3],
    /// How much it melts into the neck: as little as there is of it, as it ends and begins as the neck's own end.
    melts: f32,
    whole: Option<(Drop, f32)>,
}

impl Body {
    /// A tile `k` full, from none to all: from a drop as small as the neck `by` which it comes, it grows as tall as the tile,
    /// and spreads, still going as it reaches the far side. `comes`, how fast it does, from -1, as it leaves, to 1: what
    /// leaves draws its tail out, what comes has a heavy head. `swings`, where its weight carries it.
    fn new(tile: Rect, by: (Pos2, f32), k: f32, comes: f32, swings: Vec2) -> Option<Self> {
        if k <= 0.0 { return None }
        let half = tile.height().min(tile.width()) / 2.0;
        let inner = tile.shrink(half);
        let (one, other) = (inner.min, inner.max.max(inner.min));
        let stands = by.0.clamp(one, other);
        let (grows, spreads, free) = (ease(part(k, 0.0, 0.3)), part(k, 0.1, 1.0).powf(1.25), ease(part(1.0 - k, 0.0, 0.3)));
        let (start, tall) = (by.0.lerp(stands, grows), by.1 + (half - by.1) * grows);
        let swings = swings * ease(k);
        let end = |p: Pos2| {
            // How far it has to go, as a share of the tile.
            let reach = (p - stands).length() / (other - one).length().max(1.0);
            let drawn = if comes < 0.0 { -0.5 * comes * comes.abs().sqrt() * reach } else { 0.3 * comes * (1.0 - reach) };
            // What it swings to is pushed out, and has more of it; the other end follows, and has less.
            let ahead = if swings == Vec2::ZERO { 0.0 } else { ((p - inner.center()).dot(swings) / (swings.length() * (other - one).length().max(1.0) / 2.0)).clamp(-1.0, 1.0) };
            (start.lerp(p, spreads) + swings * (0.7 + 0.3 * ahead), (tall * (1.0 - drawn * free) + swings.length() * ahead * 0.4).max(1.0))
        };
        let round = crate::shape::round(2.0 * half);
        let whole = (round < half - 0.5 && k > 0.7).then(|| (Drop { at: tile.translate(swings * 0.7), r: round }, ease(part(k, 0.7, 1.0))));
        Some(Self { ends: [end(one), end(stands), end(other)], melts: ease(part(k, 0.0, 0.25)), whole })
    }

    fn far(&self, p: Pos2) -> f32 {
        let [a, b, c] = self.ends;
        let round = drawn(p, b, a).min(drawn(p, b, c));
        self.whole.map_or(round, |(d, k)| round + (d.far(p) - round) * k)
    }

    fn room(&self) -> Rect { self.ends.iter().map(|(p, r)| Rect::from_center_size(*p, Vec2::splat(2.0 * r))).chain(self.whole.map(|w| w.0.at)).fold(Rect::NOTHING, Rect::union) }
}

/// How far `p` is from the edge of what goes from a round to another, as tall as each at its end and smoothly from the one to
/// the other between them, as what is drawn by its own weight does.
fn drawn(p: Pos2, a: (Pos2, f32), b: (Pos2, f32)) -> f32 {
    let (way, by) = (b.0 - a.0, a.1 - b.1);
    let long = way.length();
    // One within the other.
    if long <= by.abs() + 0.001 { return ((p - a.0).length() - a.1).min((p - b.0).length() - b.1) }
    let (along, q) = (way / long, p - a.0);
    let (x, y) = (q.dot(along.rot90()).abs(), q.dot(along));
    let (sin, cos) = (by / long, (1.0 - (by / long) * (by / long)).sqrt());
    // Tight around the two: on the side of which of them, or between.
    let k = y * cos - x * sin;
    let tight = if k < 0.0 { vec2(x, y).length() - a.1 } else if k > long * cos { vec2(x, y - long).length() - b.1 } else { x * cos + y * sin - a.1 };
    // Too close to each other for a curve between them, they have the tight one.
    let curves = part(long, 1.5 * by.abs(), 4.0 * by.abs() + 1.0);
    if curves <= 0.0 { return tight }
    let t = (y / long).clamp(0.0, 1.0);
    tight + (vec2(x, y - t * long).length() - a.1 + by * ease(t) - tight) * curves
}

/// How much nearer the edge of two is than that of either, as those within `k` of each other melt.
fn melts(a: f32, b: f32, k: f32) -> f32 {
    let near = (k - (a - b).abs()).max(0.0);
    if k > 0.1 && near.is_finite() { near * near / (4.0 * k) } else { 0.0 }
}

/// The liquid on its way: what is left of it in one tile, what the other has, the neck between them, as far as its head has
/// gone and its tail has not, and the drop left behind.
struct Liquid {
    bodies: [Option<Body>; 2],
    neck: Option<[(Pos2, f32); 2]>,
    last: Option<(Pos2, f32)>,
    melts: f32,
}

impl Liquid {
    /// The same whichever way it goes: taken back, it goes through the same shapes.
    fn new(k: &Kept) -> Self {
        let (from, to, e) = (k.from.1, k.to.1, k.e.value.clamp(0.0, 1.0));
        let fast = (k.v / FAST).clamp(-1.0, 1.0);
        let (left, got) = (1.0 - part(e, 0.0, 0.76), part(e, 0.24, 1.0));
        let half = from.height().min(from.width()).min(to.height()).min(to.width()) / 2.0;
        let r = half * 0.42;
        // From within a tile to within the other, by the sides that look at each other. Far apart, its tail follows closer.
        let inside = |tile: Rect, other: Rect, r: f32| { let t = tile.shrink2(Vec2::splat(r).min(tile.size() / 2.0)); other.center().clamp(t.min, t.max) };
        let (out, into) = (inside(from, to, r), inside(to, from, r));
        let arrives = 0.36 + 0.26 * part(out.distance(into) - 2.0 * r, 16.0, 120.0);
        let at = |since: f32, until: f32| out.lerp(into, ease(part(e, since, until)));
        let (head, tail) = (at(0.05, arrives), at(1.0 - arrives, 0.95));
        // Drawn out, it thins where it was last, until it breaks.
        let thin = |e: f32, fast: f32| 1.0 - 0.62 * fast.max(0.0) * ease(part(e, 0.42, 0.8));
        // It comes from under the edge of what is there, wherever that swings, and goes back under it.
        let there = ease(part(e, 0.0, 0.08)) * ease(part(1.0 - e, 0.0, 0.08));
        let under = |r: f32| (r + SWINGS) * there - SWINGS;
        let (head, tail) = ((head, under(r * thin(1.0 - e, -fast))), (tail, under(r * thin(e, fast))));
        // What is left behind stays where the tile was last full, then runs after the rest.
        let behind = |e: f32, fast: f32, from: Rect, to: Rect| {
            let (since, until) = (part(e, 0.66, 0.98), ease(part(e, 0.5, 0.68)) * ease(part(1.0 - e, 0.01, 0.06)));
            (inside(from, to, half * 1.1).lerp(inside(to, from, half * 0.9), since * since), half * 0.3 * fast.max(0.0).sqrt() * until)
        };
        let last = [behind(e, fast, from, to), behind(1.0 - e, -fast, to, from)].into_iter().find(|d| d.1 > 0.3);
        // None of it jumps across as it sets out, nor as the last of it arrives.
        let melts = DRAWN * ease(part(e, 0.0, 0.3)) * ease(part(1.0 - e, 0.0, 0.3));
        let aside = to.center() - from.center();
        // It never goes far, however it is thrown.
        let swings = if aside == Vec2::ZERO { Vec2::ZERO } else { (if aside.x.abs() > aside.y.abs() { vec2(aside.x.signum(), 0.0) } else { vec2(0.0, aside.y.signum()) }) * SWINGS * (k.swings.value / SWINGS).tanh() };
        Self { bodies: [Body::new(from, tail, left, -fast, swings), Body::new(to, head, got, fast, swings)], neck: (e > 0.0 && e < 1.0).then_some([tail, head]), last, melts }
    }

    fn far(&self, p: Pos2) -> f32 {
        let neck = self.neck.map_or(f32::INFINITY, |[a, b]| drawn(p, a, b));
        // Each body melts into the neck, whichever is which.
        let (most, by) = self.bodies.iter().flatten().map(|b| (b.far(p), b.melts)).fold((neck, 0.0), |(far, by), (b, k)| (far.min(b), by + melts(neck, b, self.melts * k)));
        let most = most - by;
        self.last.map_or(most, |(at, r)| {
            let last = (p - at).length() - r;
            most.min(last) - melts(most, last, LAST * (r / 4.0).min(1.0))
        })
    }

    /// Its shape, its edge as soft as `feather`.
    fn mesh(&self, feather: f32, colour: Color32) -> Mesh {
        const CELL: f32 = 4.0;
        let mut mesh = Mesh::default();
        let all = self.bodies.iter().flatten().map(Body::room).chain(self.neck.into_iter().flatten().chain(self.last).map(|(p, r)| Rect::from_center_size(p, Vec2::splat(2.0 * r)))).fold(Rect::NOTHING, Rect::union).expand(CELL + 2.0);
        if !all.is_finite() || !all.is_positive() { return mesh }
        let (cols, rows) = ((all.width() / CELL).ceil() as usize, (all.height() / CELL).ceil() as usize);
        let at = |x: f32, y: f32| all.min + vec2(x, y) * CELL;
        let far: Vec<f32> = (0..=rows).flat_map(|y| (0..=cols).map(move |x| (x, y))).map(|(x, y)| self.far(at(x as f32, y as f32))).collect();
        let half = feather / 2.0;
        for y in 0..rows {
            // What is whole goes by lines, the rest a triangle at a time.
            let mut whole: Option<usize> = None;
            for x in 0..=cols {
                let corners = (x < cols).then(|| [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)].map(|(x, y)| far[y * (cols + 1) + x]));
                if corners.is_some_and(|c| c.iter().all(|f| *f <= -half)) {
                    whole.get_or_insert(x);
                    continue;
                }
                let (top, foot) = (y as f32, y as f32 + 1.0);
                if let Some(from) = whole.take() { fan(&mut mesh, &[at(from as f32, top), at(x as f32, top), at(x as f32, foot), at(from as f32, foot)].map(|p| (p, -half)), half, colour) }
                // A small drop can be within a cell, whose corners are all out of it.
                let Some([a, b, c, d]) = corners.filter(|c| c.iter().any(|f| *f < half + CELL * 0.72)) else { continue };
                // Its edge is looked at twice as close: a small drop is round.
                let p = |i: usize, j: usize| at(x as f32 + i as f32 / 2.0, top + j as f32 / 2.0);
                let mut fine = [[0.0; 3]; 3];
                for (j, line) in fine.iter_mut().enumerate() { for (i, f) in line.iter_mut().enumerate() { *f = match (i, j) { (0, 0) => a, (2, 0) => b, (2, 2) => c, (0, 2) => d, _ => self.far(p(i, j)) } } }
                for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let [a, b, c, d] = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| (p(i, j), fine[j][i]));
                    if [a, b, c, d].iter().all(|p| p.1 >= half) { continue }
                    for t in [[a, b, c], [a, c, d]] {
                        fan(&mut mesh, &cut(&t, |f| -half - f), half, colour);
                        fan(&mut mesh, &cut(&cut(&t, |f| f + half), |f| half - f), half, colour);
                    }
                }
            }
        }
        mesh
    }
}

/// What of a shape `keeps`, by how far each of its points is from the edge.
fn cut(shape: &[(Pos2, f32)], keeps: impl Fn(f32) -> f32) -> Vec<(Pos2, f32)> {
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (i, a) in shape.iter().enumerate() {
        let b = &shape[(i + 1) % shape.len()];
        let (ka, kb) = (keeps(a.1), keeps(b.1));
        if ka >= 0.0 { out.push(*a) }
        if (ka > 0.0 && kb < 0.0) || (ka < 0.0 && kb > 0.0) {
            let t = ka / (ka - kb);
            out.push((a.0.lerp(b.0, t), a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

fn fan(mesh: &mut Mesh, shape: &[(Pos2, f32)], half: f32, colour: Color32) {
    if shape.len() < 3 { return }
    let from = mesh.vertices.len() as u32;
    mesh.vertices.extend(shape.iter().map(|(p, f)| Vertex { pos: *p, uv: WHITE_UV, color: colour.gamma_multiply(((half - f) / (2.0 * half)).clamp(0.0, 1.0)) }));
    for i in 1..shape.len() as u32 - 1 { mesh.indices.extend([from, from + i, from + i + 1]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    /// Sent to another tile, it goes past its rest and back, and rests: no frame is asked for any more.
    #[test]
    fn it_swings_then_rests() {
        let (a, b) = (Rect::from_min_size(pos2(8.0, 0.0), vec2(198.0, 48.0)), Rect::from_min_size(pos2(214.0, 0.0), vec2(198.0, 48.0)));
        for fps in [30.0, 60.0, 120.0] {
            let mut k = Kept::rests(0, (0, a)).leaves((1, b));
            let (mut most, mut least, mut frames) = (0.0_f32, 0.0_f32, 0);
            while k.flows() {
                k.step(1.0 / fps, false);
                let l = Liquid::new(&k);
                if k.e.value >= 1.0 { (most, least) = (most.max(l.bodies[1].as_ref().unwrap().room().right() - b.right()), least.min(l.bodies[1].as_ref().unwrap().room().right() - b.right())) }
                frames += 1;
                assert!(frames as f32 / fps < 1.6, "still moves at {fps} frames a second");
            }
            assert!((1.0..8.0).contains(&most) && least < -0.5, "goes {most} past its rest, {least} back");
        }
    }

    #[test]
    fn it_goes_from_one_tile_to_the_other_whole() {
        let (a, b) = (Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 56.0)), Rect::from_min_size(pos2(370.0, 0.0), vec2(360.0, 56.0)));
        let below = a.translate(vec2(0.0, 66.0));
        for (from, to) in [(a, b), (b, a), (a, below), (below, b)] {
            let going = |from: Rect, to: Rect, e: f32, v: f32, by: f32| Liquid::new(&Kept { e: way(e), v, swings: swing(by), ..Kept::rests(0, (0, from)).leaves((1, to)) });
            let of = |from: Rect, to: Rect, e: f32| going(from, to, e, 0.0, 0.0);
            let at = |e: f32| of(from, to, e);
            // It is all in the one as it sets out, all in the other as it arrives.
            assert!(at(0.0).far(from.center()) < -20.0 && at(0.0).far(to.center()) > 20.0);
            assert!(at(1.0).far(to.center()) < -20.0 && at(1.0).far(from.center()) > 20.0);
            for x in [0.06, 0.5, 0.94] { assert!(at(1.0).far(to.lerp_inside(vec2(x, 0.5))) < -20.0, "the tile is not full at {x}") }
            // Half way, there is some between the two.
            let between = (to.center().clamp(from.min, from.max) + from.center().clamp(to.min, to.max).to_vec2()) / 2.0;
            assert!((0..=20).any(|i| at(i as f32 / 20.0).far(between.to_vec2().to_pos2()) < 0.0));
            // No frame is far from the one before: nothing jumps.
            let big = |e: f32| at(e).mesh(1.0, Color32::WHITE).vertices.len();
            for i in 0..=46 { assert!(big(i as f32 / 46.0) > 20) }
            // Taken back, it is the same liquid going the other way.
            for (e, x) in [0.1, 0.35, 0.5, 0.8].into_iter().flat_map(|e| [-40.0, 0.0, 30.0].map(|x| (e, x))) {
                let p = between.to_vec2().to_pos2() + vec2(x, 3.0);
                assert!((at(e).far(p) - of(to, from, 1.0 - e).far(p)).abs() < 0.01, "at {e}, {x} away");
                let (on, back) = (going(from, to, e, 2.5, 4.0), going(to, from, 1.0 - e, -2.5, -4.0));
                assert!((on.far(p) - back.far(p)).abs() < 0.01, "at {e}, {x} away, as it goes");
            }
            // However fast it goes and swings, no part of it is there at once, nor gone.
            for (v, by) in [(0.0, 0.0), (4.0, 0.0), (2.0, -5.0), (-3.0, 5.0)] {
                let seen = |e: f32| {
                    let l = going(from, to, e, v, by);
                    (0..=24).map(|i| l.far(from.center().lerp(to.center(), i as f32 / 24.0)).clamp(-3.0, 3.0)).collect::<Vec<f32>>()
                };
                for i in 0..400 {
                    let (most, at) = seen(i as f32 / 400.0).into_iter().zip(seen((i + 1) as f32 / 400.0)).enumerate().map(|(j, (a, b))| ((a - b).abs(), j)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                    assert!(most < 2.6, "{most} at {} of the way, at {v}, place {at}: {:?} to {:?}", i as f32 / 400.0, from.center(), to.center());
                }
            }
        }
    }
}
