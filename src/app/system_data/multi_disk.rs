//! Batocera's multi-disc content (G-5): the files a `.cue`, `.ccd`, `.gdi`
//! or `.m3u` sheet refers to (`FileData::hasContentFiles` /
//! `getContentFiles`), and `SystemData::removeMultiDiskContent`, which
//! hides those files (and the folders left empty) from the game list.
//!
//! The list of a sheet is cached in its `multidisk` metadata, in
//! Batocera's format: a JSON array of the files, relative to the ROM
//! folder. A sheet with a cache is not read again (Batocera's behavior:
//! `BuildMultiDiskContentCache` rebuilds every cache).

use std::collections::HashMap;

use crate::app::file_data::{FileDataRef, FileType};
use crate::core::utils::file_system_util;

/// The sheet extensions, lower-cased.
const SHEET_EXTENSIONS: [&str; 4] = [".m3u", ".cue", ".ccd", ".gdi"];

/// Whether `extensions` (a system's `<extension>` list) accepts a sheet
/// format, matched without case.
pub fn has_sheet_extension(extensions: &[String]) -> bool {
    extensions
        .iter()
        .any(|e| SHEET_EXTENSIONS.iter().any(|s| e.eq_ignore_ascii_case(s)))
}

/// `FileData::hasContentFiles`: a sheet whose format the system accepts,
/// in a system that accepts other files too.
pub fn has_content_files(path: &str, extensions: &[String]) -> bool {
    if path.is_empty() {
        return false;
    }

    let ext = file_system_util::get_extension(path).to_ascii_lowercase();
    SHEET_EXTENSIONS.contains(&ext.as_str())
        && extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext))
        && extensions.len() > 1
}

/// Batocera's `getTokens`: whitespace-separated tokens, `"..."` quoting
/// spaces.
fn get_tokens(string: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let bytes = string.as_bytes();
    let mut in_string = false;
    let mut start_pos = 0;

    for i in 0..=bytes.len() {
        let c = bytes.get(i).copied().unwrap_or(0);
        let separator = match c {
            b'"' => {
                in_string = !in_string;
                if in_string {
                    start_pos = i + 1;
                }
                true
            }
            0 | b' ' | b'\t' | b'\r' | b'\n' => true,
            _ => false,
        };
        if separator && !in_string {
            if i > start_pos {
                tokens.push(&string[start_pos..i]);
            }
            start_pos = i + 1;
        }
    }

    tokens
}

/// `.` and `..` components removed without touching the file system.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    if path.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

/// `std::fs::read`, the file recorded for the library index (its
/// metadata taken on the open file, before reading it).
fn read_recorded(path: &str) -> std::io::Result<Vec<u8>> {
    use std::io::Read;

    let mut file = std::fs::File::open(path).inspect_err(|_| {
        crate::core::utils::input_deps::note_file(path, None);
    })?;
    crate::core::utils::input_deps::note_file(path, file.metadata().ok().as_ref());
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `FileData::getContentFiles` for a sheet: the files it refers to, sorted
/// (an `std::set`).
///
/// * `.cue`: the second token of the `FILE` lines, in the sheet's folder;
/// * `.ccd`: `<stem>.cue`, `.img`, `.bin` and `.sub`;
/// * `.m3u`: each line that is neither empty nor a `#` comment, `\`
///   read as `/`, relative to the sheet's folder;
/// * `.gdi`: the fifth token of the track lines, when it has a `.`.
///
/// Batocera bug fixed: the `.m3u` entries go through `getCanonicalPath`,
/// which resolves symbolic links (a `stat` per path component, and paths
/// that no longer match the scanned tree when the ROM folder is a link);
/// `.` and `..` are removed without resolving links here.
pub fn get_content_files(path: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    let folder = file_system_util::get_parent(path);
    let ext = file_system_util::get_extension(path).to_ascii_lowercase();

    let read_lines = || -> Vec<String> {
        read_recorded(path)
            .map(|b| {
                String::from_utf8_lossy(&b)
                    .split('\n')
                    .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    match ext.as_str() {
        ".cue" => {
            for line in read_lines() {
                if !line.starts_with("FILE") {
                    continue;
                }
                let tokens = get_tokens(&line);
                if tokens.len() > 1 {
                    files.push(format!("{folder}/{}", tokens[1]));
                }
            }
        }
        ".ccd" => {
            let stem = file_system_util::get_stem(path);
            for e in ["cue", "img", "bin", "sub"] {
                files.push(format!("{folder}/{stem}.{e}"));
            }
        }
        ".m3u" => {
            for line in read_lines() {
                let trim = line.trim();
                if trim.is_empty() || trim.starts_with('#') {
                    continue;
                }
                let trim = trim.replace('\\', "/");
                if file_system_util::is_absolute(&trim) {
                    files.push(file_system_util::get_generic_path(&trim));
                } else {
                    files.push(normalize(&format!("{folder}/{trim}")));
                }
            }
        }
        ".gdi" => {
            for line in read_lines() {
                let tokens = get_tokens(&line);
                if tokens.len() > 5 && tokens[4].contains('.') {
                    files.push(format!("{folder}/{}", tokens[4]));
                }
            }
        }
        _ => {}
    }

    files.sort();
    files.dedup();
    files
}

/// A JSON string (`"..."` with escapes).
fn json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The `multidisk` value: a JSON array of strings (rapidjson's compact
/// writer).
pub fn to_json(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_string(item, &mut out);
    }
    out.push(']');
    out
}

/// Parses a JSON array of strings; `None` when it is not one.
pub fn from_json(json: &str) -> Option<Vec<String>> {
    let mut chars = json.trim().chars().peekable();
    let mut items = Vec::new();
    if chars.next()? != '[' {
        return None;
    }
    let skip_ws = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            chars.next();
        }
    };
    skip_ws(&mut chars);
    if chars.peek() == Some(&']') {
        chars.next();
        return chars.next().is_none().then_some(items);
    }
    loop {
        skip_ws(&mut chars);
        if chars.next()? != '"' {
            return None;
        }
        let mut s = String::new();
        loop {
            match chars.next()? {
                '"' => break,
                '\\' => match chars.next()? {
                    'n' => s.push('\n'),
                    'r' => s.push('\r'),
                    't' => s.push('\t'),
                    'b' => s.push('\u{8}'),
                    'f' => s.push('\u{c}'),
                    'u' => {
                        let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                        s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    c => s.push(c),
                },
                c => s.push(c),
            }
        }
        items.push(s);
        skip_ws(&mut chars);
        match chars.next()? {
            ',' => {}
            ']' => break,
            _ => return None,
        }
    }
    skip_ws(&mut chars);
    chars.next().is_none().then_some(items)
}

/// The prefix of the time stamp MiSTerStation's earlier versions put
/// first in the cache (`"mtime:<seconds>"`): such a cache is rebuilt once
/// in Batocera's format.
const OLD_STAMP_PREFIX: &str = "mtime:";

/// The content files of a sheet game, from its `multidisk` cache when it
/// has one, else read from the sheet (the cache is then written, marking
/// the game changed). `use_cache`: false for `BuildMultiDiskContentCache`
/// (always re-read).
///
/// Batocera's rules: a cache that is not empty is used as is (a value
/// that is not a JSON array gives no file), its items ending with `/`
/// skipped.
fn content_files_of(game: &FileDataRef, relative_to: &str, use_cache: bool) -> Vec<String> {
    let path = game.get_path();

    if use_cache {
        let metadata = game.metadata.borrow();
        let json = metadata.get("multidisk");
        if !json.is_empty() {
            let items = from_json(json).unwrap_or_default();
            if !items
                .first()
                .is_some_and(|first| first.starts_with(OLD_STAMP_PREFIX))
            {
                return items
                    .iter()
                    .filter(|f| !f.ends_with('/'))
                    .map(|f| file_system_util::resolve_relative_path(f, relative_to, false, true))
                    .collect();
            }
        }
    }

    let files = get_content_files(path);
    let mut items = Vec::with_capacity(files.len());
    for ct in &files {
        items.push(file_system_util::create_relative_path(
            ct,
            relative_to,
            true,
            true,
        ));
    }

    let multidisk = to_json(&items);
    let mut metadata = game.metadata.borrow_mut();
    if metadata.get("multidisk") != multidisk {
        metadata.set("multidisk", multidisk);
        metadata.set_dirty();
    }

    files
}

/// `SystemData::removeMultiDiskContent`: removes the games a sheet refers
/// to from `root`'s tree, then the folders left empty. `extensions`: the
/// system's `<extension>` list.
pub fn remove_multi_disk_content(root: &FileDataRef, extensions: &[String], use_cache: bool) {
    if !has_sheet_extension(extensions) {
        return;
    }

    let relative_to = root.get_path().to_owned();
    let mut files: Vec<String> = Vec::new();
    let mut folders: Vec<FileDataRef> = Vec::new();
    let mut games: HashMap<String, FileDataRef> = HashMap::new();

    let mut stack = vec![root.clone()];
    while let Some(current) = stack.pop() {
        for it in current.get_children().iter() {
            match it.get_type() {
                FileType::Game => {
                    games.insert(it.get_path().to_owned(), it.clone());
                    if has_content_files(it.get_path(), extensions) {
                        files.extend(content_files_of(it, &relative_to, use_cache));
                    }
                }
                FileType::Folder => {
                    folders.push(it.clone());
                    stack.push(it.clone());
                }
                _ => {}
            }
        }
    }

    for file in &files {
        if let Some(game) = games.remove(file) {
            game.destroy();
        }
    }

    // Remove empty folders
    for folder in folders.iter().rev() {
        if folder.get_children().is_empty() && folder.get_parent().is_some() {
            folder.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_follow_quotes() {
        assert_eq!(
            get_tokens("FILE \"Game (Track 1).bin\" BINARY"),
            ["FILE", "Game (Track 1).bin", "BINARY"]
        );
        assert_eq!(
            get_tokens("3 45000 4 2352 track03.bin 0"),
            ["3", "45000", "4", "2352", "track03.bin", "0"]
        );
        assert!(get_tokens("  \t ").is_empty());
    }

    #[test]
    fn json_round_trip() {
        let items = vec![
            "mtime:12".to_owned(),
            "./a \"b\".bin".to_owned(),
            "c\\d\u{1}".to_owned(),
        ];
        let json = to_json(&items);
        assert_eq!(json, r#"["mtime:12","./a \"b\".bin","c\\d\u0001"]"#);
        assert_eq!(from_json(&json), Some(items));
        assert_eq!(from_json("[]"), Some(vec![]));
        assert_eq!(
            from_json(" [ \"x\" , \"y\" ] "),
            Some(vec!["x".into(), "y".into()])
        );
        assert_eq!(from_json(""), None);
        assert_eq!(from_json("[\"x\""), None);
        assert_eq!(from_json("[1]"), None);
        assert_eq!(from_json("[\"x\"] junk"), None);
    }

    #[test]
    fn normalize_is_lexical() {
        assert_eq!(normalize("/r/psx/./a/../b.cue"), "/r/psx/b.cue");
        assert_eq!(normalize("/r//x"), "/r/x");
    }

    #[test]
    fn sheet_formats() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_str().unwrap();
        std::fs::write(
            format!("{base}/g.cue"),
            "FILE \"g (Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\nFILE g2.bin BINARY\r\nREM FILE x\n",
        )
        .unwrap();
        assert_eq!(
            get_content_files(&format!("{base}/g.cue")),
            [format!("{base}/g (Track 1).bin"), format!("{base}/g2.bin")]
        );
        assert_eq!(
            get_content_files(&format!("{base}/h.ccd")),
            [
                format!("{base}/h.bin"),
                format!("{base}/h.cue"),
                format!("{base}/h.img"),
                format!("{base}/h.sub")
            ]
        );
        std::fs::write(
            format!("{base}/m.m3u"),
            "# comment\nDisc 1.cue\n\n sub\\Disc 2.cue \n/abs/d3.chd\n",
        )
        .unwrap();
        assert_eq!(
            get_content_files(&format!("{base}/m.m3u")),
            [
                "/abs/d3.chd".to_owned(),
                format!("{base}/Disc 1.cue"),
                format!("{base}/sub/Disc 2.cue")
            ]
        );
        std::fs::write(
            format!("{base}/d.gdi"),
            "3\n1 0 4 2352 track01.bin 0\n2 600 0 2352 \"track 02.raw\" 0\n3 45000 4 2352 track03 0\n",
        )
        .unwrap();
        assert_eq!(
            get_content_files(&format!("{base}/d.gdi")),
            [
                format!("{base}/track 02.raw"),
                format!("{base}/track01.bin")
            ]
        );
        // unreadable sheet, other extensions
        assert!(get_content_files(&format!("{base}/none.cue")).is_empty());
        assert!(get_content_files(&format!("{base}/x.bin")).is_empty());

        let exts = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(has_content_files("/r/a.CUE", &exts(&[".cue", ".bin"])));
        // the system must accept another extension
        assert!(!has_content_files("/r/a.cue", &exts(&[".cue"])));
        assert!(!has_content_files("/r/a.m3u", &exts(&[".cue", ".bin"])));
        assert!(!has_content_files("", &exts(&[".cue", ".bin"])));
        assert!(has_sheet_extension(&exts(&[".chd", ".M3U"])));
        assert!(!has_sheet_extension(&exts(&[".chd", ".bin"])));
    }
}
