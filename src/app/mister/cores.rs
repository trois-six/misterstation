//! `mister::cores`: not an ES file (platform layer).
//!
//! Installed cores and games folders, found the way Main_MiSTer finds them:
//!
//! * core files carry a build date: `NES_20240101.rbf`. Main resolves a
//!   dateless reference (`_Console/NES`) by listing the directory and
//!   keeping the greatest name (`strcmp`) that starts, case-insensitively,
//!   with `NES` followed by `.` or `_` (`support/arcade/mra_loader.cpp`,
//!   `get_rbf`). Arcade cores are looked up in `<arcade root>/cores` as
//!   `Arcade-<name>` or `<name>`.
//! * the core browser shows the directories whose name starts with `_`
//!   (`_Console`, `_Computer`, `_Arcade`, `_Other`, `_Utility`,
//!   `_Unstable`, ...) and hides the date in names (`file_io.cpp`,
//!   `get_display_name`).
//! * a core's games folder is searched in `/media/usb0..5`, the network
//!   share, `/media/fat/cifs` and `/media/fat`, each with and without the
//!   `games/` prefix (`file_io.cpp`, `findPrefixDir(GAMES_DIR, true, ...)`).

use std::fs;
use std::path::{Path, PathBuf};

/// Number of USB storages Main looks at (`/media/usb0` .. `/media/usb5`).
pub const USB_COUNT: usize = 6;

/// Where the storages are mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    /// Main's root dir (`getRootDir()`), normally `/media/fat`.
    pub fat: PathBuf,
    /// Parent of `usbN` and `network`, normally `/media`.
    pub media: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            fat: PathBuf::from(super::paths::MEDIA_FAT),
            media: PathBuf::from("/media"),
        }
    }
}

impl Storage {
    /// Candidate directories for `folder`, in Main's search order
    /// (`findPrefixDir` with `no_prefix_check`).
    pub fn games_dir_candidates(&self, folder: &str) -> Vec<PathBuf> {
        let mut v = Vec::with_capacity(4 * USB_COUNT + 6);
        for n in 0..USB_COUNT {
            let usb = self.media.join(format!("usb{n}"));
            v.push(usb.join(folder));
            v.push(usb.join("games").join(folder));
        }
        let net = self.media.join("network");
        v.push(net.join(folder));
        v.push(net.join("games").join(folder));
        let cifs = self.fat.join("cifs");
        v.push(cifs.join(folder));
        v.push(cifs.join("games").join(folder));
        v.push(self.fat.join(folder));
        v.push(self.fat.join("games").join(folder));
        v
    }

    /// The games folder Main would use for `folder` (first existing
    /// candidate), like `findGamesDir`.
    pub fn find_games_dir(&self, folder: &str) -> Option<PathBuf> {
        self.games_dir_candidates(folder)
            .into_iter()
            .find(|p| p.is_dir())
    }

    /// Every existing games folder for any of `folders`, in Main's order,
    /// without duplicates.
    pub fn all_games_dirs<S: AsRef<str>>(&self, folders: &[S]) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for f in folders {
            for p in self.games_dir_candidates(f.as_ref()) {
                if p.is_dir() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Resolves an `<rbf>`-style reference (`_Console/NES`) to the
    /// installed file, like `get_rbf` for MGLs.
    pub fn resolve_rbf(&self, reference: &str) -> Option<PathBuf> {
        resolve_rbf_in(&self.fat, reference)
    }
}

/// Resolves `reference` (`dir/Name`, relative to `root`) to the newest
/// installed `dir/Name[_date].rbf`.
pub fn resolve_rbf_in(root: &Path, reference: &str) -> Option<PathBuf> {
    let full = root.join(reference);
    let dir = full.parent()?;
    let base = full.file_name()?.to_str()?;
    find_rbf(dir, &[base])
}

/// Main's `get_rbf` scan: in `dir`, the greatest (byte order) `.rbf` file
/// whose name starts (case-insensitively) with one of `prefixes` followed
/// by `.` or `_`.
pub fn find_rbf(dir: &Path, prefixes: &[&str]) -> Option<PathBuf> {
    let mut best: Option<String> = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !has_ext(&name, "rbf") || name.len() <= 4 {
            continue;
        }
        if prefixes.iter().any(|p| starts_with_core_name(&name, p))
            && best.as_deref().is_none_or(|b| b < name.as_str())
        {
            best = Some(name);
        }
    }
    best.map(|b| dir.join(b))
}

fn starts_with_core_name(name: &str, prefix: &str) -> bool {
    let n = name.as_bytes();
    let p = prefix.as_bytes();
    n.len() > p.len() && n[..p.len()].eq_ignore_ascii_case(p) && matches!(n[p.len()], b'.' | b'_')
}

fn has_ext(name: &str, ext: &str) -> bool {
    name.len() > ext.len() + 1
        && name.as_bytes()[name.len() - ext.len() - 1] == b'.'
        && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

/// Splits a core file name into its display name and date code, like
/// `get_display_name`: the extension is removed, then the name is cut at
/// the first `_20` followed by at least 6 characters; Main's date code is
/// what follows `_20` (`NES_20240315.rbf` → `NES`, `240315`).
pub fn split_core_name(file_name: &str) -> (&str, Option<&str>) {
    let stem =
        if has_ext(file_name, "rbf") || has_ext(file_name, "mra") || has_ext(file_name, "mgl") {
            &file_name[..file_name.len() - 4]
        } else {
            file_name
        };
    if !has_ext(file_name, "rbf") {
        return (stem, None);
    }
    match stem.find("_20") {
        Some(i) if stem.len() - (i + 3) >= 6 => (&stem[..i], Some(&stem[i + 3..])),
        _ => (stem, None),
    }
}

/// `NES_20240101.rbf` → `NES` (the name an `<rbf>` reference uses).
pub fn rbf_base_name(file_name: &str) -> &str {
    split_core_name(file_name).0
}

/// The arcade root of an `.mra` path (`set_arcade_root`): the path up to
/// and including the first directory starting with `_`
/// (`/media/fat/_Arcade/_Organized/x.mra` → `/media/fat/_Arcade`), or
/// `fallback_root` when there is none.
pub fn arcade_root(mra: &Path, fallback_root: &Path) -> PathBuf {
    let s = mra.to_string_lossy();
    if let Some(i) = s.find("/_")
        && let Some(j) = s[i + 1..].find('/')
    {
        return PathBuf::from(&s[..i + 1 + j]);
    }
    fallback_root.to_path_buf()
}

/// The text of the first `<rbf>` element of an MRA (`xml_scan_rbf`).
pub fn mra_rbf_name(mra_xml: &str) -> Option<&str> {
    let bytes = mra_xml.as_bytes();
    let mut from = 0;
    while let Some(off) = mra_xml[from..].find('<') {
        let start = from + off + 1;
        let tag_end = start + mra_xml[start..].find('>')?;
        let tag = &mra_xml[start..tag_end];
        let name_len = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag.len());
        if tag[..name_len].eq_ignore_ascii_case("rbf") && !tag.ends_with('/') {
            let text_end = tag_end + 1 + mra_xml[tag_end + 1..].find('<')?;
            let text = mra_xml[tag_end + 1..text_end].trim();
            return (!text.is_empty()).then_some(text);
        }
        from = tag_end + 1;
        if from >= bytes.len() {
            break;
        }
    }
    None
}

/// The core an `.mra` would load (`get_rbf` in arcade mode), or `None` when
/// it is not installed or the MRA cannot be read.
pub fn resolve_mra_rbf(mra: &Path, fallback_root: &Path) -> Option<PathBuf> {
    let xml = fs::read(mra).ok()?;
    let xml = String::from_utf8_lossy(&xml);
    let name = mra_rbf_name(&xml)?;
    let cores = arcade_root(mra, fallback_root).join("cores");
    let arcade_name = format!("Arcade-{name}");
    find_rbf(&cores, &[&arcade_name, name])
}

/// Kind of an entry of the core browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreKind {
    Rbf,
    Mra,
    Mgl,
}

/// One launchable entry of the core folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreEntry {
    /// Name without extension and date (`get_display_name`).
    pub name: String,
    /// Date code of an `.rbf` as Main shows it (`NES_20240101` → `240101`).
    pub date: Option<String>,
    pub path: PathBuf,
    pub kind: CoreKind,
    /// Folder it lives in, relative to the root (`_Console`, `_Arcade/_Organized`).
    pub folder: String,
}

/// Lists the cores of the `_*` folders under `root`, as the core browser
/// does (`ScanDirectory` with `SCANO_CORES`): only directories starting
/// with `_` are entered; `menu.rbf`, `menu_20*` and hidden files are
/// skipped. Sorted by folder, then name.
pub fn list_cores(root: &Path) -> Vec<CoreEntry> {
    let mut out = Vec::new();
    scan_core_dir(root, root, 0, &mut out);
    out.sort_by(|a, b| {
        (a.folder.as_str(), a.name.to_lowercase()).cmp(&(b.folder.as_str(), b.name.to_lowercase()))
    });
    out
}

const MAX_CORE_DEPTH: usize = 4;

fn scan_core_dir(root: &Path, dir: &Path, depth: usize, out: &mut Vec<CoreEntry>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            if name.starts_with('_') && depth < MAX_CORE_DEPTH {
                scan_core_dir(root, &path, depth + 1, out);
            }
            continue;
        }
        // Files directly in the root are not cores (menu.rbf, MiSTer, ...).
        if depth == 0 {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "menu.rbf" || lower.starts_with("menu_20") {
            continue;
        }
        let kind = if has_ext(&name, "rbf") {
            CoreKind::Rbf
        } else if has_ext(&name, "mra") {
            CoreKind::Mra
        } else if has_ext(&name, "mgl") {
            CoreKind::Mgl
        } else {
            continue;
        };
        let (display, date) = split_core_name(&name);
        let folder = dir
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.push(CoreEntry {
            name: display.to_string(),
            date: date.map(str::to_string),
            path,
            kind,
            folder,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    #[test]
    fn date_suffix_resolution_like_get_rbf() {
        let t = tempfile::tempdir().unwrap();
        let c = t.path().join("_Console");
        touch(&c.join("NES_20220101.rbf"));
        touch(&c.join("NES_20240315.rbf"));
        touch(&c.join("NESMusic_20250101.rbf"));
        touch(&c.join("SNES_20250101.rbf"));
        fs::create_dir_all(c.join("NES_29990101.rbf")).unwrap(); // a directory
        let got = resolve_rbf_in(t.path(), "_Console/NES").unwrap();
        assert_eq!(got, c.join("NES_20240315.rbf"));

        // Main quirk: the prefix match ignores case but the "newest" choice
        // is a case-sensitive strcmp, so a lowercase name wins.
        touch(&c.join("nes_20230101.RBF"));
        assert_eq!(
            resolve_rbf_in(t.path(), "_Console/NES").unwrap(),
            c.join("nes_20230101.RBF")
        );
        fs::remove_file(c.join("nes_20230101.RBF")).unwrap();

        // No date: NES.rbf vs NES_x: '_' > '.', the dated build wins.
        touch(&c.join("Gameboy.rbf"));
        assert_eq!(
            resolve_rbf_in(t.path(), "_Console/Gameboy").unwrap(),
            c.join("Gameboy.rbf")
        );
        touch(&c.join("Gameboy_20200101.rbf"));
        assert_eq!(
            resolve_rbf_in(t.path(), "_Console/Gameboy").unwrap(),
            c.join("Gameboy_20200101.rbf")
        );
        assert_eq!(resolve_rbf_in(t.path(), "_Console/PSX"), None);
        assert_eq!(resolve_rbf_in(t.path(), "_Missing/NES"), None);
    }

    #[test]
    fn split_names() {
        assert_eq!(split_core_name("NES_20240315.rbf"), ("NES", Some("240315")));
        assert_eq!(
            split_core_name("Atari.2600.ARM_20230101.rbf"),
            ("Atari.2600.ARM", Some("230101"))
        );
        assert_eq!(split_core_name("Minimig.rbf"), ("Minimig", None));
        assert_eq!(split_core_name("x_2023.rbf"), ("x_2023", None));
        assert_eq!(
            split_core_name("Pac-Man (Midway).mra"),
            ("Pac-Man (Midway)", None)
        );
        assert_eq!(rbf_base_name("PSX_20250101.rbf"), "PSX");
    }

    #[test]
    fn mra_core_lookup() {
        let t = tempfile::tempdir().unwrap();
        let arcade = t.path().join("_Arcade");
        let mra = arcade.join("_Organized").join("Pac-Man.mra");
        fs::create_dir_all(mra.parent().unwrap()).unwrap();
        fs::write(
            &mra,
            "<misterromdescription>\n<name>Pac-Man</name>\n<rbf alt=\"x\">pacman</rbf>\n</misterromdescription>",
        )
        .unwrap();
        assert_eq!(arcade_root(&mra, t.path()), arcade);
        assert_eq!(resolve_mra_rbf(&mra, t.path()), None);
        touch(&arcade.join("cores").join("Arcade-Pacman_20230101.rbf"));
        touch(&arcade.join("cores").join("Arcade-Pacman_20240101.rbf"));
        assert_eq!(
            resolve_mra_rbf(&mra, t.path()).unwrap(),
            arcade.join("cores").join("Arcade-Pacman_20240101.rbf")
        );
        assert_eq!(
            arcade_root(Path::new("/x/y.mra"), Path::new("/media/fat")),
            PathBuf::from("/media/fat")
        );
    }

    #[test]
    fn mra_rbf_text() {
        assert_eq!(mra_rbf_name("<a><RBF>jtcps1</RBF></a>"), Some("jtcps1"));
        assert_eq!(
            mra_rbf_name("<rbfx>no</rbfx><rbf/><rbf> sf2 </rbf>"),
            Some("sf2")
        );
        assert_eq!(mra_rbf_name("<a></a>"), None);
    }

    #[test]
    fn games_dir_search_order() {
        let t = tempfile::tempdir().unwrap();
        let s = Storage {
            fat: t.path().join("fat"),
            media: t.path().to_path_buf(),
        };
        assert_eq!(s.find_games_dir("NES"), None);
        fs::create_dir_all(s.fat.join("games/NES")).unwrap();
        assert_eq!(s.find_games_dir("NES").unwrap(), s.fat.join("games/NES"));
        fs::create_dir_all(t.path().join("usb1/games/NES")).unwrap();
        assert_eq!(
            s.find_games_dir("NES").unwrap(),
            t.path().join("usb1/games/NES")
        );
        fs::create_dir_all(t.path().join("usb0/NES")).unwrap();
        assert_eq!(s.find_games_dir("NES").unwrap(), t.path().join("usb0/NES"));
        fs::create_dir_all(s.fat.join("cifs/games/GBC")).unwrap();
        assert_eq!(
            s.all_games_dirs(&["NES", "GBC", "NES"]),
            vec![
                t.path().join("usb0/NES"),
                t.path().join("usb1/games/NES"),
                s.fat.join("games/NES"),
                s.fat.join("cifs/games/GBC"),
            ]
        );
    }

    #[test]
    fn core_browser_listing() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("menu.rbf"));
        touch(&r.join("MiSTer"));
        touch(&r.join("_Console/NES_20240101.rbf"));
        touch(&r.join("_Console/menu_20240101.rbf"));
        touch(&r.join("_Console/readme.txt"));
        touch(&r.join("_Console/.hidden.rbf"));
        touch(&r.join("_Arcade/Pac-Man.mra"));
        touch(&r.join("_Arcade/cores/Arcade-Pacman_20240101.rbf"));
        touch(&r.join("_Arcade/_Alternatives/Pac-Man (Bootleg).mra"));
        touch(&r.join("_Other/Game.mgl"));
        touch(&r.join("games/NES/x.rbf"));
        let names: Vec<(String, String, CoreKind)> = list_cores(r)
            .into_iter()
            .map(|e| (e.folder, e.name, e.kind))
            .collect();
        assert_eq!(
            names,
            vec![
                ("_Arcade".into(), "Pac-Man".into(), CoreKind::Mra),
                (
                    "_Arcade/_Alternatives".into(),
                    "Pac-Man (Bootleg)".into(),
                    CoreKind::Mra
                ),
                ("_Console".into(), "NES".into(), CoreKind::Rbf),
                ("_Other".into(), "Game".into(), CoreKind::Mgl),
            ]
        );
    }
}
