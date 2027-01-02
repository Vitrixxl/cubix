//! The algorithms: a puzzle's method, its steps as the page's tabs, each step's cases drawn in a grid. A case opens in
//! a dialog: its picture, its algorithm, learned or not, played on a 3D cube, its other algorithms. A step without
//! cases (an intuitive one) explains itself; its algorithms are drawn and open as cases do, what each is for under them.
use crate::block::{self, Block};
use crate::ctx::{Ctx, Memo};
use crate::diagram::{self, Control, Player, Turned};
use crate::faces::Face;
use crate::icon;
use crate::kit::{self, tx, tx1};
use crate::lifted::{self, painted};
use crate::page::{View, piece};
use crate::press::{Bit, Look, W, press};
use crate::shell;
use crate::spring::Spring;
use crate::surface::fill as fill_rect;
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Margin, Rect, Sense, Ui, pos2, vec2};
use std::rc::Rc;
use qbix_core::catalog::{Case, Set, catalog};
use qbix_core::methods::{self, Method, MethodAlg, Step};
use qbix_core::time::fmt_time;
use qbix_core::i18n::said;
use qbix_core::{t, tf};

#[derive(Debug, Clone)]
pub enum Msg {
    Menu(bool),
    Puzzle(String),
    Method(String),
    Step(usize),
    Set(String),
    /// The groups folded to their names, each on a line.
    Folded(String),
    Case(String),
    /// The case's dialog closed.
    Close,
    Learned(String, bool),
    Choose(String, String),
    Play,
    Back,
    Forward,
    Restart,
    /// Every case's algorithms the other way, which makes the case; or as they are.
    Inverse,
    /// The player stopped after this many moves (a move of the written algorithm pressed).
    Seek(usize),
    Speed,
    Drag(f32, f32),
    DragEnd,
    Query(String),
    /// Train these cases (the app takes it to the training).
    Train(Vec<String>),
    /// Practise an intuitive step (the cross…).
    TrainSteps(String),
    /// An intuitive step marked mastered, or not.
    Mastered(String, bool),
    /// One of the things to know of it (the setting they are kept in, its place), known or not any more.
    Known(String, usize),
    /// An algorithm of such a step, opened; another way of doing it, played.
    Lesson(&'static Step, &'static MethodAlg),
    Try(String),
    /// The cases chosen together (drawn round with the pointer, or pressed with Ctrl): all of them, or one more or
    /// one less.
    Select(Vec<String>),
    Toggle(String),
    /// The menu a right press opens, where, on which cases; or closed.
    Context(Option<(f32, f32, Vec<String>)>),
    /// Cases marked learned, or new, together.
    LearnAll(Vec<String>, bool),
}

pub struct Page {
    case: Option<String>,
    /// The algorithm of a step that explains itself, opened as a case is.
    lesson: Option<Lesson>,
    /// The case's dialog, coming and going.
    shown: Spring,
    open: bool,
    player: Option<Player>,
    /// The algorithm the player has.
    alg: String,
    /// Where the player is going, and stops: a step, a move pressed, back to the start; none, it plays on.
    goal: Option<usize>,
    /// The moves being taken back: the algorithm's own, and how many of them were done.
    back: Option<(Vec<String>, usize)>,
    /// Once back at the start: the moves of the algorithm chosen since, and whether it plays.
    next: Option<Vec<String>>,
    play_next: bool,
    speed: f32,
    /// A case just opened is read from its top.
    opened: std::cell::Cell<bool>,
    menu: Spring,
    menu_open: bool,
    query: String,
    selected: Vec<String>,
    /// The right press's menu, kept while it leaves.
    context: Option<(egui::Pos2, Vec<String>)>,
    context_m: Spring,
    context_open: bool,
    /// How many of each step's cases are learned, for the puzzle and its method shown.
    learned: Memo<(String, String), Vec<(usize, usize)>>,
    shelf: std::cell::RefCell<Shelf>,
}

/// An algorithm of a step that explains itself: whose it is, the size of the cube it is done on where it is one, and what is
/// looked at there.
#[derive(Clone, Copy)]
struct Lesson {
    step: &'static Step,
    alg: &'static MethodAlg,
    n: Option<usize>,
    mask: crate::cube3d::Mask,
}

impl Lesson {
    fn new(step: &'static Step, alg: &'static MethodAlg, puzzle: &str) -> Self { Self { step, alg, n: qbix_core::puzzles::puzzle(puzzle).cube_size, mask: crate::cube3d::Mask::for_name(step.mask.as_deref()) } }

    /// What makes its case on a solved cube.
    fn setup(&self) -> String { self.alg.setup.clone().unwrap_or_else(|| qbix_core::alg::invert(&self.alg.alg)) }

    fn player(&self, alg: &str) -> Option<Player> { Some(Player::new(self.n?, &self.setup(), alg, self.mask)) }

    fn id(&self) -> egui::Id { egui::Id::unique(("lesson-tile", &self.step.title, &self.alg.name, &self.alg.alg)) }

    /// Draws it about `rect`: where exactly, and how much larger it is in 3D when it is seen from above.
    fn draw(&self, ui: &Ui, rect: Rect) -> (Rect, Option<f32>) {
        let top = matches!(self.mask, crate::cube3d::Mask::Oll | crate::cube3d::Mask::Pll);
        let at = if top { rect.shrink(rect.width() * 0.08) } else { rect.expand(rect.width() * 0.05) };
        if let Some(n) = self.n { diagram::draw_moves(ui, at, &self.setup(), n, self.mask, top) }
        (at, self.n.filter(|_| top).map(lifted::over_top))
    }

    /// The step it is of, and what else it is called.
    fn told(&self) -> String { [Some(t(&self.step.title)), self.alg.detail.as_deref().map(t)].into_iter().flatten().collect::<Vec<_>>().join(" · ") }

    /// The ones before and after it.
    fn beside(&self) -> [Option<&'static MethodAlg>; 2] {
        let all = if self.step.algs.iter().any(|a| std::ptr::eq(a, self.alg)) { &self.step.algs } else { &self.step.help };
        let at = all.iter().position(|a| std::ptr::eq(a, self.alg)).unwrap_or(0);
        [at.checked_sub(1).and_then(|i| all.get(i)), all.get(at + 1)]
    }
}

/// Under this height, a window that is not a phone's lets what is over its cases scroll away.
const LOW: f32 = 500.0;
/// How wide the words of a step that explains itself are at most.
const WORDS: f32 = 480.0;

/// How large the time a case takes is written.
const PACE: f32 = 76.0;

/// The room between two cases of a grid, between two of its lines, under a group's name and before the next one.
const GAP: f32 = 4.0;
const LINE: f32 = 6.0;
const UNDER: f32 = 8.0;
const NEXT: f32 = 14.0;
/// A phone's groups hold their cases: the room at their sides, and how tall what says them is.
const WITHIN: f32 = 8.0;
const HEAD: f32 = 52.0;
/// How many more cases a frame draws of a grid not yet in sight: a picture in 3D takes a good part of a millisecond.
const AHEAD: usize = 6;

/// A case's algorithm as the player turns it: the learned one first.
fn chosen<'a>(ctx: &'a Ctx, c: &'a Case) -> Option<String> {
    ctx.store.learned.get(&c.id).and_then(|a| a.first().cloned()).or_else(|| c.algorithms.first().map(|a| a.executable()))
}

/// What the grid is asked for: a set of a step, or what a search finds in all the step's sets.
#[derive(Clone, PartialEq)]
struct Ask {
    step: String,
    set: String,
    query: String,
}

/// A case's tile, which its sheet comes out of.
fn tile_id(c: &Case) -> egui::Id { egui::Id::unique(("case-tile", &c.id)) }

/// What a case is called in the grid: its number or its name in its set, in full in a search.
fn called(c: &Case, title: bool) -> String { if title { c.said() } else { said(c.short()) } }

/// A case's set and group, or what else it is called.
fn told(c: &Case) -> String { c.detail().map_or_else(|| format!("{} · {}", t(&c.set_label), t(&c.group)), |d| format!("{} · {}", said(d), t(&c.set_label))) }

/// How large what else a case is called is written, from one of its lines to the next, and how much of the tile it leaves.
const ALSO: f32 = 12.0;
const LINES: f32 = 14.0;
fn aside() -> f32 { if kit::phone() { 14.0 } else { 12.0 } }

/// The most lines a case's name takes: over that, it is cut.
const NAME: usize = 3;

/// How many lines words of these widths take in `room`, spaces in them; too many where one of them would be cut in two.
fn rows_of(words: &[f32], room: f32) -> usize {
    if words.iter().any(|w| *w > room) { return NAME + 1 }
    let (mut rows, mut x) = (1, 0.0);
    for w in words {
        if x > 0.0 && x + w > room { (rows, x) = (rows + 1, 0.0) }
        x += w;
    }
    rows
}

/// The words of a name in a grid, by how wide each is with its space, from the font alone: a set has hundreds of them.
fn words_of(ui: &Ui, s: &str, size: f32, weight: u16) -> Vec<f32> {
    let font = egui::FontId::new(size, text(weight));
    s.split_inclusive(' ').map(|w| ui.fonts_mut(|f| w.chars().map(|c| f.glyph_width(&font, c)).sum())).collect()
}

/// A group of cases to lay out: what else each is called, under its name, and the names too long for the narrowest tile (how
/// wide each of their words is), and the room the group's own name takes.
struct Group {
    name: String,
    cases: Vec<&'static Case>,
    also: Vec<Vec<f32>>,
    long: Vec<Vec<f32>>,
    wide: f32,
}

impl Group {
    fn new(ui: &Ui, name: String, cases: Vec<&'static Case>, title: bool) -> Self {
        // Kept for all of them once one is called anything else than its name says. A phone's OLL go by their numbers: what
        // they are called is in their sheet.
        let also = if (!kit::phone() || title || !cases.iter().all(|c| c.set_label.contains("OLL"))) && cases.iter().any(|c| c.named()) { cases.iter().filter_map(|c| c.detail()).map(|d| words_of(ui, &said(d), ALSO, 500)).collect() } else { vec![] };
        let count = tf("{0} of {1}", &[&cases.len(), &cases.len()]);
        let wide = width_of(ui, &name, 16.0) + 20.0 + width_of(ui, count, 15.0);
        let long = cases.iter().map(|c| called(c, title)).filter(|s| s.chars().count() > 4).map(|s| words_of(ui, &s, 14.0, 600)).filter(|w| w.iter().sum::<f32>() > 36.0).collect();
        Self { name, cases, also, long, wide }
    }

    /// How many lines its cases' names take under tiles this wide.
    fn rows(&self, w: f32) -> usize { self.long.iter().map(|words| rows_of(words, w - 16.0)).max().unwrap_or(1).min(NAME + 1) }

    /// How many lines what else they are called takes there: none, one or two.
    fn also(&self, w: f32) -> usize { self.also.iter().map(|words| rows_of(words, w - aside())).max().unwrap_or(0).min(2) }

    fn said(&self, w: f32) -> Said { Said { rows: self.rows(w).min(NAME), also: self.also(w) } }
}

struct Tile {
    case: &'static Case,
    rect: Rect,
    said: Said,
    /// How wide its name can be, its lines as even as they can.
    name: f32,
}

/// What a line of a grid keeps under its pictures: the lines its cases' names take, then those of what else they are called.
#[derive(Clone, Copy)]
struct Said {
    rows: usize,
    also: usize,
}

impl Said {
    fn tall(self) -> f32 { 24.0 + 18.0 * (self.rows - 1) as f32 + if self.also > 0 { 18.0 + LINES * (self.also - 1) as f32 } else { 0.0 } }

    /// Enough for both.
    fn with(self, other: Self) -> Self { Self { rows: self.rows.max(other.rows), also: self.also.max(other.also) } }
}

/// A group's name over its cases.
struct Band {
    name: String,
    cases: Vec<&'static Case>,
    rect: Rect,
    /// On a phone, all it holds: its name, then its cases, whose places among the plan's are `tiles`.
    card: Option<Rect>,
    tiles: std::ops::Range<usize>,
}

impl Band {
    /// What a group is known by, folded or not.
    fn key(&self, ask: &Ask) -> String { format!("{}/{}", ask.set, self.name) }
}

/// A line of a grid: the columns of each of its groups, how many rows they take, and what is said under their cases.
struct Line {
    cols: Vec<usize>,
    rows: usize,
    said: Said,
}

/// A grid laid out from its top left, once for what it is asked for and the room it has: a frame only draws what is seen
/// of it. The groups small enough stand side by side, and a line's cases go from one margin of the page to the other.
struct Plan {
    ask: Ask,
    room: egui::Vec2,
    tongue: &'static str,
    tiles: Vec<Tile>,
    bands: Vec<Band>,
    height: f32,
}

impl Plan {
    fn groups(ui: &Ui, step: &Step, ask: &Ask) -> Vec<Group> {
        if ask.query.is_empty() { return catalog().groups(&ask.set).into_iter().map(|(g, cs)| Group::new(ui, t(&g), cs, false)).collect() }
        // A search looks among the step's cases (its sets' all), in their groups, named after their set when it has several.
        step.sets.iter().flat_map(|s| {
            let set = (step.sets.len() > 1).then(|| catalog().set(s).map_or_else(String::new, |x| format!("{} · ", t(&x.label)))).unwrap_or_default();
            catalog().groups(s).into_iter().filter_map(|(g, mut cs)| {
                cs.retain(|c| c.matches(&ask.query));
                (!cs.is_empty()).then(|| Group::new(ui, format!("{set}{}", t(&g)), cs, true))
            }).collect::<Vec<_>>()
        }).collect()
    }

    fn new(ui: &Ui, step: &Step, ask: Ask, whole: egui::Vec2) -> Self {
        let groups = Self::groups(ui, step, &ask);
        // A phone's groups are cards, their cases within them.
        let cards = kit::phone() && (groups.len() > 1 || !ask.query.is_empty());
        let within = if cards { WITHIN } else { 0.0 };
        let room = vec2(whole.x - 2.0 * within, whole.y);
        // A search keeps the size its set's cases have.
        let per = if ask.query.is_empty() { Self::per(&groups, &ask.set, room) } else { Self::per(&Self::groups(ui, step, &Ask { query: String::new(), ..ask.clone() }), &ask.set, room) };
        let (w, side) = (Self::wide(per, room.x), kit::margin());
        let bands_h = if cards { HEAD } else { Self::bands_h(&groups, !ask.query.is_empty()) };
        let (mut tiles, mut bands, mut y) = (vec![], vec![], 0.0);
        let lines = Self::lines(&groups, per, room.x);
        let mut groups = groups.into_iter();
        for line in lines {
            if y > 0.0 { y += if cards { 8.0 } else { NEXT } }
            let step = Self::step(line.cols.iter().sum(), per, room.x);
            let tall = Self::tall(w, line.said);
            let column = |i: usize| side + within + (step * i as f32).round();
            let (mut from, top) = (0, y);
            let tall_of = bands_h + Self::rows_h(line.rows, w, line.said) + within;
            for (i, &cols) in line.cols.iter().enumerate() {
                let Some(g) = groups.next() else { break };
                let first = tiles.len();
                for (k, &case) in g.cases.iter().enumerate() {
                    let at = pos2(column(from + k % cols), y + bands_h + (k / cols) as f32 * (tall + LINE));
                    let mut name = w;
                    if line.said.rows > 1 {
                        let words = words_of(ui, &called(case, !ask.query.is_empty()), 14.0, 600);
                        let rows = rows_of(&words, w - 16.0);
                        while rows > 1 && rows <= NAME && rows_of(&words, name - 20.0) == rows { name -= 4.0 }
                    }
                    tiles.push(Tile { case, name, rect: Rect::from_min_size(at, vec2(w, tall)), said: line.said });
                }
                // Its band as wide as its cases, to the page's margin at the end of the line.
                let ends = column(from)..=(if i + 1 == line.cols.len() { room.x - side } else { column(from + cols) - NEXT });
                let card = cards.then(|| Rect::from_x_y_ranges(side..=whole.x - side, top..=top + tall_of));
                if bands_h > 0.0 { bands.push(Band { name: g.name, cases: g.cases, card, tiles: first..tiles.len(), rect: card.map_or_else(|| Rect::from_x_y_ranges(ends, y..=y + bands_h - UNDER), |c| c.with_max_y(top + HEAD)) }) }
                from += cols;
            }
            y += bands_h + Self::rows_h(line.rows, w, line.said) + within;
        }
        Self { ask, room: whole, tongue: qbix_core::i18n::language(), tiles, bands, height: y }
    }

    /// What the names of the groups take over their cases: nothing over one group alone, but in a search, which says where
    /// it was found.
    fn bands_h(groups: &[Group], search: bool) -> f32 { if groups.len() > 1 || search { if kit::phone() { 44.0 + UNDER } else { 40.0 + UNDER } } else { 0.0 } }

    /// A case's tile: how wide when a line holds `per` of them, and how tall.
    fn wide(per: usize, room: f32) -> f32 { ((room - 2.0 * kit::margin() + GAP) / per as f32 - GAP).floor() }
    fn picture(w: f32) -> f32 { w - if kit::phone() { 10.0 } else { 20.0 } }
    fn tall(w: f32, said: Said) -> f32 { 6.0 + Self::picture(w) + 4.0 + said.tall() + 8.0 }
    fn rows_h(rows: usize, w: f32, said: Said) -> f32 { rows as f32 * (Self::tall(w, said) + LINE) - LINE }

    /// From one case of a line to the next, `taken` of its `per` places being taken: a line is spread from
    /// margin to margin, but where a few cases would stand far apart: they stay side by side. A phone's columns are those
    /// of all its lines.
    fn step(taken: usize, per: usize, room: f32) -> f32 {
        let across = if kit::phone() || taken * 5 < per * 2 { per } else { taken };
        if across > 1 { (room - 2.0 * kit::margin() - Self::wide(per, room)) / (across - 1) as f32 } else { 0.0 }
    }

    /// The columns the groups of a line take, at least as wide as their names; none when they are more than `per`.
    fn fit(line: &[Group], per: usize, room: f32) -> Option<Vec<usize>> {
        let mut cols: Vec<usize> = line.iter().map(|g| g.cases.len()).collect();
        loop {
            let taken = cols.iter().sum();
            if taken > per { return None }
            let step = Self::step(taken, per, room);
            let Some(i) = (0..cols.len()).find(|&i| line[i].wide + 40.0 + NEXT > cols[i] as f32 * step) else { return Some(cols) };
            cols[i] += 1;
        }
    }

    /// The groups line by line, side by side while they fit; one that takes more than a line has its own, as even as they
    /// can be. On a phone, each has its own.
    fn lines(groups: &[Group], per: usize, room: f32) -> Vec<Line> {
        let (mut lines, mut from, w) = (vec![], 0, Self::wide(per, room));
        while from < groups.len() {
            let mut line = Line { cols: vec![per], rows: groups[from].cases.len().div_ceil(per), said: groups[from].said(w) };
            if !kit::phone() && line.rows > 1 { line.cols = vec![groups[from].cases.len().div_ceil(line.rows)] }
            let mut to = from + 1;
            if !kit::phone() && line.rows == 1 {
                if let Some(cols) = Self::fit(&groups[from..to], per, room) { line.cols = cols }
                while to < groups.len() && let Some(cols) = Self::fit(&groups[from..=to], per, room) {
                    line.cols = cols;
                    line.said = line.said.with(groups[to].said(w));
                    to += 1;
                }
            }
            lines.push(line);
            from = to;
        }
        lines
    }

    /// How many cases a line holds. On a phone four, five where a drawing from above and a short name are all they say,
    /// fewer where their names would take more than two lines.
    /// Elsewhere what leaves the fewest places empty: all of them in sight if they can be, larger when it changes nothing.
    fn per(groups: &[Group], set: &str, room: egui::Vec2) -> usize {
        let names = |per: usize| groups.iter().map(|g| g.rows(Self::wide(per, room.x))).max().unwrap_or(1);
        if kit::phone() {
            let most = if groups.iter().any(|g| !g.also.is_empty() || g.cases.iter().all(|c| c.set_label.contains("OLL"))) || catalog().cases_of_set(set).any(|c| !crate::cube3d::top_view(&c.stage)) { 4 } else { 5 };
            return (2..=most).rev().find(|&per| names(per) <= 2).unwrap_or(2);
        }
        let score = |per: usize| {
            let (w, lines) = (Self::wide(per, room.x), Self::lines(groups, per, room.x));
            let tall = lines.iter().map(|l| Self::bands_h(groups, false) + Self::rows_h(l.rows, w, l.said) + NEXT).sum::<f32>() - NEXT;
            // Spread over a line, its empty places are less of a hole than at its end.
            let places = |l: &Line| per as f32 * l.rows as f32;
            let empty = |l: &Line| (per - l.cols.iter().sum::<usize>()) as f32 * l.rows as f32 * if Self::step(l.cols.iter().sum(), per, room.x) > w + 2.0 * GAP { 0.75 } else { 1.0 };
            let full = 1.0 - lines.iter().map(empty).sum::<f32>() / lines.iter().map(places).sum::<f32>().max(1.0);
            full + w / 800.0 + if tall <= room.y { 2.0 } else if w > 136.0 { -2.0 } else { 0.0 } - [0.0, 1.5, 6.0][names(per).clamp(2, 4) - 2]
        };
        (1..80).filter(|&per| (104.0..=240.0).contains(&Self::wide(per, room.x))).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(1)
    }

    /// The same cases, called the same: nothing to change on the screen.
    fn same(&self, other: &Plan) -> bool { self.tiles.len() == other.tiles.len() && self.ask.query.is_empty() == other.ask.query.is_empty() && self.tiles.iter().zip(&other.tiles).all(|(a, b)| std::ptr::eq(a.case, b.case)) }
}

/// How the grid goes from what it showed to what it is asked for, all of it at once.
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Still,
    /// Another set comes in from its side as the one before goes out.
    Slide(f32),
    /// The ground closes over the cases, the next ones made ready under it, then opens on them: a search has no side to
    /// come from.
    Shut,
    Open,
}

/// The grid on the screen.
struct Shelf {
    plan: Option<Rc<Plan>>,
    pass: Pass,
    /// How far the set that comes in has come, or how much of the ground is over the cases.
    m: Spring,
    /// What was seen as it began to change, and whether what is over the grid in its scroll went with it.
    left: Vec<egui::epaint::ClippedShape>,
    whole: bool,
    /// How many cases the frame before drew, and whether they were all those in sight.
    drawn: usize,
    ready: bool,
    /// Where each set was left in its scroll.
    places: std::collections::HashMap<String, f32>,
    /// The frame it was last drawn in: one laid out twice is one moment.
    frame: u64,
    /// How open each group that was folded is, from 1 to nothing but its name.
    folds: std::collections::HashMap<String, Spring>,
}

/// Where the groups folded are kept, each on a line.
const FOLDED: &str = "algs.folded";

impl Shelf {
    /// How open each group of `plan` is, and how much of its height they all leave. A search opens them all.
    fn opens(&mut self, ctx: &Ctx, plan: &Plan) -> (Vec<f32>, f32) {
        let folded = ctx.store.settings.pref(FOLDED).unwrap_or_default();
        let mut left = 0.0;
        let opens = plan.bands.iter().map(|b| {
            let Some(card) = b.card.filter(|_| plan.ask.query.is_empty()) else { return 1.0 };
            let key = b.key(&plan.ask);
            let to = if folded.lines().any(|f| f == key) { 0.0 } else { 1.0 };
            let f = self.folds.entry(key).or_insert(Spring::smooth(to));
            f.to(to);
            let k = f.value.max(0.0);
            left += (card.height() - HEAD) * (1.0 - k);
            k
        }).collect();
        (opens, left)
    }

    fn step(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        if frame == self.frame { return }
        self.frame = frame;
        let dt = ctx.input(|i| i.stable_dt);
        if self.folds.values_mut().fold(false, |moving, f| f.step(dt) | moving) { ctx.request_repaint() }
        let moving = self.m.step(dt);
        self.pass = match self.pass {
            Pass::Shut if self.m.value > 0.97 && self.ready => {
                self.m = Spring::quick(1.0);
                self.m.to(0.0);
                Pass::Open
            }
            Pass::Slide(_) | Pass::Open if !moving => Pass::Still,
            p => p,
        };
        if matches!(self.pass, Pass::Still | Pass::Open) { self.left.clear() }
        if self.pass != Pass::Still { ctx.request_repaint() }
    }
}

/// The place in what is painted where the next thing goes.

/// Paints again what was seen, `by` further, within `clip`.
fn again(ui: &Ui, seen: &[egui::epaint::ClippedShape], by: egui::Vec2, clip: Rect) {
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        for s in seen {
            let clip = s.clip_rect.translate(by).intersect(clip);
            if !clip.is_positive() { continue }
            let at = list.next_idx();
            list.add(clip, s.shape.clone());
            list.mutate_shape(at, |x| x.transform_after_tessellation = egui::emath::TSTransform::from_translation(by) * s.transform_after_tessellation);
        }
    });
}

impl Page {
    pub fn new() -> Self {
        let shelf = Shelf { plan: None, pass: Pass::Still, m: Spring::smooth(0.0), left: vec![], whole: false, drawn: 0, ready: true, places: Default::default(), frame: 0, folds: Default::default() };
        Self { case: None, lesson: None, shown: Spring::dialog(0.0), open: false, player: None, alg: String::new(), goal: None, back: None, next: None, play_next: false, speed: 1.0, opened: Default::default(), menu: Spring::dialog(0.0), menu_open: false, query: String::new(), selected: vec![], context: None, context_m: Spring::dialog(0.0), context_open: false, learned: Default::default(), shelf: shelf.into() }
    }

    fn puzzle(ctx: &Ctx) -> String { ctx.store.settings.pref("algs.puzzle").unwrap_or("333").to_string() }

    fn method(ctx: &Ctx) -> Option<&'static Method> {
        let p = Self::puzzle(ctx);
        let all = methods::of(&p);
        let id = ctx.store.settings.pref(&format!("algs.method.{p}")).map(String::from).unwrap_or_else(|| if p == "333" { "cfop".into() } else { all.first().map_or_else(String::new, |m| m.id.clone()) });
        all.iter().copied().find(|m| m.id == id).or_else(|| all.first().copied())
    }

    fn step_index(ctx: &Ctx) -> usize {
        let m = Self::method(ctx);
        let i: usize = m.and_then(|m| ctx.store.settings.pref(&format!("algs.step.{}", m.id))).and_then(|s| s.parse().ok()).unwrap_or_else(|| m.and_then(|m| m.steps.iter().position(|s| !s.sets.is_empty())).unwrap_or(0));
        i.min(m.map_or(0, |m| m.steps.len().saturating_sub(1)))
    }

    fn step(ctx: &Ctx) -> Option<&'static Step> { Self::method(ctx).and_then(|m| m.steps.get(Self::step_index(ctx))) }

    fn set(ctx: &Ctx) -> Option<String> {
        let step = Self::step(ctx)?;
        let chosen = ctx.store.settings.pref(&format!("algs.set.{}", step.title)).map(String::from);
        chosen.filter(|s| step.sets.contains(s)).or_else(|| step.sets.first().cloned())
    }

    /// Opens the page on a case (from the training or a search).
    pub fn show(&mut self, id: &str, ctx: &Ctx) {
        (self.case, self.lesson) = (Some(id.to_string()), None);
        self.open = true;
        self.opened.set(true);
        self.load_player(ctx);
    }

    fn player_of(ctx: &Ctx, c: &Case, alg: &str) -> Option<Player> {
        let p = Player::new(c.size()?, &c.setup, alg, crate::cube3d::Mask::for_stage(&c.stage));
        Some(if inverse(ctx) { p.undone() } else { p })
    }

    fn load_player(&mut self, ctx: &Ctx) {
        (self.goal, self.back, self.next, self.play_next) = (None, None, None, false);
        let case = self.case.as_deref().and_then(|id| catalog().case(id));
        self.alg = case.and_then(|c| chosen(ctx, c)).unwrap_or_default();
        self.player = case.and_then(|c| Self::player_of(ctx, c, &self.alg));
        if let Some(p) = &mut self.player { p.speed = self.speed }
    }

    /// The case's main algorithm is another one: the cube goes back to its start, then has it.
    fn follow(&mut self, ctx: &Ctx) {
        let Some(c) = self.case.as_deref().and_then(|id| catalog().case(id)) else { return };
        let alg = chosen(ctx, c).unwrap_or_default();
        if alg == self.alg { return }
        self.next = Self::player_of(ctx, c, &alg).map(|p| p.moves);
        self.alg = alg;
        self.play_next = false;
        self.go(0);
    }

    /// The moves done of the algorithm on the cube, and how many it has.
    fn done(&self) -> Option<(usize, usize)> {
        let p = self.player.as_ref()?;
        Some(self.back.as_ref().map_or((p.at, p.moves.len()), |(own, from)| (2 * from - p.at, own.len())))
    }

    /// Whether it plays on by itself, rather than go to where it was asked.
    fn plays(&self) -> bool { self.play_next || (self.goal.is_none() && self.player.as_ref().is_some_and(|p| p.playing)) }

    /// Takes the cube to where `n` moves are done, turn by turn, once the turn being made is.
    fn go(&mut self, n: usize) {
        self.goal = Some(if self.next.is_some() { 0 } else { n });
        if self.player.as_ref().is_some_and(|p| !p.playing) { self.head_on() }
    }

    /// The cube is between two turns: on towards the goal, forwards or taking moves back, or there.
    fn head_on(&mut self) {
        let Some((at, _)) = self.done() else { return };
        let Some(p) = &mut self.player else { return };
        if let Some((own, _)) = self.back.take() { p.moves = own }
        p.seek(at);
        p.speed = self.speed;
        if let Some(goal) = self.goal.filter(|g| *g != at) {
            // One turn at the pace of a hand, many in about half a second.
            p.speed = (goal.abs_diff(at) as f32 * 0.9).clamp(1.6, 14.0).max(self.speed);
            if goal < at {
                let own = p.moves.clone();
                p.moves.truncate(at);
                p.moves.extend(own[..at].iter().rev().map(|m| qbix_core::alg::invert_token(m)));
                self.back = Some((own, at));
            }
            p.play();
            return;
        }
        self.goal = None;
        if let Some(moves) = self.next.take() {
            p.moves = moves;
            p.restart();
        }
        if std::mem::take(&mut self.play_next) && !p.moves.is_empty() { p.play() }
    }

    fn step_player(&mut self, dt: f32) -> bool {
        let Some(p) = &mut self.player else { return false };
        let was = p.at;
        let moving = p.step(dt);
        // A turn is over.
        if p.at != was {
            let (there, over) = (self.done().zip(self.goal).is_some_and(|((at, _), goal)| if self.back.is_some() { at <= goal } else { at >= goal }), self.player.as_ref().is_some_and(|p| !p.playing));
            if there || over { self.head_on() }
        }
        moving || self.player.as_ref().is_some_and(|p| p.playing)
    }

    pub fn step_motion(&mut self, dt: f32) -> bool {
        self.shown.to(self.open as u8 as f32);
        self.context_m.to(self.context_open as u8 as f32);
        let mut moving = self.menu.step(dt) | self.shown.step(dt) | self.context_m.step(dt);
        moving |= self.step_player(dt);
        moving
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        // A selection is of the cases shown: another step, set, puzzle or method lets it go.
        if matches!(msg, Msg::Step(_) | Msg::Set(_) | Msg::Puzzle(_) | Msg::Method(_)) {
            self.selected.clear();
            self.context_open = false;
        }
        match msg {
            Msg::Menu(open) => {
                self.menu_open = open;
                self.menu.to(open as u8 as f32);
            }
            Msg::Puzzle(p) => {
                ctx.store.settings.set_pref("algs.puzzle", p);
                self.query.clear();
                self.open = false;
                ctx.changed();
            }
            Msg::Method(m) => {
                let p = Self::puzzle(ctx);
                ctx.store.settings.set_pref(&format!("algs.method.{p}"), m);
                self.menu_open = false;
                self.menu.to(0.0);
                self.query.clear();
                self.open = false;
                ctx.changed();
            }
            Msg::Select(ids) => self.selected = ids,
            Msg::Toggle(id) => {
                if let Some(i) = self.selected.iter().position(|x| *x == id) { self.selected.remove(i); } else { self.selected.push(id) }
            }
            Msg::Context(c) => {
                self.context_open = c.is_some();
                if let Some((x, y, ids)) = c { self.context = Some((egui::pos2(x, y), ids)) }
            }
            Msg::LearnAll(ids, on) => {
                for id in ids {
                    let algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                    ctx.store.set_learned(&id, on, algs);
                }
                self.context_open = false;
                ctx.changed();
                self.follow(ctx);
            }
            Msg::Step(i) => {
                if let Some(m) = Self::method(ctx) { ctx.store.settings.set_pref(&format!("algs.step.{}", m.id), i.to_string()) }
                self.query.clear();
                ctx.changed();
            }
            Msg::Set(s) => {
                if let Some(step) = Self::step(ctx) { ctx.store.settings.set_pref(&format!("algs.set.{}", step.title), s) }
                self.query.clear();
                ctx.changed();
            }
            Msg::Folded(groups) => {
                ctx.store.settings.set_pref(FOLDED, groups);
                ctx.changed();
            }
            Msg::Case(id) => {
                if self.open && self.case.as_deref() == Some(&id) {
                    self.open = false;
                } else {
                    self.show(&id, ctx);
                }
            }
            Msg::Close => self.open = false,
            Msg::Lesson(step, alg) => {
                let lesson = Lesson::new(step, alg, &Self::puzzle(ctx));
                (self.goal, self.back, self.next, self.play_next) = (None, None, None, false);
                (self.case, self.lesson, self.open) = (None, Some(lesson), true);
                self.opened.set(true);
                (self.alg, self.player) = (alg.alg.clone(), lesson.player(&alg.alg));
                if let Some(p) = &mut self.player { p.speed = self.speed }
            }
            Msg::Try(alg) => if let Some(lesson) = self.lesson.filter(|_| self.alg != alg) {
                // Back to the case, then the other one plays.
                self.next = lesson.player(&alg).map(|p| p.moves);
                (self.alg, self.play_next) = (alg, true);
                self.go(0);
            },
            Msg::Known(key, i) => {
                let mut known = known(ctx, &key);
                if let Some(at) = known.iter().position(|k| *k == i) { known.remove(at); } else { known.push(i) }
                ctx.store.settings.set_pref(&key, known.iter().map(usize::to_string).collect::<Vec<_>>().join(" "));
                ctx.changed();
            }
            Msg::Learned(id, on) => {
                let algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                ctx.store.set_learned(&id, on, algs);
                ctx.changed();
                self.follow(ctx);
            }
            Msg::Choose(id, alg) => {
                // The others it was learned with stay, after it.
                let mut algs = ctx.store.learned.get(&id).cloned().unwrap_or_default();
                algs.retain(|a| *a != alg);
                algs.insert(0, alg);
                ctx.store.set_learned(&id, true, algs);
                ctx.changed();
                self.follow(ctx);
            }
            Msg::Inverse => {
                let on = if inverse(ctx) { "off" } else { "on" };
                ctx.store.settings.set_pref("algs.inverse", on);
                ctx.changed();
                self.load_player(ctx);
            }
            Msg::Play => {
                let (at, all) = self.done().unwrap_or_default();
                if self.plays() {
                    // The turn being made is made to its end.
                    self.play_next = false;
                    if self.goal.is_none() { self.goal = Some(at + 1) }
                } else {
                    // From the start again once at the end, the moves taken back first.
                    self.play_next = true;
                    self.go(if at >= all { 0 } else { at });
                }
            }
            Msg::Back | Msg::Forward | Msg::Restart | Msg::Seek(_) => if let Some((at, all)) = self.done() {
                self.play_next = false;
                // Pressed again before it is there, one move further.
                let from = self.goal.unwrap_or(at);
                self.go(match msg {
                    Msg::Back => from.saturating_sub(1),
                    Msg::Forward => (from + 1).min(all),
                    Msg::Seek(n) => n.min(all),
                    _ => 0,
                });
            },
            Msg::Speed => {
                self.speed = diagram::next_speed(self.speed);
                if self.goal.is_none() && let Some(p) = &mut self.player { p.speed = self.speed }
            }
            Msg::Drag(x, y) => if let Some(p) = &mut self.player { p.turn_view(x, y) },
            Msg::DragEnd => if let Some(p) = &mut self.player { p.settle_view() },
            Msg::Query(q) => self.query = q,
            Msg::Mastered(key, on) => {
                ctx.store.settings.set_pref(&key, if on { "1" } else { "" });
                ctx.changed();
            }
            Msg::Train(_) | Msg::TrainSteps(_) => {}
        }
        Task::none()
    }

    pub fn escape(&mut self) {
        if self.context_open {
            self.context_open = false;
        } else if !self.selected.is_empty() && !self.open {
            self.selected.clear();
        } else if self.menu_open {
            self.menu_open = false;
            self.menu.to(0.0);
        } else if self.open {
            self.open = false;
        } else {
            self.query.clear();
        }
    }

    /// How many of a step's cases are learned, and how many they are.
    fn learned_of(ctx: &Ctx, step: &Step) -> (usize, usize) {
        let ids = || step.sets.iter().flat_map(|s| catalog().cases_of_set(s));
        (ids().filter(|c| ctx.store.is_learned(&c.id)).count(), ids().count())
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> View<'a, Msg> {
        let puzzle = Self::puzzle(ctx);
        let method = Self::method(ctx);
        let label = format!("{}{}", t(&qbix_core::puzzles::puzzle(&puzzle).label), method.map_or_else(String::new, |m| format!(" · {}", t(&m.name))));
        let step_i = Self::step_index(ctx);
        let body_puzzle = puzzle.clone();
        let cases = Self::step(ctx).is_some_and(|s| !s.sets.is_empty());
        let shown = Self::set(ctx).filter(|_| cases).and_then(|s| catalog().set(&s));
        // A search is in all the step's sets.
        let searching = cases && !self.query.trim().is_empty();
        let title = shown.filter(|_| !searching).map(|s| t(&s.label)).or_else(|| Self::step(ctx).map(|s| t(&s.title))).unwrap_or_else(|| t("Algs"));
        let mut view = View::new(title, move |ui: &mut Ui, out: &mut Vec<Msg>| match (method, Self::step(ctx)) {
            (Some(_), Some(step)) if !step.sets.is_empty() => self.cases(ui, ctx, step, out),
            (Some(_), Some(step)) => self.explain(ui, ctx, step, &body_puzzle, out),
            _ => kit::middle(ui, "no-method", |ui| kit::empty(ui, t("No method yet"), t("This puzzle's algorithms are coming."))),
        });
        if let Some(m) = method {
            let learned = self.learned.get(ctx, (puzzle.clone(), m.id.clone()), || m.steps.iter().map(|s| Self::learned_of(ctx, s)).collect());
            view.tabs = m.steps.iter().zip(learned.iter()).enumerate().map(|(i, (s, &(l, n)))| {
                let done = n == 0 && ctx.store.settings.pref(&format!("course.{puzzle}.{}", s.title)) == Some("1");
                let name = if n > 0 && !ctx.phone && m.steps.len() < 7 { format!("{} {l}/{n}", t(&s.title)) } else if done { format!("{} ✓", t(&s.title)) } else { t(&s.title) };
                (name, Msg::Step(i), i == step_i)
            }).collect();
            let of = puzzle.clone();
            view.faces = Some(Box::new(move || m.steps.iter().zip(learned.iter()).map(|(s, &(l, n))| if n > 0 { Face::Share(l, n, None) } else { Face::Lesson(ctx.store.settings.pref(&format!("course.{of}.{}", s.title)) == Some("1")) }).collect()));
        }
        // Cubes lie on the ground, and their colours are the only ones there: the page's own is for what is learned, and for
        // a phone's dock, the same under every page.
        view.block = if ctx.phone { Block { start: cases, ..Block::default() } } else { Block::none() };
        // Another puzzle or method is another page, on the side of its place in the menu.
        let place = |of: Option<usize>| of.map_or(0, |i| i as i32 + 1);
        view.depth = place(qbix_core::puzzles::puzzles().iter().position(|p| p.id == puzzle)) * 100 + place(method.and_then(|m| methods::of(&puzzle).iter().position(|x| x.id == m.id)));
        // Where the window is low, its room is the cases'.
        if let Some(set) = shown && (ctx.phone || ctx.height >= LOW) {
            let ids = || catalog().cases_of_set(&set.id);
            let learned = match Self::step(ctx) {
                Some(step) if searching => Self::learned_of(ctx, step),
                _ => (ids().filter(|c| ctx.store.is_learned(&c.id)).count(), ids().count()),
            };
            view.say = Some(if searching && ctx.phone { qbix_core::i18n::plural(self.found(), "{0} case", "{0} cases") } else { tf("{0} of {1} learned", &[&learned.0, &learned.1]) });
        }
        let (menu_open, phone) = (self.menu_open, ctx.phone);
        // On a phone, it is the puzzle alone where the names of the steps, beside it, would have no room.
        view.tools = vec![piece(move |ui, out| {
            let step = |ui: &Ui| method.map_or(0.0, |m| m.steps.iter().map(|s| width_of(ui, t(&s.title), 14.0)).fold(0.0, f32::max));
            let label = if phone && width_of(ui, &label, 14.0) + 53.0 + 8.0 + step(ui) + 61.0 > ui.available_width() { label.split(" · ").next().unwrap_or_default().to_string() } else { label };
            if crate::picker::button(ui, label, menu_open, 1.0) { out.push(Msg::Menu(!menu_open)) }
        })];
        // The menu of methods, and the case opened, each over the page as it comes and goes: in a dialog on the
        // desktop, in the sheet that rises from the bottom on a phone.
        let (m, shown) = (self.menu.value, self.shown.value);
        let opened = self.case.as_deref().and_then(|id| catalog().case(id));
        if phone && let Some(c) = opened {
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                kit::with_foot(
                    ui,
                    "case-foot",
                    14.0,
                    out,
                    |ui, out| if kit::button(Look::Primary, None, t("Train this case"), false).width(W::Fill).height(54.0).show(ui).clicked() { out.push(Msg::Train(vec![c.id.clone()])) },
                    |ui, out| {
                        // The cube on the ground; what is one's own of the case (its time, its algorithm) on the page's
                        // colour, then what else there is to know of it.
                        kit::wide_scroll(ui, "case", |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            kit::inset(ui, |ui| ui.vertical_centered(|ui| self.player_view(ui, Some(c), 250.0, 0.0, out)));
                            ui.add_space(18.0);
                            kit::band(ui, 0, 20.0, |ui| {
                                ui.spacing_mut().item_spacing.y = 12.0;
                                self.pace_view(ui, ctx, c);
                                self.algorithm_view(ui, ctx, c, out);
                            });
                            ui.add_space(22.0);
                            kit::inset(ui, |ui| self.rest_view(ui, ctx, c, out));
                        })
                    },
                )
            });
            view.drawer = Some(crate::page::Drawer { wide: false, open: self.open, key: c.id.clone(), title: c.said(), sub: Some(told(c)), back: None, from: Some(tile_id(c)), close: Msg::Close, body });
        }
        if phone && let Some(l) = self.lesson {
            let body = piece(move |ui: &mut Ui, out: &mut Vec<Msg>| {
                kit::with_foot(ui, "lesson-foot", 14.0, out, |ui, out| Self::lesson_steps(ui, &l, true, out), |ui, out| {
                    kit::wide_scroll(ui, "lesson", |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if self.player.is_some() { kit::inset(ui, |ui| ui.vertical_centered(|ui| self.player_view(ui, None, 250.0, 0.0, out))); }
                        ui.add_space(18.0);
                        kit::band(ui, 0, 20.0, |ui| self.lesson_alg(ui, &l, out));
                        ui.add_space(22.0);
                        kit::inset(ui, |ui| self.lesson_rest(ui, &l, out));
                    })
                })
            });
            view.drawer = Some(crate::page::Drawer { wide: false, open: self.open, key: format!("{}/{}", l.step.title, l.alg.name), title: t(&l.alg.name), sub: Some(l.told()), back: None, from: Some(l.id()), close: Msg::Close, body });
        }
        let (case, lesson) = (opened.filter(|_| !phone && shown > 0.002), self.lesson.filter(|_| !phone && shown > 0.002));
        let context_m = self.context_m.value;
        let context = self.context.clone().filter(|_| context_m > 0.002);
        if m > 0.002 || case.is_some() || lesson.is_some() || context.is_some() {
            let right = if phone { 20.0 } else { 40.0 + 44.0 };
            view.overlay = Some(piece(move |ui, out| {
                if m > 0.002 { shell::popover(ui, phone, m, Msg::Menu(false), 76.0, right, out, |ui, out| self.menu_view(ui, ctx, &puzzle, out)) }
                if let Some(c) = case { self.case_dialog(ui, ctx, c, shown, out) }
                if let Some(l) = lesson { self.lesson_dialog(ui, &l, shown, out) }
                if let Some((at, ids)) = context { shell::menu_at(ui, context_m, at, Msg::Context(None), out, |ui, out| Self::context_view(ui, ctx, &ids, out)) }
            }));
        }
        view
    }

    /// What a right press offers for the cases it was on: train them, mark them learned or new, open the one.
    fn context_view(ui: &mut Ui, ctx: &Ctx, ids: &[String], out: &mut Vec<Msg>) {
        let n = ids.len();
        let learned = ids.iter().filter(|id| ctx.store.is_learned(id)).count();
        let item = |ui: &mut Ui, g: char, name: String, colour: Color| press(Look::Tab { on: false }, vec![Bit::Icon(g, 15.0, colour), Bit::Text(name, 14.0, 500, ink()), Bit::Fill]).width(W::Fill).height(36.0).padding(10.0, 0.0).spacing(10.0).show(ui).clicked();
        if n > 1 {
            egui::Frame::new().inner_margin(Margin { left: 10, right: 10, top: 6, bottom: 6 }).show(ui, |ui| kit::label(ui, qbix_core::i18n::plural(n, "{0} case", "{0} cases")));
        }
        if n == 1 && item(ui, icon::EYE, t("Open"), ink3()) {
            out.push(Msg::Context(None));
            out.push(Msg::Case(ids[0].clone()));
        }
        if item(ui, icon::DUMBBELL, if n == 1 { t("Train this case") } else { tf("Train these {0} cases", &[&n]) }, acc_ink()) {
            out.push(Msg::Context(None));
            out.push(Msg::Train(ids.to_vec()));
        }
        if learned < n && item(ui, icon::CHECK, t("Mark as learned"), ok()) { out.push(Msg::LearnAll(ids.to_vec(), true)) }
        if learned > 0 && item(ui, icon::RESET, t("Mark as new"), ink3()) { out.push(Msg::LearnAll(ids.to_vec(), false)) }
        if n > 1 && item(ui, icon::CLOSE, t("Let them go"), ink3()) {
            out.push(Msg::Context(None));
            out.push(Msg::Select(vec![]));
        }
    }

    fn menu_view(&self, ui: &mut Ui, ctx: &Ctx, puzzle: &str, out: &mut Vec<Msg>) {
        let current = Self::method(ctx).map(|m| m.id.clone());
        egui::Frame::new().inner_margin(8).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let (lw, rw) = if ctx.phone { (130.0, 180.0) } else { (170.0, 230.0) };
                ui.allocate_ui(vec2(lw, 0.0), |ui| {
                    kit::column(ui, 10.0, |ui| {
                        kit::label(ui, t("Puzzle"));
                        kit::column(ui, 2.0, |ui| {
                            for p in qbix_core::puzzles::puzzles().iter().filter(|p| p.relay.is_empty() && !methods::of(&p.id).is_empty()) {
                                let on = p.id == puzzle;
                                if press(Look::Tab { on }, vec![Bit::Text(t(&p.label), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill]).width(W::Fixed(lw)).height(36.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Puzzle(p.id.clone())) }
                            }
                        });
                    });
                });
                ui.allocate_ui(vec2(rw, 0.0), |ui| {
                    kit::column(ui, 10.0, |ui| {
                        kit::label(ui, t("Method"));
                        kit::column(ui, 2.0, |ui| {
                            for m in methods::of(puzzle) {
                                let on = current.as_deref() == Some(&m.id);
                                let lines = Bit::Lines(vec![(t(&m.name), 14.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), (t(&m.level), 12.0, 400, ink3())], 1.0);
                                if press(Look::Tab { on }, vec![lines, Bit::Fill]).width(W::Fixed(rw)).height(48.0).padding(10.0, 0.0).show(ui).clicked() { out.push(Msg::Method(m.id.clone())) }
                            }
                        });
                    });
                });
            });
        });
    }

    /// A case in the grid: its diagram, as large as its place, and its name under it, on the page's colour once learned.
    fn tile(&self, ui: &mut Ui, ctx: &Ctx, tile: &Tile, rect: Rect, title: bool, live: bool, out: &mut Vec<Msg>) {
        let (c, back) = (tile.case, painted(ui));
        if live {
            let on = self.selected.contains(&c.id) || (self.open && self.case.as_deref() == Some(c.id.as_str()));
            let response = press(if on { Look::Tonal } else { Look::Tab { on } }, vec![]).padding(0.0, 0.0).id(("case", c.id.as_str())).show_at(ui, rect);
            // Ctrl adds it to the cases chosen or takes it out; a right press opens their menu (its own, outside them).
            let command = ui.input(|i| i.modifiers.command);
            if response.clicked() { out.push(if command { Msg::Toggle(c.id.clone()) } else { Msg::Case(c.id.clone()) }) }
            if response.secondary_clicked() && !ctx.phone && let Some(p) = response.interact_pointer_pos() {
                let ids = if self.selected.contains(&c.id) { self.selected.clone() } else { vec![c.id.clone()] };
                if ids.len() == 1 { out.push(Msg::Select(vec![])) }
                out.push(Msg::Context(Some((p.x, p.y, ids))));
            }
        }
        let size = Plan::picture(rect.width());
        let pic = Rect::from_min_size(pos2(rect.center().x - size / 2.0, rect.top() + 6.0), vec2(size, size));
        // A cube in 3D keeps a fifth of its square around it, a drawing from above none, another puzzle's a little.
        let (top, from) = (crate::cube3d::top_view(&c.stage), painted(ui));
        let pic_at = if top { pic.shrink(size * 0.06) } else if c.size().is_some() { pic.expand(size * 0.05) } else { pic };
        diagram::draw_case(ui, pic_at, c);
        let words = painted(ui);
        kit::case_lines(ui, &c.id, pos2(rect.center().x, pic.bottom() + 16.0), &called(c, title), tile.name, tile.said.rows, ctx.store.is_learned(&c.id));
        if tile.said.also > 0 && let Some(d) = c.detail() {
            // Within its tile, on two lines where one would leave it.
            let mut job = egui::text::LayoutJob::simple(said(d), egui::FontId::new(ALSO, text(500)), ink3().into(), rect.width() - aside());
            (job.wrap.max_rows, job.halign) = (tile.said.also, Align::Center);
            for section in &mut job.sections { section.format.line_height = Some(LINES) }
            let d = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(rect.center().x, pic.bottom() + 13.0 + 18.0 * tile.said.rows as f32), d, egui::Color32::WHITE);
        }
        if lifted::wanted(tile_id(c)) { lifted::take(ui, tile_id(c), rect, if title { fade(sunken(), 0.0) } else { sunken() }, pic_at, c.size().filter(|_| top).map(lifted::over_top), [back, from, words]) }
    }

    /// Draws what is seen in `view` of a plan whose top left is at `at`. While it comes (`most`), a few more cases each
    /// frame, those the window shows already first, and all of those unless they are still `hidden`. How many were drawn,
    /// and whether they are all there.
    #[allow(clippy::too_many_arguments)]
    fn plan(&self, ui: &mut Ui, ctx: &Ctx, plan: &Plan, opens: &[f32], at: egui::Pos2, view: Rect, most: Option<usize>, hidden: bool, out: &mut Vec<Msg>) -> (usize, bool) {
        let (window, away) = (ui.ctx().viewport_rect(), crate::turn::away());
        // How far a rectangle is from what the window shows, the page itself being on its way in.
        let far = |r: Rect| {
            let r = r.translate(away);
            (window.left() - r.right()).max(r.left() - window.right()).max(window.top() - r.bottom()).max(r.top() - window.bottom()).max(0.0)
        };
        // What is under a group that folds goes up with it; its cases are cut where it ends now.
        let (mut up, mut moved) = (0.0, vec![(0.0, Rect::EVERYTHING); plan.tiles.len()]);
        for (b, open) in plan.bands.iter().zip(opens) {
            let place = |r: Rect| r.translate(at.to_vec2() - vec2(0.0, up));
            let rect = place(b.rect);
            let known = b.cases.iter().filter(|c| ctx.store.is_learned(&c.id)).count();
            let count = tf("{0} of {1}", &[&known, &b.cases.len()]);
            let Some(card) = b.card else {
                // As full as it is learned.
                if rect.y_range().intersects(view.y_range()) && far(rect) <= 0.0 { kit::share_at(ui, rect, (&plan.ask.set, &b.name), b.name.clone(), count, known as f32 / b.cases.len().max(1) as f32, 20.0) }
                continue;
            };
            let less = (card.height() - HEAD) * (1.0 - open);
            let card = place(card);
            let card = card.with_max_y(card.max.y - less);
            for m in &mut moved[b.tiles.clone()] { *m = (up, card.with_min_y(rect.bottom())) }
            if card.y_range().intersects(view.y_range()) && far(card) <= 0.0 { self.card(ui, ctx, plan, b, card, rect, *open, (known, count), !hidden, out) }
            up += less;
        }
        let mut seen: Vec<(f32, &Tile, Rect, Rect)> = plan.tiles.iter().zip(&moved).map(|(t, (up, clip))| (t, t.rect.translate(at.to_vec2() - vec2(0.0, *up)), *clip)).filter(|(_, r, clip)| r.y_range().intersects(view.y_range()) && r.top() < clip.bottom()).map(|(t, r, clip)| (far(r), t, r, clip)).collect();
        let all = seen.len();
        if let Some(most) = most {
            let now = if hidden { 0 } else { seen.iter().filter(|s| s.0 <= 0.0).count() };
            seen.sort_by(|a, b| a.0.total_cmp(&b.0));
            seen.truncate(most.max(now));
        }
        let clip = ui.clip_rect();
        for (_, t, rect, within) in &seen {
            ui.set_clip_rect(clip.intersect(*within));
            self.tile(ui, ctx, t, *rect, !plan.ask.query.is_empty(), !hidden, out)
        }
        ui.set_clip_rect(clip);
        (seen.len(), seen.len() == all)
    }

    /// A phone's group: what holds its cases, its name on it, how many are learned, a tick once all of them are. Pressed
    /// there, it folds to its name, or opens.
    #[allow(clippy::too_many_arguments)]
    fn card(&self, ui: &mut Ui, ctx: &Ctx, plan: &Plan, b: &Band, card: Rect, head: Rect, open: f32, (known, count): (usize, String), live: bool, out: &mut Vec<Msg>) {
        let round = HEAD / 2.0;
        crate::surface::fill(ui.painter(), card, round, sunken());
        if live && plan.ask.query.is_empty() {
            let r = press(Look::Tab { on: false }, vec![]).padding(0.0, 0.0).id(("group", &plan.ask.set, &b.name)).show_at(ui, head);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &b.name));
            if r.clicked() {
                let (key, folded) = (b.key(&plan.ask), ctx.store.settings.pref(FOLDED).unwrap_or_default());
                let mut all: Vec<&str> = folded.lines().filter(|f| *f != key).collect();
                if all.len() == folded.lines().count() { all.push(&key) }
                out.push(Msg::Folded(all.join("\n")));
            }
        }
        let (p, y) = (ui.painter(), head.center().y);
        let mut x = head.right() - 18.0;
        if plan.ask.query.is_empty() {
            crate::press::paint_turned(p, pos2(x - 8.0, y), crate::words::icon(ui.ctx(), icon::CHEVRON_DOWN, 17.0), ink3(), -std::f32::consts::FRAC_PI_2 * (1.0 - open));
            x -= 26.0;
        }
        let all = known == b.cases.len();
        x = crate::press::label_at(p, pos2(x, y), egui::Align2::RIGHT_CENTER, count, 14.0, 500, ink3()).left() - 8.0;
        if all {
            kit::icon_at(p, pos2(x - 7.0, y), icon::CHECK, 15.0, ok());
            x -= 22.0;
        }
        let name = crate::press::galley1(ui, b.name.clone(), 16.0, 600, ink(), x - head.left() - 18.0);
        p.galley(pos2(head.left() + 18.0, y - name.size().y / 2.0), name, egui::Color32::WHITE);
    }

    /// On the desktop, a press and a drag from anywhere draws a frame: the cases it touches are chosen (Ctrl keeps those
    /// chosen before). Behind the tiles: their presses stay theirs. Answers the frame, to be painted over them.
    fn frame(&self, ui: &mut Ui, plan: &Plan, area: Rect, out: &mut Vec<Msg>) -> Option<Rect> {
        let mut drawn = None;
        let id = ui.make_persistent_id("cases-band");
        let (top, back) = (area.min, ui.interact(area, id, Sense::click_and_drag()));
        // Where the frame began, from the top of the tiles: it holds while the list scrolls.
        if back.drag_started() && let Some(p) = ui.input(|i| i.pointer.press_origin()).or(back.interact_pointer_pos()) {
            let kept = if ui.input(|i| i.modifiers.command) { self.selected.clone() } else { vec![] };
            ui.data_mut(|d| d.insert_temp(id.with("start"), (p - top, kept)));
        }
        if (back.dragged() || back.drag_stopped())
            && let Some((from, kept)) = ui.data(|d| d.get_temp::<(egui::Vec2, Vec<String>)>(id.with("start")))
            && let Some(now) = ui.ctx().pointer_latest_pos()
        {
            let band = Rect::from_two_pos(top + from, now);
            let mut chosen = kept;
            for t in &plan.tiles {
                if t.rect.translate(top.to_vec2()).intersects(band) && !chosen.contains(&t.case.id) { chosen.push(t.case.id.clone()) }
            }
            if chosen != self.selected { out.push(Msg::Select(chosen)) }
            if back.dragged() { drawn = Some(band) }
        }
        // A press on nothing lets the cases go; a right press there opens their menu.
        if back.clicked() && !self.selected.is_empty() { out.push(Msg::Select(vec![])) }
        if back.secondary_clicked() && !self.selected.is_empty() && let Some(p) = back.interact_pointer_pos() { out.push(Msg::Context(Some((p.x, p.y, self.selected.clone())))) }
        drawn
    }

    /// The grid in its scroll, `head` over it there when it is given, and its passage from what it showed before.
    fn grid(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, ask: Ask, head: Option<impl FnOnce(&mut Ui, &mut Vec<Msg>)>, out: &mut Vec<Msg>) {
        let room = vec2(ui.available_width() + 2.0 * kit::margin(), ui.available_height());
        let (egui_ctx, fresh, shelf) = (ui.ctx().clone(), crate::turn::arrives(), &mut *self.shelf.borrow_mut());
        shelf.step(&egui_ctx);
        if fresh {
            (shelf.pass, shelf.drawn) = (Pass::Still, 0);
            shelf.left.clear();
        }
        let key = |a: &Ask| format!("{}/{}", a.step, a.set);
        let was = shelf.plan.clone();
        let mut next = None;
        if was.as_ref().is_none_or(|p| p.ask != ask || p.room != room || p.tongue != qbix_core::i18n::language()) {
            let plan = Rc::new(Plan::new(ui, step, ask, room));
            match &was {
                Some(p) if !fresh && p.ask != plan.ask && p.ask.step == plan.ask.step && !p.same(&plan) => next = Some(plan),
                _ => {
                    if was.is_none_or(|p| key(&p.ask) != key(&plan.ask)) { kit::scroll_to(&egui_ctx, "cases", shelf.places.get(&key(&plan.ask)).copied().unwrap_or(0.0)) }
                    shelf.plan = Some(plan);
                }
            }
        }
        let Some(plan) = shelf.plan.clone() else { return };
        let (opens, less) = shelf.opens(ctx, &plan);
        kit::wide_scroll(ui, "cases", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (start, view, before, held) = (ui.cursor().min, ui.clip_rect(), painted(ui), head.is_some());
            let offset = view.top() - start.y;
            if let Some(head) = head {
                kit::inset(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    head(ui, out)
                });
                if ui.cursor().min.y > start.y { ui.add_space(14.0) }
            }
            let over = ui.cursor().min.y - start.y;
            let foot = if ctx.phone { 10.0 } else { 20.0 };
            let least = (view.height() - over).max(0.0);
            let (area, _) = ui.allocate_exact_size(vec2(room.x, if plan.tiles.is_empty() { least } else { plan.height - less + foot }), Sense::hover());
            // What is under the head alone changes, or all that is seen where the head was partly gone.
            let place = Rect::from_min_max(pos2(view.left(), view.top().max(area.top())), view.max);
            let cover = if shelf.whole { view } else { place };
            let (from, over_all) = (painted(ui), ui.painter().with_clip_rect(cover));
            let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("grid").max_rect(area));
            // What comes from the side is made ready before it is seen.
            inner.set_clip_rect(place.expand2(vec2(room.x, 0.0)));
            let ui = &mut inner;
            let coming = shelf.pass != Pass::Still || crate::turn::away() != egui::Vec2::ZERO;
            let most = coming.then_some(shelf.drawn + AHEAD);
            let (mut at, mut hidden, mut frame) = (area.min, false, None);
            match shelf.pass {
                Pass::Slide(way) => {
                    let px = ui.pixels_per_point();
                    let gone = (way * shelf.m.value.clamp(0.0, 1.0) * room.x * px).round() / px;
                    again(ui, &shelf.left, vec2(-gone, 0.0), place);
                    at.x += way * room.x - gone;
                }
                Pass::Shut => hidden = true,
                // A finger scrolls: only a pointer draws a frame.
                Pass::Still if !ctx.phone && !crate::system::android() && !ui.input(|i| i.any_touches()) => frame = self.frame(ui, &plan, area.union(place), out),
                _ => {}
            }
            if plan.tiles.is_empty() {
                kit::middle(ui, "nothing", |ui| kit::empty(ui, t("Nothing found"), t("Try a case's name (Sune, T, OLL 21) or a few moves.")));
                (shelf.drawn, shelf.ready) = (0, true);
            } else {
                (shelf.drawn, shelf.ready) = self.plan(ui, ctx, &plan, &opens, at, view, most, hidden, out);
            }
            if let Some(r) = frame {
                ui.painter().rect(r, 4.0, fade(acc(), 0.12), egui::Stroke::new(1.0, acc()), egui::StrokeKind::Inside);
                ui.ctx().request_repaint();
            }
            if hidden {
                fill_rect(&over_all, cover, 0.0, ground());
                again(ui, &shelf.left, egui::Vec2::ZERO, cover);
            }
            let to = painted(ui);
            if matches!(shelf.pass, Pass::Shut | Pass::Open) { fill_rect(&over_all, cover, 0.0, fade(ground(), shelf.m.value.clamp(0.0, 1.0))) }
            let Some(next) = next else {
                if shelf.pass == Pass::Still && plan.ask.query.is_empty() { shelf.places.insert(key(&plan.ask), offset); }
                return;
            };
            // It changes: what is seen now is what leaves.
            let slide = plan.ask.query.is_empty() && next.ask.query.is_empty() && shelf.pass != Pass::Shut;
            // A set is found where it was left; under its own head, the scroll stays where it was pressed.
            let place = if slide && held { offset } else if next.ask.query.is_empty() && !held { shelf.places.get(&key(&next.ask)).copied().unwrap_or(0.0) } else { 0.0 };
            let place = place.min(over + next.height + foot - view.height()).max(0.0);
            if shelf.pass != Pass::Shut {
                shelf.whole = held && !slide && offset > 0.5;
                shelf.left = ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).all_entries().skip(if shelf.whole { before } else { from }).take(to - if shelf.whole { before } else { from }).cloned().collect());
                let covered = if shelf.pass == Pass::Open { shelf.m.value } else { 0.0 };
                (shelf.m, shelf.pass) = if slide {
                    let i = |a: &Ask| step.sets.iter().position(|s| *s == a.set);
                    (Spring::smooth(0.0), Pass::Slide(if i(&next.ask) > i(&plan.ask) { 1.0 } else { -1.0 }))
                } else {
                    (Spring::with(covered, 2400.0, 1.0), Pass::Shut)
                };
                shelf.m.to(1.0);
            }
            (shelf.drawn, shelf.ready, shelf.plan) = (0, false, Some(next));
            if (place - offset).abs() > 0.5 { kit::scroll_to(ui.ctx(), "cases", place) }
            ui.ctx().request_repaint();
        });
    }

    fn cases(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, out: &mut Vec<Msg>) {
        let set = Self::set(ctx).unwrap_or_default();
        let learning = catalog().cases_of_set(&set).any(|c| ctx.store.is_learned(&c.id));
        // Training takes the cases chosen together first, when there are; then the cases learned, or the whole set while
        // none is.
        let train_ids = || if !self.selected.is_empty() { self.selected.clone() } else { catalog().cases_of_set(&set).filter(|c| !learning || ctx.store.is_learned(&c.id)).map(|c| c.id.clone()).collect() };
        let ask = Ask { step: Self::method(ctx).map_or_else(String::new, |m| format!("{}/{}", m.id, step.title)), set: set.clone(), query: self.query.trim().to_string() };
        let (phone, searching) = (ctx.phone, !ask.query.is_empty());
        let (several, found) = (step.sets.len() > 1, self.found());
        let head = |ui: &mut Ui, out: &mut Vec<Msg>| {
            // On a phone what is pressed (the search, the training) goes to the foot.
            if !phone {
                // As wide as the longest thing it says: the search does not move as the cases are chosen.
                let names = [t("Send set to Training"), t("Train the learned cases"), qbix_core::i18n::plural(self.selected.len().max(88), "Train the {0} case chosen", "Train the {0} cases chosen")];
                let wide = names.iter().map(|s| width_of(ui, s, 14.0)).fold(0.0, f32::max) + 32.0;
                let whole = ui.available_width();
                let mut field = (whole * 0.3).clamp(200.0, 280.0);
                let room = whole - field - wide - 20.0;
                let about = if searching { qbix_core::i18n::plural(found, "{0} case", "{0} cases") } else { catalog().set(&set).map_or_else(String::new, Set::about) };
                let (about, a) = kit::changed(ui.ctx(), egui::Id::unique("cases-about"), (searching, set.clone()), about);
                let words = |ui: &Ui, s: String, room: f32| crate::press::galley(ui, s, 13.0, 400, fade(ink3(), a), room);
                // What a set is said to be has two lines beside the search; a step where one's is longer has them over it.
                let about_of = |s: &String| catalog().set(s).map_or_else(String::new, Set::about);
                let beside = room > 120.0 && step.sets.iter().all(|s| words(ui, about_of(s), room - 10.0).rows.len() <= 2);
                if !beside {
                    let tall = step.sets.iter().map(|s| words(ui, about_of(s), whole).size().y).fold(0.0, f32::max);
                    let (rect, _) = ui.allocate_exact_size(vec2(whole, tall), Sense::hover());
                    ui.painter().galley(rect.min, words(ui, about.clone(), whole), egui::Color32::WHITE);
                    field = whole - wide - 10.0;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if beside {
                        let (rect, _) = ui.allocate_exact_size(vec2(room, 40.0), Sense::hover());
                        let g = words(ui, about, room - 10.0);
                        ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
                    }
                    let mut query = self.query.clone();
                    let hint = [t("Search by name or by moves"), t("Search")].into_iter().find(|s| crate::press::width(ui, s, 15.0, 400) < field - 26.0).unwrap_or_default();
                    if ui.allocate_ui(vec2(field, 40.0), |ui| kit::field(ui, &hint, &mut query)).inner.changed() { out.push(Msg::Query(query)) }
                    let which = if !self.selected.is_empty() { 2 } else { learning as usize };
                    let label = if which == 2 { qbix_core::i18n::plural(self.selected.len(), "Train the {0} case chosen", "Train the {0} cases chosen") } else { names[which].clone() };
                    let (label, a) = kit::changed(ui.ctx(), egui::Id::unique("cases-train"), which, label);
                    if press(Look::Primary, vec![Bit::Text(label, 14.0, 600, fade(on_acc(), a))]).width(W::Fixed(wide)).show(ui).clicked() { out.push(Msg::Train(train_ids())) }
                });
            }
            // A search looks in all of them: none is chosen then, and one pressed leaves the search for it.
            if several {
                let sets: Vec<&qbix_core::catalog::Set> = step.sets.iter().filter_map(|s| catalog().set(s)).collect();
                let items: Vec<(String, bool)> = sets.iter().map(|s| (t(&s.label), s.id == set && !searching)).collect();
                if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Set(sets[i].id.clone())) }
            }
        };
        ui.spacing_mut().item_spacing.y = 14.0;
        // The large digits of a case's time are made while the grid stands: a first one opens without them to make.
        if self.case.is_none() && !crate::turn::arrives() && crate::turn::away() == egui::Vec2::ZERO { kit::digits_ready(ui, [PACE, PACE]) }
        // Where the window is low, on a phone or on its side, what is over the cases scrolls with them and leaves them
        // its room.
        if phone && !several {
            self.grid(ui, ctx, step, ask, None::<fn(&mut Ui, &mut Vec<Msg>)>, out);
        } else if phone || ctx.height < LOW {
            self.grid(ui, ctx, step, ask, Some(head), out);
        } else {
            head(ui, out);
            self.grid(ui, ctx, step, ask, None::<fn(&mut Ui, &mut Vec<Msg>)>, out);
        }
        if !phone { return }
        block::start(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let w = ui.available_width() - 8.0 - width_of(ui, t("Train"), 16.0) - 44.0;
                let mut query = self.query.clone();
                if ui.allocate_ui(vec2(w, 46.0), |ui| kit::field(ui, &t("Search"), &mut query)).inner.changed() { out.push(Msg::Query(query)) }
                if press(Look::Primary, vec![Bit::Text(t("Train"), 16.0, 600, on_acc())]).height(46.0).padding(22.0, 0.0).show(ui).clicked() { out.push(Msg::Train(train_ids())) }
            });
        });
    }

    /// How many cases the search shown has found.
    fn found(&self) -> usize { self.shelf.borrow().plan.as_ref().map_or(0, |p| p.tiles.len()) }

    /// A step without cases: what to do, what to know, and its algorithms, drawn and opened as cases are.
    fn explain(&self, ui: &mut Ui, ctx: &Ctx, step: &'static Step, puzzle: &str, out: &mut Vec<Msg>) {
        let prose = |ui: &mut Ui, s: String| {
            let mut job = egui::text::LayoutJob::simple(s, egui::FontId::new(16.0, text(400)), mix(ink(), ink3(), 0.25).into(), ui.available_width());
            for section in &mut job.sections { section.format.line_height = Some(16.0 * 1.6) }
            ui.add(egui::Label::new(job).selectable(false));
        };
        let key = format!("course.{puzzle}.{}", step.title);
        let mastered = ctx.store.settings.pref(&key) == Some("1");
        // The words keep to a width that is read; the algorithms have the rest.
        let side = (ui.available_width() - WORDS - 48.0).max(400.0);
        let know = |ui: &mut Ui, out: &mut Vec<Msg>| {
            if !step.tips.is_empty() {
                let key = format!("{key}.known");
                let all = known(ctx, &key);
                let count = format!("{}/{}", all.iter().filter(|i| **i < step.tips.len()).count(), step.tips.len());
                kit::sec(ui, t("Good to know"), Some(&mut |ui| kit::aside(ui, &count)), |ui| kit::rows(ui, |ui| for (i, tip) in step.tips.iter().enumerate() {
                    if kit::check(ui, t(tip), all.contains(&i)) { out.push(Msg::Known(key.clone(), i)) }
                }));
            }
            ui.add_space(10.0);
            // One over the other where they have no room side by side.
            let tall = if ctx.phone { 44.0 } else { 40.0 };
            let wide = (width_of(ui, t("Mastered"), 14.0) + 22.0).max(width_of(ui, t("Mark as mastered"), 14.0)) + 32.0;
            let train = (step.train.as_deref() == Some("cross")).then(|| t("Practise in Training"));
            let over = train.as_ref().is_some_and(|s| width_of(ui, s, 14.0) + 32.0 + 8.0 + wide > ui.available_width());
            let buttons = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let fit = |w: W| if over { W::Fill } else { w };
                if let Some(s) = train && kit::button(Look::Primary, None, s, false).width(fit(W::Shrink)).height(tall).show(ui).clicked() { out.push(Msg::TrainSteps("cross-5".into())) }
                let (done, a) = kit::changed(ui.ctx(), egui::Id::unique("mastered"), mastered, mastered);
                let (look, colour) = if mastered { (Look::Tonal, acc_ink()) } else { (Look::Soft, ink()) };
                let mut bits = vec![Bit::Text(if done { t("Mastered") } else { t("Mark as mastered") }, 14.0, 600, fade(colour, a))];
                if done { bits.insert(0, Bit::Icon(icon::CHECK, 15.0, fade(colour, a))) }
                if press(look, bits).width(fit(W::Fixed(wide))).height(tall).id("mastered").show(ui).clicked() { out.push(Msg::Mastered(key.clone(), !mastered)) }
            };
            if over { ui.vertical(buttons) } else { ui.horizontal(buttons) };
        };
        kit::split(
            ui,
            ctx.phone,
            "explain",
            side,
            out,
            |ui, out| {
                ui.set_max_width(WORDS.min(ui.available_width()));
                kit::column(ui, 12.0, |ui| {
                    prose(ui, t(&step.text));
                    if let Some(m) = &step.missing { kit::small(ui, t(m)); }
                    if !ctx.phone { ui.add_space(14.0); know(ui, out) }
                });
            },
            |ui, out| {
                ui.spacing_mut().item_spacing.y = 32.0;
                for (title, algs) in [("Algorithms", &step.algs), ("Useful moves", &step.help)] {
                    if !algs.is_empty() { kit::sec(ui, t(title), None, |ui| self.lessons(ui, algs.iter().map(|a| Lesson::new(step, a, puzzle)).collect(), out)) }
                }
                // Under a phone's algorithms, which are what one comes for.
                if ctx.phone { kit::column(ui, 12.0, |ui| know(ui, out)) }
            },
        );
    }

    /// The algorithms of a step, each with what it is for: as cases are drawn, wider for the words; on a phone one under the
    /// other, its cube beside them.
    fn lessons(&self, ui: &mut Ui, all: Vec<Lesson>, out: &mut Vec<Msg>) {
        let (phone, whole) = (kit::phone(), ui.available_width());
        const LEAST: f32 = 250.0;
        let per = if phone { 1 } else { (((whole + 12.0) / (LEAST + 12.0)) as usize).clamp(1, all.len().clamp(1, 4)) };
        let w = ((whole + 12.0) / per as f32 - 12.0).min(if phone { whole } else { 380.0 });
        let side = if all.iter().all(|l| l.n.is_none()) { 0.0 } else if phone { 92.0 } else { (w * 0.62).min(200.0) };
        let words = if phone { w - side - 3.0 * 14.0 } else { w - 2.0 * 14.0 };
        // Its name, what else it is called, its moves, what it is for: each as many lines as it takes.
        let write = |ui: &Ui, l: &Lesson| -> Vec<(std::sync::Arc<egui::Galley>, f32)> {
            let lines = [(Some(t(&l.alg.name)), 16.0, 600, ink(), 0.0), (l.alg.detail.as_deref().map(t), 13.0, 500, ink3(), 2.0), (Some(l.alg.alg.clone()), 15.0, 600, ink2(), 6.0), (l.alg.note.as_deref().map(t), 13.0, 400, ink3(), 6.0)];
            lines.into_iter().filter_map(|(s, size, weight, colour, over)| {
                let mut job = egui::text::LayoutJob::simple(s?, egui::FontId::new(size, text(weight)), colour.into(), words);
                job.halign = if phone { Align::Min } else { Align::Center };
                for section in &mut job.sections { section.format.line_height = Some(size * 1.4) }
                Some((ui.fonts_mut(|f| f.layout_job(job)), over))
            }).collect()
        };
        let written: Vec<_> = all.iter().map(|l| write(ui, l)).collect();
        let tall = |lines: &Vec<(std::sync::Arc<egui::Galley>, f32)>| lines.iter().map(|(g, over)| g.size().y + over).sum::<f32>();
        ui.spacing_mut().item_spacing.y = 8.0;
        for (row, lines) in all.chunks(per).zip(written.chunks(per)) {
            let most = lines.iter().map(tall).fold(0.0, f32::max);
            let h = if phone { most.max(side) + 2.0 * 14.0 } else { most + side + if side > 0.0 { 12.0 } else { 0.0 } + 2.0 * 14.0 };
            let (line, _) = ui.allocate_exact_size(vec2(whole, h), Sense::hover());
            for (i, (l, lines)) in row.iter().zip(lines).enumerate() {
                let rect = Rect::from_min_size(line.min + vec2((w + 12.0) * i as f32, 0.0), vec2(w, h));
                if !ui.is_rect_visible(rect) { continue }
                let on = self.open && self.lesson.is_some_and(|x| std::ptr::eq(x.alg, l.alg));
                let look = if on { Look::Tonal } else if phone { Look::Soft } else { Look::Tab { on } };
                let back = painted(ui);
                let r = press(look, vec![]).padding(0.0, 0.0).id(("lesson", &l.step.title, &l.alg.name, &l.alg.alg)).show_at(ui, rect);
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::Lesson(l.step, l.alg)) }
                let picture = if phone { Rect::from_min_size(rect.min + vec2(14.0, (h - side) / 2.0), vec2(side, side)) } else { Rect::from_min_size(pos2(rect.center().x - side / 2.0, rect.top() + 14.0), vec2(side, side)) };
                let from = painted(ui);
                let (picture, top) = l.draw(ui, picture);
                let words_from = painted(ui);
                let mut at = if phone { pos2(rect.right() - 14.0 - words, rect.center().y - tall(lines) / 2.0) } else { pos2(rect.center().x, rect.top() + 14.0 + side + if side > 0.0 { 12.0 } else { 0.0 }) };
                for (g, over) in lines {
                    at.y += over;
                    ui.painter().galley(at, g.clone(), egui::Color32::WHITE);
                    at.y += g.size().y;
                }
                if lifted::wanted(l.id()) { lifted::take(ui, l.id(), rect, track(), picture, top, [back, from, words_from]) }
            }
        }
    }

    /// From one algorithm of a step to the next, and out of them.
    fn lesson_steps(ui: &mut Ui, l: &Lesson, wide: bool, out: &mut Vec<Msg>) {
        let [before, after] = l.beside();
        let mut go = |ui: &mut Ui, look: Look, name: &str, to: Option<&'static MethodAlg>, w: W| {
            if kit::button(look, None, t(name), false).width(w).height(if wide { 50.0 } else { 36.0 }).enabled(to.is_some()).show(ui).clicked() && let Some(a) = to { out.push(Msg::Lesson(l.step, a)) }
        };
        if before.is_none() && after.is_none() { return }
        if wide {
            let each = W::Fixed((ui.available_width() - 8.0) / 2.0);
            return kit::row(ui, 8.0, |ui| { go(ui, Look::Soft, "Previous", before, each); go(ui, Look::Primary, "Next", after, each) });
        }
        // A dialog's answers are laid from its right.
        go(ui, Look::Primary, "Next", after, W::Shrink);
        go(ui, Look::Soft, "Previous", before, W::Shrink);
    }

    /// An algorithm of a step: its cube, played; its moves, large; what it is for.
    fn lesson_dialog(&self, ui: &mut Ui, l: &Lesson, m: f32, out: &mut Vec<Msg>) {
        if self.opened.take() { kit::scroll_to(ui.ctx(), "dialog-content", 0.0) }
        shell::dialog(ui, m, Msg::Close, if self.player.is_some() { 920.0 } else { 560.0 }, out, |ui, out| {
            ui.spacing_mut().item_spacing.y = 4.0;
            tx(ui, t(&l.alg.name), 22.0, 700, ink());
            tx(ui, l.told(), 14.0, 500, ink3());
            ui.add_space(14.0);
            let about = |ui: &mut Ui, out: &mut Vec<Msg>| {
                ui.spacing_mut().item_spacing.y = 20.0;
                ui.set_max_width(ui.available_width() - kit::bar_room() as f32);
                kit::on_colour(ui, |ui| self.lesson_alg(ui, l, out));
                self.lesson_rest(ui, l, out);
            };
            if self.player.is_none() { return about(ui, out) }
            const CUBE: f32 = 320.0;
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(CUBE, 0.0), egui::Layout::top_down(Align::Center), |ui| self.player_view(ui, None, 300.0, 0.0, out));
                ui.add_space(28.0 - ui.spacing().item_spacing.x);
                ui.vertical(|ui| about(ui, out));
            });
        }, |ui, out| {
            Self::lesson_steps(ui, l, false, out);
            if kit::button(Look::Outline, None, t("Close"), false).height(36.0).show(ui).clicked() { out.push(Msg::Close) }
        });
    }

    fn lesson_alg(&self, ui: &mut Ui, l: &Lesson, out: &mut Vec<Msg>) {
        kit::sec(ui, t("Algorithm"), None, |ui| self.written_view(ui, egui::Id::unique(("lesson-alg", &l.step.title, &l.alg.name)), self.alg.clone(), out));
    }

    fn lesson_rest(&self, ui: &mut Ui, l: &Lesson, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 22.0;
        if let Some(note) = &l.alg.note { tx(ui, t(note), 17.0, 400, ink()); }
        if l.alg.alternatives.is_empty() { return }
        kit::sec(ui, t("Other algorithms"), None, |ui| kit::rows(ui, |ui| for a in std::iter::once(&l.alg.alg).chain(&l.alg.alternatives) {
            let (on, mut played) = (*a == self.alg, false);
            kit::alg_line(a.clone()).sub(tf("{0} moves", &[&qbix_core::alg::move_count(a)])).right(|ui| played = kit::button(Look::Soft, None, t(if on { "Shown" } else { "Play it" }), true).height(if kit::phone() { 40.0 } else { 32.0 }).enabled(!on).show(ui).clicked()).show(ui);
            if played { out.push(Msg::Try(a.clone())) }
        }));
    }

    /// A case: its cube, played; its algorithm in full, large; whether it is learned; its other algorithms, to make
    /// one the main one.
    fn case_dialog(&self, ui: &mut Ui, ctx: &Ctx, c: &'static Case, m: f32, out: &mut Vec<Msg>) {
        if self.opened.take() { kit::scroll_to(ui.ctx(), "dialog-content", 0.0) }
        shell::dialog(
            ui,
            m,
            Msg::Close,
            920.0,
            out,
            |ui, out| {
                let (start, view) = (ui.cursor().top(), ui.clip_rect());
                ui.spacing_mut().item_spacing.y = 4.0;
                tx(ui, c.said(), 22.0, 700, ink());
                tx(ui, told(c), 14.0, 500, ink3());
                ui.add_space(14.0);
                const CUBE: f32 = 320.0;
                let top = ui.cursor().min;
                let words = ui.horizontal_top(|ui| {
                    ui.add_space(CUBE + 28.0 - ui.spacing().item_spacing.x);
                    ui.vertical(|ui| {
                        // Beside the scroll's bar, not under it.
                        ui.set_max_width(ui.available_width() - kit::bar_room() as f32);
                        self.about_view(ui, ctx, c, out)
                    }).response.rect.height()
                }).inner;
                // The cube's column as tall as the words beside it, as far as the window shows them, its controls at its
                // foot: it stays in sight as they scroll.
                let tall = words.min(view.height() - (top.y - start));
                let y = top.y.max(view.top()).min(top.y + words - tall);
                let column = Rect::from_min_size(pos2(top.x, y), vec2(CUBE, tall));
                ui.scope_builder(egui::UiBuilder::new().max_rect(column).layout(egui::Layout::top_down(Align::Center)), |ui| self.player_view(ui, Some(c), (tall - 60.0).clamp(160.0, 300.0), tall, out));
            },
            |ui, out| {
                if kit::button(Look::Primary, None, t("Train this case"), false).height(36.0).show(ui).clicked() { out.push(Msg::Train(vec![c.id.clone()])) }
                if kit::button(Look::Outline, None, t("Close"), false).height(36.0).show(ui).clicked() { out.push(Msg::Close) }
            },
        );
    }

    /// The case on its cube, played move by move, turned by a drag; its controls under it.
    /// In a column `room` tall (none: as tall as it is), the cube in the middle of it and the controls at its foot.
    fn player_view(&self, ui: &mut Ui, c: Option<&Case>, size: f32, room: f32, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 12.0;
        let Some(p) = &self.player else {
            let from = painted(ui);
            if let Some(c) = c {
                let rect = diagram::case(ui, c, size.min(200.0)).rect;
                lifted::large(ui, from, rect)
            }
            return;
        };
        let around = ((room - size - 52.0) / 2.0).max(0.0);
        ui.add_space(around);
        let turned = p.view(ui, size);
        ui.add_space(around);
        match turned {
            Some(Turned::Drag(x, y)) => out.push(Msg::Drag(x, y)),
            Some(Turned::Release) => out.push(Msg::DragEnd),
            None => {}
        }
        out.extend(diagram::controls(ui, self.plays(), self.speed).map(|c| match c {
            Control::Restart => Msg::Restart,
            Control::Back => Msg::Back,
            Control::Play => Msg::Play,
            Control::Forward => Msg::Forward,
            Control::Speed => Msg::Speed,
        }));
    }

    /// What there is to know of a case beside its cube: its algorithm, its probability, its status, its other
    /// algorithms.
    fn about_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        ui.spacing_mut().item_spacing.y = 20.0;
        // What is one's own of it on the page's colour, as in a phone's sheet.
        kit::on_colour(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            self.pace_view(ui, ctx, c);
            self.algorithm_view(ui, ctx, c, out);
        });
        self.rest_view(ui, ctx, c, out);
    }

    /// How long the case takes, large, beside what the others of its set do; nothing until it was trained.
    fn pace_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case) {
        let stats = ctx.stats();
        let Some(mine) = stats.get(&c.id).and_then(|s| s.mean) else { return };
        let others: Vec<f64> = catalog().cases_of_set(&c.set).filter_map(|x| stats.get(&x.id)?.mean).collect();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PACE * 0.74 + 4.0), Sense::hover());
        kit::digits_on(ui, pos2(rect.left(), rect.center().y), &fmt_time(Some(mine)), PACE, ink());
        let all = fmt_time(Some(others.iter().sum::<f64>() / others.len() as f64));
        crate::press::label_at(ui.painter(), pos2(rect.right(), rect.bottom()), egui::Align2::RIGHT_BOTTOM, tf("mean {0}", &[&all]), 16.0, 500, ink3());
    }

    fn algorithm_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let current = chosen(ctx, c).unwrap_or_default();
        // The algorithm in full, its moves wrapping: the one just played on the accent, those before it muted.
        // Its video at the end of its line, or the case's, which says what it shows.
        let video = c.video(&current);
        let (h, back, flipped) = (if ctx.phone { 40.0 } else { 32.0 }, inverse(ctx), std::cell::Cell::new(false));
        let mut watch = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(url) = video.and_then(|a| a.youtube.as_deref()) && kit::button(Look::Soft, Some(icon::YOUTUBE), t("Video"), true).height(h).show(ui).clicked() { crate::system::open_url(url); }
            let words = vec![Bit::Text(t("Inverse"), 13.0, 600, on_chosen(back, ink()))];
            if press(Look::Chip { on: back }, words).height(h).padding(12.0, 0.0).id("alg-inverse").show(ui).clicked() { flipped.set(true) }
        };
        kit::sec(ui, t("Algorithm"), Some(&mut watch), |ui| {
            // As it is written, its brackets kept: the move being played on the accent, those before it muted.
            let written = if back { undone(&current) } else { c.algorithms.iter().find(|a| a.executable() == current).map_or_else(|| qbix_core::alg::triggers(&current), |a| a.display()) };
            self.written_view(ui, egui::Id::unique(("case-alg", &c.id)), written, out);
            if let Some(p) = &c.probability { kit::small(ui, tf("Probability {0}", &[p])); }
            if let Some(other) = video.filter(|a| a.executable() != current) { kit::small(ui, tf("The video shows {0}", &[&other.display()])); }
            if let Some(n) = &c.notes { kit::small(ui, t(n)); }
        });
        if flipped.get() { out.push(Msg::Inverse) }
    }

    /// An algorithm as it is written, large, followed as the cube makes it.
    fn written_view(&self, ui: &mut Ui, id: egui::Id, written: String, out: &mut Vec<Msg>) {
        // Another one made the main one is written once the one before is gone, the room it takes changing as it does.
        let (written, shown) = kit::changed(ui.ctx(), id, written.clone(), written);
        let at = self.done().filter(|_| self.next.is_none());
        // A move pressed takes the cube to the moment it is done.
        // The move under the pointer lights up in the accent.
        let (size, width) = (22.0, ui.available_width());
        let galley = ui.fonts_mut(|f| f.layout_job(written_job(&written, at, None, size, width, shown)));
        let tall = galley.size().y;
        let (rect, response) = ui.allocate_exact_size(vec2(width, kit::glide(ui.ctx(), id.with("tall"), tall, Some(tall), Spring::smooth)), Sense::click());
        let pos = rect.min;
        let moves = written_moves(&written);
        let count = moves.iter().flatten().max().map_or(0, |m| m + 1);
        let move_at = |p: egui::Pos2| {
            let i = galley.cursor_from_pos(p - pos).index.0;
            moves.get(i).copied().flatten().or_else(|| i.checked_sub(1).and_then(|j| moves.get(j).copied().flatten()))
        };
        let live = at.is_some_and(|(_, len)| len == count);
        let hovered = if live { response.hover_pos().and_then(move_at) } else { None };
        let galley = match hovered {
            Some(h) => ui.fonts_mut(|f| f.layout_job(written_job(&written, at, Some(h), size, width, shown))),
            None => galley.clone(),
        };
        ui.painter().galley(pos, galley, egui::Color32::WHITE);
        if live {
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() && let Some(m) = response.interact_pointer_pos().and_then(move_at) { out.push(Msg::Seek(m + 1)) }
        }
    }

    fn rest_view(&self, ui: &mut Ui, ctx: &Ctx, c: &Case, out: &mut Vec<Msg>) {
        let learned = ctx.store.is_learned(&c.id);
        let current = chosen(ctx, c).unwrap_or_default();
        ui.spacing_mut().item_spacing.y = 22.0;
        // How to set the case up on a solved cube, white on top as the algorithm starts.
        if !c.setup.trim().is_empty() {
            kit::sec(ui, t("Setup"), None, |ui| {
                tx(ui, qbix_core::alg::expand(&c.setup), if ctx.phone { 16.0 } else { 17.0 }, 500, ink2());
            });
        }
        kit::sec(ui, t("Status"), None, |ui| {
            let items = [(t("New"), !learned), (t("Learned"), learned)];
            ui.allocate_ui(vec2(220.0, 40.0), |ui| if let Some(i) = kit::segments_of(ui, &items, true) { out.push(Msg::Learned(c.id.clone(), i == 1)) });
        });
        if c.algorithms.len() > 1 {
            kit::sec(ui, t("Other algorithms"), None, |ui| {
                // In the dialog, a scroll of their own; in a phone's sheet, the sheet's scroll.
                let mut list = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for a in &c.algorithms {
                        let on = a.executable() == current;
                        let mut meta = vec![];
                        if let Some(v) = a.votes { meta.push(qbix_core::i18n::plural(v as usize, "{0} vote", "{0} votes")) }
                        meta.push(tf("{0} moves", &[&qbix_core::alg::move_count(&a.alg)]));
                        if let Some(g) = &a.generator { meta.push(g.clone()) }
                        let mut made = false;
                        // As wide whether it is the main one or can be: the words beside it stay where they are.
                        let (main, make, phone) = (t("Main"), t("Make main"), kit::phone());
                        let (w, h) = (width_of(ui, make.clone(), 13.0) + 24.0, if phone { 40.0 } else { 32.0 });
                        kit::alg_line(if inverse(ctx) { undone(&a.executable()) } else { a.display() }).sub(meta.join(" · ")).right(|ui| {
                            // Its video, said where there is room for it.
                            if let Some(url) = &a.youtube {
                                let watch = if phone { press(Look::Soft, vec![Bit::Icon(icon::YOUTUBE, 18.0, ink2())]).padding(0.0, 0.0).width(W::Fixed(h + 6.0)) } else { kit::button(Look::Soft, Some(icon::YOUTUBE), t("Video"), true) };
                                if watch.height(h).id(("video", &c.id, &a.alg)).show(ui).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { crate::system::open_url(url); }
                            }
                            let (on, shown) = kit::changed(ui.ctx(), egui::Id::unique(("main", &c.id, &a.alg)), on, on);
                            ui.allocate_ui_with_layout(vec2(w.max(width_of(ui, main.clone(), 13.0)), h), egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.set_min_size(ui.max_rect().size());
                                if on {
                                    tx1(ui, main, 13.0, 500, fade(ink3(), shown));
                                } else {
                                    made = kit::button(Look::Soft, None, make, true).height(h).opacity(shown).show(ui).clicked();
                                }
                            });
                        }).show(ui);
                        if made { out.push(Msg::Choose(c.id.clone(), a.executable())) }
                    }
                };
                // Whole: the dialog scrolls when it does not fit the window.
                list(ui)
            });
        }
    }
}

/// Whether the cases' algorithms are shown the other way: from the solved cube to the case.
fn inverse(ctx: &Ctx) -> bool { ctx.store.settings.pref("algs.inverse") == Some("on") }

/// An algorithm undone, in the pieces it is learned in.
fn undone(alg: &str) -> String { qbix_core::alg::triggers(&qbix_core::alg::invert(alg)) }

/// Which of the things to know of a step are, from the setting they are kept in.
fn known(ctx: &Ctx, key: &str) -> Vec<usize> { ctx.store.settings.pref(key).unwrap_or_default().split(' ').filter_map(|i| i.parse().ok()).collect() }

/// How wide a button's name is.
fn width_of(ui: &Ui, s: impl AsRef<str>, size: f32) -> f32 { crate::press::width(ui, s.as_ref(), size, 600) }

/// A written algorithm's words, each split into its moves (with their place among the written moves) and the marks
/// around them: `(R` is `(` then the move `R`.
fn written_parts(alg: &str) -> Vec<Vec<(String, Option<usize>)>> {
    let mut n = 0;
    alg.split_whitespace()
        .map(|word| {
            let chars: Vec<char> = word.chars().collect();
            let (mut parts, mut i) = (vec![], 0);
            while i < chars.len() {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1 }
                if i < chars.len() && "UDFBRLudfbrlMESxyz".contains(chars[i]) {
                    i += 1;
                    if i < chars.len() && chars[i] == 'w' { i += 1 }
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '\'') { i += 1 }
                    parts.push((chars[start..i].iter().collect(), Some(n)));
                    n += 1;
                } else {
                    i = start + 1;
                    parts.push((chars[start..i].iter().collect(), None));
                }
            }
            parts
        })
        .collect()
}

/// Each character of a written algorithm as `written_job` lays it out, and the move it belongs to.
fn written_moves(alg: &str) -> Vec<Option<usize>> {
    let mut out = vec![];
    for (w, word) in written_parts(alg).iter().enumerate() {
        if w > 0 { out.push(None) }
        for (part, at) in word { out.extend(part.chars().map(|_| *at)) }
    }
    out
}

/// A written algorithm laid out to wrap at `width`, the move `at` (played so far, of how many played) on the accent
/// and those before it muted, when the moves played are the moves written one for one (no repeated group).
/// How much of it shows is `shown`.
fn written_job(alg: &str, at: Option<(usize, usize)>, hover: Option<usize>, size: f32, width: f32, shown: f32) -> egui::text::LayoutJob {
    let words = written_parts(alg);
    let count = words.iter().flatten().filter(|p| p.1.is_some()).count();
    let at = at.filter(|&(_, len)| len == count).map(|(at, _)| at);
    let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: width, ..Default::default() }, ..Default::default() };
    let format = |colour: Color| egui::TextFormat { font_id: egui::FontId::new(size, text(600)), color: fade(colour, shown).into(), line_height: Some(size * 1.5), ..Default::default() };
    for (w, word) in words.iter().enumerate() {
        if w > 0 { job.append(" ", 0.0, format(ink())) }
        for (part, move_at) in word {
            let colour = match (move_at, at) {
                (Some(k), Some(at)) if k + 1 == at => acc_ink(),
                (Some(k), _) if hover == Some(*k) => mix(ink(), acc_ink(), 0.7),
                (Some(k), Some(at)) if *k < at => ink3(),
                (None, _) => ink2(),
                _ => ink(),
            };
            job.append(part, 0.0, format(colour));
        }
    }
    job
}

#[cfg(test)]
mod tests {
    /// One made the main one takes the first place, and what the case was learned with stays.
    #[test]
    fn the_main_algorithm_comes_before_the_others() {
        let mut ctx = super::Ctx::new(qbix_core::store::Store::memory());
        let mut page = super::Page::new();
        let algs = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        ctx.store.set_learned("PLL T", true, algs(&["R", "U", "F"]));
        for (main, all) in [("F", ["F", "R", "U"]), ("F", ["F", "R", "U"]), ("U", ["U", "F", "R"])] {
            let _ = page.update(super::Msg::Choose("PLL T".into(), main.into()), &mut ctx);
            assert_eq!(ctx.store.learned.get("PLL T"), Some(&algs(&all)));
        }
    }

    /// An algorithm of a step that explains itself opens on its case, which it solves; another way of doing it plays in its
    /// place; what there is to know is ticked, and stays so.
    #[test]
    fn a_step_s_algorithm_opens_as_a_case_does() {
        use super::{Lesson, Msg};
        let mut ctx = super::Ctx::new(qbix_core::store::Store::memory());
        let mut page = super::Page::new();
        let step = qbix_core::methods::get("333", "beginner").unwrap().steps.iter().find(|s| s.title == "Yellow cross").unwrap();
        let [dot, l, line] = &step.algs[..] else { panic!("three cases") };
        let _ = page.update(Msg::Lesson(step, l), &mut ctx);
        let of = page.lesson.unwrap();
        assert!(page.open && page.case.is_none() && page.alg == l.alg && std::ptr::eq(of.alg, l));
        assert!(of.beside().map(|a| a.unwrap().name.as_str()) == ["Dot", "Line"] && Lesson::new(step, dot, "333").beside()[0].is_none() && Lesson::new(step, line, "333").beside()[1].is_none());
        // Its case is what its moves solve.
        let mut cube = qbix_core::cube::Cube::solved(3);
        assert!(cube.apply(&of.setup()) && !cube.is_solved() && cube.apply(&l.alg) && cube.is_solved());
        let _ = page.update(Msg::Try(l.alternatives[0].clone()), &mut ctx);
        for _ in 0..600 { page.step_motion(1.0 / 60.0); }
        assert_eq!((page.alg.as_str(), page.player.as_ref().unwrap().moves.len()), (l.alternatives[0].as_str(), 12));
        for (i, all) in [(1, vec![1]), (0, vec![1, 0]), (1, vec![0])] {
            let _ = page.update(Msg::Known("course.333.Yellow cross.known".into(), i), &mut ctx);
            assert_eq!(super::known(&ctx, "course.333.Yellow cross.known"), all);
        }
    }

    #[test]
    fn written_moves_are_counted_past_their_brackets() {
        let parts = super::written_parts("(U) [R U R' U'] y2 r'2");
        let moves: Vec<&str> = parts.iter().flatten().filter(|p| p.1.is_some()).map(|p| p.0.as_str()).collect();
        assert_eq!(moves, ["U", "R", "U", "R'", "U'", "y2", "r'2"]);
        assert_eq!(parts[0].iter().map(|p| p.0.as_str()).collect::<String>(), "(U)");
        let chars = super::written_moves("(U) R2");
        assert_eq!(chars, [None, Some(0), None, None, Some(1), Some(1)]);
    }
}
