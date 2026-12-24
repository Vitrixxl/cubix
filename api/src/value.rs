//! JSON values. Stored data, and the receipts of what the apps sent, hold JSON written one way: an object's keys sorted,
//! a whole float without its `.0`, a request's numbers as they were typed. One type reads and writes it all.

use rusqlite::types::{Assign, ToSql, ValueRef};
use std::{
    borrow::Cow,
    fmt::Write as _,
    ops::{Index, IndexMut},
};

/// A column's or a field's name: mostly texts of the program, which cost nothing to name again.
pub type Key = Cow<'static, str>;

#[derive(Clone, Debug, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// A request's number an `Int` would not write back as it came: `1.0`, `1e3`, `-0`, or past 64 bits.
    Number(Box<str>),
    String(String),
    Array(Vec<Value>),
    Object(Map),
    /// An object whose fields are written in this order, for what the clients read as it was first written.
    Fields(Vec<(&'static str, Value)>),
}

/// An object: its members sorted by name, as they are written.
#[derive(Clone, Debug, Default)]
pub struct Map(Vec<(Key, Value)>);

static NULL: Value = Value::Null;

impl Map {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Members whose names are already sorted and unique (a row's columns).
    pub fn from_sorted(members: Vec<(Key, Value)>) -> Self {
        Self(members)
    }

    /// Members in any order; the last of those of one name stays.
    fn from_unsorted(mut members: Vec<(Key, Value)>) -> Self {
        members.sort_by(|a, b| a.0.cmp(&b.0));
        members.reverse();
        members.dedup_by(|later, first| later.0 == first.0);
        members.reverse();
        Self(members)
    }

    fn find(&self, key: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(name, _)| name.as_ref().cmp(key))
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.find(key).ok().map(|i| &self.0[i].1)
    }

    pub fn insert(&mut self, key: impl Into<Key>, value: impl Into<Value>) {
        let (key, value) = (key.into(), value.into());
        match self.find(&key) {
            Ok(i) => self.0[i].1 = value,
            Err(i) => self.0.insert(i, (key, value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.find(key).ok().map(|i| self.0.remove(i).1)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(name, value)| (name.as_ref(), value))
    }

    pub fn into_members(self) -> Vec<(Key, Value)> {
        self.0
    }
}

impl Index<&str> for Map {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}

impl<K: Into<Key>, V: Into<Value>> FromIterator<(K, V)> for Map {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(members: I) -> Self {
        Self::from_unsorted(members.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    }
}

/// A number as equality sees it: 1 and 1.0 differ, as they do in what is stored.
#[derive(PartialEq)]
enum Class {
    Int(i128),
    Float(f64),
}

impl Value {
    /// A list of anything a value is made from.
    pub fn list<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Value {
        Value::Array(items.into_iter().map(Into::into).collect())
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// The text, or none at all: `""`.
    pub fn text(&self) -> &str {
        self.as_str().unwrap_or("")
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Integers only, never 1.5 nor 1.0.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Number(raw) => raw.parse().ok(),
            _ => None,
        }
    }

    /// Non-negative integers only.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Int(n) => (*n).try_into().ok(),
            Value::Number(raw) => raw.parse().ok(),
            _ => None,
        }
    }

    /// Any number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Float(f) => Some(*f),
            Value::Number(raw) => raw.parse().ok().filter(|f: &f64| f.is_finite()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The items of a list; none for anything else.
    pub fn items(&self) -> &[Value] {
        self.as_array().map_or(&[], Vec::as_slice)
    }

    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn into_object(self) -> Option<Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    /// The member of an object that has it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object()?.get(key)
    }

    /// Sets an object's member; nothing on anything else.
    pub fn set(&mut self, key: impl Into<Key>, value: impl Into<Value>) {
        if let Some(map) = self.as_object_mut() {
            map.insert(key, value);
        }
    }

    pub fn take(&mut self) -> Value {
        std::mem::take(self)
    }

    fn class(&self) -> Option<Class> {
        match self {
            Value::Int(n) => Some(Class::Int(*n as i128)),
            Value::Float(f) => Some(Class::Float(*f)),
            Value::Number(raw) => match raw.parse::<i128>() {
                Ok(n) if (i64::MIN as i128..=u64::MAX as i128).contains(&n) => Some(Class::Int(n)),
                _ => self.as_f64().map(Class::Float),
            },
            _ => None,
        }
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            Value::Null => out.extend_from_slice(b"null"),
            Value::Bool(true) => out.extend_from_slice(b"true"),
            Value::Bool(false) => out.extend_from_slice(b"false"),
            Value::Int(n) => write_int(out, *n),
            Value::Float(f) => write_float(out, *f),
            Value::Number(raw) => out.extend_from_slice(raw.as_bytes()),
            Value::String(s) => write_text(out, s),
            Value::Array(items) => {
                out.push(b'[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(b',');
                    }
                    item.write(out);
                }
                out.push(b']');
            }
            Value::Object(map) => write_members(out, map.0.iter().map(|(k, v)| (k.as_ref(), v))),
            Value::Fields(fields) => write_members(out, fields.iter().map(|(k, v)| (*k, v))),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        self.write(&mut out);
        out
    }
}

/// The value as JSON.
impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.to_bytes()))
    }
}

fn write_members<'a>(out: &mut Vec<u8>, members: impl Iterator<Item = (&'a str, &'a Value)>) {
    out.push(b'{');
    for (i, (key, value)) in members.enumerate() {
        if i > 0 {
            out.push(b',');
        }
        write_text(out, key);
        out.push(b':');
        value.write(out);
    }
    out.push(b'}');
}

pub fn write_int(out: &mut Vec<u8>, n: i64) {
    let mut digits = [0u8; 20];
    let (mut at, mut rest) = (digits.len(), n.unsigned_abs());
    loop {
        at -= 1;
        digits[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if n < 0 {
        out.push(b'-');
    }
    out.extend_from_slice(&digits[at..]);
}

/// A float as JavaScript writes it: `5` for 5.0, an exponent only past 21 digits or under a millionth.
fn write_float(out: &mut Vec<u8>, f: f64) {
    if !f.is_finite() {
        return out.extend_from_slice(b"null");
    }
    let size = f.abs();
    let exponent = size != 0. && !(1e-6..1e21).contains(&size);
    let mut text = if exponent { format!("{f:e}") } else { f.to_string() };
    // Of two decimals as short and as near, JavaScript writes the even one, and Rust the greater.
    if let Some(dot) = text.find('.') {
        let digits = text[dot + 1..].bytes().take_while(u8::is_ascii_digit).count();
        let even = if exponent { format!("{f:.digits$e}") } else { format!("{f:.digits$}") };
        if even.parse() == Ok(f) {
            text = even;
        }
    }
    if exponent && !text.contains("e-") {
        text = text.replace('e', "e+");
    }
    out.extend_from_slice(text.as_bytes());
}

pub fn write_text(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    let bytes = text.as_bytes();
    let mut from = 0;
    for (i, &c) in bytes.iter().enumerate() {
        let short = match c {
            b'"' => b'"',
            b'\\' => b'\\',
            8 => b'b',
            12 => b'f',
            b'\n' => b'n',
            b'\r' => b'r',
            b'\t' => b't',
            0..=31 => 0,
            // The line and paragraph separators, which end a line of JavaScript.
            0xE2 if matches!(bytes.get(i + 1..i + 3), Some([0x80, 0xA8 | 0xA9])) => 1,
            _ => continue,
        };
        out.extend_from_slice(&bytes[from..i]);
        from = i + 1;
        match short {
            0 => out.extend_from_slice(format!("\\u{c:04x}").as_bytes()),
            1 => {
                out.extend_from_slice(if bytes[i + 2] == 0xA8 { b"\\u2028" } else { b"\\u2029" });
                from = i + 3;
            }
            _ => out.extend_from_slice(&[b'\\', short]),
        }
    }
    out.extend_from_slice(&bytes[from..]);
    out.push(b'"');
}

/// How deep a request's lists and objects may nest: far past any real one, well within a thread's stack.
const DEPTH: usize = 512;

/// One JSON value and nothing after it; none when it is not one.
pub fn parse(data: &[u8]) -> Option<Value> {
    let mut p = Parser { text: std::str::from_utf8(data).ok()?, at: 0 };
    let value = p.value(DEPTH)?;
    p.space();
    (p.at == p.text.len()).then_some(value)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        let there = self.peek() == Some(c);
        self.at += there as usize;
        there
    }

    fn word(&mut self, word: &str, value: Value) -> Option<Value> {
        let there = self.text.as_bytes()[self.at..].starts_with(word.as_bytes());
        self.at += word.len();
        there.then_some(value)
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.space();
        match self.peek()? {
            b'n' => self.word("null", Value::Null),
            b't' => self.word("true", Value::Bool(true)),
            b'f' => self.word("false", Value::Bool(false)),
            b'"' => self.string().map(Value::String),
            b'[' => {
                self.at += 1;
                let depth = depth.checked_sub(1)?;
                let mut items = Vec::new();
                self.space();
                if self.eat(b']') {
                    return Some(Value::Array(items));
                }
                loop {
                    items.push(self.value(depth)?);
                    self.space();
                    if self.eat(b']') {
                        return Some(Value::Array(items));
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            b'{' => {
                self.at += 1;
                let depth = depth.checked_sub(1)?;
                let mut members = Vec::new();
                self.space();
                if self.eat(b'}') {
                    return Some(Value::Object(Map::new()));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    self.eat(b':').then_some(())?;
                    members.push((Cow::Owned(key), self.value(depth)?));
                    self.space();
                    if self.eat(b'}') {
                        return Some(Value::Object(Map::from_unsorted(members)));
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            _ => self.number(),
        }
    }

    fn digits(&mut self) -> Option<()> {
        let from = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        (self.at > from).then_some(())
    }

    fn number(&mut self) -> Option<Value> {
        let from = self.at;
        self.eat(b'-');
        if !self.eat(b'0') {
            self.digits()?;
        }
        let mut whole = true;
        if self.eat(b'.') {
            whole = false;
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            whole = false;
            let _sign = self.eat(b'+') || self.eat(b'-');
            self.digits()?;
        }
        let raw = &self.text[from..self.at];
        Some(match raw.parse() {
            Ok(n) if whole && raw != "-0" => Value::Int(n),
            _ => Value::Number(raw.into()),
        })
    }

    fn string(&mut self) -> Option<String> {
        self.eat(b'"').then_some(())?;
        let mut out = String::new();
        loop {
            let rest = &self.text.as_bytes()[self.at..];
            let plain = rest.iter().position(|&c| c == b'"' || c == b'\\' || c < 32)?;
            out.push_str(&self.text[self.at..self.at + plain]);
            self.at += plain + 1;
            match rest[plain] {
                b'"' => return Some(out),
                b'\\' => {}
                _ => return None,
            }
            let escape = self.peek()?;
            self.at += 1;
            out.push(match escape {
                b'"' | b'\\' | b'/' => escape as char,
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => {
                    let unit = self.unit()?;
                    // Half a pair alone (an emoji cut in two) reads as a replacement character: the rest is kept.
                    match char::from_u32(unit) {
                        Some(c) => c,
                        None => self.low_half(unit).unwrap_or(char::REPLACEMENT_CHARACTER),
                    }
                }
                _ => return None,
            });
        }
    }

    fn unit(&mut self) -> Option<u32> {
        let digits = self.text.as_bytes().get(self.at..self.at + 4)?;
        self.at += 4;
        digits.iter().try_fold(0, |unit, &c| Some(unit << 4 | (c as char).to_digit(16)?))
    }

    /// The character `high` makes with the escape after it, read only if they make one.
    fn low_half(&mut self, high: u32) -> Option<char> {
        let from = self.at;
        let low = (self.eat(b'\\') && self.eat(b'u')).then(|| self.unit()).flatten();
        let c = low
            .filter(|low| (0xD800..0xDC00).contains(&high) && (0xDC00..0xE000).contains(low))
            .and_then(|low| char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)));
        if c.is_none() {
            self.at = from;
        }
        c
    }
}

impl Index<&str> for Value {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}

impl Index<usize> for Value {
    type Output = Value;
    fn index(&self, i: usize) -> &Value {
        self.items().get(i).unwrap_or(&NULL)
    }
}

impl IndexMut<&'static str> for Value {
    /// The member to set, made null first if the object lacks it. Only for the program's own objects.
    fn index_mut(&mut self, key: &'static str) -> &mut Value {
        let Value::Object(map) = self else { panic!("not an object") };
        let i = match map.find(key) {
            Ok(i) => i,
            Err(i) => {
                map.0.insert(i, (key.into(), Value::Null));
                i
            }
        };
        &mut map.0[i].1
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => a == b,
            (Value::Object(a), Value::Object(b)) => a.0 == b.0,
            (Value::Fields(a), Value::Fields(b)) => a == b,
            _ => self.class().is_some_and(|class| Some(class) == other.class()),
        }
    }
}

impl PartialEq<str> for Value {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == Some(other)
    }
}

impl PartialEq<&str> for Value {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == Some(*other)
    }
}

impl PartialEq<String> for Value {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == Some(other)
    }
}

/// An integer of that value.
impl PartialEq<i64> for Value {
    fn eq(&self, other: &i64) -> bool {
        self.as_i64() == Some(*other)
    }
}

impl PartialEq<bool> for Value {
    fn eq(&self, other: &bool) -> bool {
        self.as_bool() == Some(*other)
    }
}

macro_rules! value_from {
    ($($from:ty => $x:ident $value:expr;)*) => {
        $(impl From<$from> for Value {
            fn from($x: $from) -> Value { $value }
        })*
    };
}
value_from! {
    bool => b Value::Bool(b);
    i64 => n Value::Int(n);
    i32 => n Value::Int(n.into());
    u32 => n Value::Int(n.into());
    u16 => n Value::Int(n.into());
    usize => n Value::Int(n as i64);
    u64 => n i64::try_from(n).map_or_else(|_| Value::Number(n.to_string().into()), Value::Int);
    f64 => f Value::Float(f);
    &str => s Value::String(s.to_owned());
    &String => s Value::String(s.clone());
    String => s Value::String(s);
    Cow<'_, str> => s Value::String(s.into_owned());
    &Value => v v.clone();
    Map => map Value::Object(map);
    &Map => map Value::Object(map.clone());
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Value {
        value.map_or(Value::Null, Into::into)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(items: Vec<T>) -> Value {
        Value::list(items)
    }
}

/// A value as a statement's parameter; a list or an object is stored as JSON, by the caller's `to_string`.
impl ToSql for Value {
    fn to_sql(&self, parameter: Assign<'_>) -> rusqlite::Result<()> {
        let value = match self {
            Value::Null => ValueRef::Null,
            Value::Bool(b) => ValueRef::Integer(i64::from(*b)),
            Value::Int(n) => ValueRef::Integer(*n),
            Value::Float(f) => ValueRef::Real(*f),
            Value::Number(raw) => ValueRef::Text(raw.as_bytes()),
            Value::String(s) => ValueRef::Text(s.as_bytes()),
            Value::Array(_) | Value::Object(_) | Value::Fields(_) => {
                return Err(rusqlite::Error::ToSqlConversionFailure("a list or an object as a parameter".into()));
            }
        };
        value.to_sql(parameter)
    }
}

/// `json!({"id": id, "tags": [1, null]})`: a value written as JSON; an expression in it is copied.
macro_rules! json {
    (null) => { $crate::value::Value::Null };
    ([ $($items:tt)* ]) => {{
        #[allow(unused_mut)]
        let mut items: Vec<$crate::value::Value> = Vec::new();
        $crate::value::json_items!(items $($items)*);
        $crate::value::Value::Array(items)
    }};
    ({ $($members:tt)* }) => {{
        #[allow(unused_mut)]
        let mut map = $crate::value::Map::new();
        $crate::value::json_members!(map $($members)*);
        $crate::value::Value::Object(map)
    }};
    ($value:expr) => { $crate::value::ToValue::to_value(&$value) };
}
macro_rules! json_items {
    ($items:ident) => {};
    ($items:ident null $(, $($rest:tt)*)?) => { $items.push($crate::value::Value::Null); $crate::value::json_items!($items $($($rest)*)?); };
    ($items:ident {$($v:tt)*} $(, $($rest:tt)*)?) => { $items.push($crate::value::json!({$($v)*})); $crate::value::json_items!($items $($($rest)*)?); };
    ($items:ident [$($v:tt)*] $(, $($rest:tt)*)?) => { $items.push($crate::value::json!([$($v)*])); $crate::value::json_items!($items $($($rest)*)?); };
    ($items:ident $v:expr $(, $($rest:tt)*)?) => { $items.push($crate::value::json!($v)); $crate::value::json_items!($items $($($rest)*)?); };
}
macro_rules! json_members {
    ($map:ident) => {};
    ($map:ident $key:literal : null $(, $($rest:tt)*)?) => { $map.insert($key, $crate::value::Value::Null); $crate::value::json_members!($map $($($rest)*)?); };
    ($map:ident $key:literal : {$($v:tt)*} $(, $($rest:tt)*)?) => { $map.insert($key, $crate::value::json!({$($v)*})); $crate::value::json_members!($map $($($rest)*)?); };
    ($map:ident $key:literal : [$($v:tt)*] $(, $($rest:tt)*)?) => { $map.insert($key, $crate::value::json!([$($v)*])); $crate::value::json_members!($map $($($rest)*)?); };
    ($map:ident $key:literal : $v:expr $(, $($rest:tt)*)?) => { $map.insert($key, $crate::value::json!($v)); $crate::value::json_members!($map $($($rest)*)?); };
}
pub(crate) use {json, json_items, json_members};

/// What `json!` takes, without moving it out of where it is.
pub trait ToValue {
    fn to_value(&self) -> Value;
}

macro_rules! to_value {
    ($($t:ty),*) => { $(impl ToValue for $t { fn to_value(&self) -> Value { Value::from(*self) } })* };
}
to_value!(bool, i32, i64, u16, u32, u64, usize, f64);

impl ToValue for str {
    fn to_value(&self) -> Value {
        self.into()
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value {
        self.into()
    }
}

impl ToValue for Map {
    fn to_value(&self) -> Value {
        self.into()
    }
}

impl ToValue for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }
}

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}

impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToValue::to_value)
    }
}

impl<T: ToValue> ToValue for Vec<T> {
    fn to_value(&self) -> Value {
        self.as_slice().to_value()
    }
}

impl<T: ToValue> ToValue for [T] {
    fn to_value(&self) -> Value {
        Value::Array(self.iter().map(ToValue::to_value).collect())
    }
}

impl<T: ToValue, const N: usize> ToValue for [T; N] {
    fn to_value(&self) -> Value {
        self.as_slice().to_value()
    }
}

/// A time kept to the hundredth, as a competition timer gives it: the milliseconds past it dropped
/// (src/client/lib/format.ts toHundredths).
pub fn hundredths(ms: f64) -> f64 {
    (ms / 10.).floor() * 10.
}

/// Bytes in lower-case hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(text: &str) -> String {
        parse(text.as_bytes()).map_or("refused".into(), |v| v.to_string())
    }

    #[test]
    fn numbers_and_keys_are_written_one_way() {
        assert_eq!(again(r#" { "b" : 1.0, "a": [1e3, -0, 12345678901234567890, -7], "b": 2.50 } "#), r#"{"a":[1e3,-0,12345678901234567890,-7],"b":2.50}"#);
        let floats = [5., 0.1, 1e20, 1e21, 1.5e-7, 1e-6, -0., 66.7, f64::NAN];
        assert_eq!(json!(floats).to_string(), "[5,0.1,100000000000000000000,1e+21,1.5e-7,0.000001,-0,66.7,null]");
        // Two decimals as short and as near: the even one, as JavaScript.
        let ties = ["787513425806537.25", "-166858028853312.125", "8796093022208.0625", "0.50000762939453125", "5.9604644775390625e-7"].map(|text| text.parse::<f64>().unwrap());
        assert_eq!(json!(ties).to_string(), "[787513425806537.2,-166858028853312.12,8796093022208.062,0.5000076293945312,5.960464477539062e-7]");
        let id = String::from("x");
        assert_eq!(
            json!({"z": null, "id": id, "list": [{"n": 1}, [], null, 2 + 3], "none": None::<i64>}).to_string(),
            r#"{"id":"x","list":[{"n":1},[],null,5],"none":null,"z":null}"#
        );
    }

    #[test]
    fn texts_escape_as_the_stored_ones_do() {
        assert_eq!(again(r#""a\u0001\b\f\n\r\t\/\\\"<é\u2028\u2029""#), r#""a\u0001\b\f\n\r\t/\\\"<é\u2028\u2029""#);
        // An emoji, then half of one: cut, not refused.
        assert_eq!(again(r#""\ud83d\ude04 \ud83d \ude04\ud83dx""#), "\"😄 \u{fffd} \u{fffd}\u{fffd}x\"");
    }

    #[test]
    fn what_is_not_json_is_refused() {
        for bad in ["", "nul", "[1,]", "{\"a\":1,}", "01", "1.", "+1", ".5", "1e", "\"a", "\"\n\"", "\"\\x\"", "\"\\u12g4\"", "[1] 2", "{a:1}", "'a'", "NaN"] {
            assert_eq!(again(bad), "refused", "{bad}");
        }
        assert!(parse(b"\"\xff\"").is_none());
        assert!(parse("[".repeat(100_000).as_bytes()).is_none());
        assert!(parse(("[".repeat(400) + &"]".repeat(400)).as_bytes()).is_some());
    }

    #[test]
    fn integers_and_floats_stay_apart() {
        let v = parse(b"[1, 1.0, 1e0, 18446744073709551615, -1, 1e400]").unwrap();
        assert_eq!((v[0].as_i64(), v[1].as_i64(), v[2].as_i64()), (Some(1), None, None));
        assert_eq!((v[1].as_f64(), v[3].as_i64(), v[3].as_u64(), v[4].as_u64(), v[5].as_f64()), (Some(1.), None, Some(u64::MAX), None, None));
        // Past every float, a number equals nothing, itself included.
        assert!(v[5] != v[5].clone());
        assert!(v[0] != v[1] && v[1] == v[2] && v[1] == Value::Float(1.) && v[0] == Value::Int(1) && v[0] == 1);
        assert!(json!({"a": 1, "b": [2]}) == parse(br#"{"b":[2],"a":1}"#).unwrap());
    }
}
