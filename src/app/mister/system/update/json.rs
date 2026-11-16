//! JSON as Downloader reads and writes it.
//!
//! Downloader's files (`downloader.json`, `downloader_fingerprints.json`,
//! the external drive stores) are written by Python's `json.dumps` with
//! its defaults, and must be read back by Downloader after MiSTerStation
//! rewrote them. This module keeps what that needs and what the in-tree
//! RapidJSON port (`scrapers::rapid_json`) does not have:
//!
//! * objects keep the insertion order of their members (Python dicts do,
//!   and Downloader's files are written in that order); replacing a
//!   member keeps its position, removing one keeps the order of the
//!   others; lookups are hashed, since a store holds thousands of paths;
//! * a writer producing `json.dumps(obj)`'s exact text (`", "` and `": "`
//!   separators, non-ASCII escaped as `\uXXXX`) and the canonical form
//!   Downloader hashes for its external store fingerprints
//!   (`sort_keys=True, separators=(',', ':')`);
//! * numbers that are not integers keep their text, so they are written
//!   back as read.
//!
//! The parser is strict JSON (RFC 8259) over UTF-8 with depth and memory
//! limits; Python's `NaN`/`Infinity` extensions are refused.

use std::collections::HashMap;
use std::fmt::Write as _;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// Integers (Python `int`); values outside `i64` are kept as
    /// [`Json::Float`] text.
    Int(i64),
    /// Any other number, as written in the source.
    Float(Box<str>),
    Str(String),
    Arr(Vec<Json>),
    Obj(Map),
}

impl Json {
    /// An empty object.
    pub fn obj() -> Self {
        Json::Obj(Map::new())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&Map> {
        match self {
            Json::Obj(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_obj_mut(&mut self) -> Option<&mut Map> {
        match self {
            Json::Obj(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub fn is_obj(&self) -> bool {
        matches!(self, Json::Obj(_))
    }

    /// The member `key` of an object (`None` for other values).
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_obj().and_then(|m| m.get(key))
    }

    /// The member `key` of an object.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        self.as_obj_mut().and_then(|m| m.get_mut(key))
    }

    /// `obj.get(key)` as a string.
    pub fn str_of(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Json::as_str)
    }

    /// Python truthiness of `obj.get(key) == True`.
    pub fn is_true(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Json::Bool(true)))
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Json::Str(s.to_owned())
    }
}

impl From<String> for Json {
    fn from(s: String) -> Self {
        Json::Str(s)
    }
}

impl From<i64> for Json {
    fn from(i: i64) -> Self {
        Json::Int(i)
    }
}

impl From<Map> for Json {
    fn from(m: Map) -> Self {
        Json::Obj(m)
    }
}

/// An insertion-ordered map of JSON members, with hashed lookups.
///
/// Removed members leave a hole in the entry list (so the positions in the
/// index stay valid); the list is compacted when holes outnumber members.
#[derive(Clone, Default)]
pub struct Map {
    entries: Vec<Option<(String, Json)>>,
    index: HashMap<String, usize>,
}

impl std::fmt::Debug for Map {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl PartialEq for Map {
    /// Python dict equality: same members, order ignored.
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl Map {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let i = *self.index.get(key)?;
        self.entries[i].as_ref().map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        let i = *self.index.get(key)?;
        self.entries[i].as_mut().map(|(_, v)| v)
    }

    /// `d[key] = value`: an existing member keeps its position.
    #[inline(never)]
    pub fn insert(&mut self, key: impl Into<String>, value: Json) -> Option<Json> {
        let key = key.into();
        if let Some(&i) = self.index.get(&key) {
            let slot = self.entries[i].as_mut().expect("indexed entry");
            return Some(std::mem::replace(&mut slot.1, value));
        }
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push(Some((key, value)));
        None
    }

    /// `d.pop(key, None)`.
    #[inline(never)]
    pub fn remove(&mut self, key: &str) -> Option<Json> {
        let i = self.index.remove(key)?;
        let (_, v) = self.entries[i].take()?;
        if self.entries.len() > 32 && self.index.len() * 2 < self.entries.len() {
            self.compact();
        }
        Some(v)
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        for (i, e) in self.entries.iter().enumerate() {
            if let Some((k, _)) = e {
                *self.index.get_mut(k.as_str()).expect("indexed key") = i;
            }
        }
    }

    /// `d.setdefault(key, default())`, as a mutable reference.
    #[inline(never)]
    pub fn entry_or_insert_with(&mut self, key: &str, default: impl FnOnce() -> Json) -> &mut Json {
        if !self.index.contains_key(key) {
            self.insert(key, default());
        }
        self.get_mut(key).expect("just inserted")
    }

    /// `d.setdefault(key, {})` as an object: a member that is not an
    /// object is replaced by `{}` (a store of the wrong shape must not
    /// abort the update).
    #[inline(never)]
    pub fn obj_entry(&mut self, key: &str) -> &mut Map {
        if !matches!(self.get(key), Some(Json::Obj(_))) {
            self.insert(key, Json::obj());
        }
        self.get_mut(key)
            .and_then(Json::as_obj_mut)
            .expect("an object member")
    }

    /// The members in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Json)> {
        self.entries
            .iter()
            .filter_map(|e| e.as_ref().map(|(k, v)| (k.as_str(), v)))
    }

    /// The members in order, values mutable.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut Json)> {
        self.entries
            .iter_mut()
            .filter_map(|e| e.as_mut().map(|(k, v)| (k.as_str(), v)))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &Json> {
        self.iter().map(|(_, v)| v)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Json> {
        self.iter_mut().map(|(_, v)| v)
    }

    /// Consumes the map, members in order.
    pub fn into_entries(self) -> impl Iterator<Item = (String, Json)> {
        self.entries.into_iter().flatten()
    }

    /// Keeps the members for which `f` is true, in order.
    pub fn retain(&mut self, mut f: impl FnMut(&str, &mut Json) -> bool) {
        let drop: Vec<String> = self
            .iter_mut()
            .filter_map(|(k, v)| (!f(k, v)).then(|| k.to_owned()))
            .collect();
        for k in drop {
            self.remove(&k);
        }
    }

    /// `d.clear()`.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
    }
}

impl FromIterator<(String, Json)> for Map {
    fn from_iter<I: IntoIterator<Item = (String, Json)>>(iter: I) -> Self {
        let mut m = Map::new();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

/// A parse error, with the byte offset where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    pub offset: usize,
    pub message: &'static str,
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid JSON at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for JsonError {}

/// Nesting limit (Python's default recursion limit stops near 1000).
const MAX_DEPTH: usize = 256;

/// The most memory a parsed document may take, as [`Parser::charge`]
/// estimates it from the parser's allocations.
///
/// Downloader bug fixed: the parsed values had no bound but the input's
/// size (64 MiB, [`super::fetch::MAX_IN_MEMORY`]), and each value takes
/// many times its text (`0,` is 2 bytes, a [`Json`] 48 on armv7), so a
/// database or a drive's store of 64 MiB of `[0,0,...` (65 KB zipped)
/// became about 1.5 GB of values and the OOM killer picked MiSTerStation
/// or Main_MiSTer. Real documents take about 10 times their text
/// (Distribution's `db.json`: 315 KB, 32 k values and keys, in 2026-11);
/// the largest, the store, is 10 to 20 MB parsed on the DE10-Nano: the
/// limit leaves them three times that and keeps a broken database far
/// from the board's ~500 MB shared with Main_MiSTer.
const MAX_PARSED_BYTES: usize = if cfg!(target_pointer_width = "64") {
    256 << 20
} else {
    64 << 20
};

/// What one heap block costs besides its bytes (the allocator's header
/// and rounding), in the estimate.
const BLOCK: usize = 16;

/// Parses a whole document (UTF-8, an optional BOM is refused like
/// Python's `json.loads` on `bytes.decode('utf-8')`).
pub fn parse(text: &[u8]) -> Result<Json, JsonError> {
    parse_max(text, MAX_PARSED_BYTES)
}

/// [`parse`], failing once the values would take more than `max` bytes.
fn parse_max(text: &[u8], max: usize) -> Result<Json, JsonError> {
    let mut p = Parser {
        s: text,
        pos: 0,
        mem: 0,
        max_mem: max,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.pos != p.s.len() {
        return Err(p.err("extra data"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
    /// The memory the values parsed so far take (estimate).
    mem: usize,
    max_mem: usize,
}

impl Parser<'_> {
    fn err(&self, message: &'static str) -> JsonError {
        JsonError {
            offset: self.pos,
            message,
        }
    }

    /// Counts `bytes` more of parsed values; fails past the limit.
    fn charge(&mut self, bytes: usize) -> Result<(), JsonError> {
        self.mem = self.mem.saturating_add(bytes);
        if self.mem > self.max_mem {
            return Err(self.err("document too large"));
        }
        Ok(())
    }

    /// The heap block of a string (none when empty).
    fn charge_str(&mut self, s: &str) -> Result<(), JsonError> {
        if s.is_empty() {
            return Ok(());
        }
        self.charge(s.len() + BLOCK)
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn expect_lit(&mut self, lit: &[u8], v: Json) -> Result<Json, JsonError> {
        if self.s[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(v)
        } else {
            Err(self.err("expecting value"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, JsonError> {
        if depth > MAX_DEPTH {
            return Err(self.err("too deeply nested"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => {
                let s = self.string()?;
                self.charge_str(&s)?;
                Ok(Json::Str(s))
            }
            Some(b't') => self.expect_lit(b"true", Json::Bool(true)),
            Some(b'f') => self.expect_lit(b"false", Json::Bool(false)),
            Some(b'n') => self.expect_lit(b"null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.err("expecting value")),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.pos += 1;
        let mut m = Map::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(m));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expecting property name"));
            }
            let k = self.string()?;
            self.charge_str(&k)?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expecting ':' delimiter"));
            }
            self.pos += 1;
            self.ws();
            let v = self.value(depth + 1)?;
            let key_len = k.len();
            let (entries, index) = (m.entries.capacity(), m.index.capacity());
            // Python keeps the last value of a repeated key, at the
            // position of the first.
            if m.insert(k, v).is_none() && key_len > 0 {
                // the index's copy of the key
                self.charge(key_len + BLOCK)?;
            }
            if m.entries.capacity() != entries {
                let slot = std::mem::size_of::<Option<(String, Json)>>();
                self.charge((m.entries.capacity() - entries) * slot + BLOCK)?;
            }
            if m.index.capacity() != index {
                // a hash table bucket per 7/8 of capacity, one control
                // byte each
                let slot = std::mem::size_of::<(String, usize)>() + 1;
                self.charge((m.index.capacity() - index) * slot * 8 / 7 + BLOCK)?;
            }
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(m));
                }
                _ => return Err(self.err("expecting ',' delimiter")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.pos += 1;
        let mut a = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(a));
        }
        loop {
            self.ws();
            let v = self.value(depth + 1)?;
            let capacity = a.capacity();
            a.push(v);
            if a.capacity() != capacity {
                let slot = std::mem::size_of::<Json>();
                self.charge((a.capacity() - capacity) * slot + BLOCK)?;
            }
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(a));
                }
                _ => return Err(self.err("expecting ',' delimiter")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let h = self
            .s
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.err("invalid \\uXXXX escape"))?;
        let h = std::str::from_utf8(h).map_err(|_| self.err("invalid \\uXXXX escape"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("invalid \\uXXXX escape"))?;
        self.pos += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.pos += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            // copy the run of plain bytes
            let start = self.pos;
            while let Some(c) = self.peek() {
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            out.extend_from_slice(&self.s[start..self.pos]);
            match self.peek() {
                None => return Err(self.err("unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    return String::from_utf8(out).map_err(|_| self.err("invalid UTF-8"));
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let e = self.peek().ok_or_else(|| self.err("unterminated string"))?;
                    self.pos += 1;
                    let c = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi)
                                && self.s[self.pos..].starts_with(b"\\u")
                            {
                                let save = self.pos;
                                self.pos += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                                } else {
                                    self.pos = save;
                                    hi
                                }
                            } else {
                                hi
                            };
                            // Python accepts lone surrogates; they cannot
                            // be a Rust `char`, so they become U+FFFD.
                            char::from_u32(cp).unwrap_or('\u{FFFD}')
                        }
                        _ => return Err(self.err("invalid \\escape")),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                Some(_) => return Err(self.err("invalid control character")),
            }
        }
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while let Some(b'0'..=b'9') = self.peek() {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("expecting value")),
        }
        let mut is_int = true;
        if self.peek() == Some(b'.') {
            is_int = false;
            self.pos += 1;
            let d = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if d == self.pos {
                return Err(self.err("invalid number"));
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            is_int = false;
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            let d = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if d == self.pos {
                return Err(self.err("invalid number"));
            }
        }
        let text = std::str::from_utf8(&self.s[start..self.pos]).expect("ASCII number");
        if is_int && let Ok(i) = text.parse::<i64>() {
            return Ok(Json::Int(i));
        }
        self.charge(text.len() + BLOCK)?;
        Ok(Json::Float(text.into()))
    }
}

/// `json.dumps(value)` with Python's defaults.
pub fn to_python_string(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, false);
    out
}

/// `json.dumps(value, sort_keys=True, separators=(',', ':'),
/// ensure_ascii=True)`: the canonical text Downloader hashes.
pub fn to_canonical_string(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, true);
    out
}

fn write_value(out: &mut String, value: &Json, canonical: bool) {
    let (item_sep, key_sep) = if canonical { (",", ":") } else { (", ", ": ") };
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Json::Float(f) => out.push_str(f),
        Json::Str(s) => write_string(out, s),
        Json::Arr(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                write_value(out, v, canonical);
            }
            out.push(']');
        }
        Json::Obj(m) => {
            out.push('{');
            let mut members: Vec<(&str, &Json)> = m.iter().collect();
            if canonical {
                members.sort_by(|a, b| a.0.cmp(b.0));
            }
            for (i, (k, v)) in members.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                write_string(out, k);
                out.push_str(key_sep);
                write_value(out, v, canonical);
            }
            out.push('}');
        }
    }
}

/// Python's `py_encode_basestring_ascii`: everything outside `' '..='~'`
/// is escaped, astral characters as surrogate pairs.
fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_keeps_member_order() {
        let v = parse(br#"{"b": 1, "a": [true, null, "x"], "c": {"z": -2, "y": 1.5e3}}"#).unwrap();
        let keys: Vec<&str> = v.as_obj().unwrap().keys().collect();
        assert_eq!(keys, ["b", "a", "c"]);
        assert_eq!(v.get("b"), Some(&Json::Int(1)));
        assert_eq!(
            v.get("c").unwrap().get("y"),
            Some(&Json::Float("1.5e3".into()))
        );
        assert_eq!(
            to_python_string(&v),
            r#"{"b": 1, "a": [true, null, "x"], "c": {"z": -2, "y": 1.5e3}}"#
        );
    }

    #[test]
    fn writes_like_python_json_dumps() {
        let mut m = Map::new();
        m.insert("p\u{e9}", Json::from("a\"b\\c\n\u{1F600}\u{7f}\u{1}"));
        m.insert("n", Json::Int(-5));
        // Python: json.dumps({"p\u00e9": "a\"b\\c\n\U0001F600\x7f\x01", "n": -5})
        assert_eq!(
            to_python_string(&Json::Obj(m.clone())),
            r#"{"p\u00e9": "a\"b\\c\n\ud83d\ude00\u007f\u0001", "n": -5}"#
        );
        assert_eq!(
            to_canonical_string(&Json::Obj(m)),
            r#"{"n":-5,"p\u00e9":"a\"b\\c\n\ud83d\ude00\u007f\u0001"}"#
        );
    }

    #[test]
    fn unescapes_surrogate_pairs_and_repeated_keys() {
        let v = parse(br#"{"k": "\ud83d\ude00\u00e9", "a": 1, "k": 2}"#).unwrap();
        let m = v.as_obj().unwrap();
        assert_eq!(m.keys().collect::<Vec<_>>(), ["k", "a"]);
        assert_eq!(m.get("k"), Some(&Json::Int(2)));
        assert_eq!(
            parse(br#""\ud83d\ude00""#).unwrap(),
            Json::from("\u{1F600}")
        );
    }

    #[test]
    fn rejects_invalid_documents() {
        for bad in [
            &b""[..],
            b"{",
            b"[1,]",
            b"{\"a\" 1}",
            b"01",
            b"1.",
            b"NaN",
            b"\"\x01\"",
            b"\"\xff\"",
            b"{} x",
            b"\xef\xbb\xbf{}",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        let deep = "[".repeat(MAX_DEPTH + 2);
        assert!(parse(deep.as_bytes()).is_err());
    }

    #[test]
    fn big_integers_stay_text() {
        let v = parse(b"[18446744073709551616, -9223372036854775808]").unwrap();
        assert_eq!(
            v.as_arr().unwrap()[0],
            Json::Float("18446744073709551616".into())
        );
        assert_eq!(v.as_arr().unwrap()[1], Json::Int(i64::MIN));
        assert_eq!(
            to_python_string(&v),
            "[18446744073709551616, -9223372036854775808]"
        );
    }

    #[test]
    fn map_remove_keeps_order_and_reinsert_appends() {
        let mut m = Map::new();
        for i in 0..100 {
            m.insert(format!("k{i}"), Json::Int(i));
        }
        for i in (0..100).filter(|i| i % 3 != 0) {
            assert_eq!(m.remove(&format!("k{i}")), Some(Json::Int(i)));
        }
        assert_eq!(m.len(), 34);
        let keys: Vec<String> = m.keys().map(str::to_owned).collect();
        assert_eq!(keys[0], "k0");
        assert_eq!(keys[1], "k3");
        assert_eq!(m.get("k99"), Some(&Json::Int(99)));
        m.insert("k1", Json::Null);
        assert_eq!(m.keys().last(), Some("k1"));
        m.insert("k0", Json::Bool(true));
        assert_eq!(m.keys().next(), Some("k0"));
        assert_eq!(m.get("k0"), Some(&Json::Bool(true)));
        m.retain(|k, _| k != "k3");
        assert!(!m.contains_key("k3"));
        assert_eq!(m.len(), 34);
    }

    #[test]
    fn map_equality_ignores_order() {
        let a = parse(br#"{"a": 1, "b": {"c": [1]}}"#).unwrap();
        let b = parse(br#"{"b": {"c": [1]}, "a": 1}"#).unwrap();
        assert_eq!(a, b);
        let c = parse(br#"{"b": {"c": [2]}, "a": 1}"#).unwrap();
        assert_ne!(a, c);
    }

    /// A database shaped like Distribution's: `n` files with a hash, a
    /// size, a URL and tags.
    fn db_like(n: usize) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut s = String::from(r#"{"db_id": "x", "files": {"#);
        for i in 0..n {
            if i > 0 {
                s.push_str(", ");
            }
            let _ = write!(
                s,
                r#""_Console/Core_{i}.rbf": {{"hash": "{i:032x}", "size": {}, "url": "https://example.org/Core_{i}.rbf", "tags": [1, {}, 7]}}"#,
                i * 1000,
                i % 50
            );
        }
        s.push_str("}}");
        s.into_bytes()
    }

    #[test]
    fn parsed_values_are_bounded() {
        // SEC-6: values far denser than their text are refused at the
        // limit, whatever their shape
        let zeros = format!("[{}0]", "0,".repeat(100_000));
        let arrays = format!("[{}[0]]", "[0],".repeat(20_000));
        let objects = format!("[{}{{}}]", r#"{"a": 0},"#.repeat(20_000));
        let keys: String = (0..20_000).map(|i| format!(r#""{i}": 0,"#)).collect();
        let keys = format!(r#"{{{keys}"x": 0}}"#);
        let floats = format!("[{}1.5]", "1.5,".repeat(50_000));
        for doc in [&zeros, &arrays, &objects, &keys, &floats] {
            let e = parse_max(doc.as_bytes(), 1 << 20).unwrap_err();
            assert_eq!(e.message, "document too large");
            assert!(parse_max(doc.as_bytes(), 64 << 20).is_ok());
        }
        // a real database takes about 10 times its text (6 on armv7)
        let db = db_like(2_000);
        assert!(parse_max(&db, db.len() * 16).is_ok());
        assert!(parse(&db).is_ok());
    }
}
