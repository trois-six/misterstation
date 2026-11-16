//! The file options of `MiSTer.ini`: the directories their choices come
//! from and the listing a picker offers.
//!
//! The options themselves (`vfilter_default`, `vfilter_vertical_default`,
//! `vfilter_scanlines_default`, `vfilter_interlace_default`,
//! `shmask_default`, `preset_default`, `afilter_default`) are read and
//! written through [`super::ini`]'s option table, like every other INI
//! option (SYSTEM SETTINGS > VIDEO & AUDIO). Values are paths relative to
//! their directory under Main's root (`filters/`, `shadow_masks/`,
//! `presets/`, `filters_audio/`, `gamma/`), as Main_MiSTer reads them
//! (`video.cpp`, `audio.cpp` at `afb917f`); [`list_files`] lists the
//! choices.
//!
//! Cost: none until a picker opens; [`list_files`] walks one directory
//! tree on the SD card (call it on the menu's worker).

use std::path::Path;

/// The directory a file option of `MiSTer.ini` picks from (`name`
/// lower-case); `None` for the other options.
pub fn file_kind(name: &str) -> Option<FileKind> {
    Some(match name {
        "vfilter_default"
        | "vfilter_vertical_default"
        | "vfilter_scanlines_default"
        | "vfilter_interlace_default" => FileKind::Filters,
        "shmask_default" => FileKind::ShadowMasks,
        "preset_default" => FileKind::Presets,
        "afilter_default" => FileKind::AudioFilters,
        _ => return None,
    })
}

/// The directories of [`list_files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// `filters/` (`COEFF_DIR`), `.txt`.
    Filters,
    /// `shadow_masks/`, `.txt`.
    ShadowMasks,
    /// `presets/`, `.ini`.
    Presets,
    /// `filters_audio/`, `.txt`.
    AudioFilters,
    /// `gamma/`, `.txt` (Main has no INI default for it; its OSD only).
    Gamma,
}

impl FileKind {
    /// The directory under Main's root, spelled as the distribution
    /// installs it (exFAT ignores case; Main writes it lower-case).
    pub fn dir(self) -> &'static str {
        match self {
            FileKind::Filters => "Filters",
            FileKind::ShadowMasks => "Shadow_Masks",
            FileKind::Presets => "Presets",
            FileKind::AudioFilters => "Filters_Audio",
            FileKind::Gamma => "Gamma",
        }
    }

    /// The file extension Main's file browser shows.
    pub fn extension(self) -> &'static str {
        match self {
            FileKind::Presets => "ini",
            _ => "txt",
        }
    }
}

/// Deepest directory level [`list_files`] descends to.
const MAX_DEPTH: usize = 4;

/// The files a picker offers for `kind`, relative to its directory under
/// `root_dir` (Main's `getRootDir()`), `/`-separated, sorted
/// case-insensitively. Names Main could not read back from the INI
/// (characters it drops, too long) are left out. Hidden entries are
/// skipped; subdirectories are followed up to 4 levels.
pub fn list_files(root_dir: &Path, kind: FileKind) -> Vec<String> {
    let mut out = Vec::new();
    walk(&root_dir.join(kind.dir()), "", kind, 0, &mut out);
    out.sort_by_key(|s| s.to_ascii_lowercase());
    out
}

fn walk(dir: &Path, prefix: &str, kind: FileKind, depth: usize, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{prefix}{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth + 1 < MAX_DEPTH {
                walk(&e.path(), &format!("{rel}/"), kind, depth + 1, out);
            }
        } else if Path::new(&name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(kind.extension()))
            && super::ini::validate(file_option(kind), &rel).is_ok()
        {
            out.push(rel);
        }
    }
}

/// An option holding files of `kind`, for validation.
fn file_option(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Filters | FileKind::Gamma => "vfilter_default",
        FileKind::ShadowMasks => "shmask_default",
        FileKind::Presets => "preset_default",
        FileKind::AudioFilters => "afilter_default",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_pickers() {
        let t = tempfile::tempdir().unwrap();
        let w = |p: &str| {
            let p = t.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        };
        w("Filters/Scanlines/Scan 25.txt");
        w("Filters/blur.TXT");
        w("Filters/readme.md");
        w("Filters/.hidden.txt");
        w("Filters/Bad 'quote'.txt");
        w("Presets/Core Specific/Game Boy.ini");
        w("Presets/Core Specific/Game & Watch.ini");
        w("Filters_Audio/a/b/c/d/deep.txt");
        assert_eq!(
            list_files(t.path(), FileKind::Filters),
            ["blur.TXT", "Scanlines/Scan 25.txt"]
        );
        assert_eq!(
            list_files(t.path(), file_kind("vfilter_interlace_default").unwrap()),
            list_files(t.path(), FileKind::Filters)
        );
        assert_eq!(file_kind("shmask_default"), Some(FileKind::ShadowMasks));
        assert_eq!(file_kind("afilter_default"), Some(FileKind::AudioFilters));
        assert_eq!(file_kind("video_mode"), None);
        assert_eq!(
            list_files(t.path(), file_kind("preset_default").unwrap()),
            ["Core Specific/Game Boy.ini"]
        );
        assert!(list_files(t.path(), FileKind::AudioFilters).is_empty());
        assert!(list_files(t.path(), FileKind::Gamma).is_empty());
    }
}
