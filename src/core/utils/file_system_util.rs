//! Port of `es-core/src/utils/FileSystemUtil.{h,cpp}` (`Utils::FileSystem`).
//!
//! Paths are generic strings (`/` separators) like in ES. Only the Linux /
//! Unix branches are ported; the `_WIN32` ones are skipped.
//!
//! Like ES, [`exists`] caches every answer for the lifetime of the process
//! (keyed by the path string as given); only [`remove_file`] and
//! [`create_directory`] update the cache. This avoids re-`stat`ing files on
//! slow SD cards, and is also an ES quirk: a file created by other means
//! after a negative answer is still reported missing.
//!
//! Batocera additions:
//!
//! * [`get_directory_files`] (`getDirectoryFiles`): a listing with the
//!   type of each entry taken from `readdir` (no `stat` per entry).
//! * Directory listing cache (Batocera's `FileCache` folder entries, V14):
//!   [`warm_directory_cache`] lists a folder once and keeps the names of
//!   its entries; [`exists`] then answers for any file of that folder
//!   without a `stat` (an entry missing from the listing does not exist).
//!   [`preload_file_system_cache`] warms the media folders of a ROM folder
//!   on a short-lived thread when a system is focused. The listings are
//!   kept current by [`remove_file`], [`create_directory`],
//!   [`write_file_atomic`] and [`note_file_created`] (for files written by
//!   other means). Nothing is listed or kept until a folder is warmed; RAM
//!   is the entry names (about 50 to 100 bytes each).
//!
//! File names that are not valid UTF-8 are converted lossily (ES handles
//! raw bytes); such entries cannot be opened again through these paths.
//!
//! Performance (same results as ES): [`generic_path`] borrows a path that
//! is already generic instead of copying it (every function here
//! normalizes its arguments first, like ES), strings built here from
//! valid strings are not validated as UTF-8 again, [`exists_as`] lets
//! a caller answer [`exists`] for another spelling of a file already
//! `stat`ed, [`exists`]'s cache keeps each folder once for all its
//! paths (`ExistsIndex`), [`get_canonical_path`] neither `stat`s nor asks
//! the cwd for an absolute path (its own absolute path), and
//! [`get_canonical_path_with`] lets a caller answer the symbolic link
//! checks (a theme loading pass remembers them per folder).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use crate::core::test_lock;
use crate::core::utils::input_deps;

static HOME_PATH: Mutex<String> = Mutex::new(String::new());
static EXE_PATH: Mutex<String> = Mutex::new(String::new());
static PATH_EXISTS_INDEX: LazyLock<Mutex<ExistsIndex>> =
    LazyLock::new(|| Mutex::new(ExistsIndex::default()));

/// ES's `pathExistsIndex` (path string as given -> `exists` answer), stored
/// by folder: the part of a path up to its last `/` is kept once for all
/// the paths of that folder, each path keeps only its file name. The games
/// of a gamelist share their folder, so with 8,050 games the index holds
/// the file names and a table per folder instead of 8,050 full paths
/// (1.37 MB of strings and 0.96 MB of table in the harness's large home).
/// Same keys as ES's map: the split is exact (`folder + name == path`),
/// nothing is normalized.
#[derive(Debug, Default)]
struct ExistsIndex {
    folders: HashMap<Box<str>, HashMap<Box<str>, bool>>,
}

impl ExistsIndex {
    /// `path` as (folder with its trailing `/`, file name); a path without
    /// `/` has an empty folder.
    fn split(path: &str) -> (&str, &str) {
        path.split_at(path.rfind('/').map_or(0, |i| i + 1))
    }

    fn get(&self, path: &str) -> Option<bool> {
        let (folder, name) = Self::split(path);
        self.folders.get(folder)?.get(name).copied()
    }

    fn insert(&mut self, path: &str, answer: bool) {
        let (folder, name) = Self::split(path);
        let names = match self.folders.get_mut(folder) {
            Some(names) => names,
            None => self.folders.entry(folder.into()).or_default(),
        };
        match names.get_mut(name) {
            Some(known) => *known = answer,
            None => {
                names.insert(name.into(), answer);
            }
        }
    }

    fn clear(&mut self) {
        self.folders.clear();
    }
}

/// The listed folders (generic path) and the names of their entries.
static LISTINGS: LazyLock<Mutex<HashMap<String, HashSet<Box<str>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Whether [`LISTINGS`] may hold anything (skips its lock in [`exists`]
/// until a folder is warmed).
static LISTINGS_USED: AtomicBool = AtomicBool::new(false);
/// The ROM folders [`preload_file_system_cache`] was called for.
static PRELOADED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// ES builds paths as `std::string` bytes; paths read from the system
/// (`getcwd`, `readlink`, `$HOME`) are decoded lossily. Every edit done here
/// is on ASCII bytes, so the strings it builds stay valid UTF-8 without a
/// re-validation.
fn from_bytes(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `s` as a generic path, reusing `s` when it already is one.
fn into_generic(s: String) -> String {
    let generic = generic_path(&s);
    if matches!(generic, Cow::Borrowed(b) if b.len() == s.len()) {
        return s;
    }
    generic.into_owned()
}

/// The generic path of the entry `name` of the folder `path` (a generic
/// path): `getGenericPath(path + "/" + name)`, one allocation, and the name
/// only validated as UTF-8 (lossily, see the module documentation).
fn entry_path(path: &str, name: &std::ffi::OsStr) -> String {
    let name = String::from_utf8_lossy(name.as_bytes());
    let mut full_name = String::with_capacity(path.len() + 1 + name.len());
    full_name.push_str(path);
    full_name.push('/');
    full_name.push_str(&name);
    into_generic(full_name)
}

/// `getDirContent(path, recursive = false)`: every entry (except `.` and
/// `..`) as a generic path, sorted byte-wise.
pub fn get_dir_content(path: &str, recursive: bool) -> Vec<String> {
    let content_list = dir_content(path, recursive);
    // (the library index: what this listing gave)
    if input_deps::recording() {
        let (count, hash) = input_deps::listing_hash(content_list.iter().map(|p| (p.as_str(), 0)));
        input_deps::note(input_deps::Dep::DirContent {
            path: path.to_owned(),
            recursive,
            count,
            hash,
        });
    }
    content_list
}

/// [`get_dir_content`]'s listing.
fn dir_content(path: &str, recursive: bool) -> Vec<String> {
    let path = generic_path(path);
    let mut content_list = Vec::new();

    // only parse the directory, if it's a directory
    if is_directory(&path)
        && let Ok(dir) = std::fs::read_dir(&*path)
    {
        // loop over all files in the directory
        // (read_dir already ignores "." and "..")
        for entry in dir.flatten() {
            let full_name = entry_path(&path, &entry.file_name());

            // ES merges the sub-list here; the final sort makes the
            // order of insertion irrelevant
            let sub = recursive && is_directory(&full_name);
            if sub {
                let children = dir_content(&full_name, true);
                content_list.push(full_name);
                content_list.extend(children);
            } else {
                content_list.push(full_name);
            }
        }
    }

    // sort the content list
    content_list.sort_unstable();

    // return the content list
    content_list
}

/// `FileInfo` of Batocera's `getDirectoryFiles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// The generic path of the entry.
    pub path: String,
    /// The file name starts with `.`.
    pub hidden: bool,
    /// A folder, or a link to a folder.
    pub directory: bool,
    /// A symbolic link.
    pub symlink: bool,
}

/// Batocera's `getDirectoryFiles`: every entry of the folder (except `.`
/// and `..`), sorted byte-wise like [`get_dir_content`], with its type
/// from `readdir` (`d_type`): no `stat` per entry, except for symbolic
/// links (followed) and on file systems that do not report the type.
/// A missing folder gives an empty list.
pub fn get_directory_files(path: &str) -> Vec<FileInfo> {
    let path = generic_path(path);
    let mut content_list = Vec::new();

    if let Ok(dir) = std::fs::read_dir(&*path) {
        for entry in dir.flatten() {
            let name = entry.file_name();
            let full_name = entry_path(&path, &name);
            let (directory, symlink) = match entry.file_type() {
                Ok(t) if t.is_symlink() => (
                    std::fs::metadata(&full_name).is_ok_and(|m| m.is_dir()),
                    true,
                ),
                Ok(t) => (t.is_dir(), false),
                Err(_) => (false, false),
            };
            content_list.push(FileInfo {
                hidden: name.as_bytes().first() == Some(&b'.'),
                path: full_name,
                directory,
                symlink,
            });
        }
    }

    content_list.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    if input_deps::recording() {
        let (count, hash) = listing_hash(&content_list);
        input_deps::note(input_deps::Dep::Listing {
            path: path.into_owned(),
            count,
            hash,
        });
    }
    content_list
}

/// The [`input_deps::listing_hash`] of a [`get_directory_files`] listing
/// (the library index checks a folder's listing with it).
#[must_use]
pub fn listing_hash(content_list: &[FileInfo]) -> (u32, u64) {
    input_deps::listing_hash(content_list.iter().map(|f| {
        (
            f.path.as_str(),
            u8::from(f.hidden) | u8::from(f.directory) << 1 | u8::from(f.symlink) << 2,
        )
    }))
}

/// V14: lists `path` once and keeps the names of its entries, so that
/// [`exists`] answers for its files without a `stat`. Returns false when
/// the folder cannot be listed (nothing is kept). Already listed: no I/O.
pub fn warm_directory_cache(path: &str) -> bool {
    input_deps::note_effect(input_deps::Effect::Warm {
        path: path.to_owned(),
    });
    let path = get_generic_path(path);
    if lock(&LISTINGS).contains_key(&path) {
        return true;
    }

    let Ok(dir) = std::fs::read_dir(&path) else {
        return false;
    };
    let names: HashSet<Box<str>> = dir
        .flatten()
        .map(|e| String::from_utf8_lossy(e.file_name().as_bytes()).into())
        .collect();

    lock(&LISTINGS).entry(path).or_insert(names);
    LISTINGS_USED.store(true, Ordering::Release);
    true
}

/// Whether `path`'s folder is listed (see [`warm_directory_cache`]).
#[cfg(test)]
pub fn is_directory_cached(path: &str) -> bool {
    LISTINGS_USED.load(Ordering::Acquire) && lock(&LISTINGS).contains_key(&*generic_path(path))
}

/// The answer of the listing of `path`'s folder, if it is listed.
fn listed_exists(path: &str) -> Option<bool> {
    if !LISTINGS_USED.load(Ordering::Acquire) {
        return None;
    }
    let generic = generic_path(path);
    let (parent, name) = generic.rsplit_once('/')?;
    let parent = if parent.is_empty() { "/" } else { parent };
    lock(&LISTINGS)
        .get(parent)
        .map(|names| names.contains(name))
}

/// Updates the listing of `path`'s folder, if it is listed.
fn update_listing(path: &str, present: bool) {
    if !LISTINGS_USED.load(Ordering::Acquire) {
        return;
    }
    let generic = generic_path(path);
    let Some((parent, name)) = generic.rsplit_once('/') else {
        return;
    };
    let parent = if parent.is_empty() { "/" } else { parent };
    if let Some(names) = lock(&LISTINGS).get_mut(parent) {
        if present {
            names.insert(name.into());
        } else {
            names.remove(name);
        }
    }
}

/// Records a file written without this module (downloads, renames...):
/// [`exists`] reports it from now on.
pub fn note_file_created(path: &str) {
    lock(&PATH_EXISTS_INDEX).insert(path, true);
    update_listing(path, true);
}

/// Batocera's UPDATE GAMELISTS (`reloadAllGames`): forgets every cached
/// [`exists`] answer, so files added or removed since are seen.
pub fn reset_exists_cache() {
    lock(&PATH_EXISTS_INDEX).clear();
}

/// Batocera's `FileSystemCache::reset`: forgets every listing (the
/// [`exists`] answers of ES's cache are kept, as in ES).
pub fn reset_directory_cache() {
    lock(&LISTINGS).clear();
    lock(&PRELOADED).clear();
    LISTINGS_USED.store(false, Ordering::Release);
}

/// Batocera's `preloadFileSystemCache`: the first time it is called for a
/// ROM folder (a system gets the focus), lists its `images`, `videos` and
/// `manuals` folders on a short-lived background thread
/// ([`warm_directory_cache`]). The caller checks `UseFileCache`.
///
/// Not done (no user yet): Batocera also lists the system's save folder
/// for the save states.
pub fn preload_file_system_cache(path: &str) {
    if path.is_empty() || !lock(&PRELOADED).insert(path.to_owned()) {
        return;
    }

    let dir = get_generic_path(path);
    let spawned = std::thread::Builder::new()
        .name("PreloadFileSystemCache".to_owned())
        .spawn(move || {
            for media in ["images", "videos", "manuals"] {
                warm_directory_cache(&format!("{dir}/{media}"));
            }
        });
    if let Err(e) = spawned {
        log::warn!("preloadFileSystemCache: {e}");
    }
}

/// `getPathList`: the non-empty components of the generic path.
pub fn get_path_list(path: &str) -> Vec<String> {
    let path = generic_path(path);
    let mut path_list = Vec::new();

    // split at '/'
    for part in path.split('/') {
        if !part.is_empty() {
            path_list.push(part.to_owned());
        }
    }

    // return the path list
    path_list
}

/// `setHomePath`.
pub fn set_home_path(path: &str) {
    test_lock::assert_held("file_system_util::set_home_path");
    *lock(&HOME_PATH) = get_generic_path(path);
}

/// `getHomePath`: computed once: the exe folder if it holds
/// `.emulationstation/es_systems.cfg`, else `$HOME`, else the cwd.
pub fn get_home_path() -> String {
    test_lock::assert_read("file_system_util::get_home_path");
    // only construct the homepath once
    {
        let home = lock(&HOME_PATH);
        if !home.is_empty() {
            return home.clone();
        }
    }

    let mut home_path = String::new();

    // check if "getExePath()/.emulationstation/es_systems.cfg" exists
    if exists(&(get_exe_path() + "/.emulationstation/es_systems.cfg")) {
        home_path = get_exe_path();
    }

    // check for HOME environment variable
    if home_path.is_empty()
        && let Some(env_home) = std::env::var_os("HOME")
    {
        home_path = generic_path(&String::from_utf8_lossy(env_home.as_bytes())).into_owned();
    }

    // no homepath found, fall back to current working directory
    if home_path.is_empty() {
        home_path = get_cwd_path();
    }

    let mut home = lock(&HOME_PATH);
    if home.is_empty() {
        *home = home_path;
    }

    // return constructed homepath
    home.clone()
}

/// `getCWDPath`: the current working directory, `""` if `getcwd` fails.
pub fn get_cwd_path() -> String {
    // ES bug fixed: ES's buffer is 512 bytes, so a longer (valid) cwd gave
    // `""`, as if there were none; `current_dir` (getcwd) takes any cwd.
    match std::env::current_dir() {
        // return current working directory path
        Ok(cwd) => {
            use std::os::unix::ffi::OsStrExt;
            into_generic(from_bytes(cwd.as_os_str().as_bytes()))
        }
        Err(_) => String::new(),
    }
}

/// `setExePath`: folder of the running binary (`/proc/self/exe`), falling
/// back to `path` (`argv[0]`).
pub fn set_exe_path(path: &str) {
    test_lock::assert_held("file_system_util::set_exe_path");
    let mut exe_path = lock(&EXE_PATH).clone();

    if let Ok(result) = std::fs::read_link("/proc/self/exe") {
        exe_path = from_bytes(result.as_os_str().as_bytes());
    }

    exe_path = get_canonical_path(&exe_path);

    // Fallback to argv[0] if everything else fails
    if exe_path.is_empty() {
        exe_path = get_canonical_path(path);
    }
    if is_regular_file(&exe_path) {
        exe_path = get_parent(&exe_path);
    }

    *lock(&EXE_PATH) = exe_path;
}

/// `getExePath`.
pub fn get_exe_path() -> String {
    test_lock::assert_read("file_system_util::get_exe_path");
    // return constructed exepath
    lock(&EXE_PATH).clone()
}

/// `getPreferredPath`: unchanged on Unix.
pub fn get_preferred_path(path: &str) -> String {
    path.to_owned()
}

/// `getGenericPath`: drops a leading `\\?\`, turns `\` into `/`, collapses
/// repeated `/` and removes trailing `/` (except for `/` itself).
///
/// ES quirk: backslashes are converted on Unix too, so a file name
/// containing `\` cannot be addressed.
pub fn get_generic_path(path: &str) -> String {
    generic_path(path).into_owned()
}

/// [`get_generic_path`] without a copy when `path` is already generic (the
/// common case: paths built by ES's code are), so a caller that only reads
/// the result allocates nothing.
pub fn generic_path(path: &str) -> Cow<'_, str> {
    // remove "\\\\?\\"
    let p = path.strip_prefix("\\\\?\\").unwrap_or(path);

    // fast path: nothing to convert
    if is_generic(p) {
        return Cow::Borrowed(p);
    }

    // Every edit is on an ASCII byte ('\\' and '/'), so the pieces between
    // them are copied as `str`: no UTF-8 re-validation of the result.
    let mut out = String::with_capacity(p.len());
    let mut start = 0;
    for (i, c) in p.bytes().enumerate() {
        // convert '\\' to '/'
        if c == b'/' || c == b'\\' {
            out.push_str(&p[start..i]);
            start = i + 1;
            // remove double '/'
            if !out.ends_with('/') {
                out.push('/');
            }
        }
    }
    out.push_str(&p[start..]);

    // remove trailing '/' when the path is more than a simple '/'
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }

    // return generic path
    Cow::Owned(out)
}

/// Whether [`generic_path`] leaves `p` (without a `\\?\` prefix) unchanged:
/// no `\`, no `//`, no trailing `/` except for `/` itself.
fn is_generic(p: &str) -> bool {
    let b = p.as_bytes();
    // (`memchr`, a word at a time)
    if b.contains(&b'\\') {
        return false;
    }
    // no "//" (branch-free, so the compiler vectorizes it: 3 times fewer
    // instructions than a loop stopping at the first match, on the long
    // ROM paths `FileData` normalizes)
    let next = b.get(1..).unwrap_or_default();
    let double = b.iter().zip(next).fold(0u8, |acc, (&x, &y)| {
        acc | (u8::from(x == b'/') & u8::from(y == b'/'))
    });
    double == 0 && !(b.len() > 1 && b[b.len() - 1] == b'/')
}

/// `getEscapedPath`: inserts a backslash before most characters that would
/// mess up a bash path.
///
/// ES bug fixed: ES's list misses `` ` `` and `|`, and a newline or a tab
/// cannot be escaped with a backslash, so a ROM file named
/// ``Game `reboot`.zip`` ran `reboot` through `%ROM%`. `` ` `` and `|` are
/// escaped too, and a control character (newline, tab...) is put in single
/// quotes (`'<tab>'`): every POSIX shell (dash, bash, busybox's `ash`)
/// gives the path back as is. (A launch command's `%ROM%` is ES's own text,
/// checked where the template puts it: `file_data::expand_command`; this
/// text is the `game-start` event's.)
pub fn get_escaped_path(path: &str) -> String {
    let path = generic_path(path);

    // insert a backslash before most characters that would mess up a bash path
    // (ES bug fixed: `` ` `` and `|` added)
    const INVALID_CHARS: &[u8] = b"\\ '\"!$^&*(){}[]?;<>`|";

    // ES runs one pass per invalid character and skips characters already
    // preceded by a backslash. A generic path contains no backslash, so
    // every backslash ES sees was inserted by an earlier pass right before
    // a character of an earlier class: the skip never triggers, and the
    // result is "escape every invalid character", done here in one pass.
    // (the invalid characters are ASCII: the text between them is copied
    // as `str`, without a UTF-8 re-validation)
    let mut out = String::with_capacity(path.len() + 8);
    let mut start = 0;
    for (i, c) in path.bytes().enumerate() {
        if INVALID_CHARS.contains(&c) {
            out.push_str(&path[start..i]);
            out.push('\\');
            start = i;
        } else if c.is_ascii_control() {
            // ES bug fixed: a backslash-newline is a line continuation (the
            // newline is dropped) and a tab or a newline splits the word;
            // quoted, the shell keeps the character
            out.push_str(&path[start..i]);
            out.push('\'');
            out.push(char::from(c));
            out.push('\'');
            start = i + 1;
        }
    }
    out.push_str(&path[start..]);

    // return escaped path
    out
}

/// `getCanonicalPath`: absolute path with `.`/`..` and symlinks resolved.
///
/// ES quirk: a path that does not exist is not made absolute against the
/// cwd but rooted at `/` (`foo/bar` gives `/foo/bar`). A symlink whose
/// target cannot be read gives `""`.
pub fn get_canonical_path(path: &str) -> String {
    let target =
        get_canonical_path_with(path, |item| is_symlink(item).then(|| resolve_symlink(item)));
    if input_deps::recording() {
        input_deps::note(input_deps::Dep::Canonical {
            path: path.to_owned(),
            target: target.clone(),
        });
    }
    target
}

/// [`get_canonical_path`] with the symbolic links answered by
/// `link_target`: `None` for a path that is not a symbolic link, else its
/// target ([`resolve_symlink`]: `""` when unreadable). [`get_canonical_path`]
/// asks the file system (an `lstat`, then a `readlink` for a link); a
/// caller that canonicalizes many paths of the same folders (a theme
/// loading pass) can remember the answers per folder.
pub fn get_canonical_path_with(
    path: &str,
    mut link_target: impl FnMut(&str) -> Option<String>,
) -> String {
    // temporary hack for builtin resources
    if path.as_bytes().starts_with(b":/") {
        return path.to_owned();
    }

    // Performance (same result): an absolute path is its own absolute path,
    // so ES's `exists` and `getCWDPath` (a `stat` the first time, a
    // `getcwd` every time) cannot change it: skipped, as Batocera does.
    let mut path = if is_absolute(path) {
        get_generic_path(path)
    } else if exists(path) {
        get_absolute_path(path, &get_cwd_path())
    } else {
        get_generic_path(path)
    };

    // ES bug fixed: ES resolves symlinks until none is left, so a symlink
    // cycle (`a -> b`, `b -> a`, e.g. in a ROM folder) hung it forever.
    // After MAXSYMLINKS resolutions (the kernel's ELOOP limit) the path is
    // treated like an unreadable link: `""`.
    const MAXSYMLINKS: usize = 40;
    let mut resolutions = 0;

    // cleanup path
    let mut scan = true;
    while scan {
        // (`getPathList(path)`, borrowed from the previous value instead of
        // copied into a list)
        let source = into_generic(std::mem::take(&mut path));
        // ignore empty
        let mut it = source.split('/').filter(|item| !item.is_empty());

        scan = false;

        while let Some(item) = it.next() {
            // remove "/./"
            if item == "." {
                continue;
            }

            // resolve "/../"
            if item == ".." {
                // (`getParent(path)` in place: `path` is a generic path here)
                if let Some(offset) = path.rfind('/') {
                    path.truncate(offset);
                }
                continue;
            }

            // append folder to path
            path.push('/');
            path.push_str(item);

            // resolve symlink
            if let Some(resolved) = link_target(&path) {
                resolutions += 1;
                if resolved.is_empty() || resolutions > MAXSYMLINKS {
                    return String::new();
                }

                if is_absolute(&resolved) {
                    path = resolved;
                } else {
                    path = get_parent(&path) + "/" + &resolved;
                }

                for rest in it.by_ref() {
                    if !path.is_empty() {
                        path.push('/');
                    }
                    path.push_str(rest);
                }

                scan = true;
                break;
            }
        }
    }

    // return canonical path
    path
}

/// `getAbsolutePath(path, base = getCWDPath())`.
pub fn get_absolute_path(path: &str, base: &str) -> String {
    absolute_path_with_cwd(path, base, get_cwd_path)
}

/// [`get_absolute_path`] with the cwd taken from `cwd`.
fn absolute_path_with_cwd(path: &str, base: &str, cwd: fn() -> String) -> String {
    let path = get_generic_path(path);
    let base = if is_absolute(base) {
        get_generic_path(base)
    } else {
        // ES bug fixed: ES resolves a relative base against `getCWDPath()`,
        // which is `""` when `getcwd` fails (cwd deleted, or too long): the
        // `""` base is resolved against `""` again, forever (stack
        // overflow, e.g. at startup through `setExePath`). Without a cwd,
        // the base is resolved against `/`.
        let current = cwd();
        let current = if is_absolute(&current) {
            current
        } else {
            "/".to_owned()
        };
        absolute_path_with_cwd(base, &current, cwd)
    };

    // return absolute path
    if is_absolute(&path) {
        path
    } else {
        into_generic(base + "/" + &path)
    }
}

/// `getParent`: everything before the last `/` (`"/a"` gives `""`), or the
/// path itself when it has no `/`.
pub fn get_parent(path: &str) -> String {
    let path = generic_path(path);

    // find last '/' and erase it
    if let Some(offset) = path.rfind('/') {
        return path[..offset].to_owned();
    }

    // no parent found
    path.into_owned()
}

/// `getFileName`: everything after the last `/`; `"."` for `/`.
pub fn get_file_name(path: &str) -> String {
    let path = generic_path(path);

    // find last '/' and return the filename
    if let Some(offset) = path.rfind('/') {
        return if offset + 1 == path.len() {
            ".".to_owned()
        } else {
            path[offset + 1..].to_owned()
        };
    }

    // no '/' found, entire path is a filename
    path.into_owned()
}

/// `getStem`: file name without its last extension (`".bashrc"` gives
/// `""`).
pub fn get_stem(path: &str) -> String {
    let mut file_name = get_file_name(path);

    // empty fileName
    if file_name == "." {
        return file_name;
    }

    // find last '.' and erase the extension
    if let Some(offset) = file_name.rfind('.') {
        file_name.truncate(offset);
    }

    // no '.' found, filename has no extension
    file_name
}

/// `getExtension`: the last extension with its dot.
///
/// ES quirk: a file name without extension gives `"."`, not `""`.
pub fn get_extension(path: &str) -> String {
    let file_name = get_file_name(path);

    // empty fileName
    if file_name == "." {
        return file_name;
    }

    // find last '.' and return the extension
    if let Some(offset) = file_name.rfind('.') {
        return file_name[offset..].to_owned();
    }

    // no '.' found, filename has no extension
    ".".to_owned()
}

/// `resolveRelativePath`: expands `./` (relative to `relative_to`, or to
/// its parent when it is not a directory) and, if allowed, `~/`.
pub fn resolve_relative_path(
    path: &str,
    relative_to: &str,
    allow_home: bool,
    skip_directory_check: bool,
) -> String {
    let path = generic_path(path);
    let relative_to = if skip_directory_check || is_directory(relative_to) {
        generic_path(relative_to)
    } else {
        Cow::Owned(get_parent(relative_to))
    };
    let p = path.as_bytes();

    // nothing to resolve
    if p.is_empty() {
        return path.into_owned();
    }

    // replace '.' with relativeTo
    if p[0] == b'.' && p.get(1) == Some(&b'/') {
        return concat(&relative_to, "", &path[1..]);
    }

    // replace '~' with homePath
    if allow_home && p[0] == b'~' && p.get(1) == Some(&b'/') {
        return get_home_path() + &path[1..];
    }

    // absolute path
    if p[0] == b'/' {
        return path.into_owned();
    }

    // concatenate paths
    concat(&relative_to, "/", &path)
}

/// `a + b + c` in one allocation.
fn concat(a: &str, b: &str, c: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len() + c.len());
    out.push_str(a);
    out.push_str(b);
    out.push_str(c);
    out
}

/// `createRelativePath`: the reverse of [`resolve_relative_path`].
pub fn create_relative_path(
    path: &str,
    relative_to: &str,
    allow_home: bool,
    skip_directory_check: bool,
) -> String {
    let (mut result, mut contains) = remove_common_path(path, relative_to, skip_directory_check);

    // success
    if contains {
        return "./".to_owned() + &result;
    }

    if allow_home {
        (result, contains) = remove_common_path(path, &get_home_path(), true);

        // success
        if contains {
            return "~/".to_owned() + &result;
        }
    }

    // nothing to resolve
    result
}

/// `removeCommonPath`: returns the path with `common` removed and whether
/// it started with it.
///
/// ES bugs fixed:
/// * ES's test is a plain string prefix test, and the byte after the
///   prefix is always dropped: `/home/pi2/x` with common `/home/pi` gave
///   `/x` (saved as `.//x` or `~//x`, which resolves to another file), and
///   `/a` with common `/` gave `""`. The prefix must end at a `/` here.
/// * When `path == common`, ES calls `substr(length() + 1)`, which throws
///   `std::out_of_range` (crash); here the result is `""`.
pub fn remove_common_path(path: &str, common: &str, skip_directory_check: bool) -> (String, bool) {
    let path = generic_path(path);
    let common = if skip_directory_check || is_directory(common) {
        generic_path(common)
    } else {
        Cow::Owned(get_parent(common))
    };

    // check if path contains common
    // (`common` is a prefix of `path`, so the rest is sliced on a character
    // boundary, not decoded again)
    if let Some(rest) = path.strip_prefix(&*common) {
        // `common` is a generic path: only `/` itself ends with a slash
        if common.ends_with('/') {
            return (rest.to_owned(), true);
        }
        if rest.is_empty() {
            return (String::new(), true);
        }
        if let Some(rest) = rest.strip_prefix('/') {
            return (rest.to_owned(), true);
        }
    }

    // it didn't
    (path.into_owned(), false)
}

/// `resolveSymlink`: the target of the symlink `path`, as a generic path,
/// `""` when it cannot be read.
///
/// ES bug fixed: ES reads the link into a buffer of `lstat`'s `st_size`
/// bytes and returns that buffer whatever `readlink` did, so a path that is
/// not a symlink gave `st_size` NUL characters, and a `/proc` link (size 0)
/// gave `""`. Here `readlink`'s own result is used.
pub fn resolve_symlink(path: &str) -> String {
    let path = generic_path(path);

    match std::fs::read_link(&*path) {
        Ok(target) if !target.as_os_str().is_empty() => {
            into_generic(from_bytes(target.as_os_str().as_bytes()))
        }
        _ => String::new(),
    }
}

/// `removeFile`: `true` if the file was removed or did not exist.
pub fn remove_file(path: &str) -> bool {
    let generic = generic_path(path);

    // don't remove if it doesn't exists
    if !exists(&generic) {
        return true;
    }

    // try to remove file
    let removed = std::fs::remove_file(&*generic).is_ok();
    if removed {
        lock(&PATH_EXISTS_INDEX).insert(path, false);
        update_listing(&generic, false);
    }
    removed
}

fn mkdir(path: &str) -> bool {
    std::fs::DirBuilder::new().mode(0o755).create(path).is_ok()
}

/// Whether [`forbid_writes`] was called.
static WRITES_FORBIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The rest of the process creates no folder and writes no file through
/// this module: the command line diagnostics (`app::diagnostics`), which
/// may run beside a MiSTerStation using the same files.
pub fn forbid_writes() {
    WRITES_FORBIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn writes_forbidden() -> bool {
    WRITES_FORBIDDEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// `createDirectory`: creates the folder and, on failure, its parents.
pub fn create_directory(path: &str) -> bool {
    let generic = get_generic_path(path);

    // don't create if it already exists
    if exists(&generic) {
        return true;
    }
    if writes_forbidden() {
        return false;
    }

    // try to create directory
    if mkdir(&generic) {
        lock(&PATH_EXISTS_INDEX).insert(path, true);
        update_listing(&generic, true);
        return true;
    }

    // failed to create directory, try to create the parent
    let parent = get_parent(&generic);

    // only try to create parent if it's not identical to path
    if parent != generic {
        create_directory(&parent);
    }

    // try to create directory again now that the parent should exist
    let created = mkdir(&generic);
    if created {
        lock(&PATH_EXISTS_INDEX).insert(path, true);
        update_listing(&generic, true);
    }
    created
}

/// `exists`: `stat` succeeds. Cached forever per path string (see the
/// module documentation).
pub fn exists(path: &str) -> bool {
    // Fast path: return cached result without doing any I/O.
    if let Some(cached) = lock(&PATH_EXISTS_INDEX).get(path) {
        note_exists(path, cached, true);
        return cached;
    }

    // Batocera: a file of a listed folder (not stored again)
    if let Some(listed) = listed_exists(path) {
        note_exists(path, listed, false);
        return listed;
    }

    // Slow path: stat outside the lock so a blocking NAS call on the
    // background texture-loader thread doesn't stall the main thread
    // when it tries to acquire the same mutex (e.g. Scripting::fireEvent).
    let result = std::fs::metadata(&*generic_path(path)).is_ok();

    lock(&PATH_EXISTS_INDEX).insert(path, result);
    note_exists(path, result, true);

    result
}

/// The library index: records an [`exists`] answer, and that it is in
/// the cache (`cached`), for a reuse to put it there.
#[inline]
fn note_exists(path: &str, answer: bool, cached: bool) {
    if input_deps::recording() {
        input_deps::note_fs(input_deps::FsQuery::Exists, path, answer);
        if cached {
            input_deps::note_effect(input_deps::Effect::ExistsCached {
                path: path.to_owned(),
                answer,
            });
        }
    }
}

/// The library index: puts an answer [`exists`] gave, in a computation
/// reused instead of run again, into the cache, as that computation did.
pub fn cache_exists(path: &str, answer: bool) {
    lock(&PATH_EXISTS_INDEX).insert(path, answer);
}

/// [`exists`] of `path`, answered by [`exists`] of `same_file`, another
/// spelling of the same file (the caller knows it, e.g. `path` without a
/// `folder/..` pair): the file is `stat`ed once for all its spellings, and
/// `path` is cached like [`exists`] does.
pub fn exists_as(path: &str, same_file: &str) -> bool {
    if let Some(cached) = lock(&PATH_EXISTS_INDEX).get(path) {
        note_exists(path, cached, true);
        return cached;
    }
    if let Some(listed) = listed_exists(path) {
        note_exists(path, listed, false);
        return listed;
    }

    let result = exists(same_file);

    lock(&PATH_EXISTS_INDEX).insert(path, result);
    note_exists(path, result, true);

    result
}

/// `isAbsolute`: starts with `/`.
pub fn is_absolute(path: &str) -> bool {
    generic_path(path).starts_with('/')
}

/// `isRegularFile` (follows symlinks).
pub fn is_regular_file(path: &str) -> bool {
    // check if stat64 succeeded, then check for S_IFREG attribute
    let answer =
        std::fs::metadata(&*generic_path(path)).is_ok_and(|info| info.file_type().is_file());
    input_deps::note_fs(input_deps::FsQuery::IsRegularFile, path, answer);
    answer
}

/// `isDirectory` (follows symlinks).
pub fn is_directory(path: &str) -> bool {
    // check if stat64 succeeded, then check for S_IFDIR attribute
    let answer =
        std::fs::metadata(&*generic_path(path)).is_ok_and(|info| info.file_type().is_dir());
    input_deps::note_fs(input_deps::FsQuery::IsDirectory, path, answer);
    answer
}

/// `isSymlink` (`lstat`).
pub fn is_symlink(path: &str) -> bool {
    // check if lstat64 succeeded, then check for S_IFLNK attribute
    let answer = std::fs::symlink_metadata(&*generic_path(path))
        .is_ok_and(|info| info.file_type().is_symlink());
    input_deps::note_fs(input_deps::FsQuery::IsSymlink, path, answer);
    answer
}

/// `isHidden`: the file name starts with `.`.
pub fn is_hidden(path: &str) -> bool {
    let path = generic_path(path);

    // filenames starting with . are hidden in linux, we do this check for windows as well
    get_file_name(&path).starts_with('.')
}

/// `isExecutable`: regular file with any execute bit.
///
/// ES bug fixed: ES's type test is `(st_mode & S_IFREG) == S_IFREG`, which
/// sockets (`S_IFSOCK` contains the `S_IFREG` bit) also passed; the type
/// is compared whole (`S_ISREG`), as its comment intends.
pub fn is_executable(path: &str) -> bool {
    // regular files and executables, but not setuid, setgid, shared text
    const MASK: u32 = libc::S_IFREG;
    const MASK_EXEC: u32 = libc::S_IXUSR | libc::S_IXGRP | libc::S_IXOTH;

    // check if stat64 succeeded
    match std::fs::metadata(&*generic_path(path)) {
        // check for mask attributes
        Ok(info) => (info.mode() & libc::S_IFMT) == MASK && (info.mode() & MASK_EXEC) != 0,
        Err(_) => false,
    }
}

/// MiSTerStation addition (ES bug fixed: ES truncates `gamelist.xml`,
/// `es_settings.cfg`, `es_input.cfg` and collection files in place, so a
/// power cut during a save leaves a truncated file): writes `data` to a
/// temporary file next to the target, syncs it, then renames it over the
/// target. Readers see either the old or the new content.
///
/// A symlinked target is resolved first so the link itself is kept; the
/// permissions of an existing target are kept. When the directory or the
/// file system refuses the temporary file, its permissions or the rename
/// (read-only folder holding a writable file, some network file systems),
/// falls back to writing in place. A failed write or sync of the data
/// (full disk, I/O error) never does: the target is left untouched and the
/// error returned.
///
/// The written file is recorded in the [`exists`] cache and in the listing
/// of its folder (ES quirk fixed: a file that did not exist when first
/// asked for stayed missing after ES wrote it, which Batocera's gamelists
/// next to the ROMs would hit).
pub fn write_file_atomic(path: &str, data: &[u8]) -> std::io::Result<()> {
    let result = write_file_atomic_inner(path, data, true, false, |file, data| {
        std::io::Write::write_all(file, data)
    });
    if result.is_ok() {
        note_file_created(path);
    }
    result
}

/// [`write_file_atomic`] for a file of a folder other users can write to
/// (`/tmp/game.xml`, `/tmp/es_input_players.cfg`): a symbolic link at
/// `path` is replaced, not followed, and nothing falls back to writing in
/// place (which would follow it); the file gets the default permissions.
///
/// Security fix (not in ES or Batocera): following a link another user
/// planted there had any file of ours overwritten.
pub fn write_file_atomic_no_follow(path: &str, data: &[u8]) -> std::io::Result<()> {
    let result = write_file_atomic_inner(path, data, false, false, |file, data| {
        std::io::Write::write_all(file, data)
    });
    if result.is_ok() {
        note_file_created(path);
    }
    result
}

/// [`write_file_atomic`] for a file holding secrets (passwords, tokens):
/// the file gets mode 0600 (its owner only), whatever its previous mode;
/// the temporary file is created with it, so the data is never readable
/// by others, even for a moment.
///
/// Security fix (not in ES or Batocera): `es_settings.cfg` with the
/// scrapers' passwords was written with the default umask (0644).
///
/// # Errors
///
/// As [`write_file_atomic`]: the temporary file cannot be created,
/// written, synced or renamed over `path`.
pub fn write_file_atomic_private(path: &str, data: &[u8]) -> std::io::Result<()> {
    let result = write_file_atomic_inner(path, data, true, true, |file, data| {
        std::io::Write::write_all(file, data)
    });
    if result.is_ok() {
        note_file_created(path);
    }
    result
}

/// Makes a rename in `path`'s folder durable (`fsync` of the folder; the
/// current folder for a bare name). Best effort: errors are ignored.
pub fn sync_parent(path: &std::path::Path) {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => std::path::Path::new("."),
    };
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

/// [`write_file_atomic`] (`follow_links`) or
/// [`write_file_atomic_no_follow`], with mode 0600 when `private`
/// ([`write_file_atomic_private`]), writing the data into the temporary
/// file with `write` (the tests make it fail).
fn write_file_atomic_inner(
    path: &str,
    data: &[u8],
    follow_links: bool,
    private: bool,
    write: fn(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    if writes_forbidden() {
        return Err(std::io::ErrorKind::ReadOnlyFilesystem.into());
    }

    // writing in place (a refusal of the temporary file): the file keeps
    // its mode, made 0600 afterwards when private
    let in_place = |target: &std::path::Path| {
        std::fs::write(target, data)?;
        if private {
            std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    };

    let generic = get_generic_path(path);
    let (target, permissions) = if follow_links {
        // write through symlinks: replace the file the link points to
        let target = match std::fs::symlink_metadata(&generic) {
            Ok(m) if m.file_type().is_symlink() => match std::fs::canonicalize(&generic) {
                Ok(p) => p,
                Err(_) => return in_place(std::path::Path::new(&*generic)),
            },
            _ => std::path::PathBuf::from(&generic),
        };
        let permissions = if private {
            Some(std::fs::Permissions::from_mode(0o600))
        } else {
            std::fs::metadata(&target).ok().map(|m| m.permissions())
        };
        (target, permissions)
    } else {
        (std::path::PathBuf::from(&*generic), None)
    };

    let mode = if private { 0o600 } else { 0o666 };
    let (tmp, file) =
        match create_temporary_file(&target, mode, || COUNTER.fetch_add(1, Ordering::Relaxed)) {
            Ok(created) => created,
            Err(e) if follow_links && is_refusal(&e) => return in_place(&target),
            Err(e) => return Err(e),
        };

    // the error, and whether it is a refusal of the folder or the file
    // system that writing in place may not meet (`false`: a data error)
    let written = (|| {
        let mut file = file;
        let refused = |e: std::io::Error| (is_refusal(&e), e);
        write(&mut file, data).map_err(|e| (false, e))?;
        if let Some(permissions) = &permissions {
            file.set_permissions(permissions.clone()).map_err(refused)?;
        }
        file.sync_all().map_err(|e| (false, e))?;
        std::fs::rename(&tmp, &target).map_err(refused)
    })();
    match written {
        Ok(()) => {
            sync_parent(&target);
            Ok(())
        }
        Err((refusal, e)) => {
            let _ = std::fs::remove_file(&tmp);
            // a full disk or an I/O error would truncate the target in
            // place: only a refusal falls back
            if refusal && follow_links {
                in_place(&target)
            } else {
                Err(e)
            }
        }
    }
}

/// MiSTerStation addition (ES bug fixed: ES writes over an `es_settings.cfg`
/// or `es_input.cfg` it could not parse with what it understood of it, so
/// the user's other settings or controllers were lost without a word):
/// copies the file that could not be parsed to `<path>.bak` and logs where
/// it went. Called once per failed parse, before anything is saved.
pub fn keep_unparseable_copy(path: &str) {
    if writes_forbidden() {
        return;
    }
    let backup = format!("{path}.bak");
    match std::fs::copy(&*generic_path(path), &*generic_path(&backup)) {
        Ok(_) => {
            log::error!("\"{path}\" could not be parsed: it was copied to \"{backup}\"");
            note_file_created(&backup);
        }
        Err(e) => log::error!("Could not copy \"{path}\" to \"{backup}\": {e}"),
    }
}

/// Creates the temporary file of `target`, `<target>.<pid>.<n>.tmp` with
/// `n` from `next`. Security fix (not in ES): the file is created new
/// (`O_EXCL`), so a file or a symbolic link already at that predictable
/// name (another user's, or left by a crash) is never written through: the
/// next name is tried, 16 at most. `mode`: its permissions before the
/// umask (0666 is `std::fs`'s default).
fn create_temporary_file(
    target: &std::path::Path,
    mode: u32,
    mut next: impl FnMut() -> u32,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    use std::os::unix::fs::OpenOptionsExt;

    let mut attempts = 1;
    loop {
        let mut name = target.as_os_str().to_owned();
        name.push(format!(".{}.{}.tmp", std::process::id(), next()));
        let tmp = std::path::PathBuf::from(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempts < 16 => {
                attempts += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether `e` is the folder or the file system refusing a temporary file,
/// its permissions or a rename (no write access to the folder, a file
/// system without them), which a write in place may not meet; not a lack of
/// space or an I/O error.
fn is_refusal(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(
            libc::EACCES
                | libc::EPERM
                | libc::EXDEV
                | libc::EOPNOTSUPP
                | libc::EINVAL
                | libc::ENOSYS
                | libc::ENAMETOOLONG
        )
    )
}

/// The test lock (see [`crate::core::test_lock`]), under the name the
/// tests changing the home path know it by.
#[cfg(test)]
pub(crate) fn test_home_lock() -> crate::core::test_lock::TestLock {
    crate::core::test_lock::lock()
}

/// The home and exe paths, saved and restored by the test lock.
#[cfg(test)]
pub(crate) type TestState = (String, String);

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    (lock(&HOME_PATH).clone(), lock(&EXE_PATH).clone())
}

#[cfg(test)]
pub(crate) fn restore_test_state((home, exe): TestState) {
    *lock(&HOME_PATH) = home;
    *lock(&EXE_PATH) = exe;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn write_file_atomic_replaces_the_content_and_keeps_links_and_permissions() {
        let (_dir, base) = tmp();
        let file = format!("{base}/gamelist.xml");
        std::fs::write(&file, "old content, longer than the new one").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = format!("{base}/link.xml");
        symlink(&file, &link).unwrap();

        write_file_atomic(&link, b"new").unwrap();

        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        // no temporary file left behind
        let mut names: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["gamelist.xml", "link.xml"]);

        // a new file
        let created = format!("{base}/new.cfg");
        write_file_atomic(&created, b"x").unwrap();
        assert_eq!(std::fs::read(&created).unwrap(), b"x");
        // a missing folder is an error, like ES's failed open
        assert!(write_file_atomic(&format!("{base}/missing/a.cfg"), b"x").is_err());
    }

    /// A full disk while writing the temporary file leaves the target as it
    /// was (it used to be truncated by the in-place fallback).
    #[test]
    fn write_file_atomic_keeps_the_target_when_the_data_cannot_be_written() {
        let (_dir, base) = tmp();
        let file = format!("{base}/gamelist.xml");
        std::fs::write(&file, "old").unwrap();

        let error = write_file_atomic_inner(&file, b"new content", true, false, |file, data| {
            std::io::Write::write_all(file, &data[..3])?;
            Err(std::io::Error::from_raw_os_error(libc::ENOSPC))
        })
        .unwrap_err();

        assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        let names: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["gamelist.xml"]);
    }

    /// A file or link at a temporary file's name is never written through.
    #[test]
    fn temporary_files_are_created_new() {
        let (_dir, base) = tmp();
        let victim = format!("{base}/victim");
        std::fs::write(&victim, "mine").unwrap();
        let target = std::path::PathBuf::from(format!("{base}/game.xml"));
        let pid = std::process::id();
        symlink(&victim, format!("{base}/game.xml.{pid}.0.tmp")).unwrap();
        std::fs::write(format!("{base}/game.xml.{pid}.1.tmp"), "stale").unwrap();

        let mut n = 0;
        let (tmp, _file) = create_temporary_file(&target, 0o666, || {
            n += 1;
            n - 1
        })
        .unwrap();
        assert_eq!(
            tmp.to_str().unwrap(),
            format!("{base}/game.xml.{pid}.2.tmp")
        );
        assert_eq!(std::fs::read(&victim).unwrap(), b"mine");

        // every name tried is taken: an error, after 16 tries
        let mut tries = 0;
        let error = create_temporary_file(&target, 0o666, || {
            tries += 1;
            0
        })
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(tries, 16);
        assert_eq!(std::fs::read(&victim).unwrap(), b"mine");
    }

    /// A link planted at a shared temporary file's path is replaced, not
    /// followed.
    #[test]
    fn write_file_atomic_no_follow_replaces_links() {
        let (_dir, base) = tmp();
        let victim = format!("{base}/victim");
        std::fs::write(&victim, "mine").unwrap();
        let file = format!("{base}/game.xml");
        symlink(&victim, &file).unwrap();

        write_file_atomic_no_follow(&file, b"<gameList />").unwrap();

        assert_eq!(std::fs::read(&victim).unwrap(), b"mine");
        assert!(std::fs::symlink_metadata(&file).unwrap().is_file());
        assert_eq!(std::fs::read(&file).unwrap(), b"<gameList />");
        // and again, over the file
        write_file_atomic_no_follow(&file, b"x").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"x");
        assert_eq!(std::fs::read_dir(&base).unwrap().count(), 2);
    }

    /// A folder refusing the temporary file (no write access to it) still
    /// gets its writable file written, in place.
    #[test]
    fn write_file_atomic_writes_in_place_when_the_folder_refuses() {
        let (_dir, base) = tmp();
        let folder = format!("{base}/ro");
        std::fs::create_dir(&folder).unwrap();
        let file = format!("{folder}/es_settings.cfg");
        std::fs::write(&file, "old content").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        // root ignores the folder's permissions: nothing to check then
        let refused = std::fs::File::create(format!("{folder}/probe")).is_err();

        let result = write_file_atomic(&file, b"new");

        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        result.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        if refused {
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        }
    }

    fn tmp() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        // canonical, so symlinked /tmp setups do not interfere
        let path = std::fs::canonicalize(dir.path())
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        (dir, path)
    }

    #[test]
    fn generic_path_conversions() {
        assert_eq!(get_generic_path(""), "");
        assert_eq!(get_generic_path("/"), "/");
        assert_eq!(get_generic_path("//"), "/");
        assert_eq!(get_generic_path("/a//b///c/"), "/a/b/c");
        assert_eq!(get_generic_path("a\\b\\\\c"), "a/b/c");
        assert_eq!(get_generic_path("\\\\?\\C:\\x"), "C:/x");
        assert_eq!(get_generic_path("./a/"), "./a");
        assert_eq!(get_generic_path("été//x"), "été/x");
    }

    /// ES's `getGenericPath` loop on bytes (the code before the borrowed
    /// fast path).
    fn es_generic_path(path: &str) -> String {
        let mut p = path.as_bytes();
        if p.starts_with(b"\\\\?\\") {
            p = &p[4..];
        }
        let mut out: Vec<u8> = Vec::with_capacity(p.len());
        for &c in p {
            let c = if c == b'\\' { b'/' } else { c };
            if c == b'/' && out.last() == Some(&b'/') {
                continue;
            }
            out.push(c);
        }
        while out.len() > 1 && out.last() == Some(&b'/') {
            out.pop();
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn generic_path_borrows_generic_paths_and_agrees_with_es() {
        let pieces = ["", "/", "\\", "a", "é", ".", "..", "\\\\?\\", "//", "bc"];
        let mut inputs = Vec::new();
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    for d in pieces {
                        inputs.push(format!("{a}{b}{c}{d}"));
                    }
                }
            }
        }
        for path in &inputs {
            let expected = es_generic_path(path);
            let generic = generic_path(path);
            assert_eq!(generic, expected, "{path:?}");
            assert_eq!(get_generic_path(path), expected, "{path:?}");
            // already generic: borrowed, no copy
            let borrowed = matches!(generic, Cow::Borrowed(_));
            let unchanged = path.strip_prefix("\\\\?\\").unwrap_or(path) == expected;
            assert_eq!(borrowed, unchanged, "{path:?}");
            assert_eq!(into_generic(path.clone()), expected, "{path:?}");
        }
    }

    #[test]
    fn entry_paths_are_generic() {
        let name = std::ffi::OsStr::new;
        assert_eq!(entry_path("/a", name("b")), "/a/b");
        assert_eq!(entry_path("/", name("b")), "/b");
        assert_eq!(entry_path("", name("b")), "/b");
        assert_eq!(entry_path("/a", name("b\\c")), "/a/b/c");
        assert_eq!(entry_path("/a", name("é")), "/a/é");
        // invalid UTF-8 is decoded lossily (module documentation)
        assert_eq!(
            entry_path("/a", std::os::unix::ffi::OsStrExt::from_bytes(b"x\xff")),
            "/a/x\u{fffd}"
        );
        assert!(
            get_dir_content("/", false)
                .iter()
                .all(|p| p.starts_with('/') && !p[1..].contains('/'))
        );
    }

    #[test]
    fn path_list_and_parts() {
        assert_eq!(get_path_list("/a//b/c/"), ["a", "b", "c"]);
        assert_eq!(get_path_list("a"), ["a"]);
        assert!(get_path_list("/").is_empty());

        assert_eq!(get_parent("/a/b"), "/a");
        assert_eq!(get_parent("/a"), "");
        assert_eq!(get_parent("a"), "a");
        assert_eq!(get_parent("/a/b/"), "/a");

        assert_eq!(get_file_name("/a/b.txt"), "b.txt");
        assert_eq!(get_file_name("/"), ".");
        assert_eq!(get_file_name("b"), "b");
        assert_eq!(get_file_name(""), "");

        assert_eq!(get_stem("/a/b.tar.gz"), "b.tar");
        assert_eq!(get_stem("/a/.bashrc"), "");
        assert_eq!(get_stem("/a/b"), "b");
        assert_eq!(get_stem("/"), ".");

        assert_eq!(get_extension("/a/b.tar.gz"), ".gz");
        assert_eq!(get_extension("/a/.bashrc"), ".bashrc");
        assert_eq!(get_extension("/a/b"), ".");
        assert_eq!(get_extension("/a.d/b"), ".");
        assert_eq!(get_extension("/"), ".");
    }

    #[test]
    fn escaped_path() {
        assert_eq!(
            get_escaped_path("/roms/a b (USA) [!].zip"),
            "/roms/a\\ b\\ \\(USA\\)\\ \\[\\!\\].zip"
        );
        assert_eq!(
            get_escaped_path("it's \"$x\";&<>*?^{}"),
            "it\\'s\\ \\\"\\$x\\\"\\;\\&\\<\\>\\*\\?\\^\\{\\}"
        );
        assert_eq!(get_escaped_path("a\\b"), "a/b");
        assert_eq!(get_escaped_path("é (à)"), "é\\ \\(à\\)");
        assert_eq!(get_escaped_path("(x"), "\\(x");
        assert_eq!(get_escaped_path(""), "");
        // ES bug fixed: `` ` ``, `|` and the control characters
        assert_eq!(
            get_escaped_path("/roms/a `b`|c.zip"),
            "/roms/a\\ \\`b\\`\\|c.zip"
        );
        assert_eq!(get_escaped_path("a\tb\nc\x7f"), "a'\t'b'\n'c'\x7f'");
    }

    /// The POSIX shells of the targets found on this machine: `sh` (dash
    /// on Debian and Raspberry Pi OS), `dash`, `bash` and busybox's `ash`
    /// (MiSTer's).
    fn shells() -> Vec<Vec<&'static str>> {
        [
            vec!["sh"],
            vec!["dash"],
            vec!["bash"],
            vec!["busybox", "sh"],
        ]
        .into_iter()
        .filter(|shell| {
            std::process::Command::new(shell[0])
                .args(&shell[1..])
                .args(["-c", "true"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .collect()
    }

    fn run_in(shell: &[&str], command: &str) -> std::process::Output {
        std::process::Command::new(shell[0])
            .args(&shell[1..])
            .arg("-c")
            .arg(command)
            .output()
            .unwrap()
    }

    /// ES bug fixed: every ASCII byte comes back unchanged through
    /// `sh -c "printf '[%s]' <escaped>"` in every POSIX shell: one word, no
    /// expansion, no command run.
    #[test]
    fn escaped_path_round_trips_through_the_shell() {
        let (_dir, base) = tmp();
        let canary = format!("{base}/ran");
        let mut names: Vec<String> = (0x01u8..=0x7f)
            .map(|b| format!("/r/a{}b", char::from(b)))
            .collect();
        names.push(format!(
            "/r/x\n`touch {canary}`\t$(touch {canary});touch {canary}|cat"
        ));
        names.push("/r/~x #y\n\n'\"\\ * ?".to_owned());
        names.push(format!("/r/a\ntouch {canary}\n.zip"));
        names.push(format!("/r/a'\ntouch {canary}\n'.zip"));
        let shells = shells();
        assert!(shells.iter().any(|s| s[0] == "sh"));
        for shell in &shells {
            let names = names.iter().map(String::as_str).chain([
                "/r/a\nb.zip",
                "/r/a\tb.zip",
                "/r/x\n\ty\n.zip",
            ]);
            for name in names {
                let escaped = get_escaped_path(name);
                let output = run_in(shell, &format!("printf '[%s]' {escaped}"));
                assert!(output.status.success(), "{shell:?} {name:?}");
                // the generic path (`\` is `/`), as one argument
                assert_eq!(
                    String::from_utf8(output.stdout).unwrap(),
                    format!("[{}]", get_generic_path(name)),
                    "{shell:?} {name:?}"
                );
                assert!(
                    !std::path::Path::new(&canary).exists(),
                    "{shell:?} {name:?}"
                );
            }
        }
    }

    #[test]
    fn relative_paths() {
        let _home = test_home_lock();
        let base = "/nonexistent-misterstation/roms/snes";
        assert_eq!(
            resolve_relative_path("./a.sfc", base, false, true),
            format!("{base}/a.sfc")
        );
        assert_eq!(
            resolve_relative_path("a.sfc", base, false, true),
            format!("{base}/a.sfc")
        );
        assert_eq!(
            resolve_relative_path("/x/a.sfc", base, false, true),
            "/x/a.sfc"
        );
        assert_eq!(resolve_relative_path("", base, false, true), "");
        assert_eq!(
            resolve_relative_path(".", base, false, true),
            format!("{base}/.")
        );
        assert_eq!(
            resolve_relative_path("~/a", base, false, true),
            format!("{base}/~/a")
        );
        // directory check: a non-directory is replaced by its parent
        assert_eq!(
            resolve_relative_path("./a", base, false, false),
            "/nonexistent-misterstation/roms/a"
        );
        set_home_path("/home/test");
        assert_eq!(
            resolve_relative_path("~/a", base, true, true),
            "/home/test/a"
        );

        assert_eq!(
            create_relative_path(&format!("{base}/a.sfc"), base, false, true),
            "./a.sfc"
        );
        assert_eq!(
            create_relative_path("/other/a.sfc", base, false, true),
            "/other/a.sfc"
        );
        assert_eq!(
            create_relative_path("/home/test/a.sfc", base, true, true),
            "~/a.sfc"
        );
        // ES bug fixed: plain prefix test (".//a" in ES)
        assert_eq!(
            create_relative_path("/roms/snes2/a", "/roms/snes", false, true),
            "/roms/snes2/a"
        );
        assert_eq!(
            create_relative_path("/home/test2/a.sfc", base, true, true),
            "/home/test2/a.sfc"
        );
        assert_eq!(
            remove_common_path("/a/b", "/", true),
            ("a/b".to_owned(), true)
        );
        assert_eq!(
            remove_common_path("/ab/c", "/a", true),
            ("/ab/c".to_owned(), false)
        );
        assert_eq!(
            remove_common_path("/a/b", "/a/b", true),
            (String::new(), true)
        );
        assert_eq!(
            remove_common_path("/a/b", "", true),
            ("a/b".to_owned(), true)
        );
        assert_eq!(
            remove_common_path("/jeux/é/à.sfc", "/jeux/é", true),
            ("à.sfc".to_owned(), true)
        );
        assert_eq!(
            remove_common_path("/jeux/éa", "/jeux/é", true),
            ("/jeux/éa".to_owned(), false)
        );
        assert_eq!(remove_common_path("", "", true), (String::new(), true));
        // the directory check: a file's folder is the common path
        assert_eq!(
            resolve_relative_path("./b", "/nonexistent-misterstation/a.xml", true, false),
            "/nonexistent-misterstation/b"
        );
    }

    #[test]
    fn absolute_and_canonical() {
        let (_dir, root) = tmp();
        assert_eq!(get_absolute_path("b/c", "/a"), "/a/b/c");
        assert_eq!(get_absolute_path("/x", "/a"), "/x");
        // ES bug fixed: without a cwd (getcwd failing), ES recursed forever
        let no_cwd = String::new;
        assert_eq!(absolute_path_with_cwd("b", "", no_cwd), "/b");
        assert_eq!(absolute_path_with_cwd("b", "a", no_cwd), "/a/b");
        assert_eq!(absolute_path_with_cwd("", "", no_cwd), "/");
        assert_eq!(absolute_path_with_cwd("/x", "", no_cwd), "/x");
        assert!(is_absolute("/x"));
        assert!(!is_absolute("x"));
        assert!(!is_absolute(""));

        std::fs::create_dir_all(format!("{root}/real/sub")).unwrap();
        std::fs::write(format!("{root}/real/sub/file"), b"x").unwrap();
        symlink(format!("{root}/real"), format!("{root}/abs")).unwrap();
        symlink("real/sub", format!("{root}/rel")).unwrap();

        assert_eq!(
            get_canonical_path(&format!("{root}/real/./sub/../sub/file")),
            format!("{root}/real/sub/file")
        );
        assert_eq!(
            get_canonical_path(&format!("{root}/abs/sub/file")),
            format!("{root}/real/sub/file")
        );
        assert_eq!(
            get_canonical_path(&format!("{root}/rel/file")),
            format!("{root}/real/sub/file")
        );
        assert_eq!(get_canonical_path(":/help.svg"), ":/help.svg");
        // ES quirk: a missing relative path is rooted at '/'
        assert_eq!(
            get_canonical_path("no-such-dir-misterstation/x/../y"),
            "/no-such-dir-misterstation/y"
        );

        assert!(is_symlink(&format!("{root}/abs")));
        assert!(!is_symlink(&format!("{root}/real")));
        assert_eq!(resolve_symlink(&format!("{root}/rel")), "real/sub");
        // ES bug fixed: not a symlink gave st_size NULs
        assert_eq!(resolve_symlink(&format!("{root}/real/sub/file")), "");
        assert_eq!(resolve_symlink(&format!("{root}/missing")), "");
        // ES bug fixed: a /proc link (size 0) gave ""
        assert!(is_absolute(&resolve_symlink("/proc/self/exe")));

        // ES bug fixed: a symlink cycle hung ES
        symlink(format!("{root}/loop_b"), format!("{root}/loop_a")).unwrap();
        symlink("loop_a", format!("{root}/loop_b")).unwrap();
        assert_eq!(get_canonical_path(&format!("{root}/loop_a")), "");
        assert_eq!(get_canonical_path(&format!("{root}/loop_b/x")), "");
    }

    /// ES's `getCanonicalPath`, kept here as written (an `exists` and a
    /// `getCWDPath` for every path, `isSymlink` then `resolveSymlink`) to
    /// check the shortcuts against.
    fn es_canonical_path(path: &str) -> String {
        if path.as_bytes().starts_with(b":/") {
            return path.to_owned();
        }
        let mut path = if exists(path) {
            get_absolute_path(path, &get_cwd_path())
        } else {
            get_generic_path(path)
        };
        let mut resolutions = 0;
        let mut scan = true;
        while scan {
            let source = get_generic_path(&std::mem::take(&mut path));
            let mut it = source.split('/').filter(|item| !item.is_empty());
            scan = false;
            while let Some(item) = it.next() {
                if item == "." {
                    continue;
                }
                if item == ".." {
                    if let Some(offset) = path.rfind('/') {
                        path.truncate(offset);
                    }
                    continue;
                }
                path.push('/');
                path.push_str(item);
                if is_symlink(&path) {
                    let resolved = resolve_symlink(&path);
                    resolutions += 1;
                    if resolved.is_empty() || resolutions > 40 {
                        return String::new();
                    }
                    path = if is_absolute(&resolved) {
                        resolved
                    } else {
                        get_parent(&path) + "/" + &resolved
                    };
                    for rest in it.by_ref() {
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(rest);
                    }
                    scan = true;
                    break;
                }
            }
        }
        path
    }

    #[test]
    fn canonical_path_shortcuts_agree_with_es() {
        let _g = crate::core::test_lock::lock();
        let (_dir, root) = tmp();
        std::fs::create_dir_all(format!("{root}/real/sub")).unwrap();
        std::fs::write(format!("{root}/real/sub/file"), b"x").unwrap();
        symlink(format!("{root}/real"), format!("{root}/abs")).unwrap();
        symlink("real/sub", format!("{root}/rel")).unwrap();
        symlink("../real", format!("{root}/real/sub/up")).unwrap();
        symlink(format!("{root}/loop_b"), format!("{root}/loop_a")).unwrap();
        symlink("loop_a", format!("{root}/loop_b")).unwrap();
        symlink("nowhere", format!("{root}/dangling")).unwrap();

        let paths = [
            format!("{root}/real/./sub/../sub/file"),
            format!("{root}/abs/sub/file"),
            format!("{root}/abs/sub/../../abs/sub/file"),
            format!("{root}/rel/file"),
            format!("{root}/rel/../sub/file"),
            format!("{root}/real/sub/up/sub/up/sub/file"),
            format!("{root}/real/sub/missing/../file"),
            format!("{root}/missing/x/../y"),
            format!("{root}/dangling/x"),
            format!("{root}/loop_a"),
            format!("{root}/loop_b/x"),
            format!("{root}//real//sub/"),
            format!("{root}\\real\\sub\\file"),
            "/".to_owned(),
            "/..".to_owned(),
            String::new(),
            ":/help.svg".to_owned(),
            "no-such-dir-misterstation/x/../y".to_owned(),
            "./no-such-dir-misterstation".to_owned(),
        ];
        for path in &paths {
            let es = es_canonical_path(path);
            assert_eq!(get_canonical_path(path), es, "{path}");
            // the links answered by the caller (here from a table filled
            // on first use): same result
            let mut links = HashMap::new();
            for _ in 0..2 {
                let with = get_canonical_path_with(path, |item| {
                    links
                        .entry(item.to_owned())
                        .or_insert_with(|| is_symlink(item).then(|| resolve_symlink(item)))
                        .clone()
                });
                assert_eq!(with, es, "{path}");
            }
        }
    }

    #[test]
    fn dir_content_sorted() {
        let (_dir, root) = tmp();
        for f in ["b", "a", ".hidden", "B"] {
            std::fs::write(format!("{root}/{f}"), b"").unwrap();
        }
        std::fs::create_dir(format!("{root}/d")).unwrap();
        std::fs::write(format!("{root}/d/z"), b"").unwrap();

        let flat = get_dir_content(&format!("{root}/"), false);
        let names: Vec<_> = flat
            .iter()
            .map(|p| p[root.len() + 1..].to_owned())
            .collect();
        assert_eq!(names, [".hidden", "B", "a", "b", "d"]);

        let deep = get_dir_content(&root, true);
        let names: Vec<_> = deep
            .iter()
            .map(|p| p[root.len() + 1..].to_owned())
            .collect();
        assert_eq!(names, [".hidden", "B", "a", "b", "d", "d/z"]);

        assert!(get_dir_content(&format!("{root}/a"), false).is_empty());
        assert!(is_hidden(&format!("{root}/.hidden")));
        assert!(!is_hidden(&format!("{root}/a")));
        assert!(!is_hidden(""));
    }

    #[test]
    fn file_ops_and_exists_cache() {
        let (_dir, root) = tmp();
        let deep = format!("{root}/x/y/z");
        assert!(!exists(&deep));
        assert!(create_directory(&deep));
        assert!(exists(&deep));
        assert!(is_directory(&deep));
        assert!(!is_regular_file(&deep));

        let file = format!("{root}/f.sh");
        assert!(!exists(&file));
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        // ES quirk: the negative answer is cached
        assert!(!exists(&file));
        assert!(is_regular_file(&file));
        assert!(!is_executable(&file));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o744)).unwrap();
        assert!(is_executable(&file));
        assert!(!is_executable(&deep));
        // ES bug fixed: a socket (with execute bits) passed the type test
        let socket = format!("{root}/s.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!is_executable(&socket));

        let other = format!("{root}/g");
        std::fs::write(&other, b"").unwrap();
        assert!(exists(&other));
        assert!(remove_file(&other));
        assert!(!exists(&other));
        assert!(!std::path::Path::new(&other).exists());
        assert!(remove_file(&other));
    }

    #[test]
    fn exists_index_answers_like_a_map_of_whole_paths() {
        // ES's map: the path string as given, nothing normalized
        let paths = [
            "",
            "/",
            "//",
            "a",
            "a/",
            "/a",
            "/a/",
            "a//b",
            "/a/b",
            "/a/b/",
            "/a//b",
            "./a",
            "/a/./b",
            "/a/../b",
            "b",
            "/b",
            "/a/bc",
            "/ab/c",
            "/a/b/c.sfc",
            "/a/b/c.SFC",
        ];
        let mut index = ExistsIndex::default();
        let mut map = HashMap::new();
        for (i, p) in paths.iter().enumerate() {
            assert_eq!(index.get(p), None, "{p:?}");
            index.insert(p, i % 3 == 0);
            map.insert(p.to_string(), i % 3 == 0);
        }
        // a later answer replaces the earlier one, like the map's insert
        for p in ["/a/b", "a", "", "/a/b/"] {
            let answer = !map[p];
            index.insert(p, answer);
            map.insert(p.to_string(), answer);
        }
        for p in paths {
            assert_eq!(index.get(p), map.get(p).copied(), "{p:?}");
        }
        for p in ["/a/b/c", "/a/b//", "c.sfc", "/x", "/a/b/c.sf"] {
            assert_eq!(index.get(p), None, "{p:?}");
        }
        // the folder of the games is kept once
        assert_eq!(index.folders["/a/b/"].len(), 3);
        index.clear();
        assert!(paths.iter().all(|p| index.get(p).is_none()));
    }

    #[test]
    fn exists_as_answers_for_another_spelling() {
        let (_dir, root) = tmp();
        std::fs::create_dir(format!("{root}/sub")).unwrap();
        std::fs::write(format!("{root}/f"), b"").unwrap();
        let spelled = format!("{root}/sub/../f");
        assert!(exists_as(&spelled, &format!("{root}/f")));
        // cached under both spellings, like `exists`
        std::fs::remove_file(format!("{root}/f")).unwrap();
        assert!(exists(&spelled));
        assert!(exists(&format!("{root}/f")));
        let missing = format!("{root}/sub/../g");
        assert!(!exists_as(&missing, &format!("{root}/g")));
        assert!(!exists(&missing));
        // an earlier answer for the spelling wins, like `exists`
        let cached = format!("{root}/sub/../h");
        assert!(!exists(&cached));
        std::fs::write(format!("{root}/h"), b"").unwrap();
        assert!(!exists_as(&cached, &format!("{root}/h")));
    }

    #[test]
    fn cwd_and_exe() {
        let _lock = crate::core::test_lock::lock();
        let cwd = get_cwd_path();
        assert_eq!(
            cwd,
            get_generic_path(std::env::current_dir().unwrap().to_str().unwrap())
        );
        set_exe_path("ignored");
        let exe = std::env::current_exe().unwrap();
        let expected = std::fs::canonicalize(exe).unwrap();
        assert_eq!(get_exe_path(), expected.parent().unwrap().to_str().unwrap());
    }

    #[test]
    fn directory_files_carry_the_entry_types() {
        let (_dir, base) = tmp();
        std::fs::create_dir(format!("{base}/sub")).unwrap();
        std::fs::write(format!("{base}/b.nes"), "").unwrap();
        std::fs::write(format!("{base}/.hidden"), "").unwrap();
        symlink(format!("{base}/sub"), format!("{base}/a_link")).unwrap();
        symlink(format!("{base}/missing"), format!("{base}/dangling")).unwrap();

        let files = get_directory_files(&base);
        let summary: Vec<_> = files
            .iter()
            .map(|f| {
                (
                    f.path.strip_prefix(&base).unwrap().to_owned(),
                    f.hidden,
                    f.directory,
                    f.symlink,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("/.hidden".to_owned(), true, false, false),
                ("/a_link".to_owned(), false, true, true),
                ("/b.nes".to_owned(), false, false, false),
                ("/dangling".to_owned(), false, false, true),
                ("/sub".to_owned(), false, true, false),
            ]
        );
        // same order as getDirContent
        let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, get_dir_content(&base, false));
        assert!(get_directory_files(&format!("{base}/none")).is_empty());
    }

    #[test]
    fn listed_folders_answer_exists_without_stat() {
        let _lock = crate::core::test_lock::lock();
        reset_directory_cache();
        let (_dir, base) = tmp();
        let images = format!("{base}/images");
        std::fs::create_dir(&images).unwrap();
        std::fs::write(format!("{images}/mario.png"), "").unwrap();

        assert!(!is_directory_cached(&images));
        assert!(warm_directory_cache(&images));
        assert!(is_directory_cached(&images));
        assert!(!warm_directory_cache(&format!("{base}/videos")));

        // a file created behind the cache's back is not seen: the listing
        // answers, no stat is made
        std::fs::write(format!("{images}/zelda.png"), "").unwrap();
        assert!(exists(&format!("{images}/mario.png")));
        assert!(!exists(&format!("{images}/zelda.png")));
        assert!(!exists(&format!("{images}/metroid.png")));

        // our own writes and removals keep it current
        write_file_atomic(&format!("{images}/metroid.png"), b"x").unwrap();
        assert!(exists(&format!("{images}/metroid.png")));
        note_file_created(&format!("{images}/kirby.png"));
        assert!(exists(&format!("{images}/kirby.png")));
        assert!(remove_file(&format!("{images}/mario.png")));
        assert!(!exists(&format!("{images}/mario.png")));
        assert!(create_directory(&format!("{images}/sub")));
        assert!(listed_exists(&format!("{images}/sub")).unwrap());

        // a reset forgets the listings, not ES's cache
        reset_directory_cache();
        assert!(!is_directory_cached(&images));
        assert_eq!(listed_exists(&format!("{images}/sub")), None);
        assert!(exists(&format!("{images}/zelda.png")));
    }

    #[test]
    fn preload_lists_the_media_folders_once() {
        let _lock = crate::core::test_lock::lock();
        reset_directory_cache();
        let (_dir, base) = tmp();
        for media in ["images", "videos", "manuals"] {
            std::fs::create_dir(format!("{base}/{media}")).unwrap();
        }
        preload_file_system_cache(&base);
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                ["images", "videos", "manuals"]
                    .iter()
                    .all(|m| is_directory_cached(&format!("{base}/{m}")))
            }),
            "not preloaded"
        );
        // a second call does nothing
        assert!(!lock(&PRELOADED).insert(base.clone()));
        preload_file_system_cache("");
        reset_directory_cache();
    }
}
