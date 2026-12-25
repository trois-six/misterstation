//! SubRip subtitles drawn by the FFmpeg player (no ES equivalent), where
//! libVLC draws them itself:
//!
//! * the screensaver's: ES hands the file `writeSubtitle` writes to
//!   libVLC (`--sub-file`);
//! * the file next to the media (`splash.srt` beside `splash.mp4`), which
//!   libVLC finds by itself (`sub-autodetect-file`, on by default) and
//!   Batocera relies on for the version shown over its boot video:
//!   [`sidecar_files`] follows libVLC 3.0's `subtitles_Detect` and
//!   `LoadSlaves` rules for the boot video ([`Sidecar::Detect`]); the
//!   other videos only try `<video base name>.srt` ([`Sidecar::Exact`]),
//!   one open, no folder listed.
//!
//! The files are decoded as libVLC does ([`decode`]: byte order marks,
//! UTF-8 while it is valid, then Windows-1252), and any well-formed
//! SubRip file is read (numbered cues, `H:M:S,ms --> H:M:S,ms` timings
//! whose seconds may exceed 59, text lines, `<i>` italics; the other
//! SubRip tags and `{\...}` override codes are removed, as libVLC's
//! decoder does, but not drawn).

use std::path::{Path, PathBuf};

/// One line of a cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueLine {
    pub text: String,
    pub italic: bool,
}

/// A subtitle shown from `start_ms` (inclusive) to `end_ms` (exclusive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub lines: Vec<CueLine>,
}

/// `H:M:S,ms` (fields are not range checked, like VLC's `sscanf`; a time
/// past `i64`'s range is not a time: its cue is skipped).
fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (hms, ms) = s.split_once([',', '.'])?;
    let mut it = hms.split(':');
    let h: i64 = it.next()?.trim().parse().ok()?;
    let m: i64 = it.next()?.trim().parse().ok()?;
    let sec: i64 = it.next()?.trim().parse().ok()?;
    let ms: i64 = ms.trim().parse().ok()?;
    h.checked_mul(60)?
        .checked_add(m)?
        .checked_mul(60)?
        .checked_add(sec)?
        .checked_mul(1000)?
        .checked_add(ms)
}

/// The SubRip tags libVLC's decoder interprets (and removes from the
/// text): `<b>`, `<i>`, `<u>`, `<s>`, `<font ...>` and their closing tags.
fn is_srt_tag(tag: &str) -> bool {
    let name = tag.trim_start_matches('/');
    // the name ends at a space: looked for in its first 5 bytes only (the
    // names are 4 at most), so that a long text up to a `>` is not read
    // for every `<` before it
    let end = name
        .bytes()
        .take(5)
        .position(|b| b.is_ascii_whitespace())
        .unwrap_or(name.len());
    let Some(name) = name.get(..end) else {
        return false;
    };
    ["b", "i", "u", "s", "font"]
        .iter()
        .any(|t| name.eq_ignore_ascii_case(t))
}

/// The first `c` of `line` at or after `from`, through `cache`: the last
/// one found (`line.len()` once there is none left), so that the searches
/// of a line, at increasing positions, read it once.
fn find_from(line: &str, c: char, from: usize, cache: &mut usize) -> Option<usize> {
    if *cache < from {
        *cache = line[from..].find(c).map_or(line.len(), |i| from + i);
        #[cfg(test)]
        tests::SEARCHED.with(|n| n.set(n.get() + (*cache - from)));
    }
    (*cache < line.len()).then_some(*cache)
}

fn parse_line(line: &str) -> CueLine {
    let mut text = String::with_capacity(line.len());
    let mut italic = false;
    let mut pos = 0;
    // the next `>` and `}`, cached: a line of unclosed `<` stays linear
    let (mut gt, mut brace) = (0, 0);
    while let Some(i) = line[pos..].find(['<', '{']).map(|i| pos + i) {
        text.push_str(&line[pos..i]);
        let tail = &line[i..];
        // `<tag>` / `</tag>`, and SSA override codes `{\...}`
        let end = if tail.starts_with('<') {
            find_from(line, '>', i + 1, &mut gt)
                .filter(|&e| is_srt_tag(&line[i + 1..e]))
                .inspect(|&e| italic |= line[i + 1..e].eq_ignore_ascii_case("i"))
        } else if tail.starts_with("{\\") {
            find_from(line, '}', i + 1, &mut brace)
        } else {
            None
        };
        match end {
            Some(e) => pos = e + 1,
            None => {
                text.push_str(&tail[..1]);
                pos = i + 1;
            }
        }
    }
    text.push_str(&line[pos..]);
    CueLine { text, italic }
}

/// Parses a SubRip file.
pub fn parse_srt(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r')).peekable();
    while lines.peek().is_some() {
        // skip blank lines and the cue number
        let Some(line) = lines.next() else { break };
        let timing = if line.contains("-->") {
            line
        } else if line.trim().is_empty() {
            continue;
        } else {
            match lines.next() {
                Some(l) if l.contains("-->") => l,
                _ => continue,
            }
        };
        let Some((a, b)) = timing.split_once("-->") else {
            continue;
        };
        let (Some(start_ms), Some(end_ms)) = (parse_time(a), parse_time(b)) else {
            continue;
        };
        let mut cue = Cue {
            start_ms,
            end_ms,
            lines: Vec::new(),
        };
        while let Some(l) = lines.peek() {
            if l.trim().is_empty() {
                break;
            }
            cue.lines.push(parse_line(l));
            lines.next();
        }
        cues.push(cue);
    }
    cues
}

/// The cue to show at `t_ms`, if any.
pub fn active(cues: &[Cue], t_ms: i64) -> Option<&Cue> {
    cues.iter().find(|c| c.start_ms <= t_ms && t_ms < c.end_ms)
}

/// Windows-1252's characters for the bytes 0x80 to 0x9F (`?` for the five
/// it leaves undefined, what libVLC's `vlc_iconv` writes for them); the
/// bytes from 0xA0 are Latin-1.
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '?', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '?', '\u{017D}', '?', '?',
    '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}',
    '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '?', '\u{017E}', '\u{0178}',
];

fn push_cp1252(out: &mut String, bytes: &[u8]) {
    out.extend(bytes.iter().map(|&b| match b {
        0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }));
}

/// The text of a subtitle file, decoded as libVLC 3.0 does: a UTF-16
/// byte order mark converts the file, a UTF-8 one is skipped (subtitle
/// demuxer); then each cue is UTF-8 while the cues are valid UTF-8, and
/// from the first one that is not, Windows-1252 (`subsdec`'s
/// `subsdec-autodetect-utf8` and its default encoding, the `GetACP`
/// translation of Western locales).
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| -> String {
        let units = rest.as_chunks::<2>().0.iter().map(|&c| unit(c));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // cue by cue (blocks ending at a blank line)
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 2);
    let mut utf8 = true;
    let mut block_start = 0;
    let mut pos = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        pos += line.len();
        let blank = line.iter().all(|&b| b == b'\r' || b == b'\n');
        if blank || pos == bytes.len() {
            let block = &bytes[block_start..pos];
            match std::str::from_utf8(block) {
                Ok(text) if utf8 => out.push_str(text),
                _ => {
                    utf8 = false;
                    push_cp1252(&mut out, block);
                }
            }
            block_start = pos;
        }
    }
    out
}

/// libVLC's `sub-autodetect-path` default: the folders, relative to the
/// media's, where subtitle files are also looked for.
const AUTODETECT_PATHS: [&str; 4] = ["./Subtitles", "./subtitles", "./Subs", "./subs"];

/// libVLC's `SLAVE_PRIORITY_MATCH_LEFT`: the subtitle name is the media's
/// followed by other words (`splash.en.srt`).
const MATCH_LEFT: u8 = 3;
/// `SLAVE_PRIORITY_MATCH_ALL`: the same name (`splash.srt`).
const MATCH_ALL: u8 = 4;

/// `strcpy_strip_ext`: the name up to its last dot.
fn strip_ext(name: &str) -> &str {
    name.rfind('.').map_or(name, |i| &name[..i])
}

/// `strcpy_trim`: the ASCII letters and digits of `name`, lowercased,
/// each run of other characters a single space, none at the ends.
fn trim_name(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The priority `subtitles_Detect` gives a subtitle file named
/// `sub_name` for a media whose trimmed name is `media_trim`; 0 below
/// the default `sub-autodetect-fuzzy` of 3 (not loaded): a name not
/// containing the media's (`MATCH_NONE`), or with other words only in
/// front of it (`MATCH_RIGHT`).
fn priority(sub_name: &str, media_trim: &str) -> u8 {
    let trim = trim_name(strip_ext(sub_name));
    if trim == media_trim {
        return MATCH_ALL;
    }
    match trim.find(media_trim) {
        Some(i)
            if trim[i + media_trim.len()..]
                .bytes()
                .any(|b| b.is_ascii_alphanumeric()) =>
        {
            MATCH_LEFT
        }
        _ => 0,
    }
}

/// The subtitle files libVLC 3.0 loads with `media` (`subtitles_Detect`
/// with its default options, ordered as `LoadSlaves` tries them), of the
/// format read here (SubRip, `.srt`): in the media's folder and its
/// `Subtitles`, `subtitles`, `Subs` and `subs` folders, the regular files
/// whose name, without its extension and cut into lowercase words, is the
/// media's, then those adding words after it; by path within each (the
/// subfolders' `<folder>/./subs/...` first, as libVLC builds them). The
/// first one that loads is shown. Lists these folders once; nothing when
/// `media` has no folder.
pub fn sidecar_files(media: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (media.parent(), media.file_name()) else {
        return Vec::new();
    };
    if dir.as_os_str().is_empty() {
        return Vec::new();
    }
    let media_trim = trim_name(strip_ext(&name.to_string_lossy()));
    let dirs =
        std::iter::once(dir.to_path_buf()).chain(AUTODETECT_PATHS.iter().map(|sub| dir.join(sub)));
    let mut found: Vec<(u8, PathBuf)> = Vec::new();
    for folder in dirs {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            // libVLC reads more subtitle formats; only SubRip is read here
            let srt = Path::new(&*file_name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("srt"));
            if file_name.starts_with('.') || !srt {
                continue;
            }
            let prio = priority(&file_name, &media_trim);
            let path = entry.path();
            if prio >= MATCH_LEFT && path != media && path.is_file() {
                found.push((prio, path));
            }
        }
    }
    // by path (`strcmp` of the URIs), then by priority (glibc's merge sort
    // keeps the order)
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.as_os_str().cmp(b.1.as_os_str()))
    });
    found.into_iter().map(|(_, path)| path).collect()
}

/// Which subtitle file beside a media the FFmpeg player loads, where
/// libVLC's `sub-autodetect-file` would find one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sidecar {
    /// None.
    Off,
    /// `<video base name>.srt` in the video's folder only: one open
    /// attempt, no folder listed (the gamelist's, the screensaver's and
    /// the theme extras' videos).
    #[default]
    Exact,
    /// libVLC's detection ([`sidecar_files`]): the `--video` boot video.
    Detect,
}

/// The largest subtitle file read: far above any real SubRip file (a
/// feature film's is about 100 KB), so that a file from a media pack or a
/// share cannot fill the memory.
const MAX_FILE_BYTES: u64 = 4 << 20;

/// The bytes of a subtitle file: a regular file of at most
/// [`MAX_FILE_BYTES`], opened without blocking (a FIFO named `.srt` would
/// otherwise block the decoder thread, and quitting, which joins it).
/// Logs a file refused for its type or size.
fn read_file(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        log::warn!("Subtitles: {} is not a regular file", path.display());
        return None;
    }
    if meta.len() > MAX_FILE_BYTES {
        log::warn!(
            "Subtitles: {} is too large ({} bytes, at most {MAX_FILE_BYTES})",
            path.display(),
            meta.len()
        );
        return None;
    }
    // capped again, should the file grow while it is read
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).ok()?);
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The cues of a subtitle file, decoded as libVLC does; none when it
/// cannot be read, is not a regular file, is larger than
/// [`MAX_FILE_BYTES`] or holds no cue.
pub fn read_cues(path: &Path) -> Vec<Cue> {
    read_file(path).map_or_else(Vec::new, |bytes| parse_srt(&decode(&bytes)))
}

/// The cues of the subtitle file beside `media` that `mode` loads (the
/// first one giving cues); none otherwise. Reads files: called on the
/// decoder thread, once the media opened.
pub fn sidecar_cues(media: &Path, mode: Sidecar) -> Vec<Cue> {
    match mode {
        Sidecar::Off => Vec::new(),
        Sidecar::Exact => {
            let srt = media.with_extension("srt");
            if media.file_name().is_none() || srt == media {
                return Vec::new();
            }
            read_cues(&srt)
        }
        Sidecar::Detect => sidecar_files(media)
            .iter()
            .map(|file| read_cues(file))
            .find(|cues| !cues.is_empty())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// The bytes the closing-character searches of `find_from` read
        /// on this thread.
        pub(super) static SEARCHED: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn parses_write_subtitle_output() {
        let srt = "1\n00:00:01,000 --> 00:00:08,000\nGame\n<i>System</i>\n\n\
                   2\n00:00:26,000 --> 00:00:30,000\nGame\n<i>System</i>\n";
        let cues = parse_srt(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 8000));
        assert_eq!(
            cues[0].lines,
            vec![
                CueLine {
                    text: "Game".into(),
                    italic: false
                },
                CueLine {
                    text: "System".into(),
                    italic: true
                }
            ]
        );
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (26000, 30000));
        assert!(active(&cues, 999).is_none());
        assert_eq!(active(&cues, 1000), Some(&cues[0]));
        assert!(active(&cues, 8000).is_none());
        assert_eq!(active(&cues, 29_999), Some(&cues[1]));
    }

    #[test]
    fn seconds_above_59_and_crlf() {
        let cues = parse_srt("1\r\n00:00:01,000 --> 00:00:120,000\r\nA\r\n");
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 120_000));
        assert_eq!(cues[0].lines[0].text, "A");
        assert!(parse_srt("garbage\n\n").is_empty());
    }

    #[test]
    fn srt_tags_and_override_codes_are_removed() {
        let line = parse_line("<b>Bold</b> <I>it</I> <font color=\"#ff0000\">red</font>");
        assert_eq!(line.text, "Bold it red");
        assert!(line.italic);
        let line = parse_line("{\\an8}Top a<bc>d {not code} 1 < 2");
        assert_eq!(line.text, "Top a<bc>d {not code} 1 < 2");
        assert!(!line.italic);
    }

    #[test]
    fn unclosed_tags_are_kept_in_linear_time() {
        // a megabyte of `<` with a single `>` at the end, then without:
        // each `<` searched the whole rest of the line. The work is
        // counted, not timed (a loaded machine or qemu made a time limit
        // flaky): the closing-character searches read each byte at most
        // once per character (`>` and `}`), where the quadratic search
        // read about n^2 / 2 bytes, 2^39 here
        for close in [">", ""] {
            let line = format!("{}x{close}", "<".repeat(1 << 20));
            SEARCHED.with(|n| n.set(0));
            let parsed = parse_line(&line);
            let searched = SEARCHED.with(Cell::get);
            assert!(searched <= 2 * line.len(), "{searched} bytes searched");
            assert_eq!(parsed.text, line);
        }
        // the cached closing character still ends the right tag
        let line = parse_line("<<i>a</x> {\\an8}{\\b1}b");
        assert_eq!(line.text, "<a</x> b");
        assert!(line.italic);
    }

    #[test]
    fn huge_times_skip_their_cue() {
        assert_eq!(parse_time("9223372036854775807:0:0,0"), None);
        assert_eq!(parse_time("0:0:9223372036854775807,0"), None);
        assert_eq!(parse_time("0:0:0,9223372036854775807"), Some(i64::MAX));
        let cues =
            parse_srt("1\n99999999999999999:0:0,0 --> 0:0:1,0\nA\n\n2\n0:0:1,0 --> 0:0:2,0\nB\n");
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].lines[0].text, "B");
    }

    #[test]
    fn only_bounded_regular_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cue = "1\n00:00:00,000 --> 00:00:01,000\nA\n";
        // a FIFO: refused without blocking on its open
        let fifo = root.join("fifo.srt");
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
        )
        .unwrap();
        assert!(read_cues(&fifo).is_empty());
        // a link to a device: refused, not read
        let zero = root.join("zero.srt");
        std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
        assert!(read_cues(&zero).is_empty());
        // a folder
        std::fs::create_dir(root.join("dir.srt")).unwrap();
        assert!(read_cues(&root.join("dir.srt")).is_empty());
        // larger than the cap, then at the cap
        let big = root.join("big.srt");
        let mut text = cue.as_bytes().to_vec();
        text.resize(usize::try_from(MAX_FILE_BYTES).unwrap() + 1, b'\n');
        std::fs::write(&big, &text).unwrap();
        assert!(read_cues(&big).is_empty());
        text.pop();
        std::fs::write(&big, &text).unwrap();
        assert_eq!(read_cues(&big).len(), 1);
    }

    #[test]
    fn decodes_like_libvlc() {
        // the UTF-8 byte order mark is skipped
        assert_eq!(decode(b"\xEF\xBB\xBF1\nA\n"), "1\nA\n");
        // UTF-16 with a byte order mark
        assert_eq!(decode(b"\xFF\xFEA\0\xE9\0"), "A\u{e9}");
        assert_eq!(decode(b"\xFE\xFF\0A\0\xE9"), "A\u{e9}");
        // UTF-8 while the cues are valid, then Windows-1252
        let mixed = b"1\n0:0:0,0 --> 0:0:1,0\n\xC3\xA9\n\n\
                      2\n0:0:1,0 --> 0:0:2,0\n\xE9 \x80\x81\n\n\
                      3\n0:0:2,0 --> 0:0:3,0\n\xC3\xA9\n";
        let cues = parse_srt(&decode(mixed));
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].lines[0].text, "\u{e9}");
        assert_eq!(cues[1].lines[0].text, "\u{e9} \u{20ac}?");
        assert_eq!(cues[2].lines[0].text, "\u{c3}\u{a9}");
    }

    #[test]
    fn sidecar_names_match_like_libvlc() {
        let media = trim_name(strip_ext("My_Splash.MP4"));
        assert_eq!(media, "my splash");
        assert_eq!(priority("my splash.srt", &media), MATCH_ALL);
        assert_eq!(priority("MY-SPLASH.SRT", &media), MATCH_ALL);
        assert_eq!(priority("My_Splash.en.srt", &media), MATCH_LEFT);
        assert_eq!(priority("x My_Splash en.srt", &media), MATCH_LEFT);
        // words only in front of it, or another name: not loaded
        assert_eq!(priority("intro My_Splash.srt", &media), 0);
        assert_eq!(priority("other.srt", &media), 0);
    }

    #[test]
    fn sidecar_files_are_found_and_ordered_like_libvlc() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let media = root.join("splash.mp4");
        std::fs::write(&media, b"").unwrap();
        assert!(sidecar_files(&media).is_empty());
        std::fs::create_dir(root.join("subs")).unwrap();
        for name in [
            "splash.srt",
            "splash.fr.srt",
            "splash.ass",
            "other.srt",
            ".splash.srt",
            "subs/splash.srt",
            "subs/splash.de.SRT",
        ] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        // a folder is not a subtitle file
        std::fs::create_dir(root.join("splash.en.srt")).unwrap();
        let found: Vec<_> = sidecar_files(&media)
            .into_iter()
            .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().into_owned())
            .collect();
        // libVLC compares the paths it built, `<folder>/./subs/...`
        // before `<folder>/splash...` (`.` sorts before letters)
        assert_eq!(
            found,
            [
                "subs/splash.srt",
                "splash.srt",
                "subs/splash.de.SRT",
                "splash.fr.srt"
            ]
        );
        assert!(sidecar_files(Path::new("splash.mp4")).is_empty());
    }

    #[test]
    fn exact_sidecar_is_the_video_base_name_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cue = "1\n00:00:00,000 --> 00:00:01,000\nA\n";
        let media = root.join("Sonic (USA).v1.mp4");
        assert!(sidecar_cues(&media, Sidecar::Exact).is_empty());
        // other names, subfolders: only libVLC's detection finds them
        std::fs::create_dir(root.join("subs")).unwrap();
        std::fs::write(root.join("subs/Sonic (USA).v1.srt"), cue).unwrap();
        std::fs::write(root.join("Sonic (USA).v1.en.srt"), cue).unwrap();
        std::fs::write(root.join("sonic (usa) v1.srt"), cue).unwrap();
        assert!(sidecar_cues(&media, Sidecar::Exact).is_empty());
        assert_eq!(sidecar_cues(&media, Sidecar::Detect).len(), 1);
        // the last extension replaced
        std::fs::write(root.join("Sonic (USA).v1.srt"), cue).unwrap();
        assert_eq!(sidecar_cues(&media, Sidecar::Exact).len(), 1);
        assert!(sidecar_cues(&media, Sidecar::Off).is_empty());
        // a video named .srt is not its own subtitle file
        assert!(sidecar_cues(&root.join("Sonic (USA).v1.srt"), Sidecar::Exact).is_empty());
    }
}
