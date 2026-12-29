//! The year told, a page at a time over the whole window: what one's solves of it come to, each page a figure on the
//! app's colour and what it is made of standing over it; the last one is a card with all of it, to keep or to share. A
//! press, Space or the arrows go from one to the next; the profile opens it (`Page::invite`).
use crate::block::{self, Block};
use crate::ctx::{Ahead, Ctx, spawn};
use crate::icon;
use crate::kit;
use crate::page::View;
use crate::press::{Bit, Look, W, label_at, press, width};
use crate::shape::Row;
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

/// The page being drawn: its room within the window's margins, where the colour's edge is.
struct Stage {
    window: Rect,
    room: Rect,
    edge: f32,
    phone: bool,
    low: bool,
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
}

/// A line of text wherever it stands, on the colour or over it: as large as `size`, or as `room` lets it be.
#[allow(clippy::too_many_arguments)]
fn say(ui: &Ui, at: egui::Pos2, side: Align2, text: &str, size: f32, weight: u16, colour: fn() -> Color, room: f32) -> f32 {
    let size = size * (room / width(ui, text, size, weight).max(1.0)).min(1.0);
    block::split(&block::painter(ui), |p| { label_at(p, at, side, text, size, weight, colour()); });
    size
}

/// The figure a page is about, on the colour, and what it is of: beside it, or under it where the window is narrow. `under`
/// is what stands between the edge and it; `counted` is how much of it is there while it is counted, and how much its
/// digits are as wide as each other meanwhile.
fn sum(ui: &Ui, s: &Stage, under: f32, figure: &str, counted: Option<(&str, f32)>, of: &str, said: &str) {
    let room = Rect::from_min_max(pos2(s.room.left(), s.edge + under), pos2(s.room.right(), s.room.bottom()));
    // As wide as it may be on the way: the words keep their place.
    let one = |size: f32| kit::digits_width(ui, figure, size, counted.is_some());
    let (shown, even) = counted.unwrap_or((figure, 0.0));
    let (large, small) = if s.low { (24.0, 14.0) } else if s.phone { (24.0, 15.0) } else { (36.0, 19.0) };
    let beside = room.width() - one(100.0) / 100.0 * room.height() * 0.9;
    let most = room.width() * if s.phone { 1.0 } else { 0.62 };
    if !s.phone && beside > 260.0 {
        let size = (room.height() * 0.92).min(300.0).min(100.0 * most / one(100.0).max(1.0));
        let y = room.center().y;
        kit::digits_from(ui, pos2(room.left(), y), shown, size, 1.0, even, ink);
        let x = room.left() + one(size) + 36.0;
        let foot = y + size * 0.37;
        say(ui, pos2(x, foot + small * 0.2), Align2::LEFT_BOTTOM, said, small, 500, ink3, room.right() - x);
        say(ui, pos2(x, foot - small * 1.15), Align2::LEFT_BOTTOM, of, large, 600, ink, room.right() - x);
    } else {
        // The words keep their two lines at the foot, the figure what is left over them.
        let words = large * 1.25 + small * 1.5;
        let size = ((room.height() - words - 24.0) / 0.74).min(168.0).min(100.0 * most / one(100.0).max(1.0));
        let top = room.top() + ((room.height() - words - 12.0 - size * 0.74) / 2.0).max(0.0);
        kit::digits_from(ui, pos2(room.left(), top + size * 0.37), shown, size, 1.0, even, ink);
        let y = top + size * 0.74 + 12.0;
        say(ui, pos2(room.left(), y), Align2::LEFT_TOP, of, large, 600, ink, room.width());
        say(ui, pos2(room.left(), y + large * 1.25), Align2::LEFT_TOP, said, small, 500, ink3, room.width());
    }
}

/// How high what is written under the edge, at the foot of the bars, is.
fn names_high(s: &Stage) -> f32 { if s.phone || s.low { 30.0 } else { 44.0 } }

/// Bars over the colour, from their `shares` of the room: the one told (`lit`) is of the colour and stands in it, the others
/// float over it. `over` is what is written over a bar, `names` what is under it.
fn bars(ui: &Ui, s: &Stage, shares: &[f32], lit: usize, over: impl Fn(usize) -> String, names: impl Fn(usize) -> String) {
    let p = block::painter(ui);
    let n = shares.len().max(1) as f32;
    let step = s.room.width() / n;
    let gap = (step * 0.2).clamp(3.0, 18.0);
    let wide = (step - gap).min(180.0);
    let write = (wide * 0.26).clamp(13.0, 22.0);
    let high = s.edge - s.top() - write - 14.0;
    // Written over every bar, or over the one told alone where one of them would not hold.
    let texts: Vec<String> = (0..shares.len()).map(over).collect();
    let all = texts.iter().all(|x| width(ui, x, write, 600) < step - 5.0);
    for (i, share) in shares.iter().enumerate() {
        let x = s.room.left() + step * (i as f32 + 0.5);
        let k = s.risen(i as f32 / n);
        let rect = |tall: f32, foot: f32| Rect::from_min_max(pos2(x - wide / 2.0, s.edge - tall), pos2(x + wide / 2.0, s.edge - foot));
        let r = (wide / 2.0).min(56.0);
        let top = if *share <= 0.0 {
            // Nothing there: its place alone.
            let dot = (wide / 2.0).min(5.0);
            p.circle_filled(pos2(x, s.edge - gap.max(8.0) - dot), dot, track());
            continue;
        } else if i == lit {
            let tall = (share * high).max(wide.min(40.0)) * k;
            let mut bar = rect(tall, -1.0);
            // The first or the last goes to the window's side, down over the round corner there.
            let ends = [i == 0, i + 1 == shares.len()];
            if ends[0] { bar.min.x = s.window.left() }
            if ends[1] { bar.max.x = s.window.right() }
            if ends[0] || ends[1] { bar.max.y = s.edge + 60.0 }
            p.rect_filled(bar, crate::shape::corners(r.min(tall), 0.0), shade_of(1.0));
            // Hollow where it meets what it stands in.
            let hollow = gap.min(tall / 2.0).min(14.0);
            for (corner, side, end) in [(bar.left(), -1.0, ends[0]), (bar.right(), 1.0, ends[1])] { if !end { crate::shape::fillet(&p, pos2(corner, s.edge), hollow, vec2(side, -1.0), shade_of(1.0)) } }
            bar.top()
        } else {
            let foot = gap.max(8.0);
            let bar = rect((share * high).max(foot + wide.min(24.0)) * k, foot * k);
            crate::surface::fill(&p, bar, r, shade_of(0.2 + 0.3 * share));
            bar.top()
        };
        let text = &texts[i];
        if !text.is_empty() && (i == lit || all) {
            // Within the window, whatever bar it is of.
            let half = width(ui, text, write, 600) / 2.0;
            let x = x.clamp(s.window.left() + half + 8.0, s.window.right() - half - 8.0);
            label_at(&p, pos2(x, top - 6.0), Align2::CENTER_BOTTOM, text, write, 600, fade(if i == lit { ink() } else { ink2() }, k));
        }
    }
    for i in 0..shares.len() {
        let x = s.room.left() + step * (i as f32 + 0.5);
        let name = names(i);
        if !name.is_empty() { say(ui, pos2(x, s.edge + names_high(s) * 0.62), Align2::CENTER_CENTER, &name, if s.phone { 12.0 } else { 14.0 }, 600, if i == lit { ink } else { ink3 }, step * 3.0); }
    }
}

/// The year's days, a month to a line (to a column where the window stands up): as much colour as solves, all of it for the
/// days in a row.
fn calendar(ui: &Ui, s: &Stage, y: &Year) {
    let p = block::painter(ui);
    let across = s.window.width() < s.window.height();
    let label = if across { 22.0 } else { 48.0 };
    let room = if across { Rect::from_min_max(pos2(s.room.left(), s.top() + label), pos2(s.room.right(), s.edge - 20.0)) } else { Rect::from_min_max(pos2(s.room.left() + label, s.top()), pos2(s.room.right(), s.edge - 28.0)) };
    let (cols, lines) = if across { (12.0, 31.0) } else { (31.0, 12.0) };
    let cell = room.size() / vec2(cols, lines);
    let gap = (cell.min_elem() * 0.16).clamp(1.5, 6.0);
    let most = y.fullest().1.max(1) as f32;
    let run = y.streak.1 - y.streak.0 as i64 + 1..=y.streak.1;
    let today = date::today();
    for m in 0..12usize {
        let days = date::days_of(y.year * 12 + m as i64);
        let name = if across { initial(m) } else { date::month_name(m) };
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

/// A month's first letter, where its name has no room.
fn initial(month: usize) -> String { date::month_name(month).chars().take(1).flat_map(char::to_uppercase).collect() }

/// The time the cube was in hand.
fn in_hand(ms: u64) -> String {
    let minutes = ms / 60_000;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

fn solves(n: usize) -> String { tf(if n == 1 { "{0} solve" } else { "{0} solves" }, &[&grouped(n as i64)]) }

/// The puzzle of an event as it is said, "3×3".
fn puzzle_name(id: &str) -> String { t(&qbix_core::puzzles::puzzle(id).label) }

impl Page {
    pub fn is_open(&self) -> bool { self.open }
    pub fn leave(&mut self) { self.open = false }

    /// The year there is to tell now, once it is worked out; none with too few solves.
    fn year(&self, ctx: &Ctx) -> Option<Arc<Option<Year>>> {
        let year = year_told(date::today());
        self.year.get(ctx, year, move |s| Year::of(s, year)).filter(|y| y.is_some())
    }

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

    /// The way in, on the profile: the year, how many solves it has; whether it was pressed.
    pub fn invite(&self, ui: &mut Ui, ctx: &Ctx) -> bool {
        let year = self.year(ctx);
        let Some(y) = year.as_deref().and_then(Option::as_ref) else { return false };
        let phone = ctx.phone;
        let lines = Bit::Lines(vec![(t("Your year"), if phone { 17.0 } else { 20.0 }, 600, on_acc()), (solves(y.solves), 14.0, 500, acc_mute())], 2.0);
        let bits = vec![Bit::Text(y.year.to_string(), if phone { 40.0 } else { 56.0 }, 600, on_acc()), lines, Bit::Fill, Bit::Icon(icon::CHEVRON_RIGHT, 24.0, on_acc())];
        let pressed = press(Look::Primary, bits).width(W::Fill).height(if phone { 76.0 } else { 104.0 }).padding(if phone { 22.0 } else { 34.0 }, 0.0).spacing(if phone { 14.0 } else { 22.0 }).id("year-invite").show(ui).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        ui.add_space(if phone { 16.0 } else { 28.0 });
        pressed
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx) -> Option<View<'a, Msg>> {
        if !self.open { return None }
        let year = self.year(ctx)?;
        let told = Self::told((*year).as_ref()?);
        let at = self.at.min(told.len() - 1);
        let (page, high) = (told[at], Self::high(ctx, told[at]));
        let mut view = View::new(String::new(), move |ui: &mut Ui, out: &mut Vec<Msg>| {
            let Some(y) = (*year).as_ref() else { return };
            let (window, room) = (ui.ctx().viewport_rect(), kit::rest(ui));
            let s = Stage { window, room, edge: window.bottom() - high.unwrap_or(0.0), phone: ctx.phone, low: !ctx.phone && ctx.height < 520.0, age: self.age };
            // Anywhere: on to the next, or back from the window's left; what is pressed over it has its own presses.
            // A finger drawn across goes the way it is drawn, once.
            let pad = ui.interact(window, egui::Id::unique("year-pad"), egui::Sense::click_and_drag());
            let gone = pad.id.with("gone");
            if !pad.dragged() { ui.data_mut(|d| d.remove::<bool>(gone)) } else if let Some(by) = pad.total_drag_delta().map(|d| d.x).filter(|x| x.abs() > 56.0) && !ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(gone), true)) { out.push(Msg::Go(by < 0.0)) }
            if pad.clicked() && let Some(p) = pad.interact_pointer_pos() { out.push(Msg::Go(p.x > window.left() + window.width() * 0.3)) }
            match page {
                Told::Opening => opening(ui, &s, y),
                Told::Solves => {
                    let most = y.months.iter().copied().max().unwrap_or(1).max(1);
                    let lit = y.months.iter().position(|n| *n == most).unwrap_or(0);
                    bars(ui, &s, &y.months.map(|n| n as f32 / most as f32), lit, |i| grouped(y.months[i] as i64), |i| if s.phone { initial(i) } else { date::month_name(i) });
                    // It is counted as the months come up, its digits all as wide until it stands.
                    let k = s.risen(0.35);
                    let counted = (y.solves as f32 * k).round() as i64;
                    let still = ((s.age - 1.3) / 0.3).clamp(0.0, 1.0);
                    sum(ui, &s, names_high(&s), &grouped(y.solves as i64), Some((&grouped(counted), 1.0 - still)), &t("solves"), &tf("{0} with the cube in hand", &[&in_hand(y.ms)]));
                }
                Told::Days => {
                    calendar(ui, &s, y);
                    let days = plural(y.days.len(), "{0} day practised", "{0} days practised");
                    sum(ui, &s, 20.0, &y.streak.0.to_string(), None, &t("days in a row"), &format!("{} – {} · {days}", date::short(date::day_start(y.streak.1 - y.streak.0 as i64 + 1)), date::short(date::day_start(y.streak.1))));
                }
                Told::Hours => {
                    let (hour, every) = (y.hour(), if s.phone { 6 } else { 3 });
                    let most = y.hours[hour].max(1) as f32;
                    bars(ui, &s, &y.hours.map(|n| n as f32 / most), hour, |i| if i == hour { solves(y.hours[i]) } else { String::new() }, |i| if i % every == 0 { format!("{i} h") } else { String::new() });
                    let (day, n) = y.fullest();
                    sum(ui, &s, names_high(&s), &format!("{hour}:00"), None, &t("is your hour"), &tf("Your biggest day: {0}, {1}", &[&date::of_day(day), &solves(n)]));
                }
                Told::Best => if let Some(e) = &y.event { best(ui, &s, e) },
                Told::Progress => if let Some((e, by)) = y.event.as_ref().and_then(|e| Some((e, e.gained()?))) {
                    let (lo, hi) = e.steps.iter().fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
                    // A tenth between them fills the room: less keeps them close.
                    let span = (hi - lo).max(hi * 0.06);
                    let shares: Vec<f32> = e.steps.iter().map(|v| 1.0 - 0.66 * ((hi - v) / span) as f32).collect();
                    let last = shares.len() - 1;
                    bars(ui, &s, &shares, last, |i| fmt_time(Some(e.steps[i])), |_| String::new());
                    sum(ui, &s, 20.0, change(by, 0.0).0.trim_end_matches(" s"), None, &tf("seconds, {0}", &[&e.context.label()]), &tf("Usually {0} at the start, {1} at the end", &[&fmt_time(e.steps.first().copied()), &fmt_time(e.steps.last().copied())]));
                },
                Told::Cases => cases(ui, &s, y),
                Told::Puzzles => {
                    let list = &y.puzzles[..y.puzzles.len().min(if s.phone { 5 } else { 9 })];
                    let most = list[0].1.max(1) as f32;
                    bars(ui, &s, &list.iter().map(|p| p.1 as f32 / most).collect::<Vec<_>>(), 0, |i| grouped(list[i].1 as i64), |i| puzzle_name(&list[i].0));
                    sum(ui, &s, names_high(&s), &y.puzzles.len().to_string(), None, &t("puzzles"), &tf("Most of all, {0}", &[&puzzle_name(&list[0].0)]));
                }
                Told::Card => self.card(ui, &s, y, ctx, out),
            }
            line(ui, &s, at, told.len(), out);
        });
        view.solo = true;
        // Each page is one deeper than the one before: it comes in from the right, whole.
        view.depth = 1 + at as i32;
        view.block = high.map_or_else(Block::none, Block::tall);
        Some(view)
    }

    /// How high the colour stands over the window's foot; none on the card's page, which has it.
    fn high(ctx: &Ctx, page: Told) -> Option<f32> {
        let share = match page {
            Told::Card => return None,
            Told::Opening => 0.17,
            Told::Days => 0.3,
            Told::Best => 0.32,
            _ => 0.38,
        };
        Some((ctx.height * share).max(if page == Told::Opening { 110.0 } else if ctx.phone { 226.0 } else { 150.0 }))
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
                cell(ui, Rect::from_min_size(pos2(inner.left() + (one.x + gap) * (i % 2) as f32, top + (tall + gap) * (i / 2) as f32), one), name, value);
            }
            // The year's months along its foot.
            let from = top + (tall + gap) * figures.len().div_ceil(2) as f32 + 12.0 * u;
            let most = y.months.iter().copied().max().unwrap_or(1).max(1) as f32;
            let step = (inner.width() + 6.0 * u) / 12.0;
            for (i, n) in y.months.iter().enumerate() {
                let x = inner.left() + step * i as f32;
                let high = (inner.bottom() - from) * (*n as f32 / most);
                let high = high.max(6.0 * u);
                crate::surface::fill(&p, Rect::from_min_max(pos2(x, inner.bottom() - high), pos2(x + step - 6.0 * u, inner.bottom())), 12.0 * u, if *n as f32 == most { ink() } else if *n > 0 { mix(shade_of(1.0), ink(), 0.45) } else { track() });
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

/// A figure in its pebble, under its name: both as large as the pebble is tall.
fn cell(ui: &Ui, r: Rect, name: &str, value: &str) {
    let u = r.height() / 78.0;
    crate::surface::fill(ui.painter(), r, 26.0 * u.min(1.7), track());
    // Too low for two lines, they are at its two ends.
    if r.height() < 56.0 && r.width() > 180.0 {
        label_at(ui.painter(), r.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, name, 13.0, 500, ink3());
        label_at(ui.painter(), r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, value, r.height() * 0.46, 600, ink());
        return;
    }
    let x = r.left() + 18.0 * u;
    let fit = |text: &str, size: f32, weight| size * ((r.width() - 36.0 * u) / width(ui, text, size, weight).max(1.0)).min(1.0);
    label_at(ui.painter(), pos2(x, r.top() + 15.0 * u), Align2::LEFT_TOP, name, fit(name, 14.0 * u, 500), 500, ink3());
    label_at(ui.painter(), pos2(x, r.bottom() - 10.0 * u), Align2::LEFT_BOTTOM, value, fit(value, 31.0 * u, 600), 600, ink());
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

/// How high the first step of the year stands, of the last one.
const LOWEST: f32 = 0.42;

/// The year itself, a step to a digit, each higher than the one before; the last is one with the colour.
fn opening(ui: &mut Ui, s: &Stage, y: &Year) {
    let p = block::painter(ui);
    let digits = y.year.to_string();
    let n = digits.len();
    let row = Row::new(s.room.left(), s.window.right(), n);
    let high = s.edge - s.top() - if s.low { 0.0 } else { 40.0 };
    // The lowest step holds its digit whole, and what is over it.
    let over = |wide: f32| if s.low { 8.0 } else { (wide * 0.2).clamp(18.0, 60.0) };
    let size = (row.wide() * 1.05).min((high * LOWEST - crate::shape::lift() - over(row.wide()) - 10.0) / 0.74);
    for (i, c) in digits.chars().enumerate() {
        let tone = [SHADES[2], SHADES[1], SHADES[0], 1.0][(i + 4 - n.min(4)).min(3)];
        let share = LOWEST + (1.0 - LOWEST) * i as f32 / (n - 1).max(1) as f32;
        let k = s.risen(i as f32 * 0.4);
        let bar = row.bar(&p, i as f32, s.edge - high * share * k, s.edge, shade_of(tone));
        // It goes up with its step, under its round top.
        let c = c.to_string();
        let at = pos2(bar.center().x - kit::digits_width(ui, &c, size, false) / 2.0, bar.top() + size * 0.37 + over(row.wide()));
        // Nothing of it is seen out of its step.
        kit::place(ui, bar, Align::Min, |ui| {
            ui.set_clip_rect(bar);
            kit::digits_on(ui, at, &c, size, on_shade(tone));
        });
    }
    let large = if s.low { 32.0 } else if s.phone { 36.0 } else { 68.0 };
    say(ui, pos2(s.room.left(), s.top()), Align2::LEFT_TOP, &t("Your year"), large, 600, ink, row.at(n as f32 - 2.0).0 - s.room.left() - 12.0);
    let foot = (s.edge + s.room.bottom()) / 2.0;
    let hint = t(if crate::system::android() { "Tap to go on" } else { "Space, or a click, to go on" });
    say(ui, pos2(s.room.left(), foot), Align2::LEFT_CENTER, &hint, if s.phone { 17.0 } else { 20.0 }, 600, ink, s.room.width());
}

/// The best time of the year: the scramble it was made on, as the cube was, and the averages beside it.
fn best(ui: &mut Ui, s: &Stage, e: &Timed) {
    let k = s.risen(0.0);
    let room = Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right(), s.edge - 24.0));
    let averages: Vec<(String, String)> = [5, 12, 100].into_iter().zip(e.averages).filter_map(|(n, a)| Some((format!("Ao{n}"), fmt_time(Some(a?))))).collect();
    let cube = e.best.scramble.as_deref().filter(|x| !x.is_empty()).zip(e.context.cube_size());
    // Side by side where the window is wide, one over the other on a phone.
    let (left, right) = if s.phone { room.split_top_bottom_at_y(room.bottom() - if averages.is_empty() { 0.0 } else { 88.0 }) } else { room.split_left_right_at_fraction(if averages.is_empty() { 1.0 } else if cube.is_some() { 0.62 } else { 0.0 }) };
    if let Some((scramble, n)) = cube {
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
    let count = averages.len() as f32;
    for (i, (name, value)) in averages.iter().enumerate() {
        let (i, gap) = (i as f32, if s.phone { 6.0 } else { 12.0 });
        let at = if s.phone {
            let w = (right.width() - gap * (count - 1.0)) / count;
            Rect::from_min_size(pos2(right.left() + (w + gap) * i, right.bottom() - 76.0), vec2(w, 76.0))
        } else {
            let h = ((right.height() - gap * (count - 1.0)) / count).min(170.0);
            let top = right.center().y - (h * count + gap * (count - 1.0)) / 2.0;
            Rect::from_min_size(pos2(right.left(), top + (h + gap) * i), vec2(right.width(), h))
        };
        cell(ui, at, name, value);
    }
    let said = format!("{} · {}", date::short(e.best.at()), solves(e.count));
    sum(ui, s, 20.0, &fmt_time(e.best.value()), None, &tf("your best {0}", &[&e.context.label()]), &said);
}

/// The case trained the most, large, then the ones after it.
fn cases(ui: &mut Ui, s: &Stage, y: &Year) {
    let known: Vec<_> = y.cases.iter().filter_map(|(id, n)| Some((catalog().case(id)?, *n))).collect();
    let Some(&(first, n)) = known.first() else { return };
    let room = Rect::from_min_max(pos2(s.room.left(), s.top()), pos2(s.room.right(), s.edge - 24.0));
    let others = &known[1..known.len().min(if s.phone { 5 } else { 7 })];
    let (left, right) = if s.phone { room.split_top_bottom_at_y(room.bottom() - if others.is_empty() { 0.0 } else { 108.0 }) } else { room.split_left_right_at_fraction(if others.is_empty() { 1.0 } else { 0.46 }) };
    let k = s.risen(0.0);
    let side = left.size().min_elem() * 0.94;
    crate::diagram::draw_case(ui, Rect::from_center_size(left.center(), Vec2::splat(side * (0.86 + 0.14 * k))), first);
    let across = if s.phone { others.len() } else { 3 }.max(1);
    let (lines, gap) = (others.len().div_ceil(across).max(1) as f32, if s.phone { 6.0 } else { 14.0 });
    let one = vec2((right.width() - gap * (across - 1) as f32) / across as f32, if s.phone { 96.0 } else { ((right.height() - gap * (lines - 1.0)) / lines).min(280.0).min((right.width() - gap * (across - 1) as f32) / across as f32 * 1.3) });
    let top = right.bottom() - if s.phone { one.y } else { (right.height() + one.y * lines + gap * (lines - 1.0)) / 2.0 };
    for (i, (c, n)) in others.iter().enumerate() {
        let k = s.risen((i + 1) as f32 / 7.0);
        let at = Rect::from_min_size(pos2(right.left() + (one.x + gap) * (i % across) as f32, top + (one.y + gap) * (i / across) as f32), one);
        crate::shape::pebble(ui.painter(), Rect::from_center_size(at.center(), at.size() * (0.8 + 0.2 * k)), fade(sunken(), k));
        if k < 0.3 { continue }
        let write = (one.y * 0.09).clamp(13.0, 18.0);
        let picture = (one.y - write * 2.6 - 24.0).min(one.x * 0.66).max(20.0);
        let whole = picture + write * 1.7;
        crate::diagram::draw_case(ui, Rect::from_center_size(pos2(at.center().x, at.center().y - whole / 2.0 + picture / 2.0), Vec2::splat(picture)), c);
        let said = if s.phone { n.to_string() } else { format!("{} · {n}", c.said()) };
        say(ui, pos2(at.center().x, at.center().y + whole / 2.0), Align2::CENTER_BOTTOM, &said, write, 600, ink2, one.x - 16.0);
    }
    let tries: usize = y.cases.iter().map(|c| c.1).sum();
    let said = tf("{0} tries on {1}", &[&grouped(tries as i64), &plural(y.cases.len(), "{0} case", "{0} cases")]);
    sum(ui, s, 20.0, &n.to_string(), None, &tf("times {0}", &[&first.said()]), &said);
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
