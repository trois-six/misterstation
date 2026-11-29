//! MiSTer mode: the launch of an archived game Main_MiSTer cannot read
//! (a 7z) or cannot read at a usable speed (a zipped disc). Not an ES file
//! (MiSTerStation addition, the owner's decisions of 2026-11-21 and
//! 2026-11-28/29); the archive work is `mister::unpack`'s.
//!
//! [`ViewController::launch`](crate::app::views::view_controller) asks
//! [`needs_check`] (no I/O: a zip of a system whose core mounts discs, or
//! a 7z of any MGL system). When it does, [`start`] shows Batocera's busy
//! popup (`GuiLoading`) and, on its worker, reads the archive's directory:
//!
//! * a zip Main reads (a ROM set, a cartridge): the launch goes on with
//!   the zip, which Main reads itself;
//! * a game of at most `unpack::ram::LIMIT` bytes: extracted to a
//!   per-launch folder of `/tmp` with its progress, then launched from
//!   there; the archive, its gamelist entry, favorites and collections are
//!   untouched, and the folder is removed once the menu core is back
//!   (`file_data`), at the next launch of an archive or at the next start;
//! * a larger game: its free space is checked, then it is unpacked in
//!   place with its progress (percentage and megabytes, extracting then
//!   checking) and the back button cancels until the folder is renamed
//!   into place; once unpacked, the game's data follows it ([`adopt`]),
//!   the archive is deleted and the unpacked game is launched;
//! * an error says why (no space, damaged archive, a folder of that name
//!   exists...) and nothing is launched.
//!
//! No confirmation is asked (the owner's choice: the replacement is
//! automatic). Nothing here runs for a game that is not such an archive.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::file_sorts;
use crate::app::guis::gui_loading::{GuiLoading, GuiLoadingHandler};
use crate::app::mister::unpack::{self, Phase, Plan, Scope, UnpackError};
use crate::app::mister::{self, paths};
use crate::app::views::view_controller;
use crate::app::{collection_system_manager, gamelist};
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::{settings, system_conf, window};

const MB: u64 = 1024 * 1024;

/// The metadata describing the archive's bytes, not the game: computed
/// again for the unpacked game when needed.
const ARCHIVE_HASHES: [&str; 3] = ["crc32", "md5", "cheevosHash"];

/// Whether launching `game` must first look into its archive (no I/O).
pub fn needs_check(game: &FileDataRef) -> bool {
    let source = game.get_source_file_data();
    source.get_type() == FileType::Game
        && source.is_mister_launch()
        && source
            .get_system_env_data()
            .mister
            .as_ref()
            .is_some_and(|spec| unpack::may_unpack(spec, Path::new(source.get_path())))
}

/// What the worker did.
enum Outcome {
    /// A zip Main reads: launched from the zip.
    Keep,
    /// Extracted in RAM for this launch: `plan` placed in `dir`.
    InRam {
        plan: Plan,
        dir: PathBuf,
        game: PathBuf,
    },
    Unpacked {
        plan: Plan,
        game: PathBuf,
    },
    Failed(UnpackError),
}

/// Looks into `game`'s archive and unpacks it when it is a disc (see the
/// module documentation); `then` launches the game to launch (the
/// unpacked one, or `game` itself when its archive is kept).
pub fn start(game: &FileDataRef, then: impl FnOnce(FileDataRef) + 'static) {
    let source = game.get_source_file_data();
    let Some(spec) = source.get_system_env_data().mister.clone() else {
        then(game.clone());
        return;
    };
    let archive = PathBuf::from(source.get_path());
    // the game an earlier launch extracted in RAM (or a crash left)
    unpack::ram::release();
    unpack::ram::clean(Path::new(unpack::ram::ROOT));
    let reserve = gamelist_reserve(&source);
    let journal = unpack::journal_path();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let game = game.clone();
    let popup = GuiLoading::new(
        tr("PREPARING GAME..."),
        move |handler| work(&spec, &archive, reserve, &journal, &flag, handler),
        Some(Box::new(move |outcome: Outcome| {
            finish(&game, outcome, then);
        })),
    )
    .with_cancel(cancel);
    window::push_gui(gui_component::make(popup));
}

/// Room the data follow-up needs on the card besides the unpacked game:
/// the gamelist holding the game is rewritten next to the previous one,
/// kept as `gamelist.xml.old` (twice its size), plus a cluster's slack.
fn gamelist_reserve(game: &FileDataRef) -> u64 {
    let system = game.get_system();
    let env = system.get_system_env_data();
    let gamelist = if env.has_several_roots() {
        format!("{}/gamelist.xml", env.root_of(game.get_path()))
    } else {
        system.get_gamelist_path(false)
    };
    let size = std::fs::metadata(&gamelist).map_or(0, |m| m.len());
    size.saturating_mul(2).saturating_add(MB)
}

/// The worker's part: classify, check the space (with `reserve` for the
/// data follow-up), unpack.
fn work(
    spec: &mister::spec::MisterSpec,
    archive: &Path,
    reserve: u64,
    journal: &Path,
    cancel: &AtomicBool,
    handler: &dyn GuiLoadingHandler,
) -> Outcome {
    let plan = match unpack::classify(spec, archive) {
        Ok(Scope::Keep) => return Outcome::Keep,
        Ok(Scope::Ram(plan)) => return work_in_ram(&plan, cancel, handler),
        Ok(Scope::Unpack(plan)) => plan,
        Err(e) => return Outcome::Failed(e),
    };
    if let Err(e) = unpack::check_space(&plan, reserve) {
        return Outcome::Failed(e);
    }
    log::info!(
        "MiSTer: unpacking {} ({} bytes) to {}",
        archive.display(),
        plan.total,
        plan.dest.display()
    );
    let started = std::time::Instant::now();
    let mut checking = None;
    let mut shown = None;
    let result = unpack::unpack(&plan, journal, cancel, &mut |phase, done, total| {
        let key = (phase, percent(done, total), done / MB);
        if shown != Some(key) {
            shown = Some(key);
            if phase == Phase::Verifying && checking.is_none() {
                checking = Some(started.elapsed());
            }
            handler.set_text(&progress_text(phase, done, total));
        }
    });
    match result {
        Ok(game) => {
            let all = started.elapsed();
            let extracted = checking.unwrap_or(all);
            log::info!(
                "MiSTer: {} unpacked in {:.1} s (extracted in {:.1} s, checked in {:.1} s)",
                archive.display(),
                all.as_secs_f32(),
                extracted.as_secs_f32(),
                all.saturating_sub(extracted).as_secs_f32()
            );
            Outcome::Unpacked { plan, game }
        }
        Err(e) => Outcome::Failed(e),
    }
}

/// The worker's part for a game extracted in RAM: the tmpfs's free space,
/// then the extraction to a new per-launch folder.
fn work_in_ram(plan: &Plan, cancel: &AtomicBool, handler: &dyn GuiLoadingHandler) -> Outcome {
    let root = Path::new(unpack::ram::ROOT);
    if let Err(e) = unpack::ram::check_space(plan, root) {
        return Outcome::Failed(e);
    }
    let dir = unpack::ram::launch_dir(root);
    let started = std::time::Instant::now();
    let mut shown = None;
    let result = unpack::ram::extract_to(plan, &dir, cancel, &mut |phase, done, total| {
        let key = (percent(done, total), done / MB);
        if shown != Some(key) {
            shown = Some(key);
            handler.set_text(&progress_text(phase, done, total));
        }
    });
    match result {
        Ok(game) => {
            log::info!(
                "MiSTer: {} ({} bytes) extracted to {} in {:.2} s",
                plan.archive.display(),
                plan.total,
                game.display(),
                started.elapsed().as_secs_f32()
            );
            Outcome::InRam {
                plan: unpack::ram::place(plan, &dir),
                dir,
                game,
            }
        }
        Err(e) => Outcome::Failed(e),
    }
}

fn percent(done: u64, total: u64) -> u64 {
    (done.min(total) * 100).checked_div(total).unwrap_or(100)
}

/// The popup's text: `EXTRACTING GAME 42% (280 / 663 MB)`.
fn progress_text(phase: Phase, done: u64, total: u64) -> String {
    let label = match phase {
        Phase::Extracting => tr("EXTRACTING GAME"),
        Phase::Verifying => tr("CHECKING GAME"),
    };
    format!(
        "{label} {}% ({} / {} MB)",
        percent(done, total),
        done / MB,
        total.div_ceil(MB)
    )
}

/// The message of a failed unpack.
fn error_text(error: &UnpackError) -> String {
    let mb = |b: &u64| b.div_ceil(MB).to_string();
    match error {
        UnpackError::NoSpace { needed, available } => locale::fmt(
            tr("NOT ENOUGH FREE SPACE TO EXTRACT THIS GAME: {} MB NEEDED, {} MB AVAILABLE."),
            &[&mb(needed), &mb(available)],
        ),
        UnpackError::Corrupt(_) => {
            tr("THIS GAME'S ARCHIVE IS DAMAGED: IT CANNOT BE EXTRACTED.").to_owned()
        }
        UnpackError::Unsupported(why) => {
            locale::fmt(tr("THIS GAME'S ARCHIVE CANNOT BE READ:\n{}"), &[why])
        }
        UnpackError::Unsafe(why) => locale::fmt(
            tr("THIS GAME'S ARCHIVE WAS REFUSED: A FILE WOULD BE WRITTEN OUTSIDE ITS FOLDER.\n{}"),
            &[why],
        ),
        UnpackError::Exists(path) => locale::fmt(
            tr("\"{}\" ALREADY EXISTS NEXT TO THIS GAME: REMOVE OR RENAME IT TO EXTRACT THE GAME."),
            &[&path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())],
        ),
        UnpackError::Io { .. } => locale::fmt(
            tr("THE GAME COULD NOT BE EXTRACTED:\n{}"),
            &[&error.to_string()],
        ),
        UnpackError::Cancelled => tr("EXTRACTION CANCELLED").to_owned(),
    }
}

/// The UI thread's part, once the worker is done.
fn finish(game: &FileDataRef, outcome: Outcome, then: impl FnOnce(FileDataRef)) {
    match outcome {
        Outcome::Keep => then(game.clone()),
        Outcome::InRam {
            plan,
            dir,
            game: path,
        } => {
            // the game's entry, favorites and collections stay the
            // archive's; `launch_path` hands the extracted file to Main
            unpack::ram::register(&plan.archive, &dir, &path);
            // a disc, in a folder of the archive's name: the memory card a
            // launch through the zip made follows it, as for an unpack
            let source = game.get_source_file_data();
            if plan.dest != dir
                && let Some(spec) = source.get_system_env_data().mister.as_ref()
            {
                unpack::migrate_saves(spec, &plan, Path::new(paths::SAVES));
            }
            then(game.clone());
        }
        Outcome::Failed(UnpackError::Cancelled) => {
            log::info!("MiSTer: unpacking of {} cancelled", game.get_path());
        }
        Outcome::Failed(e) => {
            log::error!("MiSTer: cannot unpack {}: {e}", game.get_path());
            window::push_gui(gui_component::make(GuiMsgBox::new(&error_text(&e))));
        }
        Outcome::Unpacked { plan, game: path } => {
            let source = game.get_source_file_data();
            let (new, complete) = match adopt(&source, &path.to_string_lossy()) {
                Ok(adopted) => adopted,
                Err(why) => {
                    // the zip stays: the next launch finds the folder and
                    // finishes the job
                    log::error!("MiSTer: {} kept: {why}", plan.archive.display());
                    window::push_gui(gui_component::make(GuiMsgBox::new(&error_text(
                        &UnpackError::Io {
                            context: path.display().to_string(),
                            source: std::io::Error::other(why),
                        },
                    ))));
                    return;
                }
            };
            if let Some(spec) = source.get_system_env_data().mister.as_ref() {
                unpack::migrate_saves(spec, &plan, Path::new(paths::SAVES));
            }
            if !complete {
                // the next launch of the zip writes what is missing
                log::error!(
                    "MiSTer: {} kept: a collection file could not be written",
                    plan.archive.display()
                );
            } else if let Err(e) = unpack::remove_archive(&plan) {
                log::error!("MiSTer: cannot delete {}: {e}", plan.archive.display());
            }
            old_destroyed(&source, &new);
            then(new);
        }
    }
}

/// Moves the data of the game `old` (its archive) to the unpacked game at
/// `new_path`, in the gamelist file and in memory: a new game in the
/// system's tree (with the folders leading to it) holding `old`'s
/// metadata (without the archive's hashes), in the index, in place of
/// `old` in the collections, its own options and the startup game
/// following it. `old` is left in the tree for [`old_destroyed`] (the
/// view's cursor moves first).
///
/// When the tree or the gamelist already has the unpacked game (a folder
/// an interrupted unpack left, copied back by a sync tool, or unpacked by
/// hand), its own metadata wins: `old`'s only fills what it lacks.
///
/// Returns the game and whether everything was written (a collection file
/// that could not be written: the caller keeps the archive, whose next
/// launch completes the job); an error before anything changed in memory
/// when the gamelist could not be written.
pub(crate) fn adopt(old: &FileDataRef, new_path: &str) -> Result<(FileDataRef, bool), String> {
    let system = old.get_system();
    let old_path = old.get_path().to_owned();

    // the metadata the game gets, then the same in the file first: what a
    // power loss leaves behind is consistent, and a failed write changes
    // nothing in memory
    let existing = gamelist::find_file(&system, new_path);
    let new_name = crate::app::file_data::display_name(new_path, &system).into_owned();
    let merged = if let Some(game) = &existing {
        let mut md = game.metadata.borrow().clone();
        fill_unset(
            &mut md,
            &new_name,
            &old.metadata.borrow(),
            &old.get_display_name(),
        );
        md
    } else {
        let mut md = old.metadata.borrow().clone();
        for key in ARCHIVE_HASHES {
            if !md.get(key).is_empty() {
                md.set(key, "");
            }
        }
        md
    };
    if gamelist::move_entry(
        &system,
        &old_path,
        new_path,
        &merged,
        &new_name,
        &ARCHIVE_HASHES,
    ) == gamelist::MovedEntry::Failed
    {
        return Err(format!(
            "the gamelist of {} could not be written",
            system.get_name()
        ));
    }

    let new = match existing {
        Some(game) => {
            system.get_index().borrow_mut().remove_from_index(&game);
            game
        }
        None => gamelist::find_or_create_file(&system, new_path, FileType::Game)
            .ok_or_else(|| format!("{new_path} cannot be added to {}", system.get_name()))?,
    };
    if let Some(folder) = new.get_parent() {
        folder.name_if_unnamed();
        folder.set_listed();
    }
    new.set_listed();
    *new.metadata.borrow_mut() = merged;
    system.get_index().borrow_mut().add_to_index(&new);
    system
        .get_root_folder()
        .sort(&file_sorts::get_system_sort_type(system.get_name()));

    // unsaved changes of the game ("on exit" saves) follow it
    gamelist::remove_from_gamelist_recovery(old);
    if new.metadata.borrow().was_changed() {
        gamelist::save_to_gamelist_recovery(&new);
    }

    let complete = collection_system_manager::replace_game(old, &new);

    let moved = system_conf::move_game_settings(system.get_name(), &old_path, new_path);
    let startup = old.is_startup_game();
    if startup {
        new.set_startup_game(true);
    }
    if moved || startup {
        system_conf::save();
        settings::save_file();
    }
    Ok((new, complete))
}

/// What `md` (a game that existed, default name `new_name`) lacks, from
/// `old` (default name `old_name`): a key is filled when `md` has it
/// empty, at its default or, for the name, at the file's, and `old` has a
/// value of its own (not the archive's hashes).
fn fill_unset(
    md: &mut crate::app::meta_data::MetaDataList,
    new_name: &str,
    old: &crate::app::meta_data::MetaDataList,
    old_name: &str,
) {
    let decls = md
        .get_mdd()
        .iter()
        .chain(crate::app::meta_data::get_extended_mdd());
    for decl in decls {
        let key = decl.key;
        if ARCHIVE_HASHES.contains(&key) {
            continue;
        }
        let unset = |v: &str, name: &str| {
            v.is_empty() || v == decl.default_value || (key == "name" && v == name)
        };
        let value = old.get(key);
        if unset(md.get(key), new_name) && !unset(value, old_name) {
            let value = value.to_owned();
            md.set(key, value);
        }
    }
}

/// The game list shows `new` where `old` was, then `old` leaves the tree.
fn old_destroyed(old: &FileDataRef, new: &FileDataRef) {
    let system = old.get_system();
    let vc = view_controller::get();
    match vc.find_game_list_view(&system) {
        Some(view) => {
            vc.reload_game_list_view(&view, false);
            let view = vc.get_game_list_view(&system);
            view.borrow_mut().set_cursor(new, false);
            view.borrow_mut().remove(old, false, true);
        }
        None => old.destroy(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_says_the_phase_the_percentage_and_the_megabytes() {
        let _lock = crate::core::test_lock::lock();
        assert_eq!(
            progress_text(Phase::Extracting, 280 * MB + 5, 663 * MB),
            "EXTRACTING GAME 42% (280 / 663 MB)"
        );
        assert_eq!(
            progress_text(Phase::Verifying, 663 * MB, 663 * MB),
            "CHECKING GAME 100% (663 / 663 MB)"
        );
        assert_eq!(
            progress_text(Phase::Extracting, 0, 0),
            "EXTRACTING GAME 100% (0 / 0 MB)"
        );
    }

    #[test]
    fn errors_say_why() {
        let _lock = crate::core::test_lock::lock();
        assert_eq!(
            error_text(&UnpackError::NoSpace {
                needed: 700 * MB,
                available: 12 * MB + 1
            }),
            "NOT ENOUGH FREE SPACE TO EXTRACT THIS GAME: 700 MB NEEDED, 13 MB AVAILABLE."
        );
        assert_eq!(
            error_text(&UnpackError::Exists(PathBuf::from("/g/PSX/Game"))),
            "\"Game\" ALREADY EXISTS NEXT TO THIS GAME: REMOVE OR RENAME IT TO EXTRACT THE GAME."
        );
        assert!(error_text(&UnpackError::Corrupt("crc".into())).contains("DAMAGED"));
    }

    /// The game's data follows it from `Game.zip` to `Game/Game.cue`.
    #[test]
    fn the_games_data_follows_the_unpacked_game() {
        use crate::app::file_data::{STARTUP_GAME_PATH_KEY, clear_startup_game};
        use crate::app::system_data::{SystemData, SystemEnvironmentData};
        use crate::core::utils::file_system_util;
        use std::fs;
        use std::rc::Rc;

        let _lock = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = format!("{}/home", dir.path().display());
        let roms = format!("{}/psx", dir.path().display());
        fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        fs::create_dir_all(&roms).unwrap();
        file_system_util::set_home_path(&home);
        crate::test_support::set_gamelist_settings();
        settings::set_string("SaveGamelistsMode", "never");
        collection_system_manager::ensure_init_for_tests();

        fs::write(format!("{roms}/Game.zip"), b"zip").unwrap();
        fs::write(format!("{roms}/Other.cue"), b"cue").unwrap();
        fs::write(
            format!("{roms}/gamelist.xml"),
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game id=\"42\">\n\t\t<path>./Game.zip</path>\n\t\t<name>Game Title</name>\n\
             \t\t<playcount>3</playcount>\n\t\t<lastplayed>20260101T000000</lastplayed>\n\
             \t\t<favorite>true</favorite>\n\t\t<crc32>ABCD1234</crc32>\n\
             \t\t<image>./images/Game-image.png</image>\n\t\t<unknowntag>kept</unknowntag>\n\
             \t</game>\n\
             \t<game>\n\t\t<path>./Other.cue</path>\n\t\t<name>Other</name>\n\t</game>\n\
             </gameList>\n",
        )
        .unwrap();
        let env = Rc::new(SystemEnvironmentData {
            start_path: roms.clone(),
            search_extensions: vec![".cue".to_owned(), ".zip".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: Vec::new(),
            mister: None,
            roots: Vec::new(),
        });
        let system = SystemData::new("psx", "PlayStation", env, "psx", false);
        gamelist::parse_gamelist(&system);
        let old = system.get_root_folder().get_children_by_filename()["Game.zip"].clone();
        assert_eq!(old.metadata.borrow().get("crc32"), "ABCD1234");
        system_conf::set("psx[\"Game.zip\"].mister.Region", "PAL");
        system_conf::set(STARTUP_GAME_PATH_KEY, old.get_path());

        // the unpacked game on the card
        fs::create_dir(format!("{roms}/Game")).unwrap();
        fs::write(format!("{roms}/Game/Game.cue"), b"cue").unwrap();
        let new_path = format!("{roms}/Game/Game.cue");
        let (new, complete) = adopt(&old, &new_path).unwrap();
        assert!(complete);

        // in memory: in the tree, below a folder of the archive's name
        assert_eq!(new.get_path(), new_path);
        let folder = new.get_parent().unwrap();
        assert_eq!(folder.get_path(), format!("{roms}/Game"));
        assert!(Rc::ptr_eq(
            &folder.get_parent().unwrap(),
            system.get_root_folder()
        ));
        let md = new.metadata.borrow();
        assert_eq!(md.get("name"), "Game Title");
        assert_eq!(md.get("playcount"), "3");
        assert_eq!(md.get("lastplayed"), "20260101T000000");
        assert_eq!(md.get("favorite"), "true");
        assert_eq!(md.get("id"), "42");
        assert_eq!(md.get("crc32"), "", "the archive's hash");
        drop(md);

        // on the card: the entry moved, everything else kept
        let xml = fs::read_to_string(format!("{roms}/gamelist.xml")).unwrap();
        assert!(xml.contains("<path>./Game/Game.cue</path>"), "{xml}");
        assert!(!xml.contains("Game.zip"), "{xml}");
        assert!(xml.contains("<unknowntag>kept</unknowntag>"), "{xml}");
        assert!(xml.contains("<playcount>3</playcount>"), "{xml}");
        assert!(!xml.contains("crc32"), "{xml}");
        assert!(xml.contains("<path>./Other.cue</path>"), "{xml}");
        assert!(
            fs::read_to_string(format!("{roms}/gamelist.xml.old"))
                .unwrap()
                .contains("Game.zip")
        );

        // the game's options and the startup game
        assert_eq!(system_conf::get("psx[\"Game.cue\"].mister.Region"), "PAL");
        assert_eq!(system_conf::get("psx[\"Game.zip\"].mister.Region"), "");
        assert_eq!(system_conf::get(STARTUP_GAME_PATH_KEY), new_path);

        // the archive's entry leaves the tree
        old.destroy();
        let mut names: Vec<String> = system
            .get_root_folder()
            .get_children()
            .iter()
            .map(|c| c.get_path().to_owned())
            .collect();
        names.sort();
        assert_eq!(names, [format!("{roms}/Game"), format!("{roms}/Other.cue")]);

        system_conf::set("psx[\"Game.cue\"].mister.Region", "");
        clear_startup_game();
    }

    /// A PSX folder holding `Game.zip` (and `Game/Game.cue` when `unpacked`)
    /// with `gamelist`, loaded; the system and its folder.
    fn psx_with(
        dir: &std::path::Path,
        unpacked: bool,
        gamelist: &str,
    ) -> (crate::app::system_data::SystemDataRef, String) {
        use crate::app::system_data::{SystemData, SystemEnvironmentData};
        use crate::core::utils::file_system_util;
        use std::fs;
        use std::rc::Rc;

        let home = format!("{}/home", dir.display());
        let roms = format!("{}/psx", dir.display());
        fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        fs::create_dir_all(&roms).unwrap();
        file_system_util::set_home_path(&home);
        crate::test_support::set_gamelist_settings();
        settings::set_string("SaveGamelistsMode", "never");
        collection_system_manager::ensure_init_for_tests();
        fs::write(format!("{roms}/Game.zip"), b"zip").unwrap();
        if unpacked {
            fs::create_dir(format!("{roms}/Game")).unwrap();
            fs::write(format!("{roms}/Game/Game.cue"), b"cue").unwrap();
        }
        fs::write(format!("{roms}/gamelist.xml"), gamelist).unwrap();
        let env = Rc::new(SystemEnvironmentData {
            start_path: roms.clone(),
            search_extensions: vec![".cue".to_owned(), ".zip".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: Vec::new(),
            mister: None,
            roots: Vec::new(),
        });
        let system = SystemData::new("psx", "PlayStation", env, "psx", false);
        gamelist::parse_gamelist(&system);
        (system, roms)
    }

    /// The unpacked game was already there (an interrupted unpack's folder,
    /// a copy made by hand or put back by a sync tool, the zip copied back
    /// next to it): its own data wins, the zip's only fills what it lacks.
    #[test]
    fn an_unpacked_game_already_there_keeps_its_data() {
        use std::fs;
        let _lock = crate::core::utils::file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let (system, roms) = psx_with(
            dir.path(),
            true,
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./Game.zip</path>\n\t\t<name>Game</name>\n\
             \t\t<developer>Zip Dev</developer>\n\t\t<playcount>1</playcount>\n\
             \t\t<crc32>ABCD1234</crc32>\n\t\t<zipnote>from the zip</zipnote>\n\t</game>\n\
             \t<game id=\"7\">\n\t\t<path>./Game/Game.cue</path>\n\t\t<name>Scraped Title</name>\n\
             \t\t<desc>A description</desc>\n\t\t<image>./images/Game-image.png</image>\n\
             \t\t<playcount>5</playcount>\n\t\t<favorite>true</favorite>\n\t</game>\n\
             </gameList>\n",
        );
        let old = system.get_root_folder().get_children_by_filename()["Game.zip"].clone();
        let new_path = format!("{roms}/Game/Game.cue");
        let before = crate::app::gamelist::find_file(&system, &new_path).expect("listed");
        let (new, complete) = adopt(&old, &new_path).unwrap();
        assert!(complete);
        assert!(
            std::rc::Rc::ptr_eq(&new, &before),
            "the listed game is kept"
        );

        let md = new.metadata.borrow();
        assert_eq!(md.get("name"), "Scraped Title");
        assert_eq!(md.get("desc"), "A description");
        assert!(md.get("image").ends_with("images/Game-image.png"));
        assert_eq!(md.get("playcount"), "5");
        assert_eq!(md.get("favorite"), "true");
        assert_eq!(md.get("id"), "7");
        // what only the zip's entry had
        assert_eq!(md.get("developer"), "Zip Dev");
        assert_eq!(md.get("crc32"), "", "the archive's hash");
        drop(md);

        // one entry left, the unpacked game's, completed
        let xml = fs::read_to_string(format!("{roms}/gamelist.xml")).unwrap();
        assert_eq!(xml.matches("<path>").count(), 1, "{xml}");
        assert!(!xml.contains("Game.zip"), "{xml}");
        assert!(xml.contains("<name>Scraped Title</name>"), "{xml}");
        assert!(xml.contains("<playcount>5</playcount>"), "{xml}");
        assert!(xml.contains("<developer>Zip Dev</developer>"), "{xml}");
        assert!(xml.contains("<zipnote>from the zip</zipnote>"), "{xml}");
        assert!(!xml.contains("crc32"), "{xml}");
        old.destroy();
    }

    /// The unpacked game was in the tree with data the gamelist does not
    /// hold yet (unsaved, or listed without an entry) and the gamelist has
    /// the zip's entry only: the one entry written is the memory's merge.
    #[test]
    fn memory_and_gamelist_hold_the_same_merge() {
        use std::fs;
        let _lock = crate::core::utils::file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let (system, roms) = psx_with(
            dir.path(),
            true,
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./Game.zip</path>\n\t\t<name>Game</name>\n\
             \t\t<playcount>1</playcount>\n\t</game>\n\
             </gameList>\n",
        );
        let old = system.get_root_folder().get_children_by_filename()["Game.zip"].clone();
        let new_path = format!("{roms}/Game/Game.cue");
        let listed = crate::app::gamelist::find_file(&system, &new_path).unwrap();
        listed.metadata.borrow_mut().set("name", "Ridge Racer");
        let (new, _) = adopt(&old, &new_path).unwrap();
        let md = new.metadata.borrow();
        assert_eq!(md.get("name"), "Ridge Racer");
        assert_eq!(md.get("playcount"), "1");
        drop(md);
        let xml = fs::read_to_string(format!("{roms}/gamelist.xml")).unwrap();
        assert_eq!(xml.matches("<path>").count(), 1, "{xml}");
        assert!(xml.contains("<path>./Game/Game.cue</path>"), "{xml}");
        assert!(xml.contains("<name>Ridge Racer</name>"), "{xml}");
        assert!(xml.contains("<playcount>1</playcount>"), "{xml}");
        old.destroy();
    }

    /// A gamelist that cannot be written (a fault injected: a full or
    /// read-only card): nothing changes in memory and the caller keeps the
    /// zip.
    #[test]
    fn a_gamelist_that_cannot_be_written_keeps_the_archive() {
        use std::fs;
        let _lock = crate::core::utils::file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let (system, roms) = psx_with(
            dir.path(),
            true,
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./Game.zip</path>\n\t\t<name>Zip Title</name>\n\t</game>\n\
             </gameList>\n",
        );
        let old = system.get_root_folder().get_children_by_filename()["Game.zip"].clone();
        let new_path = format!("{roms}/Game/Game.cue");
        crate::app::gamelist::FAIL_TOOL_WRITES.with(|f| f.set(true));
        let result = adopt(&old, &new_path);
        crate::app::gamelist::FAIL_TOOL_WRITES.with(|f| f.set(false));
        assert!(result.is_err());
        let tree = crate::app::gamelist::find_file(&system, &new_path).unwrap();
        assert_ne!(tree.metadata.borrow().get("name"), "Zip Title", "untouched");
        assert!(
            fs::read_to_string(format!("{roms}/gamelist.xml"))
                .unwrap()
                .contains("./Game.zip")
        );
    }
}
