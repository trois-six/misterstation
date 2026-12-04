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
//!   others; lookups in large maps are hashed, since a store holds
//!   thousands of paths;
//! * a writer producing `json.dumps(obj)`'s exact text (`", "` and `": "`
//!   separators, non-ASCII escaped as `\uXXXX`) and the canonical form
//!   Downloader hashes for its external store fingerprints
//!   (`sort_keys=True, separators=(',', ':')`);
//! * numbers that are not integers keep their text, so they are written
//!   back as read.
//!
//! The parser is strict JSON (RFC 8259) over UTF-8 with depth and memory
//! limits; Python's `NaN`/`Infinity` extensions are refused. It reads the
//! text through a small window ([`parse_reader`]): a store or a database
//! is parsed while it is inflated, never held whole as text.
//!
//! Memory: a store is the largest document the board parses (an installed
//! Distribution: 4.9 MB of text, 20 k files). Its values took 38 MB on
//! x86-64 (about 8 times the text) with the text and zip on top; maps now
//! keep their names once (no copy in a hash index, which small maps do not
//! have), short names inline, and every list and map at its exact size:
//! 13 MB. A check for updates keeps only the files' hashes
//! ([`Keep::StoreFileHashes`]): 5 MB.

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

/// A member's name. Most of Downloader's (`hash`, `size`, `tags`,
/// `arc_id`...) are short: they are kept inline instead of in a heap block
/// of their own (a store holds about five per file, for tens of thousands
/// of files).
#[derive(Clone)]
enum Key {
    Inline { len: u8, bytes: [u8; INLINE_KEY] },
    Heap(Box<str>),
}

/// The longest inline [`Key`]: as long as it stays the size of a
/// `Box<str>` and its tag (10 bytes on armv7, 22 on 64-bit targets).
const INLINE_KEY: usize = 3 * std::mem::size_of::<usize>() - 2;

impl Key {
    fn new(s: &str) -> Self {
        if s.len() <= INLINE_KEY {
            let mut bytes = [0u8; INLINE_KEY];
            bytes[..s.len()].copy_from_slice(s.as_bytes());
            Key::Inline {
                len: u8::try_from(s.len()).expect("a short name"),
                bytes,
            }
        } else {
            Key::Heap(s.into())
        }
    }

    /// [`Key::new`] reusing `s`'s block for a long name.
    fn from_string(s: String) -> Self {
        if s.len() <= INLINE_KEY {
            Self::new(&s)
        } else {
            Key::Heap(s.into_boxed_str())
        }
    }

    fn as_bytes(&self) -> &[u8] {
        match self {
            Key::Inline { len, bytes } => &bytes[..usize::from(*len)],
            Key::Heap(s) => s.as_bytes(),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            // made from a `&str` (whole: never cut inside a character)
            Key::Inline { len, bytes } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or_default()
            }
            Key::Heap(s) => s,
        }
    }

    fn into_string(self) -> String {
        match self {
            Key::Inline { .. } => self.as_str().to_owned(),
            Key::Heap(s) => s.into_string(),
        }
    }

    /// The heap block it takes, if any.
    fn heap_len(&self) -> usize {
        match self {
            Key::Inline { .. } => 0,
            Key::Heap(s) => s.len(),
        }
    }
}

/// Maps of at most this many members are searched linearly; larger ones
/// get an [`Index`].
const LINEAR_MAX: usize = 8;

/// A `u64` that is already a hash, used as is.
#[derive(Default, Clone, Copy)]
struct Prehashed(u64);

impl std::hash::Hasher for Prehashed {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(*b);
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// The hashed lookup of a large [`Map`]: its members' positions by the
/// hash of their name. The names are not copied (the index of a store's
/// `files` used to hold a second copy of every path).
#[derive(Clone)]
struct Index {
    hasher: std::hash::RandomState,
    /// Name hash -> position of the first member with that hash.
    table: HashMap<u64, u32, std::hash::BuildHasherDefault<Prehashed>>,
    /// Positions of the members whose name hash another member's has (a
    /// 64-bit collision: practically never).
    collided: Vec<u32>,
    /// Members (the entry list may have holes).
    live: usize,
}

impl Index {
    fn with_capacity(n: usize) -> Self {
        Self {
            hasher: std::hash::RandomState::new(),
            table: HashMap::with_capacity_and_hasher(n, std::hash::BuildHasherDefault::default()),
            collided: Vec::new(),
            live: 0,
        }
    }

    fn hash(&self, key: &[u8]) -> u64 {
        use std::hash::BuildHasher as _;
        #[cfg(test)]
        if tests::ALL_COLLIDE.with(std::cell::Cell::get) {
            return 0;
        }
        self.hasher.hash_one(key)
    }

    fn add(&mut self, hash: u64, pos: usize) {
        let pos = u32::try_from(pos).expect("fewer than 2^32 members");
        match self.table.entry(hash) {
            std::collections::hash_map::Entry::Occupied(_) => self.collided.push(pos),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(pos);
            }
        }
        self.live += 1;
    }

    /// The position of the member called `key` (whose hash is `hash`).
    fn find(&self, entries: &[Option<(Key, Json)>], key: &[u8], hash: u64) -> Option<usize> {
        let named = |i: usize| {
            entries[i]
                .as_ref()
                .is_some_and(|(k, _)| k.as_bytes() == key)
        };
        let first = *self.table.get(&hash)? as usize;
        if named(first) {
            return Some(first);
        }
        self.collided
            .iter()
            .map(|&p| p as usize)
            .find(|&p| named(p))
    }

    /// Forgets the member at `pos`, whose name hashes to `hash`.
    fn forget(&mut self, hash: u64, pos: usize, entries: &[Option<(Key, Json)>]) {
        let pos = u32::try_from(pos).expect("fewer than 2^32 members");
        if self.table.get(&hash) == Some(&pos) {
            let next = self.collided.iter().position(|&p| {
                entries[p as usize]
                    .as_ref()
                    .is_some_and(|(k, _)| self.hash(k.as_bytes()) == hash)
            });
            match next {
                Some(i) => {
                    let p = self.collided.swap_remove(i);
                    self.table.insert(hash, p);
                }
                None => {
                    self.table.remove(&hash);
                }
            }
        } else {
            self.collided.retain(|&p| p != pos);
        }
        self.live -= 1;
    }
}

/// An insertion-ordered map of JSON members, with hashed lookups once
/// large.
///
/// Small maps (at most [`LINEAR_MAX`] members: a file's description) are
/// a plain list. Larger ones get an [`Index`]; removed members then leave
/// a hole in the list (so the positions in the index stay valid), which
/// is compacted when holes outnumber members.
#[derive(Clone, Default)]
pub struct Map {
    entries: Vec<Option<(Key, Json)>>,
    /// `None`: no hole in `entries`.
    index: Option<Box<Index>>,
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

    /// An empty map with room for `n` members.
    fn with_capacity(n: usize) -> Self {
        Self {
            entries: Vec::with_capacity(n),
            index: (n > LINEAR_MAX).then(|| Box::new(Index::with_capacity(n))),
        }
    }

    pub fn len(&self) -> usize {
        self.index.as_ref().map_or(self.entries.len(), |i| i.live)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    /// Where the member `key` is in `entries`.
    fn position(&self, key: &str) -> Option<usize> {
        let key = key.as_bytes();
        let named = |i: usize| {
            self.entries[i]
                .as_ref()
                .is_some_and(|(k, _)| k.as_bytes() == key)
        };
        match &self.index {
            None => (0..self.entries.len()).find(|&i| named(i)),
            Some(index) => index.find(&self.entries, key, index.hash(key)),
        }
    }

    /// The map of a large parsed object, made from its members' list
    /// (its allocation kept, cut to size): a repeated name keeps the last
    /// value at the first's position, as Python does, and leaves a hole.
    fn from_parsed(mut entries: Vec<Option<(Key, Json)>>) -> Self {
        entries.shrink_to_fit();
        let mut index = Index::with_capacity(entries.len());
        for pos in 0..entries.len() {
            let Some((key, _)) = &entries[pos] else {
                continue;
            };
            let hash = index.hash(key.as_bytes());
            match index.find(&entries, key.as_bytes(), hash) {
                Some(first) => {
                    let value = entries[pos].take().map(|(_, v)| v);
                    if let (Some(value), Some(slot)) = (value, entries[first].as_mut()) {
                        slot.1 = value;
                    }
                }
                None => index.add(hash, pos),
            }
        }
        Self {
            entries,
            index: Some(Box::new(index)),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let i = self.position(key)?;
        self.entries[i].as_ref().map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        let i = self.position(key)?;
        self.entries[i].as_mut().map(|(_, v)| v)
    }

    /// `d[key] = value`: an existing member keeps its position.
    #[inline(never)]
    pub fn insert(&mut self, key: impl Into<String>, value: Json) -> Option<Json> {
        let key = key.into();
        if let Some(i) = self.position(&key) {
            let slot = self.entries[i].as_mut().expect("indexed entry");
            return Some(std::mem::replace(&mut slot.1, value));
        }
        self.push(Key::from_string(key), value);
        None
    }

    /// [`Self::insert`] of a parsed member.
    fn insert_key(&mut self, key: Key, value: Json) {
        if let Some(i) = self.position(key.as_str()) {
            let slot = self.entries[i].as_mut().expect("indexed entry");
            slot.1 = value;
        } else {
            self.push(key, value);
        }
    }

    /// Appends a member that is not there.
    fn push(&mut self, key: Key, value: Json) {
        let pos = self.entries.len();
        if let Some(index) = &mut self.index {
            let hash = index.hash(key.as_bytes());
            index.add(hash, pos);
        }
        self.entries.push(Some((key, value)));
        if self.index.is_none() && self.entries.len() > LINEAR_MAX {
            self.reindex();
        }
    }

    /// Rebuilds the index from `entries` (none for a small map without
    /// holes).
    fn reindex(&mut self) {
        if self.entries.len() <= LINEAR_MAX && self.entries.iter().all(Option::is_some) {
            self.index = None;
            return;
        }
        let mut index = Index::with_capacity(self.entries.len());
        for (pos, e) in self.entries.iter().enumerate() {
            if let Some((k, _)) = e {
                let hash = index.hash(k.as_bytes());
                index.add(hash, pos);
            }
        }
        self.index = Some(Box::new(index));
    }

    /// `d.pop(key, None)`.
    #[inline(never)]
    pub fn remove(&mut self, key: &str) -> Option<Json> {
        let i = self.position(key)?;
        let Some(index) = &mut self.index else {
            return self.entries.remove(i).map(|(_, v)| v);
        };
        let hash = index.hash(key.as_bytes());
        index.forget(hash, i, &self.entries);
        let live = index.live;
        let (_, v) = self.entries[i].take()?;
        if self.entries.len() > 32 && live * 2 < self.entries.len() {
            self.compact();
        }
        Some(v)
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.reindex();
    }

    /// `d.setdefault(key, default())`, as a mutable reference.
    #[inline(never)]
    pub fn entry_or_insert_with(&mut self, key: &str, default: impl FnOnce() -> Json) -> &mut Json {
        let i = if let Some(i) = self.position(key) {
            i
        } else {
            self.push(Key::new(key), default());
            self.position(key).expect("just inserted")
        };
        self.entries[i].as_mut().map(|(_, v)| v).expect("a member")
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
        self.entries
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.into_string(), v))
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
        self.index = None;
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
/// estimates it from the values it makes.
///
/// Downloader bug fixed: the parsed values had no bound but the input's
/// size (64 MiB, [`super::fetch::MAX_IN_MEMORY`]), and each value takes
/// many times its text (`0,` is 2 bytes, a [`Json`] 48 on armv7 then, 16
/// now), so a database or a drive's store of 64 MiB of `[0,0,...` (65 KB
/// zipped) became about 1.5 GB of values and the OOM killer picked
/// MiSTerStation or Main_MiSTer. Real documents take less than 3 times
/// their text on x86-64, less on armv7 (Distribution's `db.json`: 325 KB,
/// 32 k values and keys, in 2026-12; an installed Distribution's store:
/// 4.9 MB of text, 20 k files, 13 MB of values on x86-64): the limit
/// leaves the largest many times that and keeps a broken database far
/// from the board's ~500 MB shared with Main_MiSTer.
const MAX_PARSED_BYTES: usize = if cfg!(target_pointer_width = "64") {
    256 << 20
} else {
    64 << 20
};

/// What one heap block costs besides its bytes (the allocator's header
/// and rounding), in the estimate.
const BLOCK: usize = 16;

/// What a member costs in its map, in the estimate: its slot and, in a
/// large map, its index bucket (a hash and a position, a control byte,
/// the table's spare 1/8).
const MEMBER: usize =
    std::mem::size_of::<Option<(Key, Json)>>() + (std::mem::size_of::<(u64, u32)>() + 1) * 8 / 7;

/// Objects and arrays with more members than this keep the list they were
/// read into (cut to size) instead of a copy at the right size.
const LARGE_LIST: usize = 1024;

/// The list kept for depth `depth` in `pool`, emptied (and the pool made
/// that deep).
fn take_list<T>(pool: &mut Vec<Vec<T>>, depth: usize) -> Vec<T> {
    if pool.len() <= depth {
        pool.resize_with(depth + 1, Vec::new);
    }
    std::mem::take(&mut pool[depth])
}

/// The window the text is read through.
const WINDOW: usize = 16 * 1024;

/// Parses a whole document (UTF-8, an optional BOM is refused like
/// Python's `json.loads` on `bytes.decode('utf-8')`).
pub fn parse(text: &[u8]) -> Result<Json, JsonError> {
    parse_max(text, MAX_PARSED_BYTES)
}

/// [`parse`], failing once the values would take more than `max` bytes.
fn parse_max(mut text: &[u8], max: usize) -> Result<Json, JsonError> {
    parse_reader_max(&mut text, max, Keep::All).map_err(|e| match e {
        ReadError::Json(e) => e,
        // (a slice reads without error)
        ReadError::Io(_) => JsonError {
            offset: 0,
            message: "read error",
        },
    })
}

/// Why [`parse_reader`] failed.
#[derive(Debug)]
pub enum ReadError {
    /// Reading the text failed (a zip member's CRC, a truncated file...).
    Io(std::io::Error),
    /// The text is not a valid document.
    Json(JsonError),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Io(e) => e.fmt(f),
            ReadError::Json(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<ReadError> for std::io::Error {
    fn from(e: ReadError) -> Self {
        match e {
            ReadError::Io(e) => e,
            ReadError::Json(e) => std::io::Error::new(std::io::ErrorKind::InvalidData, e),
        }
    }
}

/// [`parse`] of the text `reader` yields, read through a small window:
/// the text is never held whole (a store's 5 MB, inflated from its zip,
/// came on top of its values).
///
/// The reader is read to its end, also past an error in the document, and
/// its own error wins, as when the whole text was read before parsing (a
/// zip member's CRC is checked at its end).
///
/// # Errors
///
/// The reader's error, else where the document is invalid or too large.
pub fn parse_reader(reader: &mut dyn std::io::Read, keep: Keep) -> Result<Json, ReadError> {
    parse_reader_max(reader, MAX_PARSED_BYTES, keep)
}

/// What [`parse_reader`] keeps of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    All,
    /// Downloader's store, of which a check for updates only compares the
    /// files' hashes: each `dbs.<db>.files.<path>` description that is an
    /// object keeps its `hash` member alone (most of an installed
    /// Distribution's store: `arc_at`, `arc_id`, `size` and `tags` for
    /// each of 20 k files). The dropped members are read, validated and
    /// counted against the memory limit as if kept: the document fails
    /// exactly when it would whole.
    StoreFileHashes,
}

/// Where a value is in a document parsed with [`Keep::StoreFileHashes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// Somewhere nothing is dropped.
    Other,
    /// The store.
    Root,
    /// `dbs`.
    Dbs,
    /// `dbs.<db>`.
    Db,
    /// `dbs.<db>.files`.
    Files,
    /// `dbs.<db>.files.<path>`: members other than `hash` dropped.
    FileDesc,
}

impl At {
    /// Where member `key` of an object here is.
    fn member(self, key: &[u8]) -> At {
        match self {
            At::Root if key == b"dbs" => At::Dbs,
            At::Dbs => At::Db,
            At::Db if key == b"files" => At::Files,
            At::Files => At::FileDesc,
            _ => At::Other,
        }
    }
}

fn parse_reader_max(
    reader: &mut dyn std::io::Read,
    max: usize,
    keep: Keep,
) -> Result<Json, ReadError> {
    let mut p = Parser {
        reader,
        buf: vec![0u8; WINDOW],
        pos: 0,
        end: 0,
        base: 0,
        eof: false,
        io_error: None,
        mem: 0,
        max_mem: max,
        members: Vec::new(),
        items: Vec::new(),
        text: Vec::new(),
    };
    let result = p.document(match keep {
        Keep::All => At::Other,
        Keep::StoreFileHashes => At::Root,
    });
    // the values' scratch space goes before the rest is read
    let Parser {
        reader,
        buf,
        io_error,
        members,
        items,
        text,
        ..
    } = p;
    drop((buf, members, items, text));
    if let Some(e) = io_error {
        return Err(ReadError::Io(e));
    }
    match result {
        Ok(v) => Ok(v),
        Err(e) => match std::io::copy(reader, &mut std::io::sink()) {
            Err(io) => Err(ReadError::Io(io)),
            Ok(_) => Err(ReadError::Json(e)),
        },
    }
}

struct Parser<'r> {
    reader: &'r mut dyn std::io::Read,
    /// The window: `buf[pos..end]` is the text not parsed yet.
    buf: Vec<u8>,
    pos: usize,
    end: usize,
    /// The offset in the text of `buf[0]`.
    base: usize,
    /// The reader ended (or failed: `io_error`).
    eof: bool,
    io_error: Option<std::io::Error>,
    /// The memory the values parsed so far take (estimate).
    mem: usize,
    max_mem: usize,
    /// The members of the object being parsed at each depth: moved into
    /// a map of the right size once complete, or a large object's list
    /// becomes its map (no second copy of a store's 20 k files).
    members: Vec<Vec<Option<(Key, Json)>>>,
    /// The same for the arrays' items.
    items: Vec<Vec<Json>>,
    /// The string or number being read.
    text: Vec<u8>,
}

impl Parser<'_> {
    fn err(&self, message: &'static str) -> JsonError {
        JsonError {
            offset: self.offset(),
            message,
        }
    }

    /// The offset in the text of the next byte.
    fn offset(&self) -> usize {
        self.base + self.pos
    }

    /// Makes at least `n` bytes (`n` <= [`WINDOW`]) available at `pos`
    /// unless the text ends first; false then.
    fn ensure(&mut self, n: usize) -> bool {
        if self.end - self.pos >= n {
            return true;
        }
        if self.pos > 0 {
            self.buf.copy_within(self.pos..self.end, 0);
            self.base += self.pos;
            self.end -= self.pos;
            self.pos = 0;
        }
        while self.end < n && !self.eof {
            match self.reader.read(&mut self.buf[self.end..]) {
                Ok(0) => self.eof = true,
                Ok(k) => self.end += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.io_error = Some(e);
                    self.eof = true;
                }
            }
        }
        self.end - self.pos >= n
    }

    fn peek(&mut self) -> Option<u8> {
        if self.pos < self.end || self.ensure(1) {
            Some(self.buf[self.pos])
        } else {
            None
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
    fn charge_str(&mut self, len: usize) -> Result<(), JsonError> {
        if len == 0 {
            return Ok(());
        }
        self.charge(len + BLOCK)
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn document(&mut self, at: At) -> Result<Json, JsonError> {
        self.ws();
        let v = self.value(0, at)?;
        self.ws();
        if self.peek().is_some() {
            return Err(self.err("extra data"));
        }
        Ok(v)
    }

    fn expect_lit(&mut self, lit: &[u8], v: Json) -> Result<Json, JsonError> {
        if self.ensure(lit.len()) && self.buf[self.pos..self.end].starts_with(lit) {
            self.pos += lit.len();
            Ok(v)
        } else {
            Err(self.err("expecting value"))
        }
    }

    fn value(&mut self, depth: usize, at: At) -> Result<Json, JsonError> {
        if depth > MAX_DEPTH {
            return Err(self.err("too deeply nested"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth, at),
            Some(b'[') => self.array(depth),
            Some(b'"') => {
                let s = self.string()?.to_owned();
                self.charge_str(s.len())?;
                Ok(Json::Str(s))
            }
            Some(b't') => self.expect_lit(b"true", Json::Bool(true)),
            Some(b'f') => self.expect_lit(b"false", Json::Bool(false)),
            Some(b'n') => self.expect_lit(b"null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.err("expecting value")),
        }
    }

    fn object(&mut self, depth: usize, at: At) -> Result<Json, JsonError> {
        self.pos += 1;
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(Map::new()));
        }
        let mut list = take_list(&mut self.members, depth);
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expecting property name"));
            }
            let k = Key::new(self.string()?);
            self.charge_str(k.heap_len())?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expecting ':' delimiter"));
            }
            self.pos += 1;
            self.ws();
            let v = self.value(depth + 1, at.member(k.as_bytes()))?;
            self.charge(MEMBER)?;
            if at != At::FileDesc || k.as_bytes() == b"hash" {
                list.push(Some((k, v)));
            }
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.err("expecting ',' delimiter")),
            }
        }
        self.charge(BLOCK)?;
        if list.len() > LARGE_LIST {
            return Ok(Json::Obj(Map::from_parsed(list)));
        }
        let mut m = Map::with_capacity(list.len());
        // Python keeps the last value of a repeated key, at the position
        // of the first.
        for (k, v) in list.drain(..).flatten() {
            m.insert_key(k, v);
        }
        self.members[depth] = list;
        Ok(Json::Obj(m))
    }

    fn array(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.pos += 1;
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(Vec::new()));
        }
        let mut list = take_list(&mut self.items, depth);
        loop {
            self.ws();
            let v = self.value(depth + 1, At::Other)?;
            self.charge(std::mem::size_of::<Json>())?;
            list.push(v);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.err("expecting ',' delimiter")),
            }
        }
        self.charge(BLOCK)?;
        if list.len() > LARGE_LIST {
            list.shrink_to_fit();
            return Ok(Json::Arr(list));
        }
        // (at its size; the list keeps its room for the next array here)
        let mut a = Vec::with_capacity(list.len());
        a.append(&mut list);
        self.items[depth] = list;
        Ok(Json::Arr(a))
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        if !self.ensure(4) {
            return Err(self.err("invalid \\uXXXX escape"));
        }
        let h = &self.buf[self.pos..self.pos + 4];
        let h = std::str::from_utf8(h).map_err(|_| self.err("invalid \\uXXXX escape"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("invalid \\uXXXX escape"))?;
        self.pos += 4;
        Ok(v)
    }

    /// Reads a string into `text`.
    fn string(&mut self) -> Result<&str, JsonError> {
        self.pos += 1;
        self.text.clear();
        loop {
            if !self.ensure(1) {
                return Err(self.err("unterminated string"));
            }
            // copy the run of plain bytes
            let start = self.pos;
            while self.pos < self.end {
                let c = self.buf[self.pos];
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            self.text.extend_from_slice(&self.buf[start..self.pos]);
            if self.pos == self.end {
                continue;
            }
            match self.buf[self.pos] {
                b'"' => {
                    self.pos += 1;
                    let at = self.offset();
                    return std::str::from_utf8(&self.text).map_err(|_| JsonError {
                        offset: at,
                        message: "invalid UTF-8",
                    });
                }
                b'\\' => {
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
                            // (the 6 bytes of a low surrogate's escape in
                            // the window: `pos` may go back to `save`)
                            let cp = if (0xD800..0xDC00).contains(&hi)
                                && self.ensure(6)
                                && self.buf[self.pos..self.end].starts_with(b"\\u")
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
                            } else if (0xD800..0xDC00).contains(&hi)
                                && self.ensure(2)
                                && self.buf[self.pos..self.end].starts_with(b"\\u")
                            {
                                // `\uD83D\u` and fewer than 4 bytes: the
                                // escape is invalid
                                self.pos += 2;
                                self.hex4()?;
                                hi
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
                    self.text
                        .extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                _ => return Err(self.err("invalid control character")),
            }
        }
    }

    /// Takes the byte at `pos` into `text`.
    fn take(&mut self) {
        self.text.push(self.buf[self.pos]);
        self.pos += 1;
    }

    fn digits(&mut self) {
        while let Some(b'0'..=b'9') = self.peek() {
            self.take();
        }
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        self.text.clear();
        if self.peek() == Some(b'-') {
            self.take();
        }
        match self.peek() {
            Some(b'0') => self.take(),
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.err("expecting value")),
        }
        let mut is_int = true;
        if self.peek() == Some(b'.') {
            is_int = false;
            self.take();
            let d = self.text.len();
            self.digits();
            if d == self.text.len() {
                return Err(self.err("invalid number"));
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            is_int = false;
            self.take();
            if let Some(b'+' | b'-') = self.peek() {
                self.take();
            }
            let d = self.text.len();
            self.digits();
            if d == self.text.len() {
                return Err(self.err("invalid number"));
            }
        }
        let text = std::str::from_utf8(&self.text).expect("ASCII number");
        if is_int && let Ok(i) = text.parse::<i64>() {
            return Ok(Json::Int(i));
        }
        let f: Box<str> = text.into();
        self.charge(f.len() + BLOCK)?;
        Ok(Json::Float(f))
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
    fn values_stay_small() {
        // 16 bytes on armv7, 32 on x86-64 (48 and 72 when a map held its
        // hash index inline)
        assert!(std::mem::size_of::<Json>() <= 4 * std::mem::size_of::<usize>());
        assert!(std::mem::size_of::<Key>() <= std::mem::size_of::<String>());
    }

    #[test]
    fn parsed_values_are_bounded() {
        // SEC-6: values far denser than their text are refused at the
        // limit, whatever their shape
        let zeros = format!("[{}0]", "0,".repeat(100_000));
        let arrays = format!("[{}[0]]", "[0],".repeat(40_000));
        let objects = format!("[{}{{}}]", r#"{"a": 0},"#.repeat(20_000));
        let keys = (0..40_000).fold(String::new(), |mut s, i| {
            let _ = write!(s, r#""{i}": 0,"#);
            s
        });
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

    thread_local! {
        /// Every name hashes to 0 in [`Index::hash`]: the collision path.
        pub(super) static ALL_COLLIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Inserts, looks up and removes members across the small and the
    /// indexed forms of a map, holes and compaction included.
    fn exercise_map() {
        let mut m = Map::new();
        for i in 0..LINEAR_MAX {
            m.insert(format!("k{i}"), Json::Int(i64::try_from(i).unwrap()));
        }
        assert!(m.index.is_none());
        m.insert("a long name past the inline length", Json::Null);
        assert!(m.index.is_some());
        assert_eq!(m.len(), LINEAR_MAX + 1);
        for i in LINEAR_MAX..200 {
            m.insert(format!("k{i}"), Json::Int(i64::try_from(i).unwrap()));
        }
        assert_eq!(m.insert("k5", Json::Bool(true)), Some(Json::Int(5)));
        assert_eq!(m.keys().nth(5), Some("k5"));
        for i in (0..200).filter(|i| i % 10 != 0) {
            assert!(m.remove(&format!("k{i}")).is_some());
            assert!(!m.contains_key(&format!("k{i}")));
        }
        // compacted on the way: 20 left of 201
        assert_eq!(m.len(), 21);
        for i in (0..200).step_by(10) {
            assert_eq!(m.get(&format!("k{i}")), Some(&Json::Int(i)));
        }
        assert_eq!(
            m.get("a long name past the inline length"),
            Some(&Json::Null)
        );
        for i in (0..140).step_by(10) {
            m.remove(&format!("k{i}"));
        }
        m.remove("a long name past the inline length");
        assert_eq!(m.len(), 6);
        assert_eq!(
            m.keys().collect::<Vec<_>>(),
            ["k140", "k150", "k160", "k170", "k180", "k190"]
        );
        assert!(m.remove("k150").is_some());
        assert_eq!(m.get("k190"), Some(&Json::Int(190)));
        m.insert("k150", Json::Int(-1));
        assert_eq!(m.keys().last(), Some("k150"));
        let again: Map = m.clone().into_entries().collect();
        assert_eq!(again, m);
    }

    #[test]
    fn maps_small_and_indexed() {
        exercise_map();
    }

    #[test]
    fn maps_with_colliding_names() {
        ALL_COLLIDE.with(|c| c.set(true));
        exercise_map();
        // a document with a repeated name in a large object
        let keys = (0..20).fold(String::new(), |mut s, i| {
            let _ = write!(s, r#""n{i}": {i}, "#);
            s
        });
        let v = parse(format!(r#"{{{keys}"n3": "x"}}"#).as_bytes()).unwrap();
        let m = v.as_obj().unwrap();
        assert_eq!(m.len(), 20);
        assert_eq!(m.keys().nth(3), Some("n3"));
        assert_eq!(m.get("n3"), Some(&Json::from("x")));
        assert_eq!(m.get("n19"), Some(&Json::Int(19)));
        large_objects_and_arrays();
        ALL_COLLIDE.with(|c| c.set(false));
    }

    /// Objects and arrays past [`LARGE_LIST`] members keep their list:
    /// the same values, a repeated name at its first position.
    fn large_objects_and_arrays() {
        let n = LARGE_LIST + 100;
        let keys = (0..n).fold(String::new(), |mut s, i| {
            let _ = write!(s, r#""n{i}": [{i}, {i}], "#);
            s
        });
        let items = (0..n).fold(String::new(), |mut s, i| {
            let _ = write!(s, "{i}, ");
            s
        });
        let text = format!(r#"{{{keys}"n7": "x", "a": [{items}0]}}"#);
        for v in [
            parse(text.as_bytes()).unwrap(),
            trickled(text.as_bytes()).unwrap(),
        ] {
            let m = v.as_obj().unwrap();
            assert_eq!(m.len(), n + 1);
            assert_eq!(m.keys().nth(7), Some("n7"));
            assert_eq!(m.get("n7"), Some(&Json::from("x")));
            assert_eq!(
                m.get("n1000"),
                Some(&Json::Arr(vec![Json::Int(1000), Json::Int(1000)]))
            );
            assert_eq!(m.get("a").unwrap().as_arr().unwrap().len(), n + 1);
            let mut m = m.clone();
            assert_eq!(m.remove("n7"), Some(Json::from("x")));
            assert!(!m.contains_key("n7"));
            m.insert("n7", Json::Null);
            assert_eq!(m.keys().last(), Some("n7"));
            assert_eq!(
                to_python_string(&v),
                text.replacen(r#""n7": [7, 7], "#, r#""n7": "x", "#, 1)
                    .replace(r#", "n7": "x", "a""#, r#", "a""#)
            );
        }
    }

    #[test]
    fn large_lists_are_kept() {
        large_objects_and_arrays();
    }

    /// Yields one byte per read: every refill of the window is exercised.
    struct Trickle<'a>(&'a [u8]);

    impl std::io::Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let Some((first, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            buf[0] = *first;
            self.0 = rest;
            Ok(1)
        }
    }

    fn trickled(doc: &[u8]) -> Result<Json, JsonError> {
        match parse_reader(&mut Trickle(doc), Keep::All) {
            Ok(v) => Ok(v),
            Err(ReadError::Json(e)) => Err(e),
            Err(ReadError::Io(e)) => panic!("{e}"),
        }
    }

    #[test]
    fn reading_as_a_stream_gives_the_same_values_and_errors() {
        let long = format!(
            r#"{{"{}": "{}\u00e9"}}"#,
            "k".repeat(WINDOW),
            "v".repeat(WINDOW * 2)
        );
        let docs: Vec<&[u8]> = vec![
            br#"{"b": 1, "a": [true, null, "x"], "c": {"z": -2, "y": 1.5e3}}"#,
            br#"{"k": "\ud83d\ude00\u00e9", "a": 1, "k": 2}"#,
            br#"["\ud83d\u0041", "\ud83d", "\ud83d\u00", "\ud83dx"]"#,
            br#""\ud83d\u12""#,
            b"[18446744073709551616, -9223372036854775808, -0.5e-3, 1E+2]",
            b"",
            b"{",
            b"[1,]",
            b"{\"a\" 1}",
            b"01",
            b"1.",
            b"1e",
            b"-",
            b"tru",
            b"nul",
            b"\"\\u12",
            b"\"\\x\"",
            b"\"abc",
            b"NaN",
            b"\"\x01\"",
            b"\"\xff\"",
            b"{} x",
            b"\xef\xbb\xbf{}",
            b" \n\t{} \r\n",
            long.as_bytes(),
        ];
        for doc in docs {
            let whole = parse(doc);
            assert_eq!(trickled(doc), whole, "{:?}", String::from_utf8_lossy(doc));
        }
        assert_eq!(
            parse(br#""\ud83d\u0041""#).unwrap(),
            Json::from("\u{FFFD}A")
        );
        let db = db_like(300);
        assert_eq!(trickled(&db), parse(&db));
    }

    /// Fails after `ok` bytes.
    struct Failing<'a> {
        data: &'a [u8],
        ok: usize,
    }

    impl std::io::Read for Failing<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.ok == 0 {
                return Err(std::io::Error::other("broken"));
            }
            let n = buf.len().min(self.ok).min(self.data.len());
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            self.ok -= n;
            Ok(n)
        }
    }

    #[test]
    fn read_errors_win_over_the_document() {
        // a complete document, then the error (a zip member's CRC)
        let e = parse_reader(&mut Failing { data: b"{}", ok: 2 }, Keep::All).unwrap_err();
        assert_eq!(e.to_string(), "broken");
        // an invalid document, then the error further on
        let e = parse_reader(
            &mut Failing {
                data: b"{] and more",
                ok: 11,
            },
            Keep::All,
        )
        .unwrap_err();
        assert_eq!(e.to_string(), "broken");
        let e = parse_reader(&mut &b"{]"[..], Keep::All).unwrap_err();
        assert_eq!(
            e.to_string(),
            "invalid JSON at byte 1: expecting property name"
        );
    }

    #[test]
    fn stores_keep_their_files_hashes_alone() {
        let store = br#"{"dbs": {"a": {"files": {"x": {"hash": "1", "size": 2, "tags": [1], "hash": "3"}, "y": "odd", "z": {"size": 4}}, "folders": {"f": {"tags": [1]}}, "external": {"drive": {"files": {"x": {"hash": "1", "size": 2}}}}, "zips": {"z": {"description": "d", "files": {"q": {"hash": "h", "size": 1}}}}}}, "db_fingerprints": {"a": {"hash": "h", "size": 1}}, "files": {"top": {"size": 1}}}"#;
        let kept = parse_reader(&mut &store[..], Keep::StoreFileHashes).unwrap();
        let whole = parse(store).unwrap();
        let want = br#"{"dbs": {"a": {"files": {"x": {"hash": "3"}, "y": "odd", "z": {}}, "folders": {"f": {"tags": [1]}}, "external": {"drive": {"files": {"x": {"hash": "1", "size": 2}}}}, "zips": {"z": {"description": "d", "files": {"q": {"hash": "h", "size": 1}}}}}}, "db_fingerprints": {"a": {"hash": "h", "size": 1}}, "files": {"top": {"size": 1}}}"#;
        assert_eq!(kept, parse(want).unwrap());
        assert_eq!(to_python_string(&kept), String::from_utf8_lossy(want));
        assert_ne!(kept, whole);
        // the dropped members count against the limit as if kept
        for max in [64, 256, 1024, 2048] {
            let k = parse_reader_max(&mut &store[..], max, Keep::StoreFileHashes);
            let w = parse_reader_max(&mut &store[..], max, Keep::All);
            match (k, w) {
                (Ok(_), Ok(_)) => {}
                (Err(ReadError::Json(a)), Err(ReadError::Json(b))) => assert_eq!(a, b),
                (k, w) => panic!("{max}: {k:?} / {w:?}"),
            }
        }
        // an invalid dropped member fails the document
        assert!(
            parse_reader(
                &mut &br#"{"dbs": {"a": {"files": {"x": {"size": 01}}}}}"#[..],
                Keep::StoreFileHashes
            )
            .is_err()
        );
    }
}
