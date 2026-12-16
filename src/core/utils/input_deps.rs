//! MiSTerStation addition (not in ES): the record of what a computation
//! read from the file system and the settings, for the library index
//! (`app::library_index`): a system's folder scan and gamelist reading
//! (`SystemData::populate`) is run with [`record`], and its result is
//! reused at a later start while every input recorded here still gives the
//! same answer.
//!
//! The functions that read an input ([`file_system_util`]'s listings and
//! `stat`s, `XmlDocument::load_file`, the settings' getters...) call
//! [`note`] with what they answered; nothing is kept outside [`record`]
//! (one thread-local flag read per call, on the thread that reads).
//!
//! Besides the inputs, the effects a computation has on process-wide
//! state that a later reuse must reproduce ([`Effect`]: the answers of
//! `exists`' cache, the listings warmed for `PreloadMedias`) are recorded.
//!
//! [`file_system_util`]: super::file_system_util

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::os::unix::fs::MetadataExt;

/// The `stat`-like questions [`Dep::Fs`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FsQuery {
    /// `exists`: `stat` succeeds.
    Exists = 0,
    /// `isDirectory` (follows links).
    IsDirectory = 1,
    /// `isRegularFile` (follows links).
    IsRegularFile = 2,
    /// `isSymlink` (`lstat`).
    IsSymlink = 3,
}

impl FsQuery {
    /// The query of its number ([`FsQuery`] as `u8`).
    #[must_use]
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Exists,
            1 => Self::IsDirectory,
            2 => Self::IsRegularFile,
            3 => Self::IsSymlink,
            _ => return None,
        })
    }

    /// Asks the file system again (no cache).
    #[must_use]
    pub fn ask(self, path: &str) -> bool {
        let path = super::file_system_util::generic_path(path);
        match self {
            Self::Exists => std::fs::metadata(&*path).is_ok(),
            Self::IsDirectory => std::fs::metadata(&*path).is_ok_and(|m| m.is_dir()),
            Self::IsRegularFile => std::fs::metadata(&*path).is_ok_and(|m| m.is_file()),
            Self::IsSymlink => {
                std::fs::symlink_metadata(&*path).is_ok_and(|m| m.file_type().is_symlink())
            }
        }
    }
}

/// The settings getters [`Dep::Setting`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SettingGetter {
    Bool = 0,
    Int = 1,
    Float = 2,
    String = 3,
    /// `get_bool_or(name, arg)`.
    BoolOr = 4,
    /// `get_int_or(name, arg)`.
    IntOr = 5,
    /// `get_float_or(name, arg)`.
    FloatOr = 6,
    /// `get_string_or(name, arg)`.
    StringOr = 7,
    /// `get_bool_stored(name)`.
    BoolStored = 8,
    /// `with_string(name)`: the value or nothing.
    WithString = 9,
}

impl SettingGetter {
    /// The getter of its number ([`SettingGetter`] as `u8`).
    #[must_use]
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Bool,
            1 => Self::Int,
            2 => Self::Float,
            3 => Self::String,
            4 => Self::BoolOr,
            5 => Self::IntOr,
            6 => Self::FloatOr,
            7 => Self::StringOr,
            8 => Self::BoolStored,
            9 => Self::WithString,
            _ => return None,
        })
    }
}

/// What a file's content is identified by: its size and modification
/// time, compared for equality (never ordered: the clock may be wrong).
/// Inode and device numbers are left out: FAT and exFAT make them up at
/// each mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileSig {
    pub size: u64,
    pub mtime: i64,
    pub mtime_nsec: u32,
}

impl FileSig {
    /// The signature of `metadata`.
    #[must_use]
    pub fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            size: metadata.len(),
            mtime: metadata.mtime(),
            mtime_nsec: u32::try_from(metadata.mtime_nsec()).unwrap_or(0),
        }
    }

    /// The signature of the file at `path` now (`None`: missing, or not a
    /// regular file).
    #[must_use]
    pub fn of_path(path: &str) -> Option<Self> {
        std::fs::metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|m| Self::of(&m))
    }
}

/// An input a recorded computation read, with what it gave.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Dep {
    /// A `stat`-like question and its answer.
    Fs {
        query: FsQuery,
        path: String,
        answer: bool,
    },
    /// `getDirectoryFiles(path)`: the entries' count and [`listing_hash`].
    Listing { path: String, count: u32, hash: u64 },
    /// `getDirContent(path, recursive)`: the entries' count and hash.
    DirContent {
        path: String,
        recursive: bool,
        count: u32,
        hash: u64,
    },
    /// `getCanonicalPath(path)`.
    Canonical { path: String, target: String },
    /// A file read whole (`None`: it could not be opened, or is not a
    /// regular file).
    File { path: String, sig: Option<FileSig> },
    /// A setting read through `getter` (`arg`: the default of the `_or`
    /// getters), and its value as text.
    Setting {
        getter: SettingGetter,
        name: String,
        arg: String,
        value: String,
    },
    /// An input of a kind its reader knows (the library index's own:
    /// gamelist recovery, resource files...).
    Custom {
        kind: u8,
        key: String,
        value: String,
    },
    /// The computation read something no other dependency describes: its
    /// result cannot be reused.
    Uncacheable,
}

/// An effect on process-wide state a reuse must reproduce.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Effect {
    /// `exists(path)` answered and cached `answer`.
    ExistsCached { path: String, answer: bool },
    /// `warmDirectoryCache(path)` (Batocera's listing cache).
    Warm { path: String },
    /// An effect of a kind its writer knows.
    Custom {
        kind: u8,
        key: String,
        value: String,
    },
}

/// What [`record`] collected, each once, in the order first seen.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub deps: Vec<Dep>,
    pub effects: Vec<Effect>,
}

#[derive(Default)]
struct Recorder {
    recorded: Recorded,
    seen_deps: std::collections::HashSet<Dep>,
    seen_effects: std::collections::HashSet<Effect>,
}

thread_local! {
    /// Whether this thread records (read by every hooked reader).
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

/// Whether this thread records its inputs (see [`record`]).
#[inline]
#[must_use]
pub fn recording() -> bool {
    RECORDING.with(Cell::get)
}

/// Runs `f`, recording the inputs it reads and the effects it has on this
/// thread. Not nested: an inner call records into the outer one.
pub fn record<R>(f: impl FnOnce() -> R) -> (R, Recorded) {
    // (stopped even if `f` unwinds: debug and test builds catch panics)
    struct Stop;
    impl Drop for Stop {
        fn drop(&mut self) {
            RECORDING.with(|r| r.set(false));
        }
    }

    if recording() {
        return (f(), Recorded::default());
    }
    RECORDER.with_borrow_mut(|r| *r = Some(Recorder::default()));
    RECORDING.with(|r| r.set(true));
    let stop = Stop;
    let result = f();
    drop(stop);
    let recorded = RECORDER
        .with_borrow_mut(Option::take)
        .map(|r| r.recorded)
        .unwrap_or_default();
    (result, recorded)
}

/// Records `dep` (nothing outside [`record`]).
pub fn note(dep: Dep) {
    if !recording() {
        return;
    }
    RECORDER.with_borrow_mut(|r| {
        if let Some(r) = r.as_mut()
            && r.seen_deps.insert(dep.clone())
        {
            r.recorded.deps.push(dep);
        }
    });
}

/// Records `effect` (nothing outside [`record`]).
pub fn note_effect(effect: Effect) {
    if !recording() {
        return;
    }
    RECORDER.with_borrow_mut(|r| {
        if let Some(r) = r.as_mut()
            && r.seen_effects.insert(effect.clone())
        {
            r.recorded.effects.push(effect);
        }
    });
}

/// Records the answer of a `stat`-like question.
#[inline]
pub fn note_fs(query: FsQuery, path: &str, answer: bool) {
    if recording() {
        note(Dep::Fs {
            query,
            path: path.to_owned(),
            answer,
        });
    }
}

/// Records the read of the file at `path`, whose metadata (taken on the
/// open file before reading it) is `metadata` (`None`: not opened).
#[inline]
pub fn note_file(path: &str, metadata: Option<&std::fs::Metadata>) {
    if recording() {
        note(Dep::File {
            path: path.to_owned(),
            sig: metadata.filter(|m| m.is_file()).map(FileSig::of),
        });
    }
}

/// Records a setting read and its value (`value` built only when
/// recording).
#[inline]
pub fn note_setting(getter: SettingGetter, name: &str, arg: &str, value: impl FnOnce() -> String) {
    if recording() {
        note(Dep::Setting {
            getter,
            name: name.to_owned(),
            arg: arg.to_owned(),
            value: value(),
        });
    }
}

/// The hash of a folder's entries, whatever their order: the wrapping sum
/// of each entry's hash (its text and flags, with the standard library's
/// default hasher and its fixed keys), and their count. Stable for one build of the program (the index records
/// the program it was made by).
#[must_use]
pub fn listing_hash<'a>(entries: impl Iterator<Item = (&'a str, u8)>) -> (u32, u64) {
    let mut count = 0u32;
    let mut sum = 0u64;
    for (text, flags) in entries {
        let mut h = std::hash::DefaultHasher::new();
        text.hash(&mut h);
        flags.hash(&mut h);
        sum = sum.wrapping_add(h.finish());
        count = count.wrapping_add(1);
    }
    (count, sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_outside_a_record() {
        note_fs(FsQuery::Exists, "/x", true);
        assert!(!recording());
        let ((), rec) = record(|| {
            assert!(recording());
            note_fs(FsQuery::Exists, "/a", true);
            note_fs(FsQuery::Exists, "/a", true);
            note_fs(FsQuery::IsDirectory, "/a", false);
            note_effect(Effect::Warm { path: "/m".into() });
            note_effect(Effect::Warm { path: "/m".into() });
            // a nested record records into the outer one
            let ((), inner) = record(|| note(Dep::Uncacheable));
            assert_eq!(inner, Recorded::default());
        });
        assert!(!recording());
        assert_eq!(
            rec.deps,
            [
                Dep::Fs {
                    query: FsQuery::Exists,
                    path: "/a".into(),
                    answer: true
                },
                Dep::Fs {
                    query: FsQuery::IsDirectory,
                    path: "/a".into(),
                    answer: false
                },
                Dep::Uncacheable,
            ]
        );
        assert_eq!(rec.effects, [Effect::Warm { path: "/m".into() }]);
    }

    #[test]
    fn listing_hash_ignores_the_order() {
        let a = [("x", 1u8), ("y", 0)];
        let b = [("y", 0u8), ("x", 1)];
        assert_eq!(
            listing_hash(a.iter().copied()),
            listing_hash(b.iter().copied())
        );
        assert_ne!(
            listing_hash(a.iter().copied()),
            listing_hash([("x", 0u8), ("y", 0)].iter().copied())
        );
        assert_eq!(listing_hash(std::iter::empty()), (0, 0));
    }

    #[test]
    fn queries_ask_the_file_system() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_str().unwrap();
        std::fs::write(format!("{base}/f"), "x").unwrap();
        std::os::unix::fs::symlink(format!("{base}/f"), format!("{base}/l")).unwrap();
        for v in 0..4 {
            assert_eq!(FsQuery::from_u8(v).unwrap() as u8, v);
        }
        assert_eq!(FsQuery::from_u8(4), None);
        assert!(FsQuery::Exists.ask(&format!("{base}/f")));
        assert!(!FsQuery::Exists.ask(&format!("{base}/g")));
        assert!(FsQuery::IsDirectory.ask(base));
        assert!(FsQuery::IsRegularFile.ask(&format!("{base}/l")));
        assert!(FsQuery::IsSymlink.ask(&format!("{base}/l")));
        assert!(!FsQuery::IsSymlink.ask(&format!("{base}/f")));
        let sig = FileSig::of_path(&format!("{base}/f")).unwrap();
        assert_eq!(sig.size, 1);
        assert_eq!(FileSig::of_path(base), None);
        for v in 0..10 {
            assert_eq!(SettingGetter::from_u8(v).unwrap() as u8, v);
        }
        assert_eq!(SettingGetter::from_u8(10), None);
    }
}
