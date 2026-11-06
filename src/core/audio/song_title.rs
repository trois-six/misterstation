//! The song name shown when a song starts (not in ES): the name part of
//! Batocera's `AudioManager::playSong`.
//!
//! * Tracker modules (`.mod .s3m .stm .669 .mtm .far .xm .it`): the title
//!   stored in the file header, at a format-specific offset and length.
//! * MP3: the ID3v2 title (`TIT2`, `TT2` in v2.2) followed by
//!   `" - " + artist` (`TPE1` / `TP1`) when there is one, trimmed; else the
//!   ID3v1 tag (last 128 bytes, `TAG`): `" - " + title + " - " + artist`
//!   (Batocera's quirk: the leading separator, and the separator even with
//!   no artist).
//! * Otherwise, or when the tags give nothing: the file name without its
//!   extension.
//!
//! Only the tag bytes are read: the ID3v2 header and frame headers, the
//! two text frames (other frames, cover art included, are skipped with a
//! seek), or the last 128 bytes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use log::{debug, error};

use crate::core::utils::file_system_util as fs;

/// Largest text frame read (titles are short; anything bigger is junk).
const MAX_TEXT_FRAME: u32 = 64 * 1024;

/// The name Batocera shows for `song` (see the module documentation).
pub fn song_name(song: &str) -> String {
    let ext = fs::get_extension(song).to_ascii_lowercase();
    // chiptunes mod song titles parsing
    if let Some((title_offset, title_break)) = mod_title_layout(&ext)
        && let Some(name) = mod_title(song, title_offset, title_break)
        && !name.is_empty()
    {
        return name;
    }

    // now only mp3 will be parsed for ID3: .ogg, .wav and .flac will display file name
    if ext != ".mp3" {
        return fs::get_stem(song);
    }

    debug!("AudioManager::setSongName");

    // First let's try with an ID3 v2 tag
    if let Some(name) = id3v2_title(song) {
        return name;
    }

    // Then, if no v2, let's try with an ID3 v1 tag
    if let Some(name) = id3v1_title(song) {
        return name;
    }

    fs::get_stem(song)
}

/// `(title_offset, title_break)` of a tracker format.
fn mod_title_layout(ext: &str) -> Option<(u64, usize)> {
    Some(match ext {
        ".mod" | ".stm" => (0, 20),
        ".s3m" => (0, 28),
        ".669" => (0, 108),
        ".mtm" | ".it" => (4, 20),
        ".far" => (4, 40),
        ".xm" => (17, 20),
        _ => return None,
    })
}

/// The title of a tracker module: 108 bytes read at `offset` (all of them
/// must be there), cut at `title_break` and at the first NUL.
fn mod_title(song: &str, offset: u64, title_break: usize) -> Option<String> {
    let Ok(mut file) = File::open(song) else {
        error!("Error AudioManager opening modfile {song}");
        return None;
    };
    if file.seek(SeekFrom::Start(offset)).is_err() {
        error!("Error AudioManager seeking {song}");
        return None;
    }
    let mut info = [0u8; 108];
    if file.read_exact(&mut info).is_err() {
        error!("Error AudioManager reading {song}");
        return None;
    }
    Some(c_text(&info[..title_break.min(info.len())]))
}

/// Bytes up to the first NUL, as ISO-8859-1.
fn c_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    latin1(&bytes[..end])
}

/// ISO-8859-1 to UTF-8 (each byte is its code point).
///
/// Batocera bug fixed: Batocera passes the bytes through, so accented
/// letters of ISO-8859-1 tags are invalid UTF-8 and render as garbage.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// The decoded text of an ID3v2 text frame (`encoding` byte first).
fn decode_text_frame(data: &[u8]) -> String {
    let Some((&encoding, bytes)) = data.split_first() else {
        return String::new();
    };
    match encoding {
        // ISO-8859-1 / "ANSI" branch
        0 => c_text(bytes),
        // Batocera bug fixed: UTF-8 frames (ID3v2.4) were decoded as
        // UTF-16 (garbage)
        3 => {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        }
        // UNICODE branch: UTF-16 with BOM (1) or big-endian (2)
        _ => {
            let (little_endian, p) = match bytes {
                [0xFF, 0xFE, rest @ ..] => (true, rest),
                [0xFE, 0xFF, rest @ ..] => (false, rest),
                _ => (false, bytes),
            };
            let units: Vec<u16> = p
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| {
                    if little_endian {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .take_while(|&u| u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }
    }
}

/// An ID3v2 syncsafe integer.
fn syncsafe(b: &[u8]) -> u32 {
    b.iter().fold(0, |acc, &x| (acc << 7) | u32::from(x & 0x7F))
}

/// `TIT2 [+ " - " + TPE1]`, trimmed, from the file's ID3v2 tag.
fn id3v2_title(song: &str) -> Option<String> {
    let mut file = File::open(song).ok()?;
    let mut header = [0u8; 10];
    file.read_exact(&mut header).ok()?;
    if &header[..3] != b"ID3" {
        return None;
    }
    let version = header[3];
    if !(2..=4).contains(&version) {
        return None;
    }
    let flags = header[5];
    let tag_end = 10 + u64::from(syncsafe(&header[6..10]));
    let mut pos = 10u64;
    // extended header (v2.3 / v2.4)
    if version >= 3 && flags & 0x40 != 0 {
        let mut size = [0u8; 4];
        file.read_exact(&mut size).ok()?;
        let len = if version == 4 {
            u64::from(syncsafe(&size))
        } else {
            4 + u64::from(u32::from_be_bytes(size))
        };
        pos += len;
        file.seek(SeekFrom::Start(pos)).ok()?;
    }

    let (id_len, header_len) = if version == 2 { (3, 6) } else { (4, 10) };
    let (title_id, artist_id): (&[u8], &[u8]) = if version == 2 {
        (b"TT2", b"TP1")
    } else {
        (b"TIT2", b"TPE1")
    };
    let mut title: Option<String> = None;
    let mut artist: Option<String> = None;
    let mut frame = [0u8; 10];
    while pos + header_len as u64 <= tag_end && (title.is_none() || artist.is_none()) {
        file.read_exact(&mut frame[..header_len]).ok()?;
        pos += header_len as u64;
        let id = &frame[..id_len];
        if id[0] == 0 {
            // padding
            break;
        }
        let size = match version {
            2 => u32::from_be_bytes([0, frame[3], frame[4], frame[5]]),
            3 => u32::from_be_bytes([frame[4], frame[5], frame[6], frame[7]]),
            _ => syncsafe(&frame[4..8]),
        };
        if id == title_id || id == artist_id {
            if size > MAX_TEXT_FRAME {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            file.read_exact(&mut data).ok()?;
            let text = decode_text_frame(&data);
            if id == title_id {
                title = Some(text);
            } else {
                artist = Some(text);
            }
        } else {
            file.seek(SeekFrom::Current(i64::from(size))).ok()?;
        }
        pos += u64::from(size);
    }

    let mut song_name = title?;
    if let Some(artist) = artist {
        song_name += " - ";
        song_name += &artist;
    }
    Some(song_name.trim().to_owned())
}

/// `" - " + title + " - " + artist` from the file's ID3v1 tag.
fn id3v1_title(song: &str) -> Option<String> {
    let Ok(mut file) = File::open(song) else {
        error!("Error AudioManager opening mp3 file {song}");
        return None;
    };
    if file.seek(SeekFrom::End(-128)).is_err() {
        error!("Error AudioManager seeking {song}");
        return None;
    }
    let mut info = [0u8; 128];
    if file.read_exact(&mut info).is_err() {
        error!("Error AudioManager reading {song}");
        return None;
    }
    if &info[..3] != b"TAG" {
        return None;
    }
    // ES quirk (Batocera): a leading " - ", and the artist part always
    let mut song_title = format!(" - {}", c_text(&info[3..33]));
    song_title += " - ";
    song_title += &c_text(&info[33..63]);
    Some(song_title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn frame_v3(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut f = id.to_vec();
        f.extend_from_slice(&(data.len() as u32).to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(data);
        f
    }

    fn frame_v4(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let n = data.len() as u32;
        let mut f = id.to_vec();
        f.extend_from_slice(&[
            (n >> 21) as u8 & 0x7F,
            (n >> 14) as u8 & 0x7F,
            (n >> 7) as u8 & 0x7F,
            n as u8 & 0x7F,
        ]);
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(data);
        f
    }

    fn tag(version: u8, frames: &[Vec<u8>], padding: usize) -> Vec<u8> {
        let body: Vec<u8> = frames
            .iter()
            .flatten()
            .copied()
            .chain(std::iter::repeat_n(0, padding))
            .collect();
        let n = body.len() as u32;
        let mut t = vec![b'I', b'D', b'3', version, 0, 0];
        t.extend_from_slice(&[
            (n >> 21) as u8 & 0x7F,
            (n >> 14) as u8 & 0x7F,
            (n >> 7) as u8 & 0x7F,
            n as u8 & 0x7F,
        ]);
        t.extend_from_slice(&body);
        t.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        t
    }

    #[test]
    fn id3v2_title_and_artist() {
        let dir = tempfile::tempdir().unwrap();
        let picture = vec![7u8; 5000];
        let bytes = tag(
            3,
            &[
                frame_v3(b"APIC", &picture),
                frame_v3(b"TIT2", b"\0Green Hill \0"),
                frame_v3(b"TPE1", b"\x01\xFF\xFES\0e\0g\0a\0\0\0"),
            ],
            100,
        );
        let path = write(&dir, "a.mp3", &bytes);
        assert_eq!(song_name(&path), "Green Hill  - Sega");

        // v2.4 UTF-8, title only
        let bytes = tag(4, &[frame_v4(b"TIT2", "\x03Caf\u{e9}".as_bytes())], 0);
        let path = write(&dir, "b.mp3", &bytes);
        assert_eq!(song_name(&path), "Caf\u{e9}");

        // ISO-8859-1 accents become UTF-8
        let bytes = tag(3, &[frame_v3(b"TIT2", b"\0Caf\xE9")], 0);
        let path = write(&dir, "c.mp3", &bytes);
        assert_eq!(song_name(&path), "Caf\u{e9}");

        // UTF-16 big-endian without BOM
        let bytes = tag(3, &[frame_v3(b"TIT2", b"\x02\0O\0K")], 0);
        let path = write(&dir, "d.mp3", &bytes);
        assert_eq!(song_name(&path), "OK");

        // v2.2 three-letter frames
        let mut v22 = vec![b'T', b'T', b'2', 0, 0, 4, 0, b'A', b'B', b'C'];
        v22.extend_from_slice(&[b'T', b'P', b'1', 0, 0, 2, 0, b'Z']);
        let mut bytes = vec![b'I', b'D', b'3', 2, 0, 0, 0, 0, 0, v22.len() as u8];
        bytes.extend_from_slice(&v22);
        let path = write(&dir, "e.mp3", &bytes);
        assert_eq!(song_name(&path), "ABC - Z");
    }

    #[test]
    fn id3v1_and_file_name_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0xFFu8, 0xFB, 0x90, 0x00];
        let mut v1 = [0u8; 128];
        v1[..3].copy_from_slice(b"TAG");
        v1[3..8].copy_from_slice(b"Title");
        bytes.extend_from_slice(&v1);
        let path = write(&dir, "v1.mp3", &bytes);
        // Batocera's leading separator, and one even without artist
        assert_eq!(song_name(&path), " - Title - ");

        let path = write(&dir, "My Song.mp3", &[0xFF, 0xFB]);
        assert_eq!(song_name(&path), "My Song");
        // a v2 tag without title falls back to v1 / the name
        let bytes = tag(3, &[frame_v3(b"TPE1", b"\0Artist")], 0);
        let path = write(&dir, "Only Artist.mp3", &bytes);
        assert_eq!(song_name(&path), "Only Artist");

        let path = write(&dir, "track.ogg", b"OggS");
        assert_eq!(song_name(&path), "track");
        assert_eq!(song_name("/nonexistent/dir/x.flac"), "x");
    }

    #[test]
    fn tracker_titles() {
        let dir = tempfile::tempdir().unwrap();
        let mut xm = b"Extended Module: Space Debris\0\0\0".to_vec();
        xm.resize(200, b'z');
        let path = write(&dir, "debris.xm", &xm);
        // 20 bytes from offset 17
        assert_eq!(song_name(&path), "Space Debris");

        let mut m = b"axelf".to_vec();
        m.resize(200, 0);
        let path = write(&dir, "a.mod", &m);
        assert_eq!(song_name(&path), "axelf");

        // empty title, or a file shorter than the 108 bytes read
        let path = write(&dir, "empty.it", &[0u8; 200]);
        assert_eq!(song_name(&path), "empty");
        let path = write(&dir, "short.s3m", b"Short");
        assert_eq!(song_name(&path), "short");
    }
}
