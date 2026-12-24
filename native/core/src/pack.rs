//! A page of the sync's changes as the server packs it (`sync?packed=1`, api/src/pack.rs): an arithmetic coder's bits,
//! each read at the odds learnt from those already met in the same place. Whatever changes here changes there, under
//! another number than `packed=1`; tests/fixtures/sync-page.bin holds both to it.
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The content type of a packed answer.
pub const TYPE: &str = "application/x-qbix-pack";

/// After that many bits a place's odds move as slowly as they will.
const LIMIT: u16 = 30;

// Which part of a field a bit belongs to.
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

/// The bytes ran out before the page did: it was cut, or is not one.
#[derive(Debug)]
pub struct Broken;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    low: u32,
    high: u32,
    value: u32,
    /// The size of the odds' table, a power of two: the page's first byte.
    slots: u32,
    /// The odds of a one at each place, over 2^16, and how many bits set them.
    odds: Vec<(u16, u16)>,
}

fn context(field: u32, part: u32, before: u32) -> u32 { ((field * PARTS + part + 1).wrapping_mul(0x9E37_79B1) ^ before).wrapping_mul(0x85EB_CA6B) }

impl Reader<'_> {
    fn next(&mut self) -> u32 {
        self.at += 1;
        self.bytes.get(self.at - 1).copied().unwrap_or(0) as u32
    }

    fn code(&mut self, odds: u32) -> bool {
        let middle = self.low + (((self.high - self.low) as u64 * odds as u64) >> 16) as u32;
        let one = self.value <= middle;
        if one { self.high = middle } else { self.low = middle + 1 }
        while (self.low ^ self.high) >> 24 == 0 {
            self.low <<= 8;
            self.high = self.high << 8 | 255;
            self.value = self.value << 8 | self.next();
        }
        one
    }

    /// The sixteen odds, side by side in memory, of the four bits after `node` there.
    fn line(&self, context: u32, node: u32) -> u32 { (context ^ node.wrapping_mul(0x9E37_79B1)).wrapping_mul(0xC2B2_AE35) >> (32 - self.slots) & !15 }

    fn bit(&mut self, slot: u32) -> bool {
        let (odds, seen) = self.odds[slot as usize];
        let mut odds = odds as u32;
        let one = self.code(odds);
        let rate = 131_072 / (2 * seen as u32 + 3);
        if one { odds += ((65535 - odds) * rate) >> 16 } else { odds -= (odds * rate) >> 16 }
        self.odds[slot as usize] = (odds.clamp(32, 65535 - 32) as u16, (seen + 1).min(LIMIT));
        one
    }

    fn tree(&mut self, context: u32, size: u32) -> u32 {
        let (mut node, mut left) = (1, size);
        while left > 0 {
            let (line, mut at) = (self.line(context, node), 1);
            for _ in 0..left.min(4) {
                let one = self.bit(line + at) as u32;
                at = at << 1 | one;
                node = node << 1 | one;
                left -= 1;
            }
        }
        node - (1 << size)
    }

    fn number(&mut self, field: u32) -> i64 {
        let negative = self.tree(context(field, SIGN, 0), 1) == 1;
        let digit = self.tree(context(field, DIGIT, 0), 4) as u64;
        let size = self.tree(context(field, SIZE, 0), 6);
        let mut u = (size > 0) as u64;
        for i in (0..size.saturating_sub(1)).rev() {
            let one = if i + 4 >= size { self.bit(self.line(context(field, HEAD, size), 1) + u as u32) } else { self.code(1 << 15) };
            u = u << 1 | one as u64;
        }
        let u = u.wrapping_mul(10).wrapping_add(digit) as i64;
        if negative { u.wrapping_neg() } else { u }
    }

    fn text(&mut self, field: u32) -> Result<String, Broken> {
        let length = self.number(field + LENGTHS);
        let (mut bytes, mut before) = (vec![], 0u32);
        for _ in 0..length {
            let byte = self.tree(context(field, BYTE, before), 8);
            before = (before << 8 | byte) & if (byte as u8).is_ascii_digit() { 0xFFFF } else { 0xFF_FFFF };
            bytes.push(byte as u8);
            self.whole()?;
        }
        String::from_utf8(bytes).map_err(|_| Broken)
    }

    /// The coder looks four bytes ahead of what it gives, no more.
    fn whole(&self) -> Result<(), Broken> { if self.at > self.bytes.len() + 4 { Err(Broken) } else { Ok(()) } }
}

/// What a field's values are read against: the last one, and the texts met.
struct Field {
    context: u32,
    steps: bool,
    last: Value,
    number: i64,
    texts: Vec<String>,
}

impl Field {
    fn new(count: &mut u32, name: &str) -> Self {
        *count += 1;
        Self { context: *count, steps: name == "id" || name.ends_with("_id"), last: Value::Null, number: 0, texts: vec![] }
    }

    fn read(&mut self, r: &mut Reader) -> Result<Value, Broken> {
        r.whole()?;
        if r.bit(r.line(context(self.context, SAME, 0), 1)) { return Ok(self.last.clone()) }
        let kind = r.tree(context(self.context, KIND, 0), 2);
        self.last = match kind {
            0 | 1 => {
                let n = r.number(self.context);
                if kind == 0 && !self.steps {
                    json!(n)
                } else {
                    self.number = self.number.wrapping_add(n);
                    if kind == 0 { json!(self.number) } else { json!(crate::date::iso(self.number)) }
                }
            }
            _ => {
                let back = r.number(self.context);
                if back == 0 {
                    let text = r.text(self.context)?;
                    self.texts.push(text);
                }
                let i = usize::try_from(back.max(1)).ok().and_then(|b| self.texts.len().checked_sub(b)).ok_or(Broken)?;
                if kind == 2 { json!(self.texts[i]) } else { serde_json::from_str(&self.texts[i]).map_err(|_| Broken)? }
            }
        };
        Ok(self.last.clone())
    }

    fn count(&mut self, r: &mut Reader) -> Result<i64, Broken> { self.read(r)?.as_i64().ok_or(Broken) }
}

/// A packed page: the ids the server gave to what was uploaded with it, in order (0: none), then the page as its JSON
/// says it.
pub fn read(bytes: &[u8]) -> Result<(Vec<i64>, Value), Broken> {
    let slots = bytes.first().map(|b| *b as u32).filter(|b| (8..=24).contains(b)).ok_or(Broken)?;
    let mut r = Reader { bytes, at: 1, low: 0, high: u32::MAX, value: 0, slots, odds: vec![(1 << 15, 0); 1 << slots] };
    for _ in 0..4 { r.value = r.value << 8 | r.next() }
    let r = &mut r;
    let mut fields = 0;
    let [mut head, mut id, mut kind, mut names, mut there] = ["", "id", "", "", ""].map(|name| Field::new(&mut fields, name));
    let (cursor, more, uploaded, count) = (head.read(r)?, head.read(r)?, head.count(r)?, head.count(r)?);
    let mut ids = vec![];
    for _ in 0..uploaded { ids.push(id.count(r)?) }
    let mut tables: HashMap<String, Vec<(String, Field)>> = HashMap::new();
    let mut changes = vec![];
    for _ in 0..count {
        let table = kind.read(r)?.as_str().ok_or(Broken)?.to_string();
        if there.read(r)? != json!(true) {
            changes.push(json!({ "kind": table, "id": id.read(r)?, "value": null }));
            continue;
        }
        if !tables.contains_key(&table) {
            let mut columns = vec![];
            for _ in 0..head.count(r)? {
                let name = names.read(r)?.as_str().ok_or(Broken)?.to_string();
                let field = Field::new(&mut fields, &name);
                columns.push((name, field));
            }
            tables.insert(table.clone(), columns);
        }
        let mut row = Map::new();
        for (name, field) in tables.get_mut(&table).into_iter().flatten() { row.insert(name.clone(), field.read(r)?); }
        changes.push(json!({ "kind": table, "id": row.get("id").cloned().ok_or(Broken)?, "value": row }));
    }
    r.whole()?;
    Ok((ids, json!({ "changes": changes, "cursor": cursor, "more": more })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_page_is_its_json() {
        let bytes = include_bytes!("../../../tests/fixtures/sync-page.bin");
        let page: Value = serde_json::from_str(include_str!("../../../tests/fixtures/sync-page.json")).unwrap();
        let (ids, read) = read(bytes).unwrap();
        assert_eq!(ids, [901, 0, 902]);
        assert_eq!(read, page);
        // Cut short, it is refused rather than read as another.
        for n in [0, 1, 40, bytes.len() / 2, bytes.len() - 8] { assert!(super::read(&bytes[..n]).is_err(), "{n}") }
    }
}
