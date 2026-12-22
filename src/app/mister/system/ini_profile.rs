//! MiSTer's INI profiles: switching between `MiSTer.ini` and Main's
//! alternative INI files (SYSTEM SETTINGS > VIDEO & AUDIO > PROFILE IN
//! USE), exactly as Main's own Config list does it (`user_io_set_ini`):
//! the selection is written where Main keeps it ([`ini::write_altcfg`],
//! four bytes of reserved memory), then the menu core is loaded, which
//! restarts Main. The new Main reads the selected file, for its menu and
//! for every core after it, and so does MiSTerStation
//! ([`ini::main_ini_path`]): both always agree. No file is written.
//!
//! Cost: nothing until a profile is picked; then one directory listing,
//! one page of `/dev/mem` mapped twice, and Main's restart (about 2 s).

use super::ini::{self, AltInis};
use super::{Roots, main_root_dir};

/// Selects the profile `alt` (0: `MiSTer.ini`), then has Main restart on
/// its menu core with `restart`. Returns the previous selection. When
/// Main does not restart, the previous selection is put back, so that a
/// later core load does not change the profile by surprise.
///
/// # Errors
///
/// The profile's file is gone (Main refuses it too), the selection cannot
/// be written, or `restart` failed.
pub fn switch(
    roots: &Roots,
    alt: u8,
    restart: impl FnOnce() -> Result<(), String>,
) -> Result<u8, String> {
    let root = main_root_dir(roots);
    let alts = AltInis::scan(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    match alts.path(&root, alt) {
        Some(path) if path.is_file() => {}
        Some(path) => return Err(format!("{} is gone", path.display())),
        None => return Err(format!("the INI profile {alt} is gone")),
    }
    select(roots, alt, restart)
}

/// [`switch`] without looking for the file: back to the previous
/// selection, whatever it was (Main runs on its defaults without a
/// `MiSTer.ini`).
///
/// # Errors
///
/// As [`switch`], but for the file.
pub fn select(
    roots: &Roots,
    alt: u8,
    restart: impl FnOnce() -> Result<(), String>,
) -> Result<u8, String> {
    let mem = roots.map("/dev/mem");
    let failed = |e: std::io::Error| format!("{}: {e}", mem.display());
    let previous = ini::read_altcfg(&mem).map_err(failed)?;
    ini::write_altcfg(&mem, alt).map_err(failed)?;
    log::info!("MiSTer: INI profile {previous} -> {alt}");
    if let Err(e) = restart() {
        if let Err(e) = ini::write_altcfg(&mem, previous) {
            log::error!("MiSTer: INI profile {previous} not put back: {e}");
        }
        return Err(e);
    }
    Ok(previous)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A MiSTer with two profiles, `/dev/mem` a sparse file.
    fn mister() -> (tempfile::TempDir, Roots) {
        let t = tempfile::tempdir().unwrap();
        let roots = Roots::under(t.path());
        std::fs::create_dir_all(&roots.media_fat).unwrap();
        std::fs::write(roots.media_fat.join("MiSTer.ini"), "[MiSTer]\n").unwrap();
        std::fs::write(
            roots.media_fat.join("MiSTer_crt.ini"),
            "[MiSTer]\nosd_rotate=1\n",
        )
        .unwrap();
        let mem = roots.map("/dev/mem");
        std::fs::create_dir_all(mem.parent().unwrap()).unwrap();
        std::fs::File::create(&mem)
            .unwrap()
            .set_len(0x2000_0000)
            .unwrap();
        (t, roots)
    }

    fn selected(roots: &Roots) -> u8 {
        ini::read_altcfg(&roots.map("/dev/mem")).unwrap()
    }

    #[test]
    fn main_restarts_on_the_new_selection() {
        let (_t, roots) = mister();
        let files = || {
            ["MiSTer.ini", "MiSTer_crt.ini"]
                .map(|f| std::fs::read(roots.media_fat.join(f)).unwrap())
        };
        let before = files();
        // written before Main restarts, which reads it then
        let r = switch(&roots, 1, || {
            assert_eq!(selected(&roots), 1);
            Ok(())
        });
        assert_eq!(r, Ok(0));
        // our own reader follows
        let config = ini::main_config(&roots, &roots.media_fat).unwrap();
        assert_eq!(config.uint("osd_rotate"), Some(1));
        assert_eq!(switch(&roots, 0, || Ok(())), Ok(1));
        assert_eq!(selected(&roots), 0);
        assert_eq!(before, files(), "no INI file changes");
    }

    #[test]
    fn a_failure_keeps_the_previous_selection() {
        let (_t, roots) = mister();
        assert!(switch(&roots, 2, || panic!("no such profile")).is_err());
        assert_eq!(switch(&roots, 1, || Err("busy".into())), Err("busy".into()));
        assert_eq!(selected(&roots), 0);
        // back to a MiSTer.ini that does not exist: only by `select`
        switch(&roots, 1, || Ok(())).unwrap();
        std::fs::remove_file(roots.media_fat.join("MiSTer.ini")).unwrap();
        assert!(switch(&roots, 0, || panic!("gone")).is_err());
        assert_eq!(selected(&roots), 1);
        assert_eq!(select(&roots, 0, || Ok(())), Ok(1));
        assert_eq!(selected(&roots), 0);
    }
}
