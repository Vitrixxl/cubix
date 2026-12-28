//! The year told, a page at a time over the whole window: what one's solves of it come to, each page a figure on the
//! app's panel and what it is made of standing on it, what counts the most one with it; the last one is a card with all of
//! it, to keep or to share. A press, Space or the arrows go from one to the next; the profile opens it (`Page::invite`).
use crate::block;
use crate::charts::{Columns, initial};
use crate::ctx::{Ahead, Ctx, spawn};
use crate::icon;
use crate::kit;
use crate::page::View;
use crate::press::{Bit, Look, W, label_at, press, width};
use crate::task::Task;
use crate::task::keyboard::{Event, Key, key::Named};
use crate::theme::*;
use crate::wca::grouped;
use egui::{Align, Align2, Rect, Ui, Vec2, pos2, vec2};
use qbix_core::catalog::catalog;
use qbix_core::i18n::plural;
use qbix_core::time::{change, fmt_time};
use qbix_core::wrapped::{Event as Timed, Year, year_told};
use qbix_core::{date, t, tf};
use std::cell::Cell;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Msg {
    Open,
    Close,
    /// The next page, or the one before.
    Go(bool),
    /// The card kept as a picture, then whether it was; none when the person changed their mind.
    Keep,
    Kept(Option<bool>),
}

/// What there may be to tell, a page each, in their order.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Told {
    Opening,
    Solves,
    Days,
    Hours,
    Best,
    Progress,
    Cases,
    Puzzles,
    Card,
}

/// How long a page's motion lasts, in seconds: what stands on it has come up by then.
const LASTS: f32 = 1.9;

#[derive(Default)]
pub struct Page {
    open: bool,
    at: usize,
    /// For how long the page shown has been there, in seconds.
    age: f32,
    year: Ahead<i64, Option<Year>>,
    /// Where the card was last drawn, and whether its picture is being made.
    card: Cell<Option<Rect>>,
    keeping: bool,
}

/// The page being drawn: its room within the window's margins, the panel at its foot. All of a page is drawn by it, the
/// panel too: it comes in and leaves whole.
struct Stage {
    window: Rect,
    room: Rect,
    panel: Rect,
    phone: bool,
    low: bool,
    /// The window stands up: a phone, a tablet; what a wide one has side by side is one over the other.
    upright: bool,
    age: f32,
}

impl Stage {
    /// How much of the thing at `place` (0 the first, 1 the last) has come up: they follow one another.
    fn risen(&self, place: f32) -> f32 {
        let k = ((self.age - 0.18 - 0.55 * place) / 0.75).clamp(0.0, 1.0);
        1.0 - (1.0 - k).powi(3)
    }

    /// Where a page's own room begins, under the line of the pages.
    fn top(&self) -> f32 { self.room.top() + if self.low { 48.0 } else if self.phone { 60.0 } else { 76.0 } }

    fn pad(&self) -> Vec2 { block::pad(self.low) }

    /// The panel `tall`: as far from the window's foot as from its sides, what lies on it keeping the page's margins.
    fn stand(&mut self, tall: f32) {
        let foot = self.room.bottom() + self.pad().y;
        self.panel = Rect::from_min_max(pos2(self.room.left() - self.pad().x, foot - tall), pos2(self.room.right() + self.pad().x, foot));
    }

    /// The room between the line of the pages and the panel, `gap` over it.
    fn over(&self, gap: f32) -> Rect { Rect::from_min_max(pos2(self.room.left(), self.top()), pos2(self.room.right(), self.panel.top() - gap)) }

    /// Draws the panel, where nothing goes out of it.
    fn plain(&self, ui: &Ui) { crate::shape::panel(&block::painter(ui), self.panel, block::round(), None, block::gap(), shade_of(1.0)) }
}

/// A line of text as large as `size`, or as `room` lets it be; answers how wide it is.
#[allow(clippy::too_many_arguments)]
fn say(ui: &Ui, at: egui::Pos2, side: Align2, text: &str, size: f32, weight: u16, colour: Color, room: f32) -> f32 {
    let size = size * (room / width(ui, text, size, weight).max(1.0)).min(1.0);
    label_at(&block::painter(ui), at, side, text, size, weight, colour).width()
}

/// What a page is about, on its panel: a figure, what it is of, what else there is to say of it.
struct Sum {
    figure: String,
    of: String,
    said: String,
    /// What the columns over it are has its line at the panel's top.
    named: bool,
    /// It is counted up to while they come up.
    counted: Option<i64>,
}

/// How tall digits are, of their size: the room over them and under them is measured from their ink.
const CAP: f32 = 0.7;

/// `Sum` as it lies on the panel: how large its digits are and their middle from the panel's top, its words beside them or
/// under them, how tall the panel is so, with as much room over and under what is on it as at its sides.
struct Laid {
    size: f32,
    middle: f32,
    beside: bool,
    large: f32,
    small: f32,
    tall: f32,
}

impl Sum {
    fn new(figure: String, of: String, said: String) -> Self { Self { figure, of, said, named: false, counted: None } }
    /// Under columns that have names.
    fn named(self) -> Self { Self { named: true, ..self } }

    fn lay(&self, ui: &Ui, s: &Stage) -> Laid {
        // As wide as it may be on the way: the words keep their place.
        let one = kit::digits_width(ui, &self.figure, 100.0, self.counted.is_some()) / 100.0;
        let (large, small) = if s.low { (24.0, 14.0) } else if s.phone { (24.0, 15.0) } else { (36.0, 19.0) };
        let (room, high) = (s.room.width(), s.window.height());
        let size = (high * 0.28).min(320.0).min(0.62 * room / one);
        // Beside it, where they are said as large as they are.
        let words = width(ui, &self.of, large, 600).max(width(ui, &self.said, small, 500));
        let beside = !s.upright && one * size + AWAY + words <= room;
        let size = if beside { size } else { (high * 0.21).min(if s.phone { 168.0 } else { 320.0 }).min(room / one) };
        let names = if self.named { if s.phone || s.low { 26.0 } else { 40.0 } } else { 0.0 };
        let (pad, cap) = (s.pad().y, size * CAP);
        let under = if beside { 0.0 } else { 12.0 + 1.2 * large + 2.0 + 0.95 * small };
        Laid { size, middle: pad + names + cap / 2.0, beside, large, small, tall: 2.0 * pad + names + cap + under }
    }

    fn draw(&self, ui: &Ui, s: &Stage, l: &Laid) {
        let (left, right, middle) = (s.room.left(), s.room.right(), s.panel.top() + l.middle);
        let on = |c: fn() -> Color| on_block_if(true, c);
        let foot = middle + l.size * CAP / 2.0;
        // All its digits as wide as each other until it stands.
        let still = ((s.age - 1.3) / 0.3).clamp(0.0, 1.0);
        let (shown, even) = self.counted.map_or_else(|| (self.figure.clone(), 0.0), |n| (grouped((n as f32 * s.risen(0.35)).round() as i64), 1.0 - still));
        kit::digits_from(ui, pos2(left, middle), &shown, l.size, 1.0, even, || on(ink));
        if l.beside {
            // Their last line stands on the digits' own.
            let x = left + kit::digits_width(ui, &self.figure, l.size, self.counted.is_some()) + AWAY;
            say(ui, pos2(x, foot + l.small * 0.25), Align2::LEFT_BOTTOM, &self.said, l.small, 500, on(ink3), right - x);
            say(ui, pos2(x, foot - l.small * 1.1), Align2::LEFT_BOTTOM, &self.of, l.large, 600, on(ink), right - x);
        } else {
            say(ui, pos2(left, foot + 12.0), Align2::LEFT_TOP, &self.of, l.large, 600, on(ink), right - left);
            say(ui, pos2(left, foot + 14.0 + 1.2 * l.large), Align2::LEFT_TOP, &self.said, l.small, 500, on(ink3), right - left);
        }
    }
}

/// From a figure to the words beside it.
const AWAY: f32 = 36.0;

/// A column for each of these `shares` of the room, on the panel, the one told (`lit`) one with it. `over` is what is written
/// over each, `names` what is under them on the panel.
fn columns(ui: &Ui, s: &Stage, shares: &[f32], lit: usize, over: impl Fn(usize) -> String, names: impl Fn(usize) -> String) {
    let (p, n) = (block::painter(ui), shares.len().max(1) as f32);
    let c = Columns::new(s.panel.x_range(), shares.len());
    // All of them, or the one told alone where they would not all hold.
    let widest = |size: f32| (0..shares.len()).map(|i| width(ui, &over(i), size, 700)).fold(1.0, f32::max);
    let size = (c.step() * 0.2).clamp(if s.phone { 13.0 } else { 15.0 }, 22.0);
    let fits = size * ((c.step() - 5.0) / widest(size)).min(1.0);
    let (all, size) = if fits >= 11.0 { (true, fits) } else { (false, size) };
    let foot = s.panel.top() - c.gap;
    // What is over the highest has its place.
    let high = (foot - s.top() - size * 1.2 - 6.0).max(20.0);
    // One that counts nothing keeps its place, as each does before it comes up; the one told is only the panel until then.
    let tall: Vec<f32> = shares.iter().enumerate().map(|(i, share)| (share * high * s.risen(i as f32 / n)).max(if i == lit { 0.0 } else { 4.0 })).collect();
    c.on_panel(&p, s.panel, &tall, lit, |i| if shares[i] > 0.0 { shade_of(SHADES[1]) } else { track() });
    for (i, tall) in tall.iter().enumerate() {
        let (at, on, k) = (c.at(i, *tall, foot), i == lit, s.risen(i as f32 / n));
        // Within the panel's sides over it, within the page's margins on it.
        let within = |text: &str, size: f32, room: Rect| { let half = width(ui, text, size, 700) / 2.0; at.center().x.clamp(room.left() + half, (room.right() - half).max(room.left() + half)) };
        let text = if all || on { over(i) } else { String::new() };
        if !text.is_empty() { label_at(&p, pos2(within(&text, size, s.panel), at.top() - 6.0), Align2::CENTER_BOTTOM, &text, size, if on { 700 } else { 600 }, fade(if on { ink() } else { ink3() }, k)); }
        let (name, small) = (names(i), if s.phone { 12.0 } else { 14.0 });
        if !name.is_empty() { label_at(&p, pos2(within(&name, small, s.room), s.panel.top() + s.pad().y - small * 0.25), Align2::CENTER_TOP, &name, small, 600, on_block_if(true, if on { ink } else { ink3 })); }
    }
}

/// The year's days, a month to a line (to a column where the window stands up): as much colour as solves, all of it for the
/// days in a row.
fn calendar(ui: &Ui, s: &Stage, y: &Year) {
    let p = block::painter(ui);
    let across = s.upright;
    let label = if across { 22.0 } else { 48.0 };
    let room = s.over(2.0 * block::gap());
    let room = if across { room.with_min_y(room.top() + label) } else { room.with_min_x(room.left() + label) };
    let (cols, lines) = if across { (12.0, 31.0) } else { (31.0, 12.0) };
    let cell = room.size() / vec2(cols, lines);
    let gap = (cell.min_elem() * 0.16).clamp(1.5, 6.0);
    let most = y.fullest().1.max(1) as f32;
    let run = y.streak.1 - y.streak.0 as i64 + 1..=y.streak.1;
    let today = date::today();
    for m in 0..12usize {
        let days = date::days_of(y.year * 12 + m as i64);
        let name = if across { initial(&date::month_name(m)) } else { date::month_name(m) };
        let at = if across { pos2(room.left() + cell.x * (m as f32 + 0.5), room.top() - label / 2.0) } else { pos2(s.room.left(), room.top() + cell.y * (m as f32 + 0.5)) };
        // One in so many where the lines are too close for all of them.
        if across || m % (15.0 / cell.y).ceil() as usize == 0 { label_at(&p, at, if across { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER }, name, 13.0, 600, ink3()); }
        for (d, day) in days.enumerate() {
            let place = if across { vec2(m as f32, d as f32) } else { vec2(d as f32, m as f32) };
            let n = y.days.get(&day).copied().unwrap_or(0);
            let rect = Rect::from_min_size(room.min + place * cell, cell).shrink(gap / 2.0);
            let r = rect.size().min_elem() * 0.42;
            crate::surface::fill(&p, rect, r, fade(track(), if day > today { 0.35 } else { 0.8 }));
            if n == 0 { continue }
            // They come one after the other, as the year went.
            let k = s.risen((m as f32 + d as f32 / 31.0) / 12.0);
            let colour = shade_of(if run.contains(&day) { 1.0 } else { 0.24 + 0.3 * (n as f32 / most).sqrt() });
            crate::surface::fill(&p, Rect::from_center_size(rect.center(), rect.size() * k), r, colour);
        }
    }
}

/// The time the cube was in hand.
fn in_hand(ms: u64) -> String {
    let minutes = ms / 60_000;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

fn solves(n: usize) -> String { tf(if n == 1 { "{0} solve" } else { "{0} solves" }, &[&grouped(n as i64)]) }

/// The puzzle of an event as it is said, "3×3".
fn puzzle_name(id: &str) -> String { t(&qbix_core::puzzles::puzzle(id).label) }

/// What a page has on its panel; none on the first one's and the card's.
fn sum_of(page: Told, y: &Year) -> Option<Sum> {
    let event = y.event.as_ref();
    Some(match page {
        Told::Opening | Told::Card => return None,
        Told::Solves => Sum { counted: Some(y.solves as i64), ..Sum::new(grouped(y.solves as i64), t("solves"), tf("{0} with the cube in hand", &[&in_hand(y.ms)])).named() },
        Told::Days => {
            let days = plural(y.days.len(), "{0} day practised", "{0} days practised");
            Sum::new(y.streak.0.to_string(), t("days in a row"), format!("{} – {} · {days}", date::short(date::day_start(y.streak.1 - y.streak.0 as i64 + 1)), date::short(date::day_start(y.streak.1))))
        }
        Told::Hours => {
            let (day, n) = y.fullest();
            Sum::new(format!("{}:00", y.hour()), t("is your hour"), tf("Your biggest day: {0}, {1}", &[&date::of_day(day), &solves(n)])).named()
        }
        Told::Best => {
            let e = event?;
            Sum::new(fmt_time(e.best.value()), tf("your best {0}", &[&e.context.label()]), format!("{} · {}", date::short(e.best.at()), solves(e.count)))
        }
        Told::Progress => {
            let e = event?;
            Sum::new(change(e.gained()?, 0.0).0.trim_end_matches(" s").to_string(), tf("seconds, {0}", &[&e.context.label()]), tf("Usually {0} at the start, {1} at the end", &[&fmt_time(e.steps.first().copied()), &fmt_time(e.steps.last().copied())]))
        }
        Told::Cases => {
            let (first, n) = known(y).next()?;
            let tries: usize = y.cases.iter().map(|c| c.1).sum();
            Sum::new(n.to_string(), tf("times {0}", &[&first.said()]), tf("{0} tries on {1}", &[&grouped(tries as i64), &plural(y.cases.len(), "{0} case", "{0} cases")]))
        }
        Told::Puzzles => Sum::new(y.puzzles.len().to_string(), t("puzzles"), tf("Most of all, {0}", &[&puzzle_name(&y.puzzles.first()?.0)])).named(),
    })
}

/// The cases trained that the catalogue has, the most first.
fn known(y: &Year) -> impl Iterator<Item = (&'static qbix_core::catalog::Case, usize)> { y.cases.iter().filter_map(|(id, n)| Some((catalog().case(id)?, *n))) }

impl Page {
    pub fn is_open(&self) -> bool { self.open }
    pub fn leave(&mut self) { self.open = false }

    /// The year there is to tell now, once it is worked out; none with too few solves.
    fn year(&self, ctx: &Ctx) -> Option<Arc<Option<Year>>> {
        let year = year_told(date::today());
        self.year.get(ctx, year, move |s| Year::of(s, year)).filter(|y| y.is_some())
    }

    /// Whether there is a year to tell now.
    pub fn is_told(&self, ctx: &Ctx) -> bool { self.year(ctx).is_some() }

    /// Has it worked out before it is asked for.
    pub fn prepare(&self, ctx: &Ctx) {
        let year = year_told(date::today());
        self.year.ask(ctx, year, move |s| Year::of(s, year));
    }

    /// The pages there are, for what the year has.
    fn told(y: &Year) -> Vec<Told> {
        let faster = y.event.as_ref().and_then(Timed::gained).is_some_and(|g| g <= -10.0);
        [
            (Told::Opening, true),
            (Told::Solves, true),
            (Told::Days, y.streak.0 > 1),
            (Told::Hours, true),
            (Told::Best, y.event.is_some()),
            // What went slower is not a year's news.
            (Told::Progress, faster),
            (Told::Cases, y.cases.iter().map(|c| c.1).sum::<usize>() >= 20),
            (Told::Puzzles, y.puzzles.get(1).is_some_and(|p| p.1 >= 10)),
            (Told::Card, true),
        ].into_iter().filter(|x| x.1).map(|x| x.0).collect()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.open { return false }
        self.age = (self.age + dt.min(1.0 / 20.0)).min(LASTS);
        self.age < LASTS || self.keeping
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx) -> Task<Msg> {
        let last = self.year(ctx).as_deref().and_then(Option::as_ref).map_or(0, |y| Self::told(y).len() - 1);
        match msg {
            // QBIX_YEAR opens it on a page, for the captures.
            Msg::Open => (self.open, self.at, self.age) = (true, std::env::var("QBIX_YEAR").ok().and_then(|p| p.parse().ok()).unwrap_or(0), 0.0),
            Msg::Close => self.open = false,
            Msg::Go(on) => {
                let to = if on { (self.at + 1).min(last) } else { self.at.saturating_sub(1) };
                if to != self.at {
                    (self.at, self.age) = (to, 0.0);
                    self.card.set(None);
                }
            }
            Msg::Keep => {
                if !self.open || self.at != last || self.keeping { return Task::none() }
                // Pressed while the card still comes up, it stands at once, and is taken as soon as it is drawn so.
                let (Some(egui), Some(card)) = (ctx.wake.get(), self.card.get()) else {
                    self.age = LASTS;
                    return Task::perform(spawn(|| std::thread::sleep(std::time::Duration::from_millis(60))), |()| Msg::Keep);
                };
                self.keeping = true;
                let (tx, rx) = std::sync::mpsc::channel();
                egui.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| { let _ = tx.send(image); })));
                let (scale, name) = (egui.pixels_per_point(), format!("qbix-{}.png", year_told(date::today())));
                return Task::perform(spawn(move || {
                    let Ok(image) = rx.recv_timeout(std::time::Duration::from_secs(5)) else { return Some(false) };
                    let cut = whole(image.region(&card, Some(scale)));
                    crate::system::keep_picture(&name, &qbix_core::png::encode(cut.width() as u32, cut.as_raw()))
                }), Msg::Kept);
            }
            Msg::Kept(done) => {
                self.keeping = false;
                match done {
                    Some(true) if !crate::system::android() => ctx.toast(t("Picture saved")),
                    Some(false) => ctx.toast(t("The picture could not be saved")),
                    _ => {}
                }
            }
        }
        Task::none()
    }

    /// What a key does while it is open.
    pub fn key(event: &Event) -> Option<Msg> {
        let Event::KeyPressed { key: Key::Named(key), .. } = event else { return None };
        match key {
            Named::Space | Named::Enter | Named::ArrowRight | Named::ArrowDown => Some(Msg::Go(true)),
            Named::ArrowLeft | Named::ArrowUp => Some(Msg::Go(false)),
            Named::Escape => Some(Msg::Close),
            _ => None,
        }
    }

    /// The way in, on the profile: the year, how many solves it has, on a pebble as wide as the page's panel and of a shade of
    /// it; whether it was pressed.
    pub fn invite(&self, ui: &mut Ui, ctx: &Ctx) -> bool {
        let year = self.year(ctx);
        let Some(y) = year.as_deref().and_then(Option::as_ref) else { return false };
        let (phone, pad) = (ctx.phone, block::pad(false).x);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if phone || ctx.height < 480.0 { 68.0 } else { 88.0 }), egui::Sense::hover());
        let (full, less) = on_tone(3, || (ink(), ink3()));
        let lines = Bit::Lines(vec![(t("Your year"), if phone { 17.0 } else { 20.0 }, 600, full), (solves(y.solves), 14.0, 500, less)], 2.0);
        // What is at its two ends keeps the page's margins.
        let end = || Bit::Paint(Vec2::ZERO, Box::new(|_, _| {}));
        let bits = vec![end(), Bit::Text(y.year.to_string(), if phone { 40.0 } else { 52.0 }, 600, full), lines, Bit::Fill, Bit::Icon(icon::CHEVRON_RIGHT, 24.0, full), end()];
        press(Look::Tonal, bits).padding(0.0, 0.0).spacing(pad).id("year-invite").show_at(ui, rect.expand2(vec2(pad, 0.0))).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> Option<View<'a, Msg>> {
        if !self.open { return None }
        let year = self.year(ctx)?;
        let told = Self::told((*year).as_ref()?);
        let at = self.at.min(told.len() - 1);
        let page = told[at];
        let mut view = View::new(String::new(), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let Some(y) = (*year).as_ref() else { return };
            let (window, room) = (ui.ctx().viewport_rect(), kit::rest(ui));
            let mut s = Stage { window, room, panel: Rect::NOTHING, phone: ctx.phone, low: !ctx.phone && ctx.height < 480.0, upright: ctx.phone || window.width() < window.height(), age: self.age };
            // Anywhere: on to the next, or back from the window's left; what is pressed over it has its own presses.
            // A finger drawn across goes the way it is drawn, once.
            let pad = ui.interact(window, egui::Id::unique("year-pad"), egui::Sense::click_and_drag());
            let gone = pad.id.with("gone");
            if !pad.dragged() { ui.data_mut(|d| d.remove::<bool>(gone)) } else if let Some(by) = pad.total_drag_delta().map(|d| d.x).filter(|x| x.abs() > 56.0) && !ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(gone), true)) { out.push(Msg::Go(by < 0.0)) }
            if pad.clicked() && let Some(p) = pad.interact_pointer_pos() { out.push(Msg::Go(p.x > window.left() + window.width() * 0.3)) }
            // What the page is about says how tall its panel is, then what stands on it takes the rest of the window.
            let sum = sum_of(page, y);
            let laid = sum.as_ref().map(|x| x.lay(ui, &s));
            s.stand(laid.as_ref().map_or(2.0 * s.pad().y + 20.0, |l| l.tall));
            let share = |counts: &[usize]| -> Vec<f32> { let most = counts.iter().copied().max().unwrap_or(1).max(1) as f32; counts.iter().map(|n| *n as f32 / most).collect() };
            match page {
                Told::Opening => opening(ui, &s, y),
                Told::Solves => {
                    let shares = share(&y.months);
                    let lit = shares.iter().position(|k| *k >= 1.0).unwrap_or(0);
                    let whole = (0..12).all(|i| width(ui, &date::month_name(i), 14.0, 600) + 8.0 < s.panel.width() / 12.0);
                    columns(ui, &s, &shares, lit, |i| grouped(y.months[i] as i64), |i| if whole { date::month_name(i) } else { initial(&date::month_name(i)) });
                }
                Told::Days => {
                    s.plain(ui);
                    calendar(ui, &s, y);
                }
                Told::Hours => {
                    let (hour, every) = (y.hour(), if s.phone { 6 } else { 3 });
                    columns(ui, &s, &share(&y.hours), hour, |i| if i == hour { solves(y.hours[i]) } else { String::new() }, |i| if i % every == 0 { format!("{i} h") } else { String::new() });
                }
                Told::Best => if let Some(e) = &y.event { best(ui, &s, e) },
                Told::Progress => if let Some(e) = &y.event {
                    let (lo, hi) = e.steps.iter().fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
                    // A tenth between them fills the room: less keeps them close.
                    let span = (hi - lo).max(hi * 0.06);
                    let shares: Vec<f32> = e.steps.iter().map(|v| 1.0 - 0.66 * ((hi - v) / span) as f32).collect();
                    columns(ui, &s, &shares, shares.len() - 1, |i| fmt_time(Some(e.steps[i])), |_| String::new());
                },
                Told::Cases => cases(ui, &s, y),
                Told::Puzzles => {
                    let list = &y.puzzles[..y.puzzles.len().min(if s.phone { 5 } else { 9 })];
                    columns(ui, &s, &share(&list.iter().map(|p| p.1).collect::<Vec<_>>()), 0, |i| grouped(list[i].1 as i64), |i| puzzle_name(&list[i].0));
                }
                Told::Card => self.card(ui, &s, y, ctx, out),
            }
            if let (Some(sum), Some(laid)) = (&sum, &laid) { sum.draw(ui, &s, laid) }
            line(ui, &s, at, told.len(), out);
        });
        view.solo = true;
        // Each page is one deeper than the one before: it comes in from the right, whole.
        view.depth = 1 + at as i32;
        Some(view)
    }

    /// All of it on a card, to keep or to share.
    fn card(&self, ui: &mut Ui, s: &Stage, y: &Year, ctx: &Ctx, out: &mut Vec<Msg>) {
        let foot = Rect::from_min_max(pos2(s.room.left(), s.room.bottom() - 50.0), s.room.max);
        // Under it what there is to press; at its right in a window too low for that.
        let room = if s.low { Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right() - 230.0, s.room.bottom())) } else { Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right(), foot.top() - 20.0)) };
        let w = room.width().min(room.height() * 0.8).min(860.0);
        let k = s.risen(0.0);
        let at = Rect::from_center_size(room.center() + vec2(0.0, (1.0 - k) * 60.0), vec2(w, w * 1.25));
        self.card.set((k >= 1.0).then_some(at));
        // A four-hundredth of its width: all on it is as large as it is.
        let u = w / 400.0;
        crate::surface::fill(ui.painter(), at, w * ROUND, shade_of(1.0));
        on_block_if(true, || {
            let p = ui.painter().clone();
            let inner = at.shrink(26.0 * u);
            kit::digits_on(ui, pos2(inner.left(), inner.top() + 38.0 * u), &y.year.to_string(), 104.0 * u, ink());
            label_at(&p, inner.right_top() + vec2(0.0, 2.0 * u), Align2::RIGHT_TOP, "Qbix", 20.0 * u, 700, ink());
            if ctx.store.signed_in() { label_at(&p, inner.right_top() + vec2(0.0, 28.0 * u), Align2::RIGHT_TOP, ctx.username(), 13.0 * u, 500, ink3()); }
            let e = y.event.as_ref();
            let (gap, tall) = (8.0 * u, 78.0 * u);
            let mut figures = vec![
                (t("Solves"), grouped(y.solves as i64)),
                (t("Cube in hand"), in_hand(y.ms)),
                (t("Days in a row"), y.streak.0.to_string()),
                (t("Days practised"), y.days.len().to_string()),
            ];
            if let Some(e) = e {
                figures.push((tf("Best {0}", &[&e.context.label()]), fmt_time(e.best.value())));
                // The longest average there is.
                if let Some((n, a)) = [5, 12, 100].into_iter().zip(e.averages).filter_map(|(n, a)| Some((n, a?))).next_back() { figures.push((format!("Ao{n}"), fmt_time(Some(a)))) }
            }
            let top = inner.top() + 96.0 * u;
            for (i, (name, value)) in figures.iter().enumerate() {
                let one = vec2((inner.width() - gap) / 2.0, tall);
                cell(ui, Rect::from_min_size(pos2(inner.left() + (one.x + gap) * (i % 2) as f32, top + (tall + gap) * (i / 2) as f32), one), name, value, track());
            }
            // The year's months along its foot, as far from each other as the figures are.
            let from = top + (tall + gap) * figures.len().div_ceil(2) as f32 + 12.0 * u;
            let most = y.months.iter().copied().max().unwrap_or(1).max(1) as f32;
            let step = (inner.width() + gap) / 12.0;
            for (i, n) in y.months.iter().enumerate() {
                let x = inner.left() + step * i as f32;
                let high = (inner.bottom() - from) * (*n as f32 / most);
                let high = high.max(6.0 * u);
                crate::surface::fill(&p, Rect::from_min_max(pos2(x, inner.bottom() - high), pos2(x + step - gap, inner.bottom())), 12.0 * u, if *n as f32 == most { ink() } else if *n > 0 { mix(shade_of(1.0), ink(), 0.45) } else { track() });
            }
        });
        let wide = if s.phone { (foot.width() - 8.0) / 2.0 } else { 200.0 };
        let place = if s.low { Rect::from_center_size(pos2(s.room.right() - wide / 2.0, s.room.center().y), vec2(wide, 108.0)) } else { Rect::from_center_size(foot.center(), vec2(wide * 2.0 + 8.0, 50.0)) };
        let buttons = [(Look::Soft, None, t("Done"), Msg::Close), (Look::Primary, Some(icon::SHARE), t(if crate::system::android() { "Share" } else { "Save the picture" }), Msg::Keep)];
        for (i, (look, glyph, name, m)) in buttons.into_iter().enumerate() {
            let at = Rect::from_min_size(place.min + if s.low { vec2(0.0, 58.0 * i as f32) } else { vec2((wide + 8.0) * i as f32, 0.0) }, vec2(wide, 50.0));
            kit::place(ui, at, Align::Min, |ui| if kit::button(look, glyph, name, false).width(W::Fixed(wide)).height(50.0).show(ui).clicked() { out.push(m) });
        }
    }
}

/// A figure in its pebble of `colour`, under its name: both as large as the pebble is tall.
fn cell(ui: &Ui, r: Rect, name: &str, value: &str, colour: Color) {
    let (u, p) = (r.height() / 78.0, block::painter(ui));
    crate::surface::fill(&p, r, (26.0 * u).min(block::round()), colour);
    // Too low for two lines, they are at its two ends.
    if r.height() < 56.0 && r.width() > 180.0 {
        label_at(&p, r.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, name, 13.0, 500, ink3());
        label_at(&p, r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, value, r.height() * 0.46, 600, ink());
        return;
    }
    let x = r.left() + 18.0 * u;
    let fit = |text: &str, size: f32, weight| size * ((r.width() - 36.0 * u) / width(ui, text, size, weight).max(1.0)).min(1.0);
    // Those of the card alone are as small as it is.
    let small = if r.height() < 56.0 { 14.0 * u } else { (14.0 * u).max(12.0) };
    label_at(&p, pos2(x, r.top() + 15.0 * u), Align2::LEFT_TOP, name, fit(name, small, 500), 500, ink3());
    label_at(&p, pos2(x, r.bottom() - 10.0 * u), Align2::LEFT_BOTTOM, value, fit(value, 31.0 * u, 600), 600, ink());
}

/// How round the card is, of its width.
const ROUND: f32 = 0.1;

/// The card's picture to its very corners and sides: what showed of the page past them is of its colour.
fn whole(mut card: egui::ColorImage) -> egui::ColorImage {
    let [w, h] = card.resolution();
    let r = w as f32 * ROUND;
    let Some(&colour) = card.pixels().get(w * (h / 100) + w / 2) else { return card };
    for (i, p) in card.pixels_mut().iter_mut().enumerate() {
        // From the pixel to the nearest place a corner turns around: under two pixels from its edge, they are mixed.
        let of = |v: usize, long: usize| { let v = v as f32 + 0.5; (r - v).max(v - (long as f32 - r)).max(0.0) };
        let side = |v: usize, long: usize| v < 2 || v + 2 >= long;
        if side(i % w, w) || side(i / w, h) || Vec2::new(of(i % w, w), of(i / w, h)).length() > r - 2.0 && of(i % w, w) > 0.0 && of(i / w, h) > 0.0 { *p = colour }
    }
    card
}

/// Where one is: a pebble to a page, those seen filled; and the way out.
fn line(ui: &mut Ui, s: &Stage, at: usize, n: usize, out: &mut Vec<Msg>) {
    let size = if s.phone { 40.0 } else { 44.0 };
    let close = Rect::from_min_size(pos2(s.room.right() - size, s.room.top()), Vec2::splat(size));
    if press(Look::Soft, vec![Bit::Icon(icon::CLOSE, 20.0, ink())]).padding(0.0, 0.0).id("year-close").show_at(ui, close).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out.push(Msg::Close) }
    let (gap, tall) = (5.0, 5.0);
    let room = Rect::from_min_max(pos2(s.room.left(), close.center().y - tall / 2.0), pos2(close.left() - 16.0, close.center().y + tall / 2.0));
    let wide = (room.width() + gap) / n as f32 - gap;
    for i in 0..n {
        let one = Rect::from_min_size(pos2(room.left() + (wide + gap) * i as f32, room.top()), vec2(wide, tall));
        crate::surface::fill(ui.painter(), one, tall / 2.0, if i <= at { ink() } else { track() });
    }
}

/// How high the first digit of the year stands, of the last one.
const LOWEST: f32 = 0.4;

/// The year itself, a digit on each of four columns that climb, the last of them one with the panel.
fn opening(ui: &mut Ui, s: &Stage, y: &Year) {
    let p = block::painter(ui);
    let digits = y.year.to_string();
    let n = digits.len();
    let c = Columns::new(s.panel.x_range(), n);
    let foot = s.panel.top() - c.gap;
    let high = foot - s.top();
    // The lowest holds its digit in its middle; the others have theirs as far from their tops.
    let size = (c.wide * 1.15).min(high * LOWEST / 1.15).min(360.0);
    let inset = ((high * LOWEST - size * CAP) / 2.0).min(44.0);
    let tall: Vec<f32> = (0..n).map(|i| high * (LOWEST + (1.0 - LOWEST) * i as f32 / (n - 1).max(1) as f32) * s.risen(i as f32 * 0.3)).collect();
    // Nearer to the colour as they climb, each still read in the same ink.
    let tone = |i: usize| if i + 1 == n { 1.0 } else { 0.18 + 0.08 * i as f32 };
    c.on_panel(&p, s.panel, &tall, n - 1, |i| shade_of(tone(i)));
    for (i, digit) in digits.chars().enumerate() {
        let (at, digit) = (c.at(i, tall[i], foot), digit.to_string());
        // It goes up with its column, which it never leaves.
        let under = Rect::from_min_max(at.min, pos2(at.right(), if i == n - 1 { s.panel.bottom() } else { foot }));
        kit::place(ui, at, Align::Min, |ui| {
            ui.set_clip_rect(under);
            let x = at.center().x - kit::digits_width(ui, &digit, size, false) / 2.0;
            kit::digits_on(ui, pos2(x, at.top() + inset + size * CAP / 2.0), &digit, size, fade(on_shade(tone(i)), s.risen(i as f32 * 0.3)));
        });
    }
    let large = if s.low { 32.0 } else if s.phone { 36.0 } else { 68.0 };
    // Over the first ones, clear of the last.
    say(ui, pos2(s.room.left(), s.top() - large * 0.25), Align2::LEFT_TOP, &t("Your year"), large, 600, ink(), c.at(if s.low { 1 } else { 2 }, 0.0, 0.0).right() - s.room.left());
    let hint = t(if crate::system::android() { "Tap to go on" } else { "Space, or a click, to go on" });
    say(ui, pos2(s.room.left(), s.panel.center().y), Align2::LEFT_CENTER, &hint, if s.phone { 17.0 } else { 20.0 }, 600, on_block_if(true, ink), s.room.width());
}

/// The best time of the year: the scramble it was made on, as the cube was, and the averages beside it.
fn best(ui: &mut Ui, s: &Stage, e: &Timed) {
    s.plain(ui);
    let (k, gap) = (s.risen(0.0), block::gap());
    let averages: Vec<(String, String)> = [5, 12, 100].into_iter().zip(e.averages).filter_map(|(n, a)| Some((format!("Ao{n}"), fmt_time(Some(a?))))).collect();
    let cube = e.best.scramble.as_deref().filter(|x| !x.is_empty()).zip(e.context.cube_size());
    // On the panel, from side to side of a phone's; at the end of a wide window's.
    let row = s.over(gap);
    let row = Rect::from_min_max(pos2(s.panel.left(), row.top()), pos2(s.panel.right(), row.bottom()));
    let (over, right) = if averages.is_empty() { (row, None) } else if s.upright { let (a, b) = row.split_top_bottom_at_y(row.bottom() - if s.phone { 76.0 } else { 130.0 }); (a, Some(b)) } else if cube.is_some() { let (a, b) = row.split_left_right_at_x(row.right() - (row.width() * 0.37).clamp(240.0, 480.0)); (a, Some(b)) } else { (row, Some(row)) };
    if let Some((scramble, n)) = cube {
        let left = Rect::from_min_max(pos2(s.room.left(), over.top()), if s.upright { pos2(s.room.right(), over.bottom() - 2.0 * gap) } else { pos2(over.right() - 2.0 * gap, over.bottom() - gap) });
        let write = if s.phone { 14.0 } else { 18.0 };
        // On lines about as long as each other.
        let (whole, most) = (width(ui, scramble, write, 500), left.width() - 12.0);
        let rows = (whole / most).ceil().max(1.0);
        let moves = crate::press::galley(ui, scramble, write, 500, ink2(), if rows > 1.0 { (whole / rows * 1.12).min(most) } else { most });
        // Its moves under it, on as many lines as they need, but where the window is too low for both.
        let under = if s.low { 0.0 } else { moves.size().y + 14.0 };
        let stage = left.with_max_y(left.bottom() - under);
        kit::place(ui, stage, Align::Center, |ui| kit::middle(ui, "year-cube", |ui| crate::diagram::turnable(ui, n, scramble, stage.size() * (0.86 + 0.14 * k))));
        let foot = stage.center().y + (stage.size() / crate::cube3d::REACH).min_elem() * crate::cube3d::REACH.y / 2.0;
        if !s.low { ui.painter().galley(pos2(left.center().x - moves.size().x / 2.0, foot + 14.0), moves, egui::Color32::WHITE) }
    }
    let Some(right) = right else { return };
    let count = averages.len() as f32;
    for (i, (name, value)) in averages.iter().enumerate() {
        let place = i as f32;
        let at = if s.upright {
            let w = (right.width() - gap * (count - 1.0)) / count;
            Rect::from_min_size(pos2(right.left() + (w + gap) * place, right.top()), vec2(w, right.height()))
        } else {
            let h = ((right.height() - gap * (count - 1.0)) / count).min(180.0);
            Rect::from_min_size(pos2(right.left(), right.bottom() - (h + gap) * (count - place) + gap), vec2(right.width(), h))
        };
        let k = s.risen(place / 3.0);
        on_tone(3, || cell(ui, Rect::from_center_size(at.center(), at.size() * (0.9 + 0.1 * k)), name, value, shade_of(SHADES[2])));
    }
}

/// The case trained the most, large, then the ones after it.
fn cases(ui: &mut Ui, s: &Stage, y: &Year) {
    s.plain(ui);
    let known: Vec<_> = known(y).take(if s.upright { 5 } else { 7 }).collect();
    let Some(&(first, _)) = known.first() else { return };
    let (others, gap) = (&known[1..], block::gap());
    let row = s.over(gap);
    let row = Rect::from_min_max(pos2(s.panel.left(), row.top()), pos2(s.panel.right(), row.bottom()));
    let (left, right) = if others.is_empty() { (row, None) } else if s.upright { let (a, b) = row.split_top_bottom_at_y(row.bottom() - if s.phone { 100.0 } else { 200.0 }); (a.with_max_y(a.bottom() - 2.0 * gap), Some(b)) } else { let (a, b) = row.split_left_right_at_fraction(0.44); (a, Some(b)) };
    let k = s.risen(0.0);
    let side = left.size().min_elem().min(s.room.width()) * if s.phone { 1.0 } else { 0.94 };
    crate::diagram::draw_case(ui, Rect::from_center_size(left.center(), Vec2::splat(side * (0.86 + 0.14 * k))), first);
    let Some(right) = right else { return };
    let across = if s.upright { others.len() } else { 3 }.max(1);
    let lines = others.len().div_ceil(across) as f32;
    let wide = (right.width() - gap * (across - 1) as f32) / across as f32;
    let one = vec2(wide, ((right.height() - gap * (lines - 1.0)) / lines).min(wide * 1.3));
    let top = right.bottom() - (one.y + gap) * lines + gap;
    for (i, (c, n)) in others.iter().enumerate() {
        let k = s.risen((i + 1) as f32 / 7.0);
        let at = Rect::from_min_size(pos2(right.left() + (one.x + gap) * (i % across) as f32, top + (one.y + gap) * (i / across) as f32), one);
        let at = Rect::from_center_size(at.center(), at.size() * (0.9 + 0.1 * k));
        crate::surface::fill(&block::painter(ui), at, crate::shape::round(one.min_elem()).min(block::round()), fade(sunken(), k));
        if k < 0.3 { continue }
        let write = (one.y * 0.09).clamp(13.0, 18.0);
        let picture = (one.y - write * 2.6 - 24.0).min(one.x * 0.66).max(20.0);
        let whole = picture + write * 1.7;
        crate::diagram::draw_case(ui, Rect::from_center_size(pos2(at.center().x, at.center().y - whole / 2.0 + picture / 2.0), Vec2::splat(picture)), c);
        let said = if s.phone { n.to_string() } else { format!("{} · {n}", c.said()) };
        say(ui, pos2(at.center().x, at.center().y + whole / 2.0), Align2::CENTER_BOTTOM, &said, write, 600, ink2(), one.x - 16.0);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Color32, ColorImage};

    #[test]
    fn the_card_is_kept_to_its_corners() {
        // A card a hundred wide on a white page, a figure in its middle.
        let (w, h, r) = (100usize, 125usize, 10.0f32);
        let inside = |x: usize, y: usize| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((r - x).max(x - (w as f32 - r)).max(0.0), (r - y).max(y - (h as f32 - r)).max(0.0));
            dx.hypot(dy) <= r
        };
        let mut page = ColorImage::new([w, h], (0..w * h).map(|i| if inside(i % w, i / w) { Color32::BLUE } else { Color32::WHITE }).collect());
        page.pixels_mut()[w * 60 + 50] = Color32::RED;
        // Between two pixels, its side lets some of the page through.
        for y in 0..h { page.pixels_mut()[w * y] = Color32::GRAY }
        let kept = super::whole(page);
        assert_eq!(kept.pixels().iter().filter(|p| **p == Color32::BLUE).count(), w * h - 1);
        assert_eq!(kept.pixels()[w * 60 + 50], Color32::RED);
    }
}
