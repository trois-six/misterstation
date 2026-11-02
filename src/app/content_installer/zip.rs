//! The part of a zip reader the content installer needs (Batocera's
//! `ApiSystem::unzipFile` on miniz): the central directory, then every
//! member streamed to its file, inflated while read, its CRC-32 checked.
//!
//! The archives are GitHub's `archive/<branch>.zip` downloads: stored or
//! deflated members, no encryption, under 4 GiB, one top folder. Members
//! are written through one 64 KiB buffer and the inflater's 32 KiB
//! window, whatever the archive's size.
//!
//! Safety (Batocera extracts what the archive says): member paths are
//! kept below the destination (`..`, `.` and empty components dropped, no
//! absolute path), symbolic links are skipped, and the extracted size is
//! known before anything is written ([`Archive::total_size`]), so the
//! caller checks the free space first.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};

/// `End of central directory record` signature.
const EOCD_SIG: u32 = 0x0605_4b50;
/// `Central directory file header` signature.
const CDIR_SIG: u32 = 0x0201_4b50;
/// `Local file header` signature.
const LOCAL_SIG: u32 = 0x0403_4b50;
/// Size of the end-of-central-directory record without its comment.
const EOCD_LEN: usize = 22;
/// The largest central directory read (a theme's is well under 1 MiB).
const MAX_CENTRAL_DIRECTORY: u64 = 32 * 1024 * 1024;
/// The copy buffer.
const BUFFER_SIZE: usize = 64 * 1024;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("zip: {msg}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// One member of the central directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name as stored (`/` separators, folders end with `/`).
    pub name: String,
    method: u16,
    crc: u32,
    compressed_size: u64,
    pub size: u64,
    header_offset: u64,
    /// Made on Unix with the `S_IFLNK` type in its external attributes.
    symlink: bool,
}

impl Entry {
    /// A folder.
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

/// An open archive: its members, in central directory order.
pub struct Archive {
    reader: BufReader<File>,
    pub entries: Vec<Entry>,
}

impl Archive {
    /// Reads the central directory of `path`.
    pub fn open(path: &str) -> io::Result<Self> {
        let mut reader = BufReader::with_capacity(BUFFER_SIZE, File::open(path)?);
        let len = reader.seek(SeekFrom::End(0))?;
        // the EOCD record sits in the last 22 + 65535 bytes (comment)
        let tail_len = len.min((EOCD_LEN + 0xFFFF) as u64);
        reader.seek(SeekFrom::Start(len - tail_len))?;
        let mut tail = vec![0u8; tail_len as usize];
        reader.read_exact(&mut tail)?;
        let eocd = (0..=tail.len().saturating_sub(EOCD_LEN))
            .rev()
            .find(|&i| i + EOCD_LEN <= tail.len() && u32_at(&tail, i) == EOCD_SIG)
            .ok_or_else(|| bad("no end of central directory"))?;
        let e = &tail[eocd..];
        let count = usize::from(u16_at(e, 10));
        let cd_size = u64::from(u32_at(e, 12));
        let cd_offset = u64::from(u32_at(e, 16));
        drop(tail);
        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            return Err(bad("zip64 archives are not supported"));
        }
        if cd_offset + cd_size > len || cd_size > MAX_CENTRAL_DIRECTORY {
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
            let made_by_unix = cd[p + 5] == 3;
            let flags = u16_at(&cd, p + 8);
            let method = u16_at(&cd, p + 10);
            let crc = u32_at(&cd, p + 16);
            let compressed_size = u64::from(u32_at(&cd, p + 20));
            let size = u64::from(u32_at(&cd, p + 24));
            let name_len = usize::from(u16_at(&cd, p + 28));
            let extra_len = usize::from(u16_at(&cd, p + 30));
            let comment_len = usize::from(u16_at(&cd, p + 32));
            let external = u32_at(&cd, p + 38);
            let header_offset = u64::from(u32_at(&cd, p + 42));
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
            let name = String::from_utf8_lossy(&cd[p + 46..p + 46 + name_len]).into_owned();
            entries.push(Entry {
                name,
                method,
                crc,
                compressed_size,
                size,
                header_offset,
                symlink: made_by_unix && (external >> 16) & 0o170_000 == 0o120_000,
            });
            p = end;
        }
        Ok(Self { reader, entries })
    }

    /// The size of the extracted files.
    pub fn total_size(&self) -> u64 {
        self.entries.iter().map(|e| e.size).sum()
    }

    /// Extracts every member below `dest` (created when missing), calling
    /// `progress(bytes written, total)` after each file. Returns the
    /// bytes written.
    pub fn extract_all(
        &mut self,
        dest: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> io::Result<u64> {
        let total = self.total_size();
        let mut written = 0u64;
        let mut buf = vec![0u8; BUFFER_SIZE];
        std::fs::create_dir_all(dest)?;
        for index in 0..self.entries.len() {
            let entry = self.entries[index].clone();
            let Some(relative) = sanitize_member_path(&entry.name) else {
                continue;
            };
            if entry.symlink {
                log::warn!("ContentInstaller: symbolic link {} skipped", entry.name);
                continue;
            }
            let path = format!("{dest}/{relative}");
            if entry.is_dir() {
                std::fs::create_dir_all(&path)?;
                continue;
            }
            if let Some(parent) = std::path::Path::new(&path).parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&path)?;
            let mut reader = self.open_entry(&entry)?;
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                written += n as u64;
            }
            progress(written, total);
        }
        Ok(written)
    }

    /// A reader of `entry`'s content, inflated, its CRC-32 checked at the
    /// end.
    fn open_entry(&mut self, entry: &Entry) -> io::Result<EntryReader<'_>> {
        self.reader.seek(SeekFrom::Start(entry.header_offset))?;
        let mut h = [0u8; 30];
        self.reader.read_exact(&mut h)?;
        if u32_at(&h, 0) != LOCAL_SIG {
            return Err(bad("bad local header"));
        }
        let skip = i64::from(u16_at(&h, 26)) + i64::from(u16_at(&h, 28));
        self.reader.seek_relative(skip)?;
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
}

/// A member's path below the extraction folder, `None` when nothing is
/// left (`..`, `.`, empty and absolute components are dropped).
pub fn sanitize_member_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

enum Inner<'a> {
    Stored(io::Take<&'a mut BufReader<File>>),
    Deflated(Box<flate2::read::DeflateDecoder<io::Take<&'a mut BufReader<File>>>>),
}

/// See [`Archive::open_entry`].
struct EntryReader<'a> {
    inner: Inner<'a>,
    hasher: crc32fast::Hasher,
    remaining: u64,
    expected_crc: u32,
}

impl Read for EntryReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let max = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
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

/// Builds zip archives for the tests.
#[cfg(test)]
pub(crate) mod test_zip {
    use std::io::Write;

    use super::{CDIR_SIG, EOCD_SIG, LOCAL_SIG};

    /// A member: name, data, deflated, Unix mode (0: made on MS-DOS).
    pub struct Member<'a> {
        pub name: &'a str,
        pub data: &'a [u8],
        pub deflate: bool,
        pub mode: u32,
    }

    impl<'a> Member<'a> {
        pub fn file(name: &'a str, data: &'a [u8]) -> Self {
            Self {
                name,
                data,
                deflate: true,
                mode: 0,
            }
        }
    }

    /// The bytes of a zip holding `members`, with a comment like GitHub's.
    pub fn build(members: &[Member<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for m in members {
            let crc = crc32fast::hash(m.data);
            let body = if m.deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(m.data).unwrap();
                e.finish().unwrap()
            } else {
                m.data.to_vec()
            };
            let method: u16 = if m.deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x800u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(m.name.as_bytes());
            out.extend_from_slice(&body);

            central.extend_from_slice(&CDIR_SIG.to_le_bytes());
            let made_by: u16 = if m.mode != 0 { 0x0314 } else { 0x0014 };
            central.extend_from_slice(&made_by.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x800u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(m.mode << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(m.name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        let comment = b"0123456789abcdef0123456789abcdef01234567";
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        out.extend_from_slice(comment);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_zip::{Member, build};
    use super::*;

    fn archive(dir: &tempfile::TempDir, members: &[Member<'_>]) -> String {
        let path = dir.path().join("a.zip");
        std::fs::write(&path, build(members)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn extracts_stored_and_deflated_members_below_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![b'x'; 200_000];
        let zip = archive(
            &dir,
            &[
                Member {
                    name: "repo-master/",
                    data: b"",
                    deflate: false,
                    mode: 0,
                },
                Member::file("repo-master/theme.xml", b"<theme/>"),
                Member {
                    name: "repo-master/art/big.bin",
                    data: &big,
                    deflate: false,
                    mode: 0,
                },
                Member::file("../../escape.txt", b"no"),
                Member::file("/abs/x.txt", b"abs"),
            ],
        );
        let mut a = Archive::open(&zip).unwrap();
        assert_eq!(a.entries.len(), 5);
        assert_eq!(a.total_size(), 8 + 200_000 + 2 + 3);
        let dest = dir.path().join("out");
        let dest = dest.to_str().unwrap();
        let mut calls = Vec::new();
        let written = a.extract_all(dest, &mut |w, t| calls.push((w, t))).unwrap();
        assert_eq!(written, a.total_size());
        assert_eq!(calls.last(), Some(&(written, written)));
        assert_eq!(
            std::fs::read(format!("{dest}/repo-master/theme.xml")).unwrap(),
            b"<theme/>"
        );
        assert_eq!(
            std::fs::read(format!("{dest}/repo-master/art/big.bin")).unwrap(),
            big
        );
        // kept inside the destination
        assert_eq!(std::fs::read(format!("{dest}/escape.txt")).unwrap(), b"no");
        assert_eq!(std::fs::read(format!("{dest}/abs/x.txt")).unwrap(), b"abs");
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn symbolic_links_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let zip = archive(
            &dir,
            &[
                Member {
                    name: "t/link",
                    data: b"/etc/passwd",
                    deflate: false,
                    mode: 0o120_777,
                },
                Member {
                    name: "t/file",
                    data: b"ok",
                    deflate: true,
                    mode: 0o100_644,
                },
            ],
        );
        let mut a = Archive::open(&zip).unwrap();
        let dest = dir.path().join("out");
        a.extract_all(dest.to_str().unwrap(), &mut |_, _| {})
            .unwrap();
        assert!(!dest.join("t/link").exists());
        assert_eq!(std::fs::read(dest.join("t/file")).unwrap(), b"ok");
    }

    #[test]
    fn corrupt_archives_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.zip");
        std::fs::write(&path, b"not a zip at all").unwrap();
        assert!(Archive::open(path.to_str().unwrap()).is_err());

        // a CRC mismatch is an error, not a silently wrong file
        let mut bytes = build(&[Member {
            name: "f",
            data: b"hello",
            deflate: false,
            mode: 0,
        }]);
        let at = 30 + 1; // the stored data, after the local header and name
        bytes[at] = b'X';
        std::fs::write(&path, bytes).unwrap();
        let mut a = Archive::open(path.to_str().unwrap()).unwrap();
        let out = dir.path().join("out");
        assert!(
            a.extract_all(out.to_str().unwrap(), &mut |_, _| {})
                .is_err()
        );
    }

    #[test]
    fn member_paths_are_sanitized() {
        assert_eq!(sanitize_member_path("a/b/c"), Some("a/b/c".to_owned()));
        assert_eq!(sanitize_member_path("./a//b/"), Some("a/b".to_owned()));
        assert_eq!(sanitize_member_path("../../a"), Some("a".to_owned()));
        assert_eq!(sanitize_member_path("a\\..\\b"), Some("a/b".to_owned()));
        assert_eq!(sanitize_member_path("/"), None);
        assert_eq!(sanitize_member_path(".."), None);
    }
}
