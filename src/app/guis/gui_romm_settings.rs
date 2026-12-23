//! The RomM menus (Batocera's `GuiRommSettings`): ROMM in the main menu,
//! once ENABLE ROMM INTEGRATION is on in SYSTEM SETTINGS.
//!
//! What a platform does not have is not shown: SYNC SAVES and DOWNLOAD
//! MISSING BIOS exist on a Batocera installation only.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_romm_pairing::GuiRommPairing;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::romm::client::Error;
use crate::app::romm::config::{self, Config};
use crate::app::romm::download::format_size;
use crate::app::romm::library::{self, Key};
use crate::app::romm::{
    auth, cache, collections, media, play_sessions, queue, service, snapshot, sync,
};
use crate::app::system_data::{self, SystemData};
use crate::app::views::view_controller;
use crate::core::components::menu_theme::menu_text;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::locale::{self, tr};
use crate::core::resources::font::Alignment;
use crate::core::{system_conf, window};

/// Switches and what each one stands for.
type Switches<T> = Rc<Vec<(T, Rc<RefCell<SwitchComponent>>)>>;

fn message(text: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new(text)));
}

fn notify(text: &str) {
    window::display_notification_message(text, -1);
}

fn ask(text: &str, yes: impl Fn() + 'static) {
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(text, yes)));
}

fn games(n: usize) -> String {
    locale::fmt(tr("{} GAMES"), &[&n])
}

fn reload() {
    view_controller::reload_all_games(false);
}

/// Whether the lists would hold games of the server once loaded again.
fn has_library(config: &Config) -> bool {
    config.is_usable() && !sync::library_systems(&config.url).is_empty()
}

fn switch(on: bool) -> Rc<RefCell<SwitchComponent>> {
    let s = gui_component::make(SwitchComponent::new(false));
    s.borrow_mut().set_state(on);
    s
}

fn is_on(s: &Rc<RefCell<SwitchComponent>>) -> bool {
    s.borrow().get_state()
}

/// ENABLE ROMM INTEGRATION: `on_changed` once the menu closed (the lists
/// staying as they are), to show or hide the ROMM entry.
pub fn add_enable_switch(s: &mut GuiSettings, on_changed: fn()) {
    s.add_switch(
        tr("ENABLE ROMM INTEGRATION"),
        tr("Play the games of your RomM server."),
        config::ENABLED,
        false,
        Some(Rc::new(move || {
            config::persist();
            let config = Config::load();
            if config.is_usable() {
                service::request(false);
            } else {
                service::cancel();
                queue::cancel_all();
            }
            if has_library(&config) == library::is_active() {
                window::defer(on_changed);
            } else {
                reload();
            }
        })),
    );
}

/// SYNCHRONIZE AT START: on until turned off, unlike
/// [`GuiSettings::add_switch`]'s keys.
fn add_sync_at_start(s: &mut GuiSettings) {
    let on = config::syncs_at_start();
    let row = switch(on);
    s.add_with_description(
        tr("SYNCHRONIZE AT START"),
        tr("In the background. Off: only when you ask."),
        Some(row.clone()),
        None,
        false,
        false,
    );
    s.add_save_func(move || {
        if is_on(&row) != on {
            crate::core::system_conf::set_bool(config::SYNC_AT_START, !on);
        }
    });
}

fn account_text(config: &Config) -> String {
    if !config.is_paired() {
        tr("NOT PAIRED").to_owned()
    } else if config.credentials.username.is_empty() {
        tr("PAIRED").to_owned()
    } else {
        locale::fmt(tr("PAIRED AS {}"), &[&config.credentials.username])
    }
}

/// ROMM.
pub fn open() {
    let config = Config::load();
    let mut s = GuiSettings::new(tr("ROMM"));
    if config.is_paired() {
        s.add_group(tr("LIBRARY"));
        let status: Rc<RefCell<TextComponent>> =
            menu_text(&service::status(&config.url), Alignment::Right);
        let st = status.clone();
        s.add_with_label_ex(
            tr("SYNC STATUS"),
            Some(status),
            false,
            Some(Rc::new(move || open_sync_actions(&st))),
        );
        entry(&mut s, tr("SYNCHRONIZE NOW"), false, || request_sync(false));
        let close = s.close_handle();
        entry(&mut s, tr("APPLY LIBRARY CHANGES"), false, move || {
            close();
            reload();
        });
        entry(&mut s, tr("SYSTEMS"), true, open_systems);
        entry(&mut s, tr("COLLECTIONS"), true, open_collections);
        if crate::core::installation::is_batocera() {
            entry(&mut s, tr("DOWNLOAD MISSING BIOS"), false, download_bios);
        }

        s.add_group(tr("SETTINGS"));
        s.add_with_description(
            tr("LIBRARY MANAGEMENT"),
            tr("Media, favorites, play time, cache"),
            None,
            Some(Rc::new(open_library_management)),
            false,
            false,
        );
        add_sync_at_start(&mut s);
        let close = s.close_handle();
        s.add_with_description(
            tr("SERVER & ACCOUNT"),
            &account_text(&config),
            None,
            Some(Rc::new(move || open_server_account(&close))),
            false,
            false,
        );
    } else {
        add_server_rows(&mut s, &config);
        add_account_rows(&mut s, &config);
    }

    s.on_finalize(|| {
        config::persist();
        let after = Config::load();
        if has_library(&after) != library::is_active() {
            reload();
        }
    });
    window::push_gui(gui_component::make(s));
}

fn entry(s: &mut GuiSettings, label: &str, arrow: bool, run: impl Fn() + 'static) {
    s.add_entry(label, arrow, Some(Rc::new(run)), false, false);
}

fn request_sync(full: bool) {
    notify(if service::request(full) {
        tr("ROMM SYNCHRONIZATION STARTED")
    } else {
        tr("ROMM SYNCHRONIZATION ALREADY RUNNING")
    });
}

fn open_sync_actions(status: &Rc<RefCell<TextComponent>>) {
    if !service::is_running() {
        let text = service::status(&Config::load().url);
        status.borrow_mut().set_text(&text);
        message(&text);
        return;
    }
    let paused = service::is_paused();
    let (st, st2) = (status.clone(), status.clone());
    let (title, action) = if paused {
        (tr("SYNCHRONIZATION PAUSED"), tr("CONTINUE"))
    } else {
        (tr("SYNCHRONIZATION IN PROGRESS"), tr("PAUSE"))
    };
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        title,
        action,
        Some(Rc::new(move || {
            service::set_paused(!paused);
            st.borrow_mut().set_text(if paused {
                tr("SYNCHRONIZING...")
            } else {
                tr("PAUSED")
            });
        })),
        tr("STOP"),
        Some(Rc::new(move || {
            service::cancel();
            st2.borrow_mut().set_text(tr("CANCELLING..."));
        })),
        tr("BACK"),
        None,
    )));
}

// The server and the account --------------------------------------------------

fn add_server_rows(s: &mut GuiSettings, config: &Config) {
    s.add_group(tr("SERVER"));
    let close = s.close_handle();
    s.add_input_text_config_row(
        tr("SERVER ADDRESS"),
        config::URL,
        false,
        false,
        Some(Rc::new(move |title: &str, value: &str, save: OkCallback| {
            let close = close.clone();
            let edited: OkCallback = Rc::new(move |new: &str| {
                let config = Config::load();
                let url = config::normalize_url(new);
                if !config.is_paired() || url == config.url {
                    save(&url);
                    return;
                }
                let (save, close) = (save.clone(), close.clone());
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &format!(
                        "{}\n{}",
                        tr("CHANGE THE ROMM SERVER?"),
                        locale::fmt(
                            tr("This device will be unpaired from {} and its library removed from the game lists. Downloaded games are kept."),
                            &[&config.url]
                        )
                    ),
                    tr("CHANGE AND PAIR"),
                    Some(Rc::new(move || {
                        save(&url);
                        config::persist();
                        close();
                        switch_server();
                    })),
                    tr("CANCEL"),
                    None,
                    "",
                    None,
                )));
            });
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                title, value, edited, false,
            )));
        })),
    );
    // applied at once: PAIR THIS DEVICE of the same page uses it
    let insecure = switch(config.allow_self_signed);
    s.add_with_description(
        tr("ALLOW SELF-SIGNED CERTIFICATE"),
        tr("Only for HTTPS servers using a certificate you created yourself."),
        Some(insecure.clone()),
        None,
        false,
        false,
    );
    // (the callback runs while the switch is borrowed)
    let on = Cell::new(config.allow_self_signed);
    insecure
        .borrow_mut()
        .set_on_changed_callback(Some(Rc::new(move || {
            on.set(!on.get());
            system_conf::set_bool(config::INSECURE, on.get());
        })));
    s.add_save_func(config::persist);
}

fn add_account_rows(s: &mut GuiSettings, config: &Config) {
    s.add_group(tr("ACCOUNT"));
    s.add_with_label(
        tr("STATUS"),
        menu_text(&account_text(config), Alignment::Right),
    );
    let close = s.close_handle();
    entry(s, tr("PAIR THIS DEVICE"), true, move || pair_device(&close));
    let close = s.close_handle();
    entry(s, tr("ENTER A PAIRING CODE"), true, move || {
        enter_pairing_code(&close);
    });
}

/// SERVER & ACCOUNT of a paired device; `close_parent` closes ROMM.
fn open_server_account(close_parent: &Rc<dyn Fn()>) {
    let config = Config::load();
    let mut s = GuiSettings::new(tr("SERVER & ACCOUNT"));
    add_server_rows(&mut s, &config);
    add_account_rows(&mut s, &config);
    let (close, parent) = (s.close_handle(), close_parent.clone());
    entry(&mut s, tr("UNPAIR THIS DEVICE"), false, move || {
        let (close, parent) = (close.clone(), parent.clone());
        ask(
            tr("UNPAIR THIS DEVICE FROM ROMM?\nDOWNLOADED GAMES ARE KEPT."),
            move || {
                service::cancel();
                queue::cancel_all();
                config::clear_credentials();
                close();
                parent();
                if library::is_active() {
                    reload();
                }
            },
        );
    });
    window::push_gui(gui_component::make(s));
}

/// The server of the settings, or a message asking for its address.
fn server() -> Option<Config> {
    let config = Config::load();
    if config.url.is_empty() {
        message(tr("ENTER THE SERVER ADDRESS FIRST."));
        return None;
    }
    Some(config)
}

/// A pairing succeeded: the library is read, ROMM shown again.
fn paired(close: &Rc<dyn Fn()>) {
    close();
    service::request(false);
    let id = window::peek_gui_id();
    // (SERVER & ACCOUNT closed, ROMM is under it)
    if let Some(top) = window::gui_stack().last()
        && top.borrow().as_any().is::<GuiSettings>()
        && let Some(id) = id
    {
        window::remove_gui(id);
    }
    open();
}

fn pair_device(close: &Rc<dyn Fn()>) {
    let Some(config) = server() else { return };
    let close = close.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let (flag, asked) = (cancel.clone(), config.clone());
    window::push_gui(gui_component::make(
        GuiLoading::new(
            tr("CONTACTING THE SERVER..."),
            move |_| auth::probe(&asked, &flag),
            Some(Box::new(move |answer: Result<auth::ServerInfo, Error>| {
                match answer {
                    Ok(info) if info.device_pairing => {
                        window::push_gui(gui_component::make(GuiRommPairing::new(
                            config,
                            move || paired(&close),
                        )));
                    }
                    // RomM 4: the codes its own pages give
                    Ok(_) => enter_pairing_code(&close),
                    Err(Error::Cancelled) => {}
                    Err(e) => message(&format!(
                        "{}\n{}",
                        tr("UNABLE TO REACH THE ROMM SERVER"),
                        e.message()
                    )),
                }
            })),
        )
        .with_cancel(cancel),
    ));
}

fn enter_pairing_code(close: &Rc<dyn Fn()>) {
    let Some(config) = server() else { return };
    let close = close.clone();
    let on_code: OkCallback = Rc::new(move |code: &str| {
        let code = code.trim().to_owned();
        if code.is_empty() {
            return;
        }
        let (mut config, close) = (config.clone(), close.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        window::push_gui(gui_component::make(
            GuiLoading::new(
                tr("PAIRING..."),
                move |_| auth::exchange_code(&mut config, &code, &flag),
                Some(Box::new(move |result: Result<(), String>| match result {
                    Ok(()) => {
                        notify(tr("PAIRED WITH ROMM"));
                        paired(&close);
                    }
                    Err(e) => message(&format!("{}\n{e}", tr("PAIRING FAILED"))),
                })),
            )
            .with_cancel(cancel),
        ));
    });
    window::push_gui(gui_component::make(GuiTextEditPopup::new(
        tr("ROMM PAIRING CODE"),
        "",
        on_code,
        false,
    )));
}

/// Another server: the previous library goes, then this device is paired.
fn switch_server() {
    queue::cancel_all();
    config::clear_credentials();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("REMOVING THE PREVIOUS LIBRARY..."),
        |_| {
            service::stop();
            cache::clean_up(&Config::load(), &[]);
        },
        Some(Box::new(|()| {
            reload();
            // (after the reload, which closes every menu)
            window::defer(|| {
                window::defer(|| {
                    open();
                    pair_device(&(Rc::new(|| {}) as Rc<dyn Fn()>));
                });
            });
        })),
    )));
}

// The library -----------------------------------------------------------------

/// The full name of a system, the ones without a game here included.
fn system_label(name: &str) -> String {
    system_data::system_vector()
        .iter()
        .find(|s| s.get_name() == name)
        .map_or_else(|| name.to_owned(), |s| s.get_full_name().to_owned())
}

fn open_systems() {
    let config = Config::load();
    let mut systems: Vec<(String, String)> = sync::library_systems(&config.url)
        .into_iter()
        .map(|name| (system_label(&name), name))
        .collect();
    if systems.is_empty() {
        message(tr("NO ROMM GAMES YET. SYNCHRONIZE FIRST."));
        return;
    }
    systems.sort_by_cached_key(|(label, _)| label.to_lowercase());

    let mut s = GuiSettings::new(tr("ROMM SYSTEMS"));
    let mut switches = Vec::new();
    for (label, name) in systems {
        let sw = switch(!config.hidden_systems.contains(&name));
        let count = snapshot::count(&sync::library_file(&config.url, &name));
        s.add_with_description(&label, &games(count), Some(sw.clone()), None, false, false);
        switches.push((name, sw));
    }
    s.add_save_func(move || {
        // the hidden ones the server has no game for right now stay hidden
        let mut hidden = config.hidden_systems.clone();
        for (name, sw) in &switches {
            if is_on(sw) {
                hidden.remove(name);
            } else {
                hidden.insert(name.clone());
            }
        }
        if hidden != config.hidden_systems {
            config::save_set(config::HIDDEN_SYSTEMS, &hidden);
            reload();
        }
    });
    window::push_gui(gui_component::make(s));
}

fn open_collections() {
    let config = Config::load();
    let mut all = collections::read(&config.url);
    if all.is_empty() {
        message(tr("NO ROMM COLLECTIONS YET. SYNCHRONIZE FIRST."));
        return;
    }
    all.sort_by_cached_key(|c| c.display_name().to_lowercase());

    let mut s = GuiSettings::new(tr("ROMM COLLECTIONS"));
    let switches: Switches<String> = Rc::new(
        all.iter()
            .map(|c| (c.key.clone(), switch(config.collections.contains(&c.key))))
            .collect(),
    );
    let sw = switches.clone();
    entry(
        &mut s,
        tr("DOWNLOAD SELECTED COLLECTIONS"),
        false,
        move || {
            let selected: BTreeSet<String> = sw
                .iter()
                .filter(|(_, s)| is_on(s))
                .map(|(k, _)| k.clone())
                .collect();
            download_collections(&selected);
        },
    );
    for (c, (_, sw)) in all.iter().zip(switches.iter()) {
        let mut text = games(c.games.len());
        if c.smart {
            text = format!("{text} - {}", tr("SMART COLLECTION"));
        }
        s.add_with_description(
            &c.display_name(),
            &text,
            Some(sw.clone()),
            None,
            false,
            false,
        );
    }
    s.add_save_func(move || {
        let mut selected = config.collections.clone();
        for (key, sw) in switches.iter() {
            if is_on(sw) {
                selected.insert(key.clone());
            } else {
                selected.remove(key);
            }
        }
        if selected != config.collections {
            config::save_set(config::COLLECTIONS, &selected);
            reload();
        }
    });
    window::push_gui(gui_component::make(s));
}

/// The games of the server in the lists.
fn listed_games() -> impl Iterator<Item = FileDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| s.is_game_system() && !s.is_collection())
        .flat_map(|s| {
            s.get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false)
        })
}

/// Queues the games of `selected` that are not on the card.
fn download_collections(selected: &BTreeSet<String>) {
    if selected.is_empty() {
        message(tr("SELECT AT LEAST ONE COLLECTION."));
        return;
    }
    let config = Config::load();
    let wanted: HashSet<(String, String)> = collections::read(&config.url)
        .into_iter()
        .filter(|c| selected.contains(&c.key))
        .flat_map(|c| c.games)
        .collect();
    let games_: Vec<FileDataRef> = listed_games()
        .filter(|g| g.is_remote())
        .filter(|g| {
            let system = g.get_system();
            let folder = library::folder_of(&system);
            g.get_path()
                .strip_prefix(folder)
                .and_then(|p| p.strip_prefix('/'))
                .is_some_and(|f| wanted.contains(&(system.get_name().to_owned(), f.to_owned())))
        })
        .collect();
    if games_.is_empty() {
        message(tr(
            "ALL THE GAMES OF THESE COLLECTIONS ARE ALREADY ON THIS DEVICE.",
        ));
        return;
    }
    // their size, from the snapshots of their systems
    let mut size = 0;
    let systems: BTreeSet<&String> = wanted.iter().map(|(s, _)| s).collect();
    let paths: HashSet<&str> = games_.iter().map(|g| g.get_path()).collect();
    for name in systems {
        let Some(system) = games_
            .iter()
            .map(|g| g.get_system())
            .find(|s| s.get_name() == name)
        else {
            continue;
        };
        let folder = library::folder_of(&system).to_owned();
        let _ = snapshot::read(&sync::library_file(&config.url, name), |r| {
            if paths.contains(format!("{folder}/{}", r.file).as_str()) {
                size += r.size;
            }
        });
    }
    drop(paths);
    ask(
        &locale::fmt(
            tr("DOWNLOAD {} GAMES ({})?"),
            &[&games_.len(), &format_size(size)],
        ),
        move || {
            for game in &games_ {
                queue::download(game);
            }
        },
    );
}

/// DOWNLOAD MISSING BIOS (Batocera).
fn download_bios() {
    use crate::app::romm::bios;
    let config = Config::load();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    window::push_gui(gui_component::make(
        GuiLoading::new(
            tr("CHECKING BIOS FILES..."),
            move |handler| {
                let missing = bios::missing("");
                let root = crate::core::paths::get().root.clone();
                bios::download(&config, &root, &missing, &flag, &|file| {
                    handler.set_text(&format!("{}\r\n{file}", tr("BIOS FROM ROMM")));
                })
            },
            Some(Box::new(|o: bios::Outcome| {
                let mut text = format!(
                    "{}: {}\n{}: {}",
                    tr("BIOS FILES DOWNLOADED FROM ROMM"),
                    o.downloaded,
                    tr("MISSING BIOS FILES NOT ON ROMM"),
                    o.not_on_server
                );
                if o.failed > 0 {
                    text = format!("{text}\n{}: {}", tr("FAILED DOWNLOADS"), o.failed);
                }
                message(&text);
            })),
        )
        .with_cancel(cancel),
    ));
}

// LIBRARY MANAGEMENT ------------------------------------------------------------

fn sync_if_usable() {
    if Config::load().is_usable() {
        service::request(false);
    }
}

fn open_library_management() {
    let config = Config::load();
    let mut s = GuiSettings::new(tr("LIBRARY MANAGEMENT"));

    s.add_group(tr("MEDIA"));
    entry(&mut s, tr("SYNC FROM LIBRARY"), true, || open_media(true));
    s.add_with_description(
        tr("DOWNLOAD ALONG WITH ROM"),
        tr("Besides the media synced from the library"),
        None,
        Some(Rc::new(|| open_media(false))),
        false,
        false,
    );
    let mut images = vec![(tr("AUTOMATIC"), "auto")];
    images.extend(
        media::ALL
            .iter()
            .filter(|m| m.can_be_image)
            .map(|m| (tr(m.label), m.key)),
    );
    s.add_option_list(
        tr("IMAGE SHOWN"),
        tr("Automatic: the cover, else the large cover, a screenshot, the title screen..."),
        &images,
        config::IMAGE,
        false,
        Some(Rc::new(|| {
            sync_if_usable();
            reload();
        })),
    );

    let batocera = crate::core::installation::is_batocera();
    s.add_group(if batocera {
        tr("FAVORITES, PLAY TIME & SAVES")
    } else {
        tr("FAVORITES & PLAY TIME")
    });
    s.add_switch(
        tr("SYNC FAVORITES"),
        tr("The games in your RomM favorites are favorites here."),
        config::FAVORITES,
        false,
        Some(Rc::new(reload)),
    );
    let c = &config.credentials;
    let play = if !c.scopes.is_empty() && !c.has_scope("roms.user.write") {
        tr("Pair this device again to allow it.")
    } else if play_sessions::is_refused() {
        tr("Refused by RomM: pair this device again.")
    } else {
        tr("Send the play time of RomM games to RomM.")
    };
    s.add_switch(
        tr("SYNC PLAY TIME"),
        play,
        config::PLAY_SESSIONS,
        false,
        None,
    );
    if batocera {
        s.add_switch(
            tr("SYNC SAVES"),
            tr("Saves and save states follow you between devices through RomM."),
            config::SYNC_SAVES,
            false,
            None,
        );
    }

    s.add_group(tr("STORAGE"));
    let usage = cache::usage(&config.url);
    let limit = cache::limit(&config, usage);
    let mut used = locale::fmt(tr("USED: {}"), &[&format_size(usage)]);
    if limit != u64::MAX {
        used = format!("{used} / {}", format_size(limit));
    }
    let sizes: Vec<(String, String)> = [1u32, 2, 5, 10, 20, 50]
        .iter()
        .map(|gb| (locale::fmt(tr("{} GB"), &[gb]), (gb * 1024).to_string()))
        .collect();
    let mut list = vec![(tr("AUTOMATIC"), "auto")];
    list.extend(sizes.iter().map(|(l, v)| (l.as_str(), v.as_str())));
    list.push((tr("UNLIMITED"), "unlimited"));
    s.add_option_list(
        tr("MEDIA CACHE SIZE"),
        &used,
        &list,
        config::CACHE_SIZE,
        false,
        Some(Rc::new(sync_if_usable)),
    );
    entry(&mut s, tr("CLEAN UP LOCAL CACHE"), false, clean_up);

    s.add_group(tr("MAINTENANCE"));
    entry(&mut s, tr("FULL RESYNC"), false, || request_sync(true));
    window::push_gui(gui_component::make(s));
}

fn clean_up() {
    if service::is_running() {
        message(tr(
            "A SYNCHRONIZATION IS RUNNING. TRY AGAIN WHEN IT IS OVER.",
        ));
        return;
    }
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("CLEANING UP..."),
        |_| cache::clean_up(&Config::load(), &SystemData::known_systems()),
        Some(Box::new(|(files, bytes): (usize, u64)| {
            let text = format!(
                "{}: {files}\n{}: {}",
                tr("FILES REMOVED"),
                tr("SPACE FREED"),
                format_size(bytes)
            );
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                &text,
                tr("OK"),
                // games may still show what was removed
                (files > 0).then(|| Rc::new(reload) as Rc<dyn Fn()>),
                "",
                None,
                "",
                None,
            )));
        })),
    )));
}

/// SYNC FROM LIBRARY (`library`), or DOWNLOAD ALONG WITH ROM.
fn open_media(from_library: bool) {
    let config = Config::load();
    let (title, prefix, before) = if from_library {
        (
            tr("SYNC FROM LIBRARY"),
            config::SYNC_PREFIX,
            config.sync_media,
        )
    } else {
        (
            tr("DOWNLOAD ALONG WITH ROM"),
            config::WITH_ROM_PREFIX,
            config.with_rom_media,
        )
    };
    let mut s = GuiSettings::new(title);
    let mut switches = Vec::new();
    for (i, m) in media::ALL.iter().enumerate().filter(|(_, m)| !m.image_only) {
        let sw = switch(before[i]);
        s.add_with_label(tr(m.label), sw.clone());
        switches.push((i, sw));
    }
    let switches: Switches<usize> = Rc::new(switches);
    let write = {
        let switches = switches.clone();
        move || {
            for (i, sw) in switches.iter() {
                let value = if is_on(sw) { "1" } else { "0" };
                system_conf::set(&format!("{prefix}{}", media::ALL[*i].key), value);
            }
            config::persist();
        }
    };
    let again = write.clone();
    entry(&mut s, tr("DOWNLOAD MEDIA AGAIN"), false, move || {
        // the selection shown is the one used
        again();
        if from_library {
            library_media_again();
        } else {
            downloaded_media_again();
        }
    });
    s.add_save_func(move || {
        let changed = |on: bool| {
            switches
                .iter()
                .any(|(i, s)| is_on(s) != before[*i] && is_on(s) == on)
        };
        let (turned_on, turned_off) = (changed(true), changed(false));
        if turned_on || turned_off {
            write();
            if from_library {
                // (the ones turned off are removed by it)
                sync_if_usable();
            }
        }
    });
    window::push_gui(gui_component::make(s));
}

/// Whether a synchronization runs: said, and the action refused.
fn refuse_while_running() -> bool {
    let running = service::is_running();
    if running {
        message(tr(
            "A SYNCHRONIZATION IS RUNNING. TRY AGAIN WHEN IT IS OVER.",
        ));
    }
    running
}

fn library_media_again() {
    if refuse_while_running() {
        return;
    }
    let config = Config::load();
    if !config.sync_media.iter().any(|on| *on) {
        message(tr("SELECT AT LEAST ONE MEDIA TYPE."));
        return;
    }
    ask(
        tr("DOWNLOAD THE SELECTED MEDIA AGAIN FOR ALL ROMM GAMES NOT ON THIS DEVICE?"),
        move || {
            let dir = config::server_cache_dir(&config.url);
            for (m, _) in media::ALL
                .iter()
                .zip(config.sync_media)
                .filter(|(_, on)| *on)
            {
                let _ = std::fs::remove_dir_all(format!("{dir}/{}", m.folder));
            }
            if service::request(false) {
                notify(tr("DOWNLOADING MEDIA AGAIN IN THE BACKGROUND"));
            }
        },
    );
}

fn downloaded_media_again() {
    if refuse_while_running() {
        return;
    }
    let config = Config::load();
    let names: Vec<&str> = (0..media::COUNT)
        .filter(|i| config.fetches_with_rom(*i))
        .map(|i| tr(media::ALL[i].label))
        .collect();
    if names.is_empty() {
        message(tr("SELECT AT LEAST ONE MEDIA TYPE."));
        return;
    }
    let downloaded = library::downloaded();
    let keys: Vec<Key> = listed_games()
        .filter(|g| !g.is_remote() && downloaded.contains(g.get_path()))
        .map(|g| Key::of(&g))
        .collect();
    if keys.is_empty() {
        message(tr("NO GAME DOWNLOADED FROM ROMM ON THIS DEVICE YET."));
        return;
    }
    ask(
        &format!(
            "{}: {}\n{}",
            tr("DOWNLOAD AGAIN"),
            names.join(", "),
            locale::fmt(tr("FOR THE {} GAMES DOWNLOADED FROM ROMM?"), &[&keys.len()])
        ),
        move || {
            if queue::download_media(keys.clone()) {
                notify(tr("DOWNLOADING MEDIA AGAIN IN THE BACKGROUND"));
            }
        },
    );
}

#[cfg(test)]
mod flow_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::gui_settings::test_util::*;
    use crate::app::romm::testing::{Answer, FakeServer};
    use crate::core::installation;

    fn titles() -> Vec<String> {
        with_top::<GuiSettings, _>(|s| labels(s.menu()))
    }

    pub(super) fn set_up(batocera: bool) -> Env {
        let env = Env::new();
        installation::set_batocera_for_test(batocera);
        if batocera {
            std::fs::create_dir_all(env.home.path().join("configs/emulationstation")).unwrap();
        }
        // (no library left by another test)
        system_conf::set(config::ENABLED, "");
        library::prepare(Vec::new);
        system_conf::set(config::ENABLED, "1");
        env
    }

    pub(super) fn pair(url: &str) {
        system_conf::set(config::URL, url);
        config::save_credentials(&config::Credentials {
            token: "secret".into(),
            server: url.into(),
            username: "ada".into(),
            ..Default::default()
        });
    }

    fn shown() {
        window::flush_deferred();
    }

    #[test]
    fn a_device_that_is_not_paired() {
        let env = set_up(false);
        open();
        shown();
        let all = titles();
        for label in ["SERVER ADDRESS", "PAIR THIS DEVICE", "ENTER A PAIRING CODE"] {
            assert!(all.iter().any(|l| l == label), "{label}: {all:?}");
        }
        assert!(!all.iter().any(|l| l == "SYNCHRONIZE NOW"));
        // no address: nothing is asked of the network
        let row = all.iter().position(|l| l == "PAIR THIS DEVICE").unwrap();
        go_to_row(&env, row);
        env.press(KEY_A);
        shown();
        assert!(top_is::<GuiMsgBox>());
    }

    #[test]
    fn what_a_platform_lacks_is_not_shown() {
        for batocera in [false, true] {
            let _env = set_up(batocera);
            pair("http://nas");
            open();
            shown();
            let all = titles();
            assert!(all.iter().any(|l| l == "SYNCHRONIZE NOW"), "{all:?}");
            assert_eq!(all.iter().any(|l| l == "DOWNLOAD MISSING BIOS"), batocera);
            open_library_management();
            shown();
            let all = titles();
            // SYNC SAVES is a row of its own (rows with a description have
            // no plain label)
            assert_eq!(all.len(), if batocera { 9 } else { 8 }, "{all:?}");
            assert!(!format!("{:?}", Config::load()).contains("secret"));
        }
    }

    #[test]
    fn unpairing_forgets_the_token() {
        let _env = set_up(false);
        pair("http://nas");
        assert!(Config::load().is_paired());
        config::clear_credentials();
        assert!(!Config::load().is_paired());
        assert_eq!(account_text(&Config::load()), "NOT PAIRED");
    }

    #[test]
    fn pages_of_an_empty_library() {
        let _env = set_up(false);
        let server = FakeServer::start(|_| Answer::status(500, ""));
        pair(&server.url);
        for page in [open_systems as fn(), open_collections] {
            page();
            shown();
            assert!(top_is::<GuiMsgBox>());
        }
        assert!(server.requests().is_empty(), "the menus asked the server");
    }

    #[test]
    fn the_switch_acts_when_it_changes() {
        thread_local! {
            static CHANGED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        let env = set_up(false);
        system_conf::set(config::ENABLED, "");
        for (press, enabled, calls) in [(false, false, 0), (true, true, 1), (false, true, 1)] {
            let mut s = GuiSettings::new("TEST");
            add_enable_switch(&mut s, || CHANGED.set(CHANGED.get() + 1));
            window::push_gui(gui_component::make(s));
            if press {
                env.press(KEY_A);
            }
            env.press(KEY_B);
            shown();
            assert_eq!(config::is_enabled(), enabled);
            assert_eq!(CHANGED.get(), calls);
        }
        assert!(!service::is_running(), "no server is paired");
    }

    /// On until turned off in the ROMM menu, and nothing asked at start
    /// then.
    #[test]
    fn the_synchronization_at_start_can_be_turned_off() {
        let env = set_up(false);
        let server = FakeServer::start(|_| Answer::status(500, ""));
        pair(&server.url);
        assert!(config::syncs_at_start());
        service::start_up();
        while service::is_running() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let asked = server.requests().len();
        assert!(asked > 0, "no synchronization at start");

        let mut s = GuiSettings::new("TEST");
        add_sync_at_start(&mut s);
        window::push_gui(gui_component::make(s));
        env.press(KEY_A);
        env.press(KEY_B);
        shown();
        assert!(!config::syncs_at_start());
        service::start_up();
        assert!(!service::is_running());
        assert_eq!(server.requests().len(), asked);
    }
}
