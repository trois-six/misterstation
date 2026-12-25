//! The library of the server as last synchronized: one file per system,
//! `library/<system>.lib` in the server's cache (Batocera: an XML file per
//! system, all of them kept in memory).
//!
//! Tens of thousands of games on a board with 500 MB shared with
//! Main_MiSTer: the records stay on the card. A file is written and read
//! one record at a time (`library_index`'s encoding, each record behind
//! its length), so a synchronization holds one page of games, the start
//! holds what the game lists show and nothing more, and a game's full
//! record (its files, its media) is looked up when it is downloaded.
//!
//! The file ends with a mark and the number of records: a truncated or
//! damaged file is seen and ignored, as if never synchronized.

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::media;
use crate::app::library_index::{Reader, Writer};

/// The first bytes of a file; its last byte is the format. A change of
/// [`Record`] or of the order of `media::ALL` changes it: the next
/// synchronization is then a full one.
pub const MAGIC: [u8; 8] = *b"MSROMM\x00\x02";
/// The length of the closing mark.
const END: u32 = u32::MAX;
/// The largest record read.
const MAX_RECORD: u32 = 4 * 1024 * 1024;

/// How the files of a game are laid out here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// One file in the system's folder.
    #[default]
    Single,
    /// The discs in a folder of the game's name, a playlist beside it.
    Playlist,
    /// The game is a folder (`<game>.pc`).
    Folder,
    /// A sheet and its tracks, in the system's folder.
    Sheet,
    /// MiSTer: the discs or the sheet and its tracks, in a folder of the
    /// game's name; the game is the first disc.
    Set,
    /// A playlist of the server, with the discs that are its games.
    Loose,
}

impl Kind {
    const ALL: [Self; 6] = [
        Self::Single,
        Self::Playlist,
        Self::Folder,
        Self::Sheet,
        Self::Set,
        Self::Loose,
    ];
}

/// A file of a multi-file game.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Part {
    pub id: u32,
    /// The game it belongs to when not this one (a [`Kind::Loose`]'s disc).
    pub rom_id: u32,
    pub size: u64,
    /// Inside the game's folder.
    pub path: String,
    /// Empty when unknown, or not the file's own.
    pub md5: String,
}

/// A media of a game on the server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Media {
    /// Its position in `media::ALL`.
    pub kind: u8,
    /// 0 when unknown.
    pub size: u64,
    pub url: String,
    /// The file's (`.mp4`), when the address does not end with it.
    pub extension: String,
}

/// A game of the server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    /// The game's file here, from the system's folder.
    pub file: String,
    pub rom_id: u32,
    /// The file to download (a [`Kind::Single`]), or the one launched.
    pub file_id: u32,
    pub platform_id: u32,
    /// The size of all its files.
    pub size: u64,
    /// Empty when unknown, or not the file's own (an archive's is its
    /// content's).
    pub md5: String,
    pub kind: Kind,
    /// The folder of the parts, from the system's folder.
    pub folder: String,
    pub parts: Vec<Part>,
    /// The paths of the discs, in the playlist's order.
    pub discs: Vec<String>,
    /// A disc a [`Kind::Loose`] playlist lists: not shown on its own.
    pub in_playlist: bool,
    pub media: Vec<Media>,
    pub cheevos_id: u32,
    pub cheevos_hash: String,
    pub name: String,
    pub desc: String,
    pub release_date: String,
    pub developer: String,
    pub publisher: String,
    pub genre: String,
    pub players: String,
    pub rating: String,
}

/// Whether `text` is a dot and one to four letters or digits.
pub fn is_extension(text: &str) -> bool {
    text.strip_prefix('.')
        .is_some_and(|e| (1..=4).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()))
}

impl Record {
    /// The media of `kind`.
    pub fn media(&self, kind: usize) -> Option<&Media> {
        self.media.iter().find(|m| usize::from(m.kind) == kind)
    }

    /// The name of a media in the cache.
    pub fn media_file(&self, media: &Media) -> String {
        let path = media.url.split('?').next().unwrap_or("");
        let extension = super::names::extension(path);
        let extension = [&extension, &media.extension]
            .into_iter()
            .find(|e| is_extension(e))
            .map_or(".png", String::as_str);
        format!("{}{extension}", self.rom_id)
    }

    fn texts(&self) -> [&str; 11] {
        [
            &self.md5,
            &self.folder,
            &self.cheevos_hash,
            &self.name,
            &self.desc,
            &self.release_date,
            &self.developer,
            &self.publisher,
            &self.genre,
            &self.players,
            &self.rating,
        ]
    }

    fn encode(&self, w: &mut Writer) {
        // the name first: what a lookup compares
        w.str(&self.file);
        for n in [self.rom_id, self.file_id, self.platform_id, self.cheevos_id] {
            w.num(u64::from(n));
        }
        w.num(self.size);
        w.u8(self.kind as u8);
        w.u8(u8::from(self.in_playlist));
        for t in self.texts() {
            w.str(t);
        }
        w.num(self.parts.len() as u64);
        for p in &self.parts {
            w.num(u64::from(p.id));
            w.num(u64::from(p.rom_id));
            w.num(p.size);
            w.str(&p.path);
            w.str(&p.md5);
        }
        w.num(self.discs.len() as u64);
        for d in &self.discs {
            w.str(d);
        }
        w.num(self.media.len() as u64);
        for m in &self.media {
            w.u8(m.kind);
            w.num(m.size);
            w.str(&m.url);
            w.str(&m.extension);
        }
    }

    fn decode(data: &[u8]) -> Option<Self> {
        let mut r = Reader::new(data);
        let text = |r: &mut Reader<'_>| r.str().map(str::to_owned);
        let file = text(&mut r)?;
        let (rom_id, file_id, platform_id, cheevos_id) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
        let size = r.num()?;
        let kind = *Kind::ALL.get(usize::from(r.u8()?))?;
        let in_playlist = r.bool()?;
        let mut record = Self {
            file,
            rom_id,
            file_id,
            platform_id,
            size,
            kind,
            in_playlist,
            cheevos_id,
            md5: text(&mut r)?,
            folder: text(&mut r)?,
            cheevos_hash: text(&mut r)?,
            name: text(&mut r)?,
            desc: text(&mut r)?,
            release_date: text(&mut r)?,
            developer: text(&mut r)?,
            publisher: text(&mut r)?,
            genre: text(&mut r)?,
            players: text(&mut r)?,
            rating: text(&mut r)?,
            ..Self::default()
        };
        for _ in 0..r.num()? {
            record.parts.push(Part {
                id: r.u32()?,
                rom_id: r.u32()?,
                size: r.num()?,
                path: text(&mut r)?,
                md5: text(&mut r)?,
            });
        }
        for _ in 0..r.num()? {
            record.discs.push(text(&mut r)?);
        }
        for _ in 0..r.num()? {
            let media = Media {
                kind: r.u8()?,
                size: r.num()?,
                url: text(&mut r)?,
                extension: text(&mut r)?,
            };
            if usize::from(media.kind) < media::COUNT {
                record.media.push(media);
            }
        }
        r.is_empty().then_some(record)
    }
}

/// A snapshot being written: next to its file, which it replaces when
/// [finished](Self::finish), and removed otherwise.
pub struct SnapshotWriter {
    path: PathBuf,
    temporary: PathBuf,
    out: Option<BufWriter<std::fs::File>>,
    count: u32,
    buffer: Writer,
}

impl SnapshotWriter {
    pub fn create(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("lib.tmp");
        let mut out = BufWriter::with_capacity(64 * 1024, std::fs::File::create(&temporary)?);
        out.write_all(&MAGIC)?;
        Ok(Self {
            path: path.to_owned(),
            temporary,
            out: Some(out),
            count: 0,
            buffer: Writer::default(),
        })
    }

    pub fn push(&mut self, record: &Record) -> io::Result<()> {
        self.buffer.buf.clear();
        record.encode(&mut self.buffer);
        let length = u32::try_from(self.buffer.buf.len())
            .ok()
            .filter(|l| *l <= MAX_RECORD);
        let (Some(length), Some(out)) = (length, &mut self.out) else {
            log::warn!("RomM: {}: too large, left out", record.file);
            return Ok(());
        };
        out.write_all(&length.to_le_bytes())?;
        out.write_all(&self.buffer.buf)?;
        self.count += 1;
        Ok(())
    }

    /// Replaces the file; the number of records.
    pub fn finish(mut self) -> io::Result<u32> {
        let Some(mut out) = self.out.take() else {
            return Ok(0);
        };
        out.write_all(&END.to_le_bytes())?;
        out.write_all(&self.count.to_le_bytes())?;
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        std::fs::rename(&self.temporary, &self.path)?;
        Ok(self.count)
    }
}

impl Drop for SnapshotWriter {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.temporary);
    }
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "damaged library snapshot")
}

/// Reads the encoded records of a file, in order, until `each` returns
/// false.
fn frames(path: &Path, mut each: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let mut input = BufReader::with_capacity(64 * 1024, std::fs::File::open(path)?);
    let mut magic = [0; 8];
    input.read_exact(&mut magic)?;
    if magic != MAGIC {
        return Err(damaged());
    }
    let mut number = [0; 4];
    let mut data = Vec::new();
    let mut count = 0u32;
    loop {
        input.read_exact(&mut number)?;
        let length = u32::from_le_bytes(number);
        if length == END {
            input.read_exact(&mut number)?;
            return if u32::from_le_bytes(number) == count {
                Ok(())
            } else {
                Err(damaged())
            };
        }
        if length > MAX_RECORD {
            return Err(damaged());
        }
        data.resize(length as usize, 0);
        input.read_exact(&mut data)?;
        count += 1;
        if !each(&data) {
            return Ok(());
        }
    }
}

/// Reads every record of a file, one at a time.
pub fn read(path: &Path, mut each: impl FnMut(Record)) -> io::Result<()> {
    let mut valid = true;
    frames(path, |data| {
        match Record::decode(data) {
            Some(record) => each(record),
            None => valid = false,
        }
        valid
    })?;
    if valid { Ok(()) } else { Err(damaged()) }
}

/// The record of the game at `file` (from the system's folder); only that
/// one is decoded.
pub fn find(path: &Path, file: &str) -> Option<Record> {
    let mut found = None;
    frames(path, |data| {
        if Reader::new(data).str() == Some(file) {
            found = Record::decode(data);
        }
        found.is_none()
    })
    .ok()?;
    found
}

/// The identifier of each game of a file and a digest of its record: what
/// tells a changed game from one that is the same.
pub fn digests(path: &Path) -> Vec<(u32, u64)> {
    let mut found = Vec::new();
    let read = frames(path, |data| {
        let mut r = Reader::new(data);
        if let (Some(_), Some(id)) = (r.str(), r.u32()) {
            found.push((id, super::config::fnv1a(data)));
        }
        true
    });
    if read.is_err() {
        found.clear();
    }
    found
}

/// The number of games of a file, discs of a playlist aside.
pub fn count(path: &Path) -> usize {
    let mut n = 0;
    let _ = read(path, |r| n += usize::from(!r.in_playlist));
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(i: u32) -> Record {
        Record {
            file: format!("Game {i}.nes"),
            rom_id: i,
            file_id: i + 1000,
            platform_id: 3,
            size: 5_000_000_000,
            md5: "d41d8cd98f00b204e9800998ecf8427e".into(),
            kind: Kind::Set,
            folder: "Game".into(),
            parts: vec![Part {
                id: 1,
                rom_id: 0,
                size: 7,
                path: "a/b.bin".into(),
                md5: String::new(),
            }],
            discs: vec!["x.chd".into()],
            in_playlist: i == 2,
            media: vec![Media {
                kind: 0,
                size: 12,
                url: "/assets/romm/resources/roms/1/cover.JPG?ts=1 2".into(),
                extension: ".gif".into(),
            }],
            cheevos_id: 9,
            cheevos_hash: "AB".into(),
            name: "Jeu é".into(),
            desc: "text".into(),
            ..Record::default()
        }
    }

    #[test]
    fn records_are_written_and_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library/nes.lib");
        let mut w = SnapshotWriter::create(&path).unwrap();
        for i in 1..=3 {
            w.push(&record(i)).unwrap();
        }
        assert!(!path.exists());
        assert_eq!(w.finish().unwrap(), 3);
        let mut all = Vec::new();
        read(&path, |r| all.push(r)).unwrap();
        assert_eq!(all, [record(1), record(2), record(3)]);
        assert_eq!(find(&path, "Game 3.nes"), Some(record(3)));
        assert_eq!(find(&path, "Game 4.nes"), None);
        assert_eq!(count(&path), 2);
        let digests = digests(&path);
        assert_eq!(digests.iter().map(|d| d.0).collect::<Vec<_>>(), [1, 2, 3]);
        assert_ne!(digests[0].1, digests[1].1);
        assert_eq!(all[0].media_file(&all[0].media[0]), "1.jpg");
        let odd = Media {
            url: "/x/cover.a_b".into(),
            ..Media::default()
        };
        assert_eq!(all[0].media_file(&odd), "1.png");
        let served = |extension: &str| Media {
            url: "/api/roms/1/media/video?ts=5".into(),
            extension: extension.into(),
            ..Media::default()
        };
        assert_eq!(all[0].media_file(&served(".mp4")), "1.mp4");
        assert_eq!(all[0].media_file(&served("./../x")), "1.png");
    }

    #[test]
    fn a_writer_given_up_leaves_the_file_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nes.lib");
        std::fs::write(&path, b"old").unwrap();
        let mut w = SnapshotWriter::create(&path).unwrap();
        w.push(&record(1)).unwrap();
        drop(w);
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn damaged_files_are_refused_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nes.lib");
        let mut w = SnapshotWriter::create(&path).unwrap();
        w.push(&record(1)).unwrap();
        w.finish().unwrap();
        let good = std::fs::read(&path).unwrap();
        for length in 0..good.len() {
            std::fs::write(&path, &good[..length]).unwrap();
            assert!(read(&path, |_| {}).is_err(), "{length}");
        }
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xFF;
            std::fs::write(&path, &bad).unwrap();
            let _ = read(&path, |_| {}); // never panics
        }
    }
}
