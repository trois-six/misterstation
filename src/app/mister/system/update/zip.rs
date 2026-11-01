//! A minimal zip reader for Downloader's archives.
//!
//! Downloader's databases are published as `db.json.zip` (one JSON entry),
//! its archive summaries as `*_summary.json.zip`, and its archives
//! (cheats, palettes, MRA alternatives...) as zip files whose members are
//! extracted one by one or all at once. All of them are plain zip files:
//! stored or deflated members, no encryption, under 4 GiB. That needs only
//! the central directory and a member reader, about what
//! `app::hasher`'s private reader does; the `zip` crate would add about
//! 90 KB of ARM code (study, "Dependencies").
//!
//! Members are inflated with `flate2` (already linked, pure Rust backend)
//! while being read, so an archive of any size costs one 64 KiB buffer and
//! the inflater's 32 KiB window; each member's CRC-32 is checked at its
//! end.

use std::io::{self, Read, Seek, SeekFrom};

/// One member of the central directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The member name as stored (`/` separators, directories end with `/`).
    pub name: String,
    method: u16,
    crc: u32,
    compressed_size: u64,
    pub size: u64,
    header_offset: u64,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

/// An open archive: its members, in central directory order.
pub struct Archive<R> {
    reader: R,
    pub entries: Vec<Entry>,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("zip: {msg}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

const EOCD_SIG: u32 = 0x0605_4b50;
const CDIR_SIG: u32 = 0x0201_4b50;
const LOCAL_SIG: u32 = 0x0403_4b50;
/// Size of the end-of-central-directory record without its comment.
const EOCD_LEN: usize = 22;

impl<R: Read + Seek> Archive<R> {
    /// Reads the central directory of `reader`.
    pub fn open(mut reader: R) -> io::Result<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        // the EOCD record sits in the last 22 + 65535 bytes (comment)
        let tail_len = len.min((EOCD_LEN + 0xFFFF) as u64);
        reader.seek(SeekFrom::Start(len - tail_len))?;
        let mut tail = vec![0u8; tail_len as usize];
        reader.read_exact(&mut tail)?;
        let eocd = (0..=tail.len().saturating_sub(EOCD_LEN))
            .rev()
            .find(|&i| u32_at(&tail, i) == EOCD_SIG)
            .ok_or_else(|| bad("no end of central directory"))?;
        let e = &tail[eocd..];
        let count = u16_at(e, 10) as usize;
        let cd_size = u32_at(e, 12) as u64;
        let cd_offset = u32_at(e, 16) as u64;
        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            return Err(bad("zip64 archives are not supported"));
        }
        if cd_offset + cd_size > len {
            return Err(bad("central directory out of bounds"));
        }
        reader.seek(SeekFrom::Start(cd_offset))?;
        let mut cd = vec![0u8; cd_size as usize];
        reader.read_exact(&mut cd)?;
        let mut entries = Vec::with_capacity(count);
        let mut p = 0usize;
        for _ in 0..count {
            if p + 46 > cd.len() || u32_at(&cd, p) != CDIR_SIG {
                return Err(bad("bad central directory entry"));
            }
            let flags = u16_at(&cd, p + 8);
            let method = u16_at(&cd, p + 10);
            let crc = u32_at(&cd, p + 16);
            let compressed_size = u32_at(&cd, p + 20) as u64;
            let size = u32_at(&cd, p + 24) as u64;
            let name_len = u16_at(&cd, p + 28) as usize;
            let extra_len = u16_at(&cd, p + 30) as usize;
            let comment_len = u16_at(&cd, p + 32) as usize;
            let header_offset = u32_at(&cd, p + 42) as u64;
            let end = p + 46 + name_len + extra_len + comment_len;
            if end > cd.len() {
                return Err(bad("bad central directory entry"));
            }
            if flags & 1 != 0 {
                return Err(bad("encrypted members are not supported"));
            }
            if compressed_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || header_offset == 0xFFFF_FFFF
            {
                return Err(bad("zip64 members are not supported"));
            }
            let raw_name = &cd[p + 46..p + 46 + name_len];
            // bit 11: UTF-8 names; otherwise CP437, which Python's zipfile
            // decodes as such (ASCII names are the same in both)
            let name = if flags & 0x800 != 0 {
                String::from_utf8_lossy(raw_name).into_owned()
            } else {
                raw_name.iter().map(|&b| cp437(b)).collect()
            };
            entries.push(Entry {
                name,
                method,
                crc,
                compressed_size,
                size,
                header_offset,
            });
            p = end;
        }
        Ok(Self { reader, entries })
    }

    /// The members' names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// A reader of member `index`'s content, inflated, its CRC-32 checked
    /// when the end is reached.
    pub fn open_entry(&mut self, index: usize) -> io::Result<EntryReader<'_, R>> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| bad("no such member"))?
            .clone();
        self.reader.seek(SeekFrom::Start(entry.header_offset))?;
        let mut h = [0u8; 30];
        self.reader.read_exact(&mut h)?;
        if u32_at(&h, 0) != LOCAL_SIG {
            return Err(bad("bad local header"));
        }
        let skip = u16_at(&h, 26) as i64 + u16_at(&h, 28) as i64;
        self.reader.seek(SeekFrom::Current(skip))?;
        let raw = (&mut self.reader).take(entry.compressed_size);
        let inner = match entry.method {
            0 => Inner::Stored(raw),
            8 => Inner::Deflated(Box::new(flate2::read::DeflateDecoder::new(raw))),
            m => return Err(bad(&format!("compression method {m} is not supported"))),
        };
        Ok(EntryReader {
            inner,
            hasher: crc32fast::Hasher::new(),
            remaining: entry.size,
            expected_crc: entry.crc,
        })
    }

    /// The index of the member called `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }
}

/// CP437 to Unicode, for names without the UTF-8 flag.
fn cp437(b: u8) -> char {
    const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    if b < 0x80 {
        b as char
    } else {
        HIGH.chars().nth((b - 0x80) as usize).unwrap_or('?')
    }
}

enum Inner<'a, R: Read> {
    Stored(io::Take<&'a mut R>),
    Deflated(Box<flate2::read::DeflateDecoder<io::Take<&'a mut R>>>),
}

/// See [`Archive::open_entry`].
pub struct EntryReader<'a, R: Read> {
    inner: Inner<'a, R>,
    hasher: crc32fast::Hasher,
    remaining: u64,
    expected_crc: u32,
}

impl<R: Read> Read for EntryReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let max = buf
            .len()
            .min(self.remaining.min(usize::MAX as u64) as usize);
        let n = match &mut self.inner {
            Inner::Stored(r) => r.read(&mut buf[..max])?,
            Inner::Deflated(r) => r.read(&mut buf[..max])?,
        };
        if n == 0 {
            return Err(bad("member is truncated"));
        }
        self.hasher.update(&buf[..n]);
        self.remaining -= n as u64;
        if self.remaining == 0 && self.hasher.clone().finalize() != self.expected_crc {
            return Err(bad("CRC-32 mismatch"));
        }
        Ok(n)
    }
}

/// Reads the single JSON member of a `*.json.zip` (Downloader refuses a
/// zipped JSON with more than one member).
pub fn read_single_member<R: Read + Seek>(reader: R) -> io::Result<Vec<u8>> {
    let mut archive = Archive::open(reader)?;
    if archive.entries.len() != 1 {
        return Err(bad(&format!(
            "Could not load zipped json, because it has {} elements!",
            archive.entries.len()
        )));
    }
    let mut out = Vec::with_capacity(archive.entries[0].size.min(64 << 20) as usize);
    archive.open_entry(0)?.read_to_end(&mut out)?;
    Ok(out)
}

/// Python's `ZipFile._extract_member` path sanitizing: the member's path
/// below the extraction folder, `None` when nothing is left (`..`, `.`,
/// empty and drive components are dropped).
pub fn sanitize_member_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name
        .split('/')
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    /// Builds a zip in memory: `(name, data, deflate)` members.
    pub(crate) fn build_zip(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in members {
            let crc = crc32fast::hash(data);
            let body = if *deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x800u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);
            central.extend_from_slice(&CDIR_SIG.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x800u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn reads_stored_and_deflated_members() {
        let big = vec![b'x'; 200_000];
        let z = build_zip(&[
            ("a.txt", b"hello", false),
            ("dir/b.bin", &big, true),
            ("dir/", b"", false),
        ]);
        let mut a = Archive::open(Cursor::new(z)).unwrap();
        assert_eq!(
            a.names().collect::<Vec<_>>(),
            ["a.txt", "dir/b.bin", "dir/"]
        );
        assert!(a.entries[2].is_dir());
        let mut s = String::new();
        a.open_entry(0).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello");
        let mut v = Vec::new();
        a.open_entry(1).unwrap().read_to_end(&mut v).unwrap();
        assert_eq!(v, big);
        assert_eq!(a.find("dir/b.bin"), Some(1));
    }

    #[test]
    fn detects_corruption() {
        let mut z = build_zip(&[("a.txt", b"hello world", false)]);
        // flip a byte of the stored data
        let pos = z.windows(5).position(|w| w == b"hello").unwrap();
        z[pos] = b'j';
        let mut a = Archive::open(Cursor::new(z)).unwrap();
        let mut v = Vec::new();
        assert!(a.open_entry(0).unwrap().read_to_end(&mut v).is_err());
        assert!(Archive::open(Cursor::new(b"not a zip".to_vec())).is_err());
    }

    #[test]
    fn single_member_json() {
        let z = build_zip(&[("db.json", br#"{"a": 1}"#, true)]);
        assert_eq!(read_single_member(Cursor::new(z)).unwrap(), br#"{"a": 1}"#);
        let z = build_zip(&[("a", b"", false), ("b", b"", false)]);
        assert!(read_single_member(Cursor::new(z)).is_err());
    }

    #[test]
    fn sanitizes_member_paths_like_python() {
        assert_eq!(sanitize_member_path("a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(
            sanitize_member_path("/etc/../passwd").as_deref(),
            Some("etc/passwd")
        );
        assert_eq!(sanitize_member_path("./x//y/").as_deref(), Some("x/y"));
        assert_eq!(sanitize_member_path("../.."), None);
    }
}
