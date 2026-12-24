//! A film: the pictures of a motion on one sheet, each with its time, and how much of the window changed at each frame.
use image::{Rgba, RgbaImage, imageops};

pub struct Film {
    pub name: String,
    /// Seconds between two pictures kept, and since the last one.
    pub every: f32,
    since: f32,
    at: f32,
    kept: Vec<(f32, RgbaImage)>,
    last: Option<RgbaImage>,
    /// At each frame: its time, the share of the window that changed, how much it did.
    changes: Vec<(f32, f32, f32)>,
}

impl Film {
    pub fn new(name: String, every: f32) -> Self { Self { name, every, since: f32::INFINITY, at: 0.0, kept: vec![], last: None, changes: vec![] } }

    pub fn frame(&mut self, dt: f32, picture: RgbaImage) {
        if let Some(last) = &self.last {
            self.at += dt;
            let (share, much) = change(last, &picture);
            self.changes.push((self.at, share, much));
        }
        self.since += dt;
        if self.since >= self.every - 0.0005 {
            self.since = 0.0;
            self.kept.push((self.at, picture.clone()));
        }
        self.last = Some(picture);
    }

    /// The sheet, and what the frames say.
    pub fn cut(self) -> (RgbaImage, String) {
        let n = self.kept.len().max(1) as u32;
        let (w, h) = self.kept.first().map_or((1, 1), |k| k.1.dimensions());
        // As near to a sheet twice as wide as tall as they make, no wider than 2400.
        let per = ((n as f32 * 1.6 * h as f32 / w as f32).sqrt().round() as u32).clamp(1, n);
        let cell = (2400 / per).min(w);
        let tall = (h as f32 * cell as f32 / w as f32) as u32;
        let mut sheet = RgbaImage::from_pixel(per * (cell + 8) - 8, n.div_ceil(per) * (tall + 24), Rgba([90, 90, 96, 255]));
        for (i, (at, picture)) in self.kept.iter().enumerate() {
            let (x, y) = (i as u32 % per * (cell + 8), i as u32 / per * (tall + 24));
            let small = if cell == w { picture.clone() } else { imageops::resize(picture, cell, tall, imageops::FilterType::Triangle) };
            imageops::replace(&mut sheet, &small, x as i64, y as i64 + 20);
            write(&mut sheet, &format!("{at:.3}"), x + 4, y + 4);
        }
        let mut said = String::new();
        let moved: Vec<&(f32, f32, f32)> = self.changes.iter().filter(|c| c.2 > 0.0).collect();
        let (Some(first), Some(end)) = (moved.first(), moved.last()) else { return (sheet, "nothing moved".into()) };
        said += &format!("moves from {:.3} to {:.3} s ({} frames of {})\n", first.0, end.0, moved.len(), self.changes.len());
        // A jump: a frame that changes far more than those around it.
        for (i, c) in self.changes.iter().enumerate() {
            let near = |k: usize| self.changes.get(k).map_or(0.0, |c| c.2);
            let around = if i == 0 { near(1) } else { near(i - 1).max(near(i + 1)) };
            if c.1 >= 0.005 && c.2 > 0.35 && c.2 > around * 3.0 { said += &format!("  JUMP at {:.3}: {:.1}% of the window at once\n", c.0, c.1 * 100.0) }
        }
        said += "  frame: share of the window that changed, how much\n";
        // Not the still ones at the end.
        let long = self.changes.iter().rposition(|c| c.2 > 0.0).map_or(0, |i| i + 1);
        for c in &self.changes[..long] { said += &format!("  {:.3} {:5.1}% {:6.2} {}\n", c.0, c.1 * 100.0, c.2, "#".repeat((c.2 * 4.0).ceil().min(60.0) as usize)) }
        (sheet, said)
    }
}

/// How much two pictures differ: the share of the pixels that changed, the mean change (of 255).
fn change(a: &RgbaImage, b: &RgbaImage) -> (f32, f32) {
    if a.dimensions() != b.dimensions() { return (1.0, 255.0) }
    let (mut moved, mut much) = (0u64, 0u64);
    for (p, q) in a.as_raw().chunks_exact(4).zip(b.as_raw().chunks_exact(4)) {
        let d = (0..3).map(|i| p[i].abs_diff(q[i]) as u64).max().unwrap_or(0);
        moved += (d > 6) as u64;
        much += d;
    }
    let n = (a.width() as u64 * a.height() as u64) as f32;
    (moved as f32 / n, much as f32 / n)
}

/// Digits and a point, 3 by 5, twice as large.
fn write(sheet: &mut RgbaImage, s: &str, x: u32, y: u32) {
    const DIGITS: [u16; 11] = [0b111_101_101_101_111, 0b010_110_010_010_111, 0b111_001_111_100_111, 0b111_001_111_001_111, 0b101_101_111_001_001, 0b111_100_111_001_111, 0b111_100_111_101_111, 0b111_001_010_010_010, 0b111_101_111_101_111, 0b111_101_111_001_111, 0b000_000_000_000_010];
    for (i, c) in s.chars().enumerate() {
        let bits = DIGITS[c.to_digit(10).map_or(10, |d| d as usize)];
        for k in 0..15u32 {
            if bits >> (14 - k) & 1 == 0 { continue }
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (x + i as u32 * 8 + k % 3 * 2 + dx, y + k / 3 * 2 + dy);
                if px < sheet.width() && py < sheet.height() { sheet.put_pixel(px, py, Rgba([255, 255, 255, 255])) }
            }
        }
    }
}
