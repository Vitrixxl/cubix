//! Qbix: where the next rectangle goes in the atlas.
//!
//! It was a row at a time, each as high as its highest letter: a page's letters come between the digits of a time, ten times
//! as high, and two thirds of the image stayed empty. Here what is taken is a skyline, seen from under: each letter goes as
//! high up as it fits.

/// How many pixels more to send to the graphics card are worth a row: it is sent one rectangle a frame, around all that is
/// new, which letters made together and put far apart would have cover the whole image.
const SENT: usize = 1024;

#[derive(Clone)]
pub(crate) struct Skyline {
    width: usize,

    /// From the left to the right: where a stretch begins, and the row it is taken down to.
    flats: Vec<(usize, usize)>,
}

impl Skyline {
    /// All of the width is free from the row `top` on.
    pub fn new(width: usize, top: usize) -> Self {
        Self {
            width,
            flats: vec![(0, top)],
        }
    }

    /// The row all is taken down to.
    pub fn bottom(&self) -> usize {
        self.flats.iter().map(|flat| flat.1).max().unwrap_or(0)
    }

    /// Takes a place `w` wide, no wider than all of it, and `h` high. `sent` says how many pixels more a place at that
    /// column and row has the frame send.
    pub fn place(
        &mut self,
        w: usize,
        h: usize,
        sent: impl Fn(usize, usize) -> usize,
    ) -> (usize, usize) {
        let under = |i: usize| {
            let end = self.flats[i].0 + w;
            let over = self.flats[i..].iter().take_while(move |flat| flat.0 < end);
            let (n, y) = over.fold((0, 0), |(n, y), flat| (n + 1, y.max(flat.1)));
            (n, self.flats[i].0, y)
        };
        let (_, i, (n, x, y)) = (0..self.flats.len())
            .take_while(|&i| self.flats[i].0 + w <= self.width)
            .map(|i| (i, under(i)))
            .map(|(i, at)| (at.2 + sent(at.1, at.2) / SENT, i, at))
            .min_by_key(|&(cost, ..)| cost)
            .expect("the first stretch begins at the left");
        // What the last stretch under it has past it stays as it was.
        let (end, last) = (x + w, self.flats[i + n - 1].1);
        let next = self.flats.get(i + n).map_or(self.width, |flat| flat.0);
        let past = (end < next).then_some((end, last));
        self.flats
            .splice(i..i + n, core::iter::once((x, y + h)).chain(past));
        self.flats.dedup_by_key(|flat| flat.1);
        (x, y)
    }
}
