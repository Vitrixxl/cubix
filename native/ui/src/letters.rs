//! The letters the pages are written with, remembered from a launch to the next. A letter's picture is made the first time
//! it is drawn at a size, which is nearly all that a page costs as it first arrives: they are made ahead, a few at a
//! time, while nothing moves.
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Context, FontId};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Past this size a letter is a time's digit, laid alone.
const ALONE: f32 = 48.0;
/// What a frame at rest gives to them, and the room they may take in the picture of all letters, in pixels.
const SLICE: Duration = Duration::from_millis(2);
const ROOM: f32 = 5_000_000.0;

/// The letters used at a size and a weight.
#[derive(Default, Clone)]
struct Used {
    ascii: u128,
    others: BTreeSet<char>,
    /// When they last were, the largest the last.
    at: usize,
}

impl Used {
    /// Adds the letters of a text; whether one was not there.
    fn add(&mut self, s: &str) -> bool {
        let mut fresh = false;
        for c in s.chars().filter(|c| !c.is_whitespace() && !c.is_control()) {
            if c.is_ascii() {
                let bit = 1 << c as u32;
                fresh |= self.ascii & bit == 0;
                self.ascii |= bit;
            } else {
                fresh |= self.others.insert(c)
            }
        }
        fresh
    }

    fn all(&self) -> impl Iterator<Item = char> { (0..128u8).filter(|c| self.ascii & (1 << c) != 0).map(char::from).chain(self.others.iter().copied()) }
}

#[derive(Default)]
struct Letters {
    used: Sizes,
    clock: usize,
    read: bool,
    /// One was used that the file does not have.
    fresh: bool,
    /// The picture of all letters was emptied, or never held any: they are all to be made.
    lost: bool,
    /// What is still to be made, the last first.
    due: Vec<(f32, u16, char)>,
}

type Sizes = HashMap<(u32, u16), Used>;

thread_local! {
    static LETTERS: RefCell<Letters> = RefCell::default();
}

fn file() -> PathBuf {
    // Never in the folder of who runs the tests.
    if cfg!(test) { std::env::temp_dir().join("qbix-test-letters") } else { qbix_core::store::default_dir().join("letters") }
}

/// A line a size: it, its weight, its letters; the last used first.
fn read(text: &str) -> Sizes {
    let lines: Vec<&str> = text.lines().collect();
    lines.iter().enumerate().filter_map(|(i, line)| {
        let mut words = line.splitn(3, ' ');
        let size: f32 = words.next()?.parse().ok().filter(|s| (1.0..1000.0).contains(s))?;
        let weight = words.next()?.parse().ok()?;
        let mut used = Used { at: lines.len() - i, ..Used::default() };
        used.add(words.next()?);
        Some(((size.to_bits(), weight), used))
    }).collect()
}

fn written(used: &Sizes, scale: f32) -> String { latest(used, scale).iter().map(|(size, weight, u)| format!("{size} {weight} {}\n", u.all().collect::<String>())).collect() }

/// The sizes, the last used first, as many as there is room for on a screen this fine.
fn latest(used: &Sizes, scale: f32) -> Vec<(f32, u16, &Used)> {
    let mut all: Vec<_> = used.iter().map(|(&(size, weight), u)| (f32::from_bits(size), weight, u)).collect();
    all.sort_by_key(|(size, weight, u)| (std::cmp::Reverse(u.at), size.to_bits(), *weight));
    let mut left = ROOM;
    all.retain(|(size, _, u)| {
        let room = (size * scale).powi(2) * 0.7 * (u.all().count() * places(*size, scale).len()) as f32;
        let fits = room <= left;
        if fits { left -= room }
        fits
    });
    all
}

/// Where in a pixel a letter is drawn: at four places, but where the pixels are too small to tell (`App::look`).
fn places(size: f32, scale: f32) -> &'static [f32] { if size > ALONE || scale >= crate::kit::FINE { &[0.0] } else { &[0.0, 0.25, 0.5, 0.75] } }

/// A letter as it is drawn beside another, where that is not as it is alone: Onest cuts its t before a round letter, and
/// raises a colon or a dash after a capital or a digit.
fn beside(c: char) -> Option<String> { match c { 't' => Some("to".into()), ':' | '-' | '–' => Some(format!("0{c}")), _ => None } }

/// A text is laid out that was not kept.
pub fn used(s: &str, size: f32, weight: u16) {
    LETTERS.with_borrow_mut(|l| {
        l.clock += 1;
        let known = l.used.entry((size.to_bits(), weight)).or_default();
        // After all of the file's.
        known.at = l.clock + 1_000_000;
        l.fresh |= known.add(s);
    })
}

/// The picture of all letters is empty.
pub fn lost() { LETTERS.with_borrow_mut(|l| l.lost = true) }

/// Makes a few of them, while nothing moves; whether some are left. Then the file is written, if it lacks any.
pub fn ready(ctx: &Context) -> bool {
    LETTERS.with_borrow_mut(|l| {
        let scale = ctx.pixels_per_point();
        if !l.read {
            l.read = true;
            let known = std::fs::read_to_string(file()).map(|t| read(&t)).unwrap_or_default();
            l.fresh = l.used.iter().any(|(k, mine)| known.get(k).is_none_or(|u| mine.ascii & !u.ascii != 0 || !mine.others.is_subset(&u.others)));
            for (k, u) in known {
                let mine = l.used.entry(k).or_default();
                mine.ascii |= u.ascii;
                mine.others.extend(u.others);
                mine.at = mine.at.max(u.at);
            }
        }
        if std::mem::take(&mut l.lost) {
            l.due = latest(&l.used, scale).iter().flat_map(|(size, weight, u)| u.all().map(|c| (*size, *weight, c))).collect();
            l.due.reverse();
        }
        let begun = Instant::now();
        while let Some((size, weight, c)) = l.due.pop() {
            for (at, text) in places(size, scale).iter().flat_map(|at| [Some(c.to_string()), beside(c)].into_iter().flatten().map(move |t| (at, t))) {
                let format = TextFormat { font_id: FontId::new(size, crate::words::family(weight)), color: Color32::PLACEHOLDER, ..Default::default() };
                let mut job = LayoutJob::single_section(text, format);
                job.sections[0].leading_space = at / scale;
                ctx.fonts_mut(|f| f.layout_job(job));
            }
            if begun.elapsed() > SLICE { return true }
        }
        if std::mem::take(&mut l.fresh) {
            let text = written(&l.used, scale);
            std::thread::spawn(move || {
                // Whole or not at all; lost, it is learnt again.
                let (file, new) = (file(), file().with_extension(qbix_core::store::now_ms().to_string()));
                if std::fs::write(&new, text).is_ok() { let _ = std::fs::rename(new, file); }
            });
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_whose_letters_were_made_ahead_makes_none() {
        let ctx = Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let said = "Data, the state of it all: a time to start, 12:30-45, A-B";
        let mut full = ctx.run_ui(Default::default(), |ui| {
            // Nothing is read from the device, nor written there.
            LETTERS.with_borrow_mut(|l| l.read = true);
            used(said, 15.0, 400);
            LETTERS.with_borrow_mut(|l| (l.fresh, l.lost) = (false, true));
            while ready(ui.ctx()) {}
            let made = |ctx: &Context| ctx.fonts(|f| f.image().pixels().iter().filter(|p| p.a() > 0).count());
            let before = made(ui.ctx());
            crate::words::laid(ui.ctx(), said, 15.0, 400, crate::words::Fit::Line);
            assert_eq!(before, made(ui.ctx()));
        });
        full.textures_delta.clear();
    }

    /// What vendor/epaint changes: small letters go between large ones, none over another, and room is made before it lacks.
    #[test]
    fn the_letters_are_packed_close_and_never_one_over_another() {
        let ctx = Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let mut places = std::collections::BTreeSet::new();
        for frame in 0..5 {
            let mut full = ctx.run_ui(egui::RawInput { max_texture_side: Some(4096), ..Default::default() }, |ui| ui.ctx().fonts_mut(|f| {
                // On a phone: a page's letters, and the digits of its times.
                for (size, said) in [(14.0, "The quick brown fox jumps over"), (169.0, "0123456789:."), (34.0, "the lazy dog"), (12.0, "PACK MY BOX WITH"), (98.0, "0123456789"), (21.0, "five dozen jugs")] {
                    let galley = f.layout_no_wrap(said.into(), FontId::new(size * 2.75 + frame as f32, crate::theme::text(600)), Color32::WHITE);
                    places.extend(galley.rows.iter().flat_map(|r| &r.glyphs).map(|g| (g.uv_rect.min, g.uv_rect.max)).filter(|(a, b)| a != b));
                }
                f.make_room(64);
            }));
            full.textures_delta.clear();
        }
        let [w, h] = ctx.fonts(|f| f.font_image_resolution());
        let area: usize = places.iter().map(|(a, b)| (b[0] - a[0]) as usize * (b[1] - a[1]) as usize).sum();
        assert!(places.len() > 300 && places.iter().all(|(_, b)| b[0] as usize <= w && b[1] as usize + 64 <= h), "{} letters, {w}x{h}", places.len());
        assert!(area * 2 > w * h, "{area} pixels of letters in {w}x{h}");
        let places: Vec<_> = places.into_iter().collect();
        for (i, (a, b)) in places.iter().enumerate() {
            assert!(places[..i].iter().all(|(c, d)| a[0] > d[0] || c[0] > b[0] || a[1] > d[1] || c[1] > b[1]), "two letters touch: {a:?} {b:?}");
        }
    }

    #[test]
    fn what_is_written_is_read_the_same_and_the_oldest_leave_first() {
        let mut all = read("16 500 abc\n13.5 400 é ü\nnot a size\n9000 400 x\n");
        assert_eq!(all.len(), 2);
        assert_eq!(written(&all, 1.0), "16 500 abc\n13.5 400 éü\n");
        let many: String = (0x4e00..0x5080).filter_map(char::from_u32).collect();
        for (i, size) in [48.0f32, 47.0, 46.0].into_iter().enumerate() {
            let mut u = Used { at: 10 + i, ..Used::default() };
            assert!(u.add(&many) && !u.add(&many));
            all.insert((size.to_bits(), 400), u);
        }
        // The last used that there is room for, then what is older and small enough.
        assert_eq!(latest(&all, 1.0).iter().map(|l| l.0).collect::<Vec<_>>(), [46.0, 16.0, 13.5]);
        assert_eq!(latest(&all, 0.5).len(), 5);
    }
}
