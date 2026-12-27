//! Bytes that cross between the app and what runs it (`host`): numbers in little-endian, texts and bytes after their
//! length. Written by hand rather than by a library: an app downloaded today is run by the host of an older build, and
//! both must read the same thing whatever they were compiled with.

/// What is written.
#[derive(Default)]
pub struct Out(pub Vec<u8>);

macro_rules! numbers {
    ($($t:ident)*) => {
        impl Out { $(pub fn $t(&mut self, v: $t) -> &mut Self { self.0.extend(v.to_le_bytes()); self })* }
        impl In<'_> { $(pub fn $t(&mut self) -> Option<$t> { let (head, rest) = self.0.split_first_chunk()?; self.0 = rest; Some($t::from_le_bytes(*head)) })* }
    };
}
numbers!(u8 u32 u64 i32 i64 f32 f64);

impl Out {
    pub fn new() -> Self { Self::default() }
    pub fn yes(&mut self, v: bool) -> &mut Self { self.u8(v as u8) }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.u32(b.len() as u32).0.extend_from_slice(b);
        self
    }
    pub fn text(&mut self, s: &str) -> &mut Self { self.bytes(s.as_bytes()) }
    /// Whether there is one, then it.
    pub fn maybe<T>(&mut self, v: Option<T>, write: impl FnOnce(&mut Self, T)) -> &mut Self {
        self.yes(v.is_some());
        if let Some(v) = v { write(self, v) }
        self
    }
    pub fn done(&mut self) -> Vec<u8> { std::mem::take(&mut self.0) }
}

/// What is left to read; None past the end.
pub struct In<'a>(pub &'a [u8]);

impl<'a> In<'a> {
    pub fn yes(&mut self) -> Option<bool> { self.u8().map(|b| b != 0) }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    pub fn text(&mut self) -> Option<&'a str> { std::str::from_utf8(self.bytes()?).ok() }
    pub fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> { if self.yes()? { read(self).map(Some) } else { Some(None) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_nothing_past_the_end() {
        let written = Out::new().u8(7).text("é R'").maybe(Some(-3i64), |o, v| { o.i64(v); }).maybe(None::<u8>, |o, v| { o.u8(v); }).f32(1.5).done();
        let mut r = In(&written);
        assert_eq!((r.u8(), r.text(), r.maybe(In::i64), r.maybe(In::u8), r.f32()), (Some(7), Some("é R'"), Some(Some(-3)), Some(None), Some(1.5)));
        assert_eq!((r.u8(), In(&[9, 0, 0, 0, 1]).bytes()), (None, None));
    }
}
