//! A reader of libretro's `.rdb` databases (MiSTerStation addition, for
//! the Libretro scraper): RetroArch's `libretrodb` format, re-implemented
//! from the files themselves (no RetroArch code).
//!
//! A database is `RARCHDB\0`, the offset of its metadata (8 bytes, big
//! endian), then one `MessagePack` map per record, a `MessagePack` `nil`, and
//! at that offset the metadata, a map whose `count` is the number of
//! records. A record's members are text (`name`, `description`,
//! `publisher`, `developer`, `genre`...), numbers (`releaseyear`,
//! `releasemonth`, `users`, `size`) and binary hashes (`crc` on 4 bytes,
//! `md5`, `sha1`). Some records carry only a hash and metadata from
//! another catalogue (genre, players): they complete the named record of
//! the same CRC.
//!
//! Only the `MessagePack` the databases use is read: maps, arrays, text,
//! binary, integers, booleans, floats and `nil`; extensions are skipped.
//! A malformed or truncated database is an error, never an empty one.
//! Nesting is bounded ([`MAX_DEPTH`]): a crafted file cannot exhaust the
//! stack.

/// The databases' magic.
const MAGIC: &[u8; 8] = b"RARCHDB\0";

/// The deepest nesting read (the records are flat maps).
const MAX_DEPTH: usize = 16;

/// A `MessagePack` value, its text and binary borrowed from the file.
#[derive(Debug, Clone, PartialEq)]
enum Value<'a> {
    Nil,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(&'a [u8]),
    Bin(&'a [u8]),
    Array(Vec<Value<'a>>),
    Map(Vec<(Value<'a>, Value<'a>)>),
    /// An extension (skipped).
    Ext,
}

/// A cursor on the file.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

const TRUNCATED: &str = "truncated";

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or(TRUNCATED)?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn uint(&mut self, n: usize) -> Result<u64, String> {
        Ok(self
            .take(n)?
            .iter()
            .fold(0u64, |v, b| (v << 8) | u64::from(*b)))
    }

    fn len(&mut self, n: usize) -> Result<usize, String> {
        usize::try_from(self.uint(n)?).map_err(|_| TRUNCATED.to_owned())
    }

    fn sint(&mut self, n: usize) -> Result<i128, String> {
        let v = self.uint(n)?;
        let bits = n * 8;
        // sign-extend the `bits`-bit value
        let shift = 128 - bits;
        Ok((i128::from(v) << shift) >> shift)
    }

    fn value(&mut self, depth: usize) -> Result<Value<'a>, String> {
        if depth > MAX_DEPTH {
            return Err("nested too deep".to_owned());
        }
        let tag = self.take(1)?[0];
        Ok(match tag {
            0x00..=0x7f => Value::Int(i128::from(tag)),
            0x80..=0x8f => self.map(usize::from(tag & 0x0f), depth)?,
            0x90..=0x9f => self.array(usize::from(tag & 0x0f), depth)?,
            0xa0..=0xbf => Value::Str(self.take(usize::from(tag & 0x1f))?),
            0xc0 => Value::Nil,
            0xc2 => Value::Bool(false),
            0xc3 => Value::Bool(true),
            0xc4..=0xc6 => {
                let n = self.len(1 << (tag - 0xc4))?;
                Value::Bin(self.take(n)?)
            }
            0xc7..=0xc9 => {
                let n = self.len(1 << (tag - 0xc7))?;
                self.take(n + 1)?;
                Value::Ext
            }
            0xca => Value::Float(f64::from(f32::from_bits(
                u32::try_from(self.uint(4)?).unwrap_or(0),
            ))),
            0xcb => Value::Float(f64::from_bits(self.uint(8)?)),
            0xcc..=0xcf => Value::Int(i128::from(self.uint(1 << (tag - 0xcc))?)),
            0xd0..=0xd3 => Value::Int(self.sint(1 << (tag - 0xd0))?),
            0xd4..=0xd8 => {
                self.take(1 + (1 << (tag - 0xd4)))?;
                Value::Ext
            }
            0xd9..=0xdb => {
                let n = self.len(1 << (tag - 0xd9))?;
                Value::Str(self.take(n)?)
            }
            0xdc | 0xdd => {
                let n = self.len(if tag == 0xdc { 2 } else { 4 })?;
                self.array(n, depth)?
            }
            0xde | 0xdf => {
                let n = self.len(if tag == 0xde { 2 } else { 4 })?;
                self.map(n, depth)?
            }
            0xe0..=0xff => Value::Int(i128::from(i8::from_ne_bytes([tag]))),
            0xc1 => return Err("invalid MessagePack".to_owned()),
        })
    }

    fn array(&mut self, n: usize, depth: usize) -> Result<Value<'a>, String> {
        // (a lying count stops at the end of the file)
        let mut items = Vec::with_capacity(n.min(64));
        for _ in 0..n {
            items.push(self.value(depth + 1)?);
        }
        Ok(Value::Array(items))
    }

    fn map(&mut self, n: usize, depth: usize) -> Result<Value<'a>, String> {
        let mut items = Vec::with_capacity(n.min(64));
        for _ in 0..n {
            let key = self.value(depth + 1)?;
            let value = self.value(depth + 1)?;
            items.push((key, value));
        }
        Ok(Value::Map(items))
    }
}

/// A game of a database (the members the scraper uses).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// Its name (No-Intro's, Redump's...), the thumbnails' name too.
    pub name: Option<String>,
    pub description: Option<String>,
    pub publisher: Option<String>,
    pub developer: Option<String>,
    pub genre: Option<String>,
    /// `releaseyear`, `releasemonth`, `releaseday` (0: unknown).
    pub year: u32,
    pub month: u32,
    pub day: u32,
    /// `users`: the players.
    pub users: u32,
    pub crc: Option<u32>,
    pub size: Option<u64>,
}

impl Record {
    /// Fills what this record lacks from `other` (a hash-only record of
    /// the same CRC).
    pub fn complete_from(&mut self, other: &Self) {
        for (mine, theirs) in [
            (&mut self.description, &other.description),
            (&mut self.publisher, &other.publisher),
            (&mut self.developer, &other.developer),
            (&mut self.genre, &other.genre),
        ] {
            if mine.is_none() {
                mine.clone_from(theirs);
            }
        }
        if self.year == 0 {
            (self.year, self.month, self.day) = (other.year, other.month, other.day);
        }
        if self.users == 0 {
            self.users = other.users;
        }
    }
}

/// The text of a value, `None` when empty or not text.
fn text(value: &Value<'_>) -> Option<String> {
    match value {
        Value::Str(s) if !s.is_empty() => Some(String::from_utf8_lossy(s).into_owned()),
        _ => None,
    }
}

/// A non-negative integer value that fits `u32`, else 0.
fn number(value: &Value<'_>) -> u32 {
    match value {
        Value::Int(i) => u32::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

fn record(entries: &[(Value<'_>, Value<'_>)]) -> Record {
    let mut record = Record::default();
    for (key, value) in entries {
        let Value::Str(key) = key else {
            continue;
        };
        match *key {
            b"name" => record.name = text(value),
            b"description" => record.description = text(value),
            b"publisher" => record.publisher = text(value),
            b"developer" => record.developer = text(value),
            b"genre" => record.genre = text(value),
            b"releaseyear" => record.year = number(value),
            b"releasemonth" => record.month = number(value),
            b"releaseday" => record.day = number(value),
            b"users" => record.users = number(value),
            b"crc" => {
                if let Value::Bin(b) = value
                    && let Ok(crc) = <[u8; 4]>::try_from(*b)
                {
                    record.crc = Some(u32::from_be_bytes(crc));
                }
            }
            b"size" => {
                if let Value::Int(i) = value {
                    record.size = u64::try_from(*i).ok();
                }
            }
            _ => {}
        }
    }
    record
}

/// Reads a database.
///
/// # Errors
///
/// What is wrong with it (bad magic, truncated, a record that is not a
/// map, a record count that does not match).
pub fn parse(data: &[u8]) -> Result<Vec<Record>, String> {
    if data.len() < 17 || &data[..8] != MAGIC {
        return Err("not a libretro database".to_owned());
    }
    let offset = usize::try_from(u64::from_be_bytes(
        data[8..16].try_into().map_err(|_| TRUNCATED.to_owned())?,
    ))
    .map_err(|_| TRUNCATED.to_owned())?;
    if !(17..data.len()).contains(&offset) {
        return Err("bad metadata offset".to_owned());
    }
    let mut meta = Reader { data, pos: offset };
    let count = match meta.value(0)? {
        Value::Map(entries) => entries.iter().find_map(|(k, v)| match (k, v) {
            (Value::Str(b"count"), Value::Int(n)) => usize::try_from(*n).ok(),
            _ => None,
        }),
        _ => None,
    }
    .ok_or("no record count")?;

    let mut reader = Reader {
        data: &data[..offset],
        pos: 16,
    };
    let mut records = Vec::with_capacity(count.min(offset / 8));
    loop {
        match reader.value(0)? {
            Value::Nil => break,
            Value::Map(entries) => records.push(record(&entries)),
            _ => return Err("a record is not a map".to_owned()),
        }
    }
    if records.len() != count {
        return Err(format!(
            "{} records where the database says {count}",
            records.len()
        ));
    }
    Ok(records)
}

/// Tests: builds a database of `records`, each a list of members.
#[cfg(test)]
pub(crate) mod build {
    /// A member's value.
    pub(crate) enum V<'a> {
        S(&'a str),
        U(u64),
        B(&'a [u8]),
    }

    fn str_header(out: &mut Vec<u8>, len: usize) {
        if len < 32 {
            out.push(0xa0 | u8::try_from(len).unwrap());
        } else if len < 256 {
            out.extend([0xd9, u8::try_from(len).unwrap()]);
        } else {
            out.push(0xda);
            out.extend(u16::try_from(len).unwrap().to_be_bytes());
        }
    }

    fn value(out: &mut Vec<u8>, v: &V<'_>) {
        match v {
            V::S(s) => {
                str_header(out, s.len());
                out.extend(s.as_bytes());
            }
            V::U(n) if *n < 128 => out.push(u8::try_from(*n).unwrap()),
            V::U(n) => {
                out.push(0xcf);
                out.extend(n.to_be_bytes());
            }
            V::B(b) => {
                out.extend([0xc4, u8::try_from(b.len()).unwrap()]);
                out.extend(*b);
            }
        }
    }

    /// The database's bytes.
    pub(crate) fn rdb(records: &[&[(&str, V<'_>)]]) -> Vec<u8> {
        let mut out = b"RARCHDB\0".to_vec();
        out.extend([0u8; 8]);
        for members in records {
            out.push(0xde);
            out.extend(u16::try_from(members.len()).unwrap().to_be_bytes());
            for (key, v) in *members {
                value(&mut out, &V::S(key));
                value(&mut out, v);
            }
        }
        out.push(0xc0);
        let offset = out.len() as u64;
        out[8..16].copy_from_slice(&offset.to_be_bytes());
        out.push(0x81);
        value(&mut out, &V::S("count"));
        value(&mut out, &V::U(records.len() as u64));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::build::{V, rdb};
    use super::*;

    #[test]
    fn reads_records_and_count() {
        let data = rdb(&[
            &[
                ("name", V::S("Zero Racers (Japan, USA) (En)")),
                ("description", V::S("Zero Racers")),
                ("publisher", V::S("Nintendo")),
                ("releaseyear", V::U(1996)),
                ("releasemonth", V::U(3)),
                ("size", V::U(1_048_576)),
                ("crc", V::B(&[0x71, 0x55, 0x37, 0x96])),
            ],
            &[
                ("genre", V::S("Racing")),
                ("users", V::U(1)),
                ("crc", V::B(&[0x71, 0x55, 0x37, 0x96])),
            ],
        ]);
        let records = parse(&data).unwrap();
        assert_eq!(records.len(), 2);
        let r = &records[0];
        assert_eq!(r.name.as_deref(), Some("Zero Racers (Japan, USA) (En)"));
        assert_eq!(r.publisher.as_deref(), Some("Nintendo"));
        assert_eq!((r.year, r.month, r.day), (1996, 3, 0));
        assert_eq!(r.crc, Some(0x7155_3796));
        assert_eq!(r.size, Some(1_048_576));
        assert_eq!(records[1].name, None);
        assert_eq!(records[1].genre.as_deref(), Some("Racing"));

        let mut merged = records[0].clone();
        merged.complete_from(&records[1]);
        assert_eq!(merged.genre.as_deref(), Some("Racing"));
        assert_eq!(merged.users, 1);
        assert_eq!(merged.publisher.as_deref(), Some("Nintendo"));
    }

    #[test]
    fn every_messagepack_form_is_read() {
        let mut r = Reader {
            data: &[
                0x92, 0xd0, 0xfe, 0xcd, 0x01, 0x00, // [-2, 256]
                0xc3, 0xca, 0x3f, 0x80, 0x00, 0x00, // true, 1.0f32
                0xd4, 0x01, 0x02, // fixext 1
                0xc7, 0x01, 0x05, 0x09, // ext 8
                0xe0, // -32
                0x80, // {}
                0xdc, 0x00, 0x01, 0xa1, b'x', // array16 ["x"]
                0xc1,
            ],
            pos: 0,
        };
        assert_eq!(
            r.value(0).unwrap(),
            Value::Array(vec![Value::Int(-2), Value::Int(256)])
        );
        assert_eq!(r.value(0).unwrap(), Value::Bool(true));
        assert_eq!(r.value(0).unwrap(), Value::Float(1.0));
        assert_eq!(r.value(0).unwrap(), Value::Ext);
        assert_eq!(r.value(0).unwrap(), Value::Ext);
        assert_eq!(r.value(0).unwrap(), Value::Int(-32));
        assert_eq!(r.value(0).unwrap(), Value::Map(Vec::new()));
        assert_eq!(r.value(0).unwrap(), Value::Array(vec![Value::Str(b"x")]));
        assert!(r.value(0).is_err());
        // past the end
        assert!(r.value(0).is_err());
    }

    #[test]
    fn malformed_databases_are_errors() {
        assert!(parse(b"").is_err());
        assert!(parse(b"NOTARDB\0\0\0\0\0\0\0\0\x11\xc0").is_err());

        let good = rdb(&[&[("name", V::S("A"))]]);
        assert!(parse(&good).is_ok());

        // truncated: the metadata offset is past the end
        assert!(parse(&good[..good.len() - 4]).is_err());

        // a count that does not match
        let mut wrong = good.clone();
        let last = wrong.len() - 1;
        wrong[last] = 2;
        assert!(parse(&wrong).unwrap_err().contains("says 2"));

        // a record that is not a map
        let mut not_map = b"RARCHDB\0".to_vec();
        not_map.extend(19u64.to_be_bytes());
        not_map.extend([0x01, 0xc0, 0x00]);
        not_map.extend([0x81, 0xa5]);
        not_map.extend(b"count");
        not_map.push(0x01);
        assert!(parse(&not_map).is_err());

        // nested too deep: no stack exhaustion
        let mut deep = vec![0x91; 1000];
        deep.push(0xc0);
        let mut r = Reader {
            data: &deep,
            pos: 0,
        };
        assert!(r.value(0).unwrap_err().contains("deep"));
    }
}
