//! The disk tools of SYSTEM SETTINGS on a Batocera installation:
//! BACKUP USER DATA (`GuiBackupStart` / `GuiBackup`, `batocera-sync`),
//! INSTALL ON A NEW DISK (`GuiInstallStart` / `GuiInstall`,
//! `batocera-install`), EJECT AN EXTRA DISK (`openUnmountDriveSettings`,
//! `batocera-storage-manager`) and, in FRONTEND DEVELOPER OPTIONS, FORMAT
//! A DISK (`openFormatDriveSettings` / `ThreadedFormatter`,
//! `batocera-format`), re-implemented from Batocera's behavior.
//!
//! Every destructive action asks as Batocera does: installing needs ARE
//! YOU SURE? switched on, ejecting and formatting ask a YES / NO question.
//! A backup only copies to the chosen device: Batocera starts it without a
//! question, so does MiSTerStation.
//!
//! The backup and the installation run behind the busy animation, the
//! script's last line as its text (the scripts' output read from their
//! pipe as they write it); the format runs in the background with a card
//! showing its output.
//!
//! Cost: nothing until a tool opens; then its list script runs once on
//! the UI thread as in Batocera (`batocera-sync list`, `batocera-install
//! listDisks` and `listArchs`, `batocera-storage-manager list_ejectable`,
//! `batocera-format listDisks` and `listFstypes`).

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::gui_loading::{GuiLoading, GuiLoadingHandler, run_in_background};
use super::super::super::gui_settings::{self, GuiSettings};
use super::super::*;
use crate::app::api_system;
use crate::core::components::menu_theme::screen_full_screen_menus;

/// The menu's position of Batocera's start screens: centered with
/// full-screen menus, else centered across and 10 % from the top.
fn place_start_menu(s: &GuiSettings) {
    let mut menu = s.menu().borrow_mut();
    let size = menu.get_size();
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    let y = if screen_full_screen_menus() {
        (sh - size.y) / 2.0
    } else {
        sh * 0.1
    };
    menu.set_position((sw - size.x) / 2.0, y, 0.0);
}

/// The message of a failed backup or installation.
fn script_error() -> String {
    format!(
        "{}: check the system/logs directory",
        tr("AN ERROR OCCURRED")
    )
}

/// `GuiBackup` / `GuiInstall`: the script behind the busy animation (its
/// lines as the text), then FINISHED or the error.
fn run_behind_busy(script: impl FnOnce(&dyn Fn(&str)) -> (String, i32) + Send + 'static) {
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("WORKING..."),
        move |handler: &dyn GuiLoadingHandler| script(&|line| handler.set_text(line)).1,
        Some(Box::new(|code: i32| {
            let text = if code == 0 {
                tr("FINISHED").to_owned()
            } else {
                script_error()
            };
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                &text,
                tr("OK"),
                None,
                "",
                None,
                "",
                None,
            )));
        })),
    )));
}

// ---------------------------------------------------------------------------
// BACKUP USER DATA
// ---------------------------------------------------------------------------

/// A `batocera-sync list` line as a choice: `DEV <uuid> <label...>` shows
/// the label and keeps the UUID; another line is both.
pub(super) fn backup_entry(line: &str) -> Option<(String, String)> {
    if line.starts_with("DEV") {
        let tokens: Vec<&str> = line.split(' ').collect();
        if tokens.len() < 3 {
            return None;
        }
        return Some((tokens[2..].join(" "), tokens[1].to_owned()));
    }
    Some((line.to_owned(), line.to_owned()))
}

/// `GuiBackupStart(window)`: TARGET DEVICE, START and BACK.
pub(super) fn open_backup_start() {
    let available = api_system::get_available_backup_devices();
    let storage = OptionListComponent::<String>::new(tr("TARGET DEVICE"), false);
    {
        let mut list = storage.borrow_mut();
        for line in &available {
            if let Some((name, value)) = backup_entry(line) {
                list.add(&name, value, false);
            }
        }
        if available.is_empty() {
            list.add(tr("NO DEVICE FOUND"), String::new(), true);
        } else {
            list.select_first_item();
        }
    }

    let id = Rc::new(std::cell::Cell::new(None));
    let start = {
        let storage = storage.clone();
        let id = id.clone();
        Rc::new(move || {
            let device = storage.borrow().get_selected();
            if !device.is_empty() {
                run_behind_busy(move |func| api_system::backup_system(&device, func));
                if let Some(id) = id.get() {
                    gui_settings::delete_gui(id);
                }
            }
        }) as Rc<dyn Fn()>
    };
    let mut s = GuiSettings::new_with_button(tr("BACKUP USER DATA"), tr("START"), Some(start));
    id.set(Some(s.id()));
    s.add_with_label(tr("TARGET DEVICE"), storage);
    place_start_menu(&s);
    window::push_gui(gui_component::make(s));
}

// ---------------------------------------------------------------------------
// INSTALL ON A NEW DISK
// ---------------------------------------------------------------------------

/// `GuiInstallStart(window)`: TARGET DEVICE, TARGET ARCHITECTURE, ARE YOU
/// SURE?, INSTALL and BACK; NETWORK REQUIRED without architectures (they
/// come from Batocera's server).
pub(super) fn open_install_start() {
    let available = api_system::get_available_install_devices();
    let architectures = api_system::get_available_install_architectures();
    let running_board = api_system::get_running_board();

    if architectures.is_empty() {
        let s = GuiSettings::new_with_button(tr("INSTALL ON A NEW DISK"), "-----", None);
        let id = s.id();
        s.menu()
            .borrow_mut()
            .add_button(tr("NETWORK REQUIRED"), "back", move || {
                gui_settings::delete_gui(id)
            });
        place_start_menu(&s);
        window::push_gui(gui_component::make(s));
        return;
    }

    // available install storage
    let storage = OptionListComponent::<String>::new(tr("TARGET DEVICE"), false);
    {
        let mut list = storage.borrow_mut();
        list.add(tr("SELECT"), String::new(), true);
        for line in &available {
            // concatenate the ending words
            let tokens: Vec<&str> = line.split(' ').collect();
            if tokens.len() >= 2 {
                list.add(&tokens[1..].join(" "), tokens[0].to_owned(), false);
            }
        }
    }

    // available install architecture
    let architecture = OptionListComponent::<String>::new(tr("TARGET ARCHITECTURE"), false);
    {
        let mut list = architecture.borrow_mut();
        list.add(tr("SELECT"), String::new(), false);
        for arch in &architectures {
            list.add(arch, arch.clone(), *arch == running_board);
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }

    let validation = gui_component::make(SwitchComponent::new(false));

    let id = Rc::new(std::cell::Cell::new(None));
    let start = {
        let (storage, architecture, validation) =
            (storage.clone(), architecture.clone(), validation.clone());
        let id = id.clone();
        Rc::new(move || {
            let device = storage.borrow().get_selected();
            let arch = architecture.borrow().get_selected();
            if !device.is_empty() && !arch.is_empty() && validation.borrow().get_state() {
                run_behind_busy(move |func| api_system::install_system(&device, &arch, func));
                if let Some(id) = id.get() {
                    gui_settings::delete_gui(id);
                }
            } else {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "INVALID PARAMETERS",
                ))));
            }
        }) as Rc<dyn Fn()>
    };

    let mut s =
        GuiSettings::new_with_button(tr("INSTALL ON A NEW DISK"), tr("INSTALL"), Some(start));
    id.set(Some(s.id()));
    s.add_with_label(tr("TARGET DEVICE"), storage);
    s.add_with_label(tr("TARGET ARCHITECTURE"), architecture);
    s.add_with_label(tr("ARE YOU SURE?"), validation);
    place_start_menu(&s);
    window::push_gui(gui_component::make(s));
}

// ---------------------------------------------------------------------------
// EJECT AN EXTRA DISK
// ---------------------------------------------------------------------------

/// `openUnmountDriveSettings`: SAFELY EJECT A DISK, the merged drives of
/// `batocera-storage-manager list_ejectable` (`<name>:<mount point>`).
///
/// Lean difference: Batocera ejects on the UI thread (the screen freezes
/// while the disk syncs); the eject runs on the background worker, the
/// card showing meanwhile.
pub(super) fn open_unmount_drive_settings() {
    let mut s = GuiSettings::new(tr("SAFELY EJECT A DISK"));
    let id = s.id();

    let storage = OptionListComponent::<String>::new(tr("MERGED DRIVE"), false);
    {
        let mut list = storage.borrow_mut();
        let mut found = false;
        // Ask the manager for a list of merged drives that can be ejected
        for line in api_system::get_ejectable_drives() {
            if let Some((name, path)) = line.split_once(':') {
                list.add(name, path.to_owned(), false);
                found = true;
            }
        }
        if found {
            list.select_first_item();
        } else {
            list.add(tr("NO MERGED DRIVES FOUND"), String::new(), true);
        }
    }
    s.add_with_label(tr("MERGED DRIVE"), storage.clone());

    s.add_entry(
        tr("EJECT"),
        false,
        Some(Rc::new(move || {
            let path = storage.borrow().get_selected();
            if path.is_empty() {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr("NO DRIVE SELECTED"))));
                return;
            }
            // Batocera's untranslated question
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                "ARE YOU SURE YOU WANT TO EJECT THIS DRIVE?\n\nThis will unmount the drive and remove it from the boot configuration.",
                "YES, EJECT",
                Some(Rc::new(move || eject(id, path.clone()))),
                "NO",
                None,
                "",
                None,
            )));
        })),
        false,
        false,
    );

    window::push_gui(gui_component::make(s));
}

/// The eject (after its question): the card, the script, then the result.
fn eject(menu: crate::core::gui_component::ComponentId, path: String) {
    let ui = window::ui_thread();
    let card = ui.create_async_notification(false);
    card.update_text(tr("Ejecting..."), "");
    run_in_background(move || {
        let success = api_system::eject_drive(&path);
        ui.post(move || {
            card.close();
            if success {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    "DEVICE EJECTED SAFELY.\nGAME LISTS WILL REFRESH WHEN YOU CLICK OK.",
                    "OK",
                    Some(Rc::new(move || {
                        gui_settings::delete_gui(menu);
                        if menu_stubs::scraper_is_running() || hasher::is_running() {
                            return;
                        }
                        scripting::fire_event("update-gamelists", &[]);
                        ext::reload_all_games(true);
                    })),
                    "",
                    None,
                    "",
                    None,
                )));
            } else {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    "FAILED TO EJECT DEVICE.",
                    "OK",
                    None,
                    "",
                    None,
                    "",
                    None,
                )));
            }
        });
    });
}

// ---------------------------------------------------------------------------
// FORMAT A DISK
// ---------------------------------------------------------------------------

/// `openFormatDriveSettings`: FORMAT DEVICE, DEVICE TO FORMAT, FILE
/// SYSTEM, FORMAT NOW (after its question).
pub(super) fn open_format_drive_settings() {
    let mut s = GuiSettings::new(tr("FORMAT DEVICE"));
    let id = s.id();

    // Drive
    let storage = OptionListComponent::<String>::new(tr("DEVICE TO FORMAT"), false);
    {
        let mut list = storage.borrow_mut();
        let disks = api_system::get_format_disk_list();
        if disks.is_empty() {
            list.add(tr("NONE"), String::new(), false);
        } else {
            for disk in &disks {
                if let Some((value, name)) = disk.split_once(' ') {
                    list.add(name, value.to_owned(), false);
                }
            }
        }
        list.select_first_item();
    }
    s.add_with_label(tr("DEVICE TO FORMAT"), storage.clone());

    // File system
    let file_system = OptionListComponent::<String>::new(tr("FILE SYSTEM"), false);
    {
        let mut list = file_system.borrow_mut();
        let file_systems = api_system::get_format_file_systems();
        if file_systems.is_empty() {
            list.add(tr("NONE"), String::new(), false);
        } else {
            for fs in &file_systems {
                list.add(fs, fs.clone(), false);
            }
        }
        list.select_first_item();
    }
    s.add_with_label(tr("FILE SYSTEM"), file_system.clone());

    s.add_entry(
        tr("FORMAT NOW"),
        false,
        Some(Rc::new(move || {
            let disk = storage.borrow().get_selected();
            let fs = file_system.borrow().get_selected();
            if disk.is_empty() || fs.is_empty() {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "SELECTED OPTIONS ARE INVALID",
                ))));
                return;
            }
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                tr("ARE YOU SURE YOU WANT TO FORMAT THIS DRIVE?"),
                tr("YES"),
                Some(Rc::new(move || {
                    start_formatter(&disk, &fs);
                    gui_settings::delete_gui(id);
                })),
                tr("NO"),
                None,
                "",
                None,
            )));
        })),
        false,
        false,
    );

    window::push_gui(gui_component::make(s));
}

/// `ThreadedFormatter::mInstance != nullptr`.
///
/// Batocera bug fixed: Batocera set its instance after starting the
/// thread, which cleared it when done: a format ending at once left the
/// instance set to a deleted object, and every later format said "A DRIVE
/// IS ALREADY BEING FORMATTED."; the flag is set before the thread starts.
static FORMATTING: AtomicBool = AtomicBool::new(false);

/// `ThreadedFormatter::start(window, disk, fileSystem)`.
pub(super) fn start_formatter(disk: &str, file_system: &str) {
    if FORMATTING.swap(true, Ordering::AcqRel) {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr(
            "A DRIVE IS ALREADY BEING FORMATTED.",
        ))));
        return;
    }

    let ui = window::ui_thread();
    let card = ui.create_async_notification(true);
    card.update_title(&format!("\u{F085} {}", tr("FORMATTING DEVICE")));
    card.update_text(&format!("{} {disk}", tr("Formatting")), "");

    let (disk, file_system) = (disk.to_owned(), file_system.to_owned());
    let spawned = std::thread::Builder::new()
        .name("formatter".to_owned())
        .spawn({
            let card = card.clone();
            move || {
                let ret = api_system::format_disk(&disk, &file_system, &|info| {
                    if !info.is_empty() {
                        card.update_percent(-1);
                        card.update_text(info, "");
                    }
                });
                if ret == 69 {
                    ui.display_notification_message(
                        tr("A REBOOT IS REQUIRED TO COMPLETE THE OPERATION"),
                        -1,
                    );
                }
                card.close();
                FORMATTING.store(false, Ordering::Release);
            }
        });
    if let Err(e) = spawned {
        log::error!("ThreadedFormatter: cannot start the thread: {e}");
        card.close();
        FORMATTING.store(false, Ordering::Release);
    }
}

/// Tests: whether a format runs.
#[cfg(test)]
pub(super) fn is_formatting() -> bool {
    FORMATTING.load(Ordering::Acquire)
}
