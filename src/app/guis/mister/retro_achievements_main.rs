//! `MAIN_MISTER` WITH RETROACHIEVEMENTS (RETROACHIEVEMENT SETTINGS, MiSTer
//! mode): odelot's RetroAchievements Main_MiSTer and its cores, installed
//! only when asked (`update::ra_main`), from the network or from an
//! offline update folder on the SD card or a USB drive; ROLL BACK puts the
//! previous Main back. Nothing is installed or fetched otherwise.
//!
//! Cost: nothing until opened; opening reads the state (four `stat`s,
//! `MiSTer.ini`) and looks for the offline folders holding the release (one
//! `stat` per drive and folder) on the background worker.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::system_screen::{self, Loaded};
use super::updates;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::info::StorageKind;
use crate::app::mister::system::update::ra_main::{self, FolderFetcher, InstallError, Status};
use crate::app::mister::system::update::{self, catalog_source, config, local};
use crate::app::retro_achievements;
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;

const TITLE: &str = "MAIN_MISTER WITH RETROACHIEVEMENTS";

/// What the screen shows.
#[derive(Debug, Clone)]
struct State {
    status: Status,
    /// The offline folders holding the release: kind, drive, folder.
    folders: Vec<(StorageKind, String, PathBuf)>,
}

fn load() -> State {
    let roots = Roots::system();
    let fat = roots.media_fat.clone();
    let folders = local::offline_folders(&roots)
        .into_iter()
        .filter(|(_, _, f)| {
            FolderFetcher::new(f)
                .file_of(ra_main::PINS.zip.url)
                .is_some()
        })
        .collect();
    State {
        status: ra_main::status(&fat),
        folders,
    }
}

/// Opens the screen.
pub fn open() {
    Loaded::open(tr(TITLE), load, |s, state, screen| build(s, &state, screen));
}

fn build(s: &mut GuiSettings, state: &State, screen: &Loaded<State>) {
    let st = &state.status;
    let installed = match (&st.version, st.main) {
        (Some(v), true) => locale::fmt(tr("INSTALLED ({})"), &[&to_upper(v)]),
        (_, true) => tr("INSTALLED").to_owned(),
        _ => tr("NOT INSTALLED").to_owned(),
    };
    system_screen::add_info(
        s,
        tr("STATUS"),
        tr("ODELOT'S EXPERIMENTAL MAIN_MISTER, AS MISTER_RA BESIDE THE OFFICIAL ONE"),
        &installed,
    );
    system_screen::add_info(
        s,
        "MISTER.INI [RA_*]",
        tr("THE MAIN THE RETROACHIEVEMENTS CORES START"),
        &st.ini_main
            .as_deref()
            .map_or_else(|| tr("NONE").to_owned(), to_upper),
    );
    let net = screen.clone();
    system_screen::add_action(
        s,
        tr("INSTALL FROM THE INTERNET"),
        &locale::fmt(
            tr("RELEASE {} AND ITS 15 CORES (ABOUT 62 MB)"),
            &[&ra_main::MAIN_TAG.to_uppercase()],
        ),
        "",
        move || confirm_install(&net, None),
    );
    for (kind, drive, folder) in &state.folders {
        let screen = screen.clone();
        let folder = folder.clone();
        system_screen::add_action(
            s,
            &locale::fmt(
                tr("INSTALL FROM {}"),
                &[&updates::drive_label(*kind, drive)],
            ),
            &to_upper(&format!("{}/{}", local::FOLDER, ra_main::LOCAL_FOLDER)),
            "",
            move || confirm_install(&screen, Some(folder.clone())),
        );
    }
    if state.folders.is_empty() {
        system_screen::add_info(
            s,
            tr("NO OFFLINE FILES FOUND"),
            &locale::fmt(
                tr(
                    "COPY {} AND THE CORES' .RBF FILES TO MISTERSTATION-OFFLINE-UPDATE/RETROACHIEVEMENTS ON THE SD CARD OR A USB DRIVE",
                ),
                &[&to_upper(ra_main::MAIN_ZIP.file_name())],
            ),
            "",
        );
    }
    if st.can_roll_back {
        let screen = screen.clone();
        let text = if st.previous {
            tr("PUT THE PREVIOUS MISTER_RA BACK?")
        } else {
            tr("REMOVE MISTER_RA AND ITS MISTER.INI LINE? THE CORES STAY.")
        };
        system_screen::add_action(s, tr("ROLL BACK"), "", "", move || {
            let screen = screen.clone();
            system_screen::confirm(text, tr("YES"), tr("NO"), move || {
                screen.act(
                    tr("PLEASE WAIT"),
                    || ra_main::rollback(&Roots::system().media_fat),
                    |r| {
                        retro_achievements::reset_mister_unlock();
                        match r {
                            Ok(()) => system_screen::toast(tr("DONE")),
                            Err(e) => system_screen::message_fmt(
                                tr("COULD NOT ROLL BACK:\n{}"),
                                &to_upper(&e),
                            ),
                        }
                    },
                );
            });
        });
    }
}

fn confirm_install(screen: &Loaded<State>, folder: Option<PathBuf>) {
    let screen = screen.clone();
    system_screen::confirm(
        tr(
            "INSTALL ODELOT'S EXPERIMENTAL RETROACHIEVEMENTS MAIN_MISTER AND ITS CORES? MISTER.INI GETS [RA_*] MAIN=MISTER_RA; A PREVIOUS MISTER_RA IS KEPT FOR ROLL BACK.",
        ),
        tr("INSTALL"),
        tr("NO"),
        move || {
            let folder = folder.clone();
            screen.act(
                tr("INSTALLING..."),
                move || install(folder),
                |r| {
                    retro_achievements::reset_mister_unlock();
                    match r {
                        Ok(_) => system_screen::message(tr(
                            "RETROACHIEVEMENTS MAIN_MISTER INSTALLED. ENTER YOUR ACCOUNT IN RETROACHIEVEMENT SETTINGS, AND CHOOSE THE RETROACHIEVEMENTS CORE VERSION (OR RETROACHIEVEMENTS FIRST) IN EMULATOR SETTINGS.",
                        )),
                        Err(e) => system_screen::message_fmt(
                            tr("THE INSTALL FAILED:\n{}"),
                            &to_upper(&e),
                        ),
                    }
                },
            );
        },
    );
}

/// The install on the worker: from `folder`, else the network (an address
/// and a usable clock first, or a clear error at once).
fn install(folder: Option<PathBuf>) -> Result<ra_main::Installed, String> {
    let setup = update::Setup::system();
    let fat = setup.roots.media_fat.clone();
    let cancel = AtomicBool::new(false);
    let result = if let Some(folder) = folder {
        ra_main::install(
            &fat,
            &FolderFetcher::new(&folder),
            &ra_main::PINS,
            &cancel,
            &mut |_| {},
        )
    } else {
        if !crate::core::components::system_status::ip_address_connected() {
            return Err(tr("NO NETWORK").to_owned());
        }
        let sys = setup.roots.sys.clone();
        if update::clock::wait_until_usable(
            &|| update::clock::status(&sys).usable(),
            catalog_source::CLOCK_WAIT,
            &cancel,
        )
        .is_err()
        {
            return Err(tr("THE CLOCK IS NOT SET: CERTIFICATES CANNOT BE CHECKED").to_owned());
        }
        let base = fat.to_string_lossy().into_owned();
        let (timeout, proxy) = config::read(&setup.ini, &base).map_or_else(
            |_| {
                (
                    config::Config::defaults(&base, setup.ini.clone()).downloader_timeout,
                    String::new(),
                )
            },
            |c| (c.downloader_timeout, c.http_proxy),
        );
        let fetcher = update::fetch::NetFetcher::new(timeout, &proxy).map_err(|e| e.to_string())?;
        ra_main::install(&fat, &fetcher, &ra_main::PINS, &cancel, &mut |_| {})
    };
    result.map_err(|e: InstallError| e.to_string())
}
