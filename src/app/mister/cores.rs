//! `mister::cores`: not an ES file (platform layer).
//!
//! Installed cores, found the way Main_MiSTer finds them:
//!
//! * core files carry a build date: `NES_20240101.rbf`. Main resolves a
//!   dateless reference (`_Console/NES`) by listing the directory and
//!   keeping the greatest name (`strcmp`) that starts, case-insensitively,
//!   with `NES` followed by `.` or `_` (`support/arcade/mra_loader.cpp`,
//!   `get_rbf`). Arcade cores are looked up in `<arcade root>/cores` as
//!   `Arcade-<name>` or `<name>`; the date is cut from names like Main's
//!   `get_display_name` (`file_io.cpp`).

use std::fs;
use std::path::{Path, PathBuf};

/// Where the storages are mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    /// Main's root dir (`getRootDir()`), normally `/media/fat`.
    pub fat: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            fat: PathBuf::from(super::paths::MEDIA_FAT),
        }
    }
}

impl Storage {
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

/// The core an `.mgl` would load (`get_rbf` for an MGL, `xml_load`), or
/// `None` when it is not installed, or the MGL cannot be read or names
/// none: its first `<rbf>`, joined to Main's root `root` as text
/// (`get_rbf_path`: an absolute reference is not found, as in Main), the
/// newest dated file of that name in its folder.
#[must_use]
pub fn resolve_mgl_rbf(mgl: &Path, root: &Path) -> Option<PathBuf> {
    let xml = fs::read(mgl).ok()?;
    let xml = String::from_utf8_lossy(&xml);
    let reference = mra_rbf_name(&xml)?;
    let full = PathBuf::from(format!("{}/{reference}", root.display()));
    let dir = full.parent()?;
    let base = full.file_name()?.to_str()?;
    find_rbf(dir, &[base])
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

    /// An MGL's core (a favorite's, a `_Console` profile's, a collection's)
    /// is found as `get_rbf` finds it, wherever the MGL is.
    #[test]
    fn mgl_core_lookup() {
        let t = tempfile::tempdir().unwrap();
        let mgl = t.path().join("_@Favorites").join("_Sub").join("Zelda.mgl");
        fs::create_dir_all(mgl.parent().unwrap()).unwrap();
        fs::write(
            &mgl,
            "<mistergamedescription>\n\t<rbf>_Console/SNES</rbf>\n\t\
             <file delay=\"1\" type=\"f\" index=\"0\" path=\"/media/fat/games/SNES/Zelda.sfc\"/>\n\
             </mistergamedescription>\n",
        )
        .unwrap();
        assert_eq!(resolve_mgl_rbf(&mgl, t.path()), None);
        touch(&t.path().join("_Console/SNES_20230101.rbf"));
        touch(&t.path().join("_Console/SNES_20250101.rbf"));
        assert_eq!(
            resolve_mgl_rbf(&mgl, t.path()).unwrap(),
            t.path().join("_Console/SNES_20250101.rbf")
        );
        // a core at the root (no folder in the reference)
        fs::write(
            &mgl,
            "<mistergamedescription><rbf>Menu2</rbf></mistergamedescription>",
        )
        .unwrap();
        assert_eq!(resolve_mgl_rbf(&mgl, t.path()), None);
        touch(&t.path().join("Menu2_20200101.rbf"));
        assert_eq!(
            resolve_mgl_rbf(&mgl, t.path()).unwrap(),
            t.path().join("Menu2_20200101.rbf")
        );
        // Main joins an absolute reference to its root: never found
        let absolute = format!(
            "<mistergamedescription><rbf>{}</rbf></mistergamedescription>",
            t.path().join("_Console/SNES").display()
        );
        fs::write(&mgl, absolute).unwrap();
        assert_eq!(resolve_mgl_rbf(&mgl, t.path()), None);
        // no <rbf>, or no file
        fs::write(&mgl, "<mistergamedescription/>").unwrap();
        assert_eq!(resolve_mgl_rbf(&mgl, t.path()), None);
        assert_eq!(resolve_mgl_rbf(&t.path().join("gone.mgl"), t.path()), None);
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
}
