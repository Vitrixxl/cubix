//! The timer: the scramble and the averages at the top, the time large in the middle, the whole window to press.
//! Held for `HOLD` it turns green; let go, it runs; a press anywhere (or space) stops it.
use crate::{ACCENT, GROUND, INK, LINE, MUTE, OK};
use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, FontFamily, FontId, Key, Pos2, Rect, Ui, Vec2};

const HOLD: f64 = 0.3;

#[derive(Clone, Copy)]
enum Phase {
    Idle,
    Holding(f64),
    Running(f64),
    /// Stopped, until the press that stopped it ends.
    Stopped,
}

pub struct Timer {
    scramble: String,
    times: Vec<f64>,
    phase: Phase,
    shown: f64,
}

impl Timer {
    pub fn new() -> Timer {
        let mut timer = Timer { scramble: String::new(), times: Vec::new(), phase: Phase::Idle, shown: 0.0 };
        timer.next();
        timer
    }

    fn next(&mut self) { self.scramble = crate::host::scramble("333"); }

    pub fn ui(&mut self, ui: &mut Ui, took_us: u64) {
        let (now, down) = ui.input(|i| (i.time, i.pointer.any_down() || i.key_down(Key::Space)));
        self.phase = match self.phase {
            Phase::Idle if down => Phase::Holding(now),
            Phase::Holding(_) if !down => {
                if self.ready(now) { Phase::Running(now) } else { Phase::Idle }
            }
            Phase::Running(start) if down => {
                self.shown = now - start;
                self.times.push(self.shown);
                self.next();
                Phase::Stopped
            }
            Phase::Stopped if !down => Phase::Idle,
            phase => phase,
        };
        if let Phase::Running(start) = self.phase {
            self.shown = now - start;
        }
        if matches!(self.phase, Phase::Holding(_) | Phase::Running(_)) {
            ui.ctx().request_repaint();
        }

        // The ground under the status bar and notches too; the content clear of them.
        let p = ui.painter();
        p.rect_filled(ui.ctx().viewport_rect(), 0.0, GROUND);
        let area = ui.ctx().content_rect();
        let phone = area.width() < 720.0;
        let pad = if phone { 20.0 } else { 48.0 };
        let running = matches!(self.phase, Phase::Running(_));

        // The time, large, a little above the middle.
        let color = match self.phase {
            Phase::Holding(_) if self.ready(now) => OK,
            Phase::Holding(_) => Color32::from_rgb(0xf2, 0x76, 0x6d),
            _ => INK,
        };
        let size = (area.width() * 0.2).clamp(56.0, 140.0);
        p.text(Pos2::new(area.center().x, area.top() + area.height() * 0.45), Align2::CENTER_CENTER, clock(self.shown), FontId::new(size, FontFamily::Name("strong".into())), color);

        if !running {
            // The puzzle, the scramble, then the averages, all at the top: the bottom half is for the thumb.
            let mut y = area.top() + pad + 8.0;
            p.text(Pos2::new(area.center().x, y), Align2::CENTER_TOP, "3×3", FontId::proportional(14.0), MUTE);
            y += 28.0;
            let mut job = LayoutJob::simple(self.scramble.clone(), FontId::proportional(if phone { 19.0 } else { 24.0 }), INK, (area.width() - 2.0 * pad).min(760.0));
            job.halign = Align::Center;
            let galley = p.layout_job(job);
            p.galley(Pos2::new(area.center().x, y), galley.clone(), INK);
            y += galley.size().y + 24.0;
            let stats = [("Ao5", average(&self.times, 5)), ("Ao12", average(&self.times, 12)), ("Best", self.times.iter().copied().reduce(f64::min))];
            let width = (area.width() - 2.0 * pad).min(420.0) / 3.0;
            p.hline((area.center().x - 1.5 * width)..=(area.center().x + 1.5 * width), y, (1.0, LINE));
            y += 14.0;
            for (i, (label, value)) in stats.iter().enumerate() {
                let x = area.center().x + (i as f32 - 1.0) * width;
                p.text(Pos2::new(x, y), Align2::CENTER_TOP, *label, FontId::proportional(13.0), MUTE);
                p.text(Pos2::new(x, y + 20.0), Align2::CENTER_TOP, value.map_or("–".into(), clock), FontId::new(18.0, FontFamily::Name("strong".into())), INK);
            }
            if self.times.is_empty() {
                p.circle_filled(Pos2::new(area.center().x, area.bottom() - pad - 4.0), 3.0, ACCENT);
            }
        }
        if took_us > 0 {
            let r = Rect::from_min_size(Pos2::new(area.left() + 8.0, area.bottom() - 22.0), Vec2::new(200.0, 16.0));
            p.text(r.left_top(), Align2::LEFT_TOP, format!("ui {:.1} ms", took_us as f64 / 1000.0), FontId::monospace(11.0), MUTE);
        }
    }

    fn ready(&self, now: f64) -> bool { matches!(self.phase, Phase::Holding(t) if now - t >= HOLD) }
}

/// The mean of the last `n` times without the best and the worst, as the WCA counts it.
fn average(times: &[f64], n: usize) -> Option<f64> {
    let mut last = times.get(times.len().checked_sub(n)?..)?.to_vec();
    last.sort_by(f64::total_cmp);
    Some(last[1..n - 1].iter().sum::<f64>() / (n - 2) as f64)
}

fn clock(seconds: f64) -> String {
    let cs = (seconds * 100.0).floor() as u64;
    if cs >= 6000 { format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100) } else { format!("{}.{:02}", cs / 100, cs % 100) }
}

#[test]
fn averages() {
    assert_eq!(average(&[1.0, 2.0, 3.0, 4.0], 5), None);
    assert_eq!(average(&[9.0, 1.0, 2.0, 3.0, 4.0, 5.0], 5), Some(3.0));
    assert_eq!(clock(62.345), "1:02.34");
}

