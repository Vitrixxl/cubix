//! A page of the change feed as the native app takes it (`/api/sync?packed=1`): the rows of the JSON page, all their
//! fields, in about a third of what that page weighs once gzipped. An arithmetic coder writes them bit by bit, each at the
//! odds learnt from the bits already met in the same place: a field that seldom changes costs next to nothing, a
//! scramble's letter follows from the three before it. The app reads it in native/core/src/pack.rs: whatever changes here
//! changes there, under another number than `packed=1` (tests/fixtures/sync-page.bin holds both to it).

use crate::{activity::parse_iso, value::Value};
use std::collections::HashMap;

pub const TYPE: &str = "application/x-qbix-pack";

/// After that many bits a place's odds move as slowly as they will.
const LIMIT: usize = 30;

/// The size of the odds' table, a power of two, the page's first byte: two megabytes for a full page, 128 KB for the few
/// solves of a day.
fn slots(changes: usize) -> u32 {
    if changes > 500 { 19 } else { 15 }
}

/// What a value is written as.
const INT: u32 = 0;
const AT: u32 = 1;
const TEXT: u32 = 2;
const JSON: u32 = 3;

/// Which part of a field a bit belongs to.
const SAME: u32 = 0;
const KIND: u32 = 1;
const SIGN: u32 = 2;
const DIGIT: u32 = 3;
const SIZE: u32 = 4;
const HEAD: u32 = 5;
const BYTE: u32 = 6;
const PARTS: u32 = 7;

/// A text's length counts as a field of its own, past every other.
const LENGTHS: u32 = 1 << 10;

/// The odds of a one, over 2^16, its first bit flipped so that a new table, all zeros, holds even ones; how many bits
/// set them.
#[derive(Clone, Copy, Default)]
struct Odds {
    one: u16,
    seen: u16,
}

/// How far the next bit moves them, by how many did.
const RATES: [u32; LIMIT + 1] = {
    let mut rates = [0; LIMIT + 1];
    let mut n = 0;
    while n <= LIMIT {
        rates[n] = 131072 / (2 * n as u32 + 3);
        n += 1;
    }
    rates
};

struct Packer {
    low: u32,
    high: u32,
    out: Vec<u8>,
    slots: u32,
    odds: Vec<Odds>,
}

/// A place of its own for a field's part, given what came before.
fn context(field: u32, part: u32, before: u32) -> u32 {
    ((field * PARTS + part + 1).wrapping_mul(0x9E37_79B1) ^ before).wrapping_mul(0x85EB_CA6B)
}

impl Packer {
    /// The sixteen odds, side by side in memory, of the four bits after `node` there.
    fn line(&self, context: u32, node: u32) -> u32 {
        (context ^ node.wrapping_mul(0x9E37_79B1)).wrapping_mul(0xC2B2_AE35) >> (32 - self.slots) & !15
    }

    fn code(&mut self, one: bool, odds: u32) {
        let middle = self.low + ((u64::from(self.high - self.low) * u64::from(odds)) >> 16) as u32;
        if one {
            self.high = middle;
        } else {
            self.low = middle + 1;
        }
        while (self.low ^ self.high) >> 24 == 0 {
            self.out.push((self.high >> 24) as u8);
            self.low <<= 8;
            self.high = self.high << 8 | 255;
        }
    }

    fn bit(&mut self, slot: u32, one: bool) {
        let at = &mut self.odds[slot as usize];
        let mut odds = u32::from(at.one ^ 0x8000);
        let (before, rate) = (odds, RATES[usize::from(at.seen)]);
        if one {
            odds += ((65535 - odds) * rate) >> 16;
        } else {
            odds -= (odds * rate) >> 16;
        }
        at.one = odds.clamp(32, 65535 - 32) as u16 ^ 0x8000;
        if usize::from(at.seen) < LIMIT {
            at.seen += 1;
        }
        self.code(one, before);
    }

    /// Writes the low `size` bits of a value, each at odds of its own after those above it.
    fn tree(&mut self, context: u32, value: u32, mut size: u32) {
        let mut node = 1;
        while size > 0 {
            let (line, mut at) = (self.line(context, node), 1);
            for _ in 0..size.min(4) {
                size -= 1;
                let one = value >> size & 1;
                self.bit(line + at, one == 1);
                at = at << 1 | one;
                node = node << 1 | one;
            }
        }
    }

    /// Its sign, its last digit (times kept to the hundredth end in 0), then the size of the rest and its bits, the first
    /// three after the leading one at learnt odds, those below at even ones.
    fn number(&mut self, field: u32, v: i64) {
        self.tree(context(field, SIGN, 0), u32::from(v < 0), 1);
        let whole = v.unsigned_abs();
        self.tree(context(field, DIGIT, 0), (whole % 10) as u32, 4);
        let rest = whole / 10;
        let size = u64::BITS - rest.leading_zeros();
        self.tree(context(field, SIZE, 0), size, 6);
        for i in (0..size.saturating_sub(1)).rev() {
            let one = rest >> i & 1 == 1;
            if i + 4 >= size {
                let slot = self.line(context(field, HEAD, size), 1) + (rest >> (i + 1)) as u32;
                self.bit(slot, one);
            } else {
                self.code(one, 1 << 15);
            }
        }
    }

    /// Its length, then its bytes, each after the three before it (two after a digit, which says little of the third).
    fn text(&mut self, field: u32, text: &str) {
        self.number(field + LENGTHS, text.len() as i64);
        let mut before = 0;
        for &c in text.as_bytes() {
            self.tree(context(field, BYTE, before), u32::from(c), 8);
            before = (before << 8 | u32::from(c)) & if c.is_ascii_digit() { 0xFFFF } else { 0xFF_FFFF };
        }
    }

    fn value(&mut self, f: &mut Field, v: &Value) {
        let same = *v == f.last;
        let slot = self.line(context(f.context, SAME, 0), 1);
        self.bit(slot, same);
        if same {
            return;
        }
        f.last = v.clone();
        let kind = |p: &mut Self, kind| p.tree(context(f.context, KIND, 0), kind, 2);
        let json;
        let text = if let Some(n) = v.as_i64() {
            kind(self, INT);
            if f.steps {
                self.number(f.context, n.wrapping_sub(f.number));
                f.number = n;
            } else {
                self.number(f.context, n);
            }
            return;
        } else if let Some(text) = v.as_str() {
            if let Some(at) = parse_iso(text) {
                kind(self, AT);
                self.number(f.context, at.wrapping_sub(f.number));
                f.number = at;
                return;
            }
            kind(self, TEXT);
            text
        } else {
            kind(self, JSON);
            json = v.to_string();
            &json
        };
        // A text met already is named by how many others came since it first did.
        if let Some(i) = f.texts.get(text) {
            self.number(f.context, (f.texts.len() - i) as i64);
            return;
        }
        self.number(f.context, 0);
        f.texts.insert(text.to_owned(), f.texts.len());
        self.text(f.context, text);
    }
}

/// What a field's values are written against: the last one, and the texts met.
struct Field {
    context: u32,
    /// An id: written as its distance from the one before.
    steps: bool,
    last: Value,
    number: i64,
    texts: HashMap<String, usize>,
}

#[derive(Default)]
struct Fields(u32);

impl Fields {
    fn next(&mut self, name: &str) -> Field {
        self.0 += 1;
        let steps = name == "id" || name.ends_with("_id");
        Field { context: self.0, steps, last: Value::Null, number: 0, texts: HashMap::new() }
    }
}

/// Writes a page: the ids given to the operations uploaded with it, in their order (0: none), then the changes.
pub fn page(ids: &[i64], page: &Value) -> Vec<u8> {
    let changes = page["changes"].items();
    let slots = slots(changes.len());
    let mut p = Packer { low: 0, high: u32::MAX, out: vec![slots as u8], slots, odds: vec![Odds::default(); 1 << slots] };
    let mut fields = Fields::default();
    let [mut head, mut id, mut kind, mut names, mut there] = ["", "id", "", "", ""].map(|name| fields.next(name));
    p.value(&mut head, &page["cursor"]);
    p.value(&mut head, &page["more"]);
    p.value(&mut head, &ids.len().into());
    p.value(&mut head, &changes.len().into());
    for &n in ids {
        p.value(&mut id, &n.into());
    }
    // A kind's fields, named before its first row: every row of a table has them all.
    let mut tables: HashMap<&str, Vec<(&str, Field)>> = HashMap::new();
    for change in changes {
        let table = change["kind"].text();
        p.value(&mut kind, &table.into());
        let row = change["value"].as_object();
        p.value(&mut there, &row.is_some().into());
        let Some(row) = row else {
            p.value(&mut id, &change["id"]);
            continue;
        };
        let columns = tables.entry(table).or_insert_with(|| {
            let columns: Vec<_> = row.iter().map(|(name, _)| (name, fields.next(name))).collect();
            p.value(&mut head, &columns.len().into());
            for (name, _) in &columns {
                p.value(&mut names, &(*name).into());
            }
            columns
        });
        for (name, field) in columns {
            p.value(field, &row[name]);
        }
    }
    p.out.push((p.high >> 24) as u8);
    p.out
}

#[cfg(test)]
mod tests {
    use crate::value::parse;

    /// The packed page the native app reads (native/core/src/pack.rs) from this same file: every kind of row and value, a
    /// deletion, a page that goes on. PACK_FIXTURE=1 writes it again, when the format changes and its number with it.
    #[test]
    fn the_packed_page_is_the_one_the_app_reads() {
        let file = |kind| format!("{}/../tests/fixtures/sync-page.{kind}", env!("CARGO_MANIFEST_DIR"));
        let page = parse(&std::fs::read(file("json")).unwrap()).unwrap();
        let got = super::page(&[901, 0, 902], &page);
        if std::env::var_os("PACK_FIXTURE").is_some() {
            std::fs::write(file("bin"), &got).unwrap();
        }
        assert!(got == std::fs::read(file("bin")).unwrap());
    }
}
