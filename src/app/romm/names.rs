//! The names a server gives, made safe before they become files here.
//!
//! Upstream keeps the last part of a server's path and refuses `..`; the
//! card of a MiSTer is exFAT, which also refuses names a Linux server
//! allows. A name is changed only as much as needed; one that says
//! nothing is refused, and so is any path leaving its folder.

/// The characters exFAT and FAT refuse, besides controls.
const FORBIDDEN: &[char] = &['"', '*', '/', ':', '<', '>', '?', '\\', '|'];

/// Names Windows reserves, with or without an extension: a card is read
/// on a PC too.
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// The longest name kept: 255 UTF-16 units on exFAT, 255 bytes on ext4;
/// 240 leaves room for the suffix of a part being downloaded.
const MAX_NAME: usize = 240;

fn is_reserved(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    RESERVED.contains(&lower.as_str())
        || (lower.len() == 4
            && (lower.starts_with("com") || lower.starts_with("lpt"))
            && lower.ends_with(|c: char| c.is_ascii_digit() && c != '0'))
}

/// `name` as a file name valid on every card, `None` when nothing is left
/// of it or when it is a path.
pub fn file_name(name: &str) -> Option<String> {
    if name.contains(['/', '\\', '\0']) || name == "." || name == ".." {
        return None;
    }
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_control() || FORBIDDEN.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    // exFAT drops them silently; a leading dot hides the file
    out.truncate(out.trim_end_matches(['.', ' ']).len());
    let start = out.len() - out.trim_start_matches(['.', ' ']).len();
    out.drain(..start);
    if out.is_empty() {
        return None;
    }
    if is_reserved(out.split('.').next().unwrap_or("")) {
        out.insert(0, '_');
    }
    if out.len() > MAX_NAME {
        // the extension is what tells the system: it stays
        let extension = out
            .rfind('.')
            .filter(|i| out.len() - i <= 12)
            .map(|i| out[i..].to_owned())
            .unwrap_or_default();
        let mut end = MAX_NAME - extension.len();
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.truncate(out.trim_end_matches(['.', ' ']).len());
        out.push_str(&extension);
    }
    Some(out)
}

/// The last part of a server's path as a file name.
pub fn last_part(path: &str) -> Option<String> {
    file_name(path.rsplit('/').next().unwrap_or(path))
}

/// A path inside a game's folder, each part made valid; `None` for an
/// absolute path, one climbing out, or one too deep to be a game's.
pub fn relative_path(path: &str) -> Option<String> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > 8 {
        return None;
    }
    let parts: Option<Vec<String>> = parts.into_iter().map(file_name).collect();
    Some(parts?.join("/"))
}

/// The extension with its dot, lowercase; `""` without one.
pub fn extension(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// The name without its extension.
pub fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_names_are_kept() {
        for n in [
            "Sonic (USA).md",
            "Pokémon - Édition.gb",
            "a.b.c",
            "東方.zip",
        ] {
            assert_eq!(file_name(n).as_deref(), Some(n));
        }
    }

    #[test]
    fn hostile_names() {
        for n in [
            "..",
            ".",
            "",
            "../../MiSTer",
            "a/b",
            "a\\b",
            "...",
            " . ",
            "a\0b",
        ] {
            assert_eq!(file_name(n), None, "{n:?}");
        }
        assert_eq!(file_name("Who? \"What\".nes").unwrap(), "Who_ _What_.nes");
        assert_eq!(file_name("a\nb\u{1b}.nes").unwrap(), "a_b_.nes");
        assert_eq!(file_name("game.nes. .").unwrap(), "game.nes");
        assert_eq!(file_name(".hidden.nes").unwrap(), "hidden.nes");
        assert_eq!(file_name("con.nes").unwrap(), "_con.nes");
        assert_eq!(file_name("COM1").unwrap(), "_COM1");
        assert_eq!(file_name("control.nes").unwrap(), "control.nes");
        let long = file_name(&format!("{}.nes", "é".repeat(300))).unwrap();
        assert!(long.len() <= 240 && long.ends_with("é.nes"));
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(relative_path("cd1/track 1.bin").unwrap(), "cd1/track 1.bin");
        assert_eq!(relative_path("a//b").unwrap(), "a/b");
        for p in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a\\..\\x",
            "a/b/c/d/e/f/g/h/i",
        ] {
            assert_eq!(relative_path(p), None, "{p}");
        }
        assert_eq!(last_part("roms/nes/x.nes").unwrap(), "x.nes");
        assert_eq!(last_part("roms/.."), None);
        assert_eq!(extension("A.B/x.NES"), ".nes");
        assert_eq!(extension(".hidden"), "");
        assert_eq!(stem("a.b.nes"), "a.b");
    }
}
