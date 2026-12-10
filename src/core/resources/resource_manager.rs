//! Port of `es-core/src/resources/ResourceManager.{h,cpp}`.
//!
//! The ResourceManager exists to...
//! Allow loading resources embedded into the executable like an actual file.
//! Allow embedded resources to be optionally remapped to actual files for
//! further customization.
//!
//! ES's singleton becomes module functions. The path lookups only read the
//! file system and are callable from any thread (the texture loader thread
//! reads files through [`get_file_data`]); the list of reloadables is
//! main-thread state, like every `IReloadable` (fonts, textures).

use std::cell::{Cell, RefCell};
use std::rc::Weak;

use crate::core::utils::file_system_util;

/// `struct ResourceData`: the bytes of a file, `ptr == None` / `length == 0`
/// when it could not be read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResourceData {
    pub ptr: Option<Vec<u8>>,
    pub length: usize,
    /// Not in ES: the file read, as its open file's status gives it (its
    /// inode, size, and modification and change times, hashed, never 0;
    /// 0 when unknown): another file at the path, or the same one written
    /// again, reads as another stamp (within the file system's time
    /// resolution: FAT's 2 s). No stat by path: the read's own.
    pub stamp: u64,
}

impl ResourceData {
    /// The bytes, empty when the file could not be read.
    pub fn as_slice(&self) -> &[u8] {
        self.ptr.as_deref().unwrap_or(&[])
    }
}

/// `class IReloadable`: resources released around a game launch
/// (`Window::deinit` / `Window::init`).
pub trait IReloadable {
    fn unload(&self) -> bool;
    fn reload(&self);
}

/// `ResourceManager::ReloadableInfo`.
struct ReloadableInfo {
    data: Weak<dyn IReloadable>,
    reload: bool,
}

thread_local! {
    /// `mReloadables`.
    static RELOADABLES: RefCell<Vec<ReloadableInfo>> = const { RefCell::new(Vec::new()) };
    /// Set while [`unload_all`] or [`reload_all`] walk the list by index:
    /// [`add_reloadable`] must not prune it then.
    static WALKING: Cell<bool> = const { Cell::new(false) };
}

/// Sets [`WALKING`] for a walk of the list (restored on unwind too).
struct Walk(bool);

impl Walk {
    fn start() -> Self {
        Walk(WALKING.with(|w| w.replace(true)))
    }
}

impl Drop for Walk {
    fn drop(&mut self) {
        WALKING.with(|w| w.set(self.0));
    }
}

/// `getResourcePath`: maps `:/foo` to the first existing of
/// `~/.emulationstation/resources/foo`, `<exe dir>/resources/foo` and
/// `<cwd>/resources/foo`; any other path is returned unmodified.
///
/// On a Batocera installation the first folder is Batocera's configuration
/// folder's `resources`, then, for the images (`.svg`, `.png`, `.jpg`),
/// Batocera's own resources (`/usr/share/emulationstation/resources`)
/// before the binary's, as Batocera looks them up: its menus, switches,
/// arrows, stars, help and battery icons look as in Batocera. Deviation:
/// MiSTerStation's other resources (fonts, translations, shaders, data
/// files) and its identity images ([`OWN_IMAGES`]) come before Batocera
/// ES's, which they must win over.
pub fn get_resource_path(path: &str) -> String {
    if !path.starts_with(":/") {
        // not a resource, return unmodified path
        return path.to_owned();
    }
    let program = crate::core::installation::is_batocera()
        .then(|| crate::core::paths::get().emulation_station.clone());
    resource_path_in(
        path,
        &crate::core::paths::user_es(),
        &file_system_util::get_exe_path(),
        program.as_deref(),
        &file_system_util::get_cwd_path(),
    )
}

/// The images of MiSTerStation's identity, never taken from Batocera's
/// resources (the loading screen's logo, the window icon).
const OWN_IMAGES: [&str; 2] = ["splash.svg", "window_icon_256.png"];

/// Whether the resource `rest` (the path after `:/`) is looked up in
/// Batocera's program folder before the binary's: the images, but
/// MiSTerStation's [`OWN_IMAGES`].
fn batocera_first(rest: &str) -> bool {
    let ext = rest.rsplit_once('.').map_or("", |(_, e)| e);
    ["svg", "png", "jpg"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
        && !OWN_IMAGES.contains(&rest)
}

/// [`get_resource_path`] with explicit configuration, exe, program data
/// (Batocera) and cwd folders.
fn resource_path_in(
    path: &str,
    user_es: &str,
    exe: &str,
    program: Option<&str>,
    cwd: &str,
) -> String {
    // check if this is a resource file
    if let Some(rest) = path.strip_prefix(":/") {
        // check in homepath
        let test = format!("{user_es}/resources/{rest}");
        if file_system_util::exists(&test) {
            return test;
        }

        let program = program.filter(|p| *p != exe);
        let program_first = program.is_some() && batocera_first(rest);

        // Batocera's program folder, first for its images
        if program_first && let Some(program) = program {
            let test = format!("{program}/resources/{rest}");
            if file_system_util::exists(&test) {
                return test;
            }
        }

        // check in exepath
        let test = format!("{exe}/resources/{rest}");
        if file_system_util::exists(&test) {
            return test;
        }

        // Batocera's program folder
        if !program_first && let Some(program) = program {
            let test = format!("{program}/resources/{rest}");
            if file_system_util::exists(&test) {
                return test;
            }
        }

        // check in cwd
        let test = format!("{cwd}/resources/{rest}");
        if file_system_util::exists(&test) {
            return test;
        }
    }

    // not a resource, return unmodified path
    path.to_owned()
}

/// `getFileData`.
pub fn get_file_data(path: &str) -> ResourceData {
    //check if its a resource
    let respath = get_resource_path(path);

    if file_system_util::exists(&respath) {
        return load_file(&respath);
    }

    //if the file doesn't exist, return an "empty" ResourceData
    ResourceData::default()
}

/// `loadFile`.
fn load_file(path: &str) -> ResourceData {
    match read_stamped(path) {
        Ok((data, stamp)) if !data.is_empty() => {
            let length = data.len();
            ResourceData {
                ptr: Some(data),
                length,
                stamp,
            }
        }
        //error reading file, return an "empty" ResourceData
        _ => ResourceData::default(),
    }
}

/// The bytes of the file at `path` and its stamp ([`ResourceData::stamp`]),
/// from the open file's status (the one `std::fs::read` takes to size its
/// buffer).
fn read_stamped(path: &str) -> std::io::Result<(Vec<u8>, u64)> {
    use std::io::Read as _;
    use std::os::unix::fs::MetadataExt as _;
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    let mut data = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.read_to_end(&mut data)?;
    #[allow(clippy::cast_sign_loss)] // (bits hashed)
    let words = [
        meta.ino(),
        meta.size(),
        meta.mtime() as u64,
        meta.mtime_nsec() as u64,
        meta.ctime() as u64,
        meta.ctime_nsec() as u64,
    ];
    let stamp = words.iter().fold(0xCBF2_9CE4_8422_2325_u64, |h, &w| {
        (h ^ w).wrapping_mul(0x0100_0000_01B3)
    });
    Ok((data, stamp.max(1)))
}

/// `fileExists`.
pub fn file_exists(path: &str) -> bool {
    //if it exists as a resource file, return true
    if get_resource_path(path) != path {
        return true;
    }

    file_system_util::exists(path)
}

/// `unloadAll`: unloads every live reloadable and remembers which ones
/// actually released something; drops the expired entries.
pub fn unload_all() {
    let _walk = Walk::start();
    let mut i = 0;
    loop {
        // Never hold the list borrowed while calling into a reloadable.
        let data = RELOADABLES.with(|r| {
            let mut r = r.borrow_mut();
            while i < r.len() {
                if let Some(data) = r[i].data.upgrade() {
                    return Some(data);
                }
                r.remove(i);
            }
            None
        });
        let Some(data) = data else { break };
        let reload = data.unload();
        RELOADABLES.with(|r| r.borrow_mut()[i].reload = reload);
        i += 1;
    }
    // The resident resource SVG rasters are released with the textures
    // (not in ES, see `svg_cache`).
    super::texture_data::svg_cache::clear();
}

/// `reloadAll`: reloads what [`unload_all`] unloaded; drops the expired
/// entries.
pub fn reload_all() {
    let _walk = Walk::start();
    let mut i = 0;
    loop {
        let data = RELOADABLES.with(|r| {
            let mut r = r.borrow_mut();
            while i < r.len() {
                if let Some(data) = r[i].data.upgrade() {
                    let reload = std::mem::take(&mut r[i].reload);
                    return Some((data, reload));
                }
                r.remove(i);
            }
            None
        });
        let Some((data, reload)) = data else { break };
        if reload {
            data.reload();
        }
        i += 1;
    }
}

/// `addReloadable`.
///
/// ES bug fixed: ES only drops the entries of destroyed resources in
/// `unloadAll` / `reloadAll` (game launches), so the list grew by one entry
/// per texture or font ever created (every menu opening, every grid
/// scroll) for as long as no game was launched. The expired entries are
/// dropped here when the list is full, before it grows: the list stays
/// within twice the live resources, in the same order, at an amortized
/// constant cost.
pub fn add_reloadable(reloadable: Weak<dyn IReloadable>) {
    let walking = WALKING.with(Cell::get);
    RELOADABLES.with(|r| {
        let mut r = r.borrow_mut();
        if !walking && r.len() == r.capacity() {
            r.retain(|info| info.data.strong_count() > 0);
        }
        r.push(ReloadableInfo {
            data: reloadable,
            reload: false,
        });
    });
}

/// Number of entries in the reloadable list (expired ones included until
/// the next [`unload_all`] / [`reload_all`]), for tests and diagnostics.
#[cfg(test)]
pub fn reloadable_count() -> usize {
    RELOADABLES.with(|r| r.borrow().len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn resource_lookup_prefers_home_then_exe_then_cwd() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().to_str().unwrap().to_owned();
        let (home, exe, cwd) = (
            format!("{root}/home"),
            format!("{root}/exe"),
            format!("{root}/cwd"),
        );
        let home_res = format!("{home}/.emulationstation/resources");
        let exe_res = format!("{exe}/resources");
        let cwd_res = format!("{cwd}/resources");
        for d in [&home_res, &exe_res, &cwd_res] {
            std::fs::create_dir_all(d).unwrap();
        }
        for (d, f) in [
            (&home_res, "all.txt"),
            (&exe_res, "all.txt"),
            (&cwd_res, "all.txt"),
            (&exe_res, "exe_cwd.txt"),
            (&cwd_res, "exe_cwd.txt"),
            (&cwd_res, "cwd.txt"),
        ] {
            std::fs::write(format!("{d}/{f}"), f).unwrap();
        }

        let user_es = format!("{home}/.emulationstation");
        let find = |p: &str| resource_path_in(p, &user_es, &exe, None, &cwd);
        assert_eq!(find(":/all.txt"), format!("{home_res}/all.txt"));
        assert_eq!(find(":/exe_cwd.txt"), format!("{exe_res}/exe_cwd.txt"));
        assert_eq!(find(":/cwd.txt"), format!("{cwd_res}/cwd.txt"));
        // Missing resources and plain paths are returned unmodified.
        assert_eq!(find(":/nope.png"), ":/nope.png");
        assert_eq!(find("/tmp/x.png"), "/tmp/x.png");
        assert_eq!(find(""), "");

        // Batocera: its program folder's resources after the binary's,
        // but its images (menu switches and arrows, stars, help icons)
        // before, except MiSTerStation's identity images
        let program = format!("{root}/usr/share/emulationstation");
        let program_res = format!("{program}/resources");
        std::fs::create_dir_all(format!("{program_res}/help")).unwrap();
        std::fs::create_dir_all(format!("{exe_res}/help")).unwrap();
        for f in ["all.txt", "exe_cwd.txt", "program.txt"] {
            std::fs::write(format!("{program_res}/{f}"), f).unwrap();
        }
        for f in ["on.svg", "help/buttons_south.svg", "star.PNG", "splash.svg"] {
            std::fs::write(format!("{program_res}/{f}"), f).unwrap();
            std::fs::write(format!("{exe_res}/{f}"), f).unwrap();
        }
        let find = |p: &str| resource_path_in(p, &user_es, &exe, Some(&program), &cwd);
        assert_eq!(find(":/all.txt"), format!("{home_res}/all.txt"));
        assert_eq!(find(":/exe_cwd.txt"), format!("{exe_res}/exe_cwd.txt"));
        assert_eq!(find(":/program.txt"), format!("{program_res}/program.txt"));
        assert_eq!(find(":/cwd.txt"), format!("{cwd_res}/cwd.txt"));
        assert_eq!(find(":/on.svg"), format!("{program_res}/on.svg"));
        assert_eq!(
            find(":/help/buttons_south.svg"),
            format!("{program_res}/help/buttons_south.svg")
        );
        assert_eq!(find(":/star.PNG"), format!("{program_res}/star.PNG"));
        assert_eq!(find(":/splash.svg"), format!("{exe_res}/splash.svg"));
        // elsewhere the binary's
        let find = |p: &str| resource_path_in(p, &user_es, &exe, None, &cwd);
        assert_eq!(find(":/on.svg"), format!("{exe_res}/on.svg"));
    }

    #[test]
    fn bundled_resources_are_found_through_the_cwd() {
        let _lock = crate::core::test_lock::lock();
        // `cargo test` runs in the repository root, which has resources/.
        let path = get_resource_path(":/mamenames.xml");
        assert!(path.ends_with("/resources/mamenames.xml"), "{path}");
        assert!(file_exists(":/mamenames.xml"));
        assert!(!file_exists(":/does_not_exist.png"));
        let data = get_file_data(":/mamenames.xml");
        assert_eq!(data.length, data.as_slice().len());
        assert!(data.length > 0);
        assert_eq!(
            get_file_data(":/does_not_exist.png"),
            ResourceData::default()
        );
    }

    #[test]
    fn empty_file_gives_empty_data() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("empty");
        std::fs::write(&p, b"").unwrap();
        let data = get_file_data(p.to_str().unwrap());
        assert!(data.ptr.is_none());
        assert_eq!(data.length, 0);
    }

    struct Counter {
        unloads: Cell<u32>,
        reloads: Cell<u32>,
        unload_result: bool,
    }

    impl IReloadable for Counter {
        fn unload(&self) -> bool {
            self.unloads.set(self.unloads.get() + 1);
            self.unload_result
        }
        fn reload(&self) {
            self.reloads.set(self.reloads.get() + 1);
        }
    }

    fn counter(unload_result: bool) -> Rc<Counter> {
        Rc::new(Counter {
            unloads: Cell::new(0),
            reloads: Cell::new(0),
            unload_result,
        })
    }

    #[test]
    fn reload_only_what_was_unloaded_and_prune_expired() {
        let a = counter(true);
        let b = counter(false);
        let c = counter(true);
        let a_dyn: Rc<dyn IReloadable> = a.clone();
        let b_dyn: Rc<dyn IReloadable> = b.clone();
        let c_dyn: Rc<dyn IReloadable> = c.clone();
        add_reloadable(Rc::downgrade(&a_dyn));
        add_reloadable(Rc::downgrade(&b_dyn));
        add_reloadable(Rc::downgrade(&c_dyn));
        drop(c_dyn);
        drop(c);
        assert_eq!(reloadable_count(), 3);

        unload_all();
        assert_eq!(reloadable_count(), 2);
        assert_eq!((a.unloads.get(), b.unloads.get()), (1, 1));

        reload_all();
        assert_eq!((a.reloads.get(), b.reloads.get()), (1, 0));
        // The reload flag is cleared: a second reload does nothing.
        reload_all();
        assert_eq!(a.reloads.get(), 1);
    }

    #[test]
    fn expired_entries_are_dropped_before_the_list_grows() {
        // ES bug fixed: the list grew with every resource ever created
        RELOADABLES.with(|r| r.borrow_mut().clear());
        let live = counter(true);
        let live_dyn: Rc<dyn IReloadable> = live.clone();
        add_reloadable(Rc::downgrade(&live_dyn));
        for _ in 0..10_000 {
            let gone: Rc<dyn IReloadable> = counter(true);
            add_reloadable(Rc::downgrade(&gone));
        }
        let capacity = RELOADABLES.with(|r| r.borrow().capacity());
        assert!(capacity <= 8, "{capacity}");
        assert!(reloadable_count() <= capacity);
        // the live entry is still first, and still unloaded / reloaded
        unload_all();
        assert_eq!(reloadable_count(), 1);
        reload_all();
        assert_eq!((live.unloads.get(), live.reloads.get()), (1, 1));
    }

    #[test]
    fn nothing_is_pruned_while_walking_the_list() {
        RELOADABLES.with(|r| r.borrow_mut().clear());
        let _walk = Walk::start();
        for _ in 0..100 {
            let gone: Rc<dyn IReloadable> = counter(true);
            add_reloadable(Rc::downgrade(&gone));
        }
        assert_eq!(reloadable_count(), 100);
    }
}
