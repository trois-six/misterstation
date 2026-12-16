//! RETROACHIEVEMENTS SETTINGS (Batocera's `GuiRetroAchievementsSettings`)
//! and INDEX GAMES (its `GuiHashStart` for RetroAchievements),
//! re-implemented from their behavior; not part of RetroPie ES.
//!
//! * SETTINGS: RETROACHIEVEMENTS (on / off), USERNAME, PASSWORD, and
//!   MiSTerStation's WEB API KEY (the user's own key for the profile and
//!   achievement lists).
//! * OPTIONS (emulator mode; RetroArch earns the achievements): HARDCORE
//!   MODE, LEADERBOARDS, VERBOSE MODE, RICH PRESENCE, ENCORE MODE,
//!   AUTOMATIC SCREENSHOT, CHALLENGE INDICATORS, UNOFFICIAL ACHIEVEMENTS,
//!   UNLOCK SOUND (when sounds are installed); then SHOW RETROACHIEVEMENTS
//!   ENTRY IN MAIN MENU. On MiSTer only the last one, unless Main_MiSTer
//!   earns achievements (`retro_achievements::mister_unlock_support`,
//!   detected the first time the menu opens): then HARDCORE MODE too; the
//!   menu shows the account and switch of Main_MiSTer's configuration,
//!   and what the user changes goes to it when the menu closes
//!   (`retro_achievements::write_mister_config`), never what the user
//!   left alone.
//! * GAME INDEXES: INDEX NEW GAMES AT STARTUP, INDEX GAMES.
//!
//! When the menu closes with RetroAchievements turned on, or the account
//! changed, or no token: the account is checked by a login (on the
//! background worker, under the busy popup; Batocera blocks the UI
//! thread), the token stored, and the new games indexed silently; a
//! failed login turns RetroAchievements off with the error. The RetroArch
//! options are then written for the options engine.
//!
//! Cost: nothing until opened; one login when the account changes.

use std::collections::HashSet;
use std::rc::Rc;

use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::hasher;
use crate::app::retro_achievements::{self as ra, IndexType};
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::{GuiMsgBox, GuiMsgBoxIcon};
use crate::core::locale::tr;
use crate::core::{settings, system_conf, window};

/// Whether this is a MiSTer (the cores, not RetroArch, run the games).
fn is_mister() -> bool {
    #[cfg(test)]
    if let Some(m) = test_mister::get() {
        return m;
    }
    crate::app::mister::framebuffer::is_mister()
}

#[cfg(test)]
pub(crate) mod test_mister {
    use std::cell::Cell;
    thread_local! {
        static MISTER: Cell<Option<bool>> = const { Cell::new(None) };
    }
    pub fn set(value: Option<bool>) {
        MISTER.with(|m| m.set(value));
    }
    pub fn get() -> Option<bool> {
        MISTER.with(Cell::get)
    }
}

/// RETROACHIEVEMENTS SETTINGS (GAME SETTINGS > ACCOUNTS). On MiSTer, the
/// first time in the session, whether Main_MiSTer earns achievements is
/// found first, behind the busy popup (its binary is read).
pub fn open() {
    if is_mister() && !ra::mister_unlock_detected() {
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            |_| {
                // the screen reads the cached answer
                let _ = ra::detect_mister_unlock();
            },
            Some(Box::new(|()| {
                window::push_gui(gui_component::make(build()));
            })),
        )));
        return;
    }
    window::push_gui(gui_component::make(build()));
}

/// A Main_MiSTer that earns achievements, as the menu found it.
struct MainMister {
    support: ra::MisterUnlock,
    /// Its configuration when the menu opened.
    file: ra::MisterConfig,
    /// The values the menu showed (the settings, seeded from that file).
    before: ra::MisterMenuValues,
}

/// On a MiSTer whose Main_MiSTer earns achievements: reads its
/// configuration and makes the settings show what it holds (its account
/// and hardcore switch), so that closing the menu changes in it only
/// what the user changed.
fn main_mister() -> Option<Rc<MainMister>> {
    if !is_mister() {
        return None;
    }
    let support = ra::mister_unlock_support()?;
    let file = ra::read_mister_config(&support);
    ra::seed_from_mister_config(&file);
    Some(Rc::new(MainMister {
        support,
        file,
        before: ra::MisterMenuValues::current(),
    }))
}

/// The menu.
pub fn build() -> GuiSettings {
    let mut s = GuiSettings::new(tr("RETROACHIEVEMENT SETTINGS"));
    s.add_group(tr("SETTINGS"));

    let main = main_mister();
    let was_enabled = ra::is_enabled();
    let username = ra::user_name();
    let password = system_conf::get(ra::PASSWORD);

    // retroachievements_enable
    let enabled = gui_component::make(SwitchComponent::new(false));
    enabled.borrow_mut().set_state(was_enabled);
    s.add_with_label(tr("RETROACHIEVEMENTS"), enabled.clone());

    // retroachievements, username, password
    s.add_input_text_config_row(tr("USERNAME"), ra::USERNAME, false, false, None);
    s.add_input_text_config_row(tr("PASSWORD"), ra::PASSWORD, true, false, None);
    // MiSTerStation: the user's web API key (no key is built in)
    s.add_input_text_config_row(tr("WEB API KEY"), ra::API_KEY, true, false, None);

    s.add_group(tr("OPTIONS"));
    if !is_mister() {
        for (key, _, label, description) in ra::UNLOCK_OPTIONS {
            // (labels and descriptions marked with `n_` in the table)
            let description = if description.is_empty() {
                ""
            } else {
                tr(description)
            };
            s.add_switch(tr(label), description, key, false, None);
        }

        // Unlock sound
        let sounds = ra::unlock_sounds();
        if !sounds.is_empty() {
            let current = system_conf::get(ra::SOUND);
            let list =
                OptionListComponent::<String>::new(tr("RETROACHIEVEMENT UNLOCK SOUND"), false);
            {
                let mut l = list.borrow_mut();
                let known = sounds.contains(&current);
                // the first item when the current sound is not installed
                l.add(
                    tr("none"),
                    "none".to_owned(),
                    current.is_empty() || current == "none" || !known,
                );
                for sound in &sounds {
                    l.add(tr(&sound.to_uppercase()), sound.clone(), current == *sound);
                }
            }
            s.add_with_label(tr("UNLOCK SOUND"), list.clone());
            s.add_save_func(move || {
                system_conf::set(ra::SOUND, &list.borrow().get_selected());
            });
        }
    } else if main.is_some() {
        // a Main_MiSTer that earns achievements: its hardcore switch
        let (key, _, label, description) = ra::UNLOCK_OPTIONS[0];
        s.add_switch(tr(label), tr(description), key, false, None);
    }

    // MiSTer: odelot's Main_MiSTer that earns achievements, installed on
    // request (`update::ra_main`)
    if is_mister()
        && let Some(open) = super::menu_stubs::mister_retroachievements_main()
    {
        s.add_entry(
            tr("MAIN_MISTER WITH RETROACHIEVEMENTS"),
            true,
            Some(Rc::new(open)),
            false,
            false,
        );
    }

    s.add_switch(
        tr("SHOW RETROACHIEVEMENTS ENTRY IN MAIN MENU"),
        tr("View your RetroAchievement stats right from the main menu!"),
        "RetroachievementsMenuitem",
        true,
        None,
    );

    s.add_group(tr("GAME INDEXES"));
    s.add_switch(
        tr("INDEX NEW GAMES AT STARTUP"),
        "",
        "CheevosCheckIndexesAtStart",
        true,
        None,
    );
    s.add_entry(
        tr("INDEX GAMES"),
        true,
        Some(Rc::new(|| {
            if hasher::check_close_if_running() {
                open_index_games();
            }
        })),
        false,
        false,
    );

    // the last save function: the account
    s.add_save_func(move || {
        let new_state = enabled.borrow().get_state();
        on_saved(was_enabled, new_state, &username, &password, main.clone());
    });
    s
}

/// What happens when the menu closes (Batocera's last save function).
fn on_saved(
    was_enabled: bool,
    new_state: bool,
    username: &str,
    password: &str,
    main: Option<Rc<MainMister>>,
) {
    let new_username = ra::user_name();
    let new_password = system_conf::get(ra::PASSWORD);
    let token = system_conf::get(ra::TOKEN);
    let account_changed = username != new_username || password != new_password;
    if account_changed {
        ra::cache::clear();
    }

    if new_state && (!was_enabled || account_changed || token.is_empty()) {
        let transport = ra::transport();
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            move |_| ra::login(transport.as_ref(), &new_username, &new_password),
            Some(Box::new(move |result: Result<String, String>| {
                match result {
                    Ok(token) => {
                        system_conf::set(ra::TOKEN, &token);
                        finish(was_enabled, true, main.as_deref());
                    }
                    Err(e) => {
                        system_conf::set(ra::TOKEN, "");
                        window::push_gui(gui_component::make(GuiMsgBox::new_with_icon(
                            &format!("{}\n{e}", tr("UNABLE TO ACTIVATE RETROACHIEVEMENTS:")),
                            tr("OK"),
                            None,
                            "",
                            None,
                            "",
                            None,
                            GuiMsgBoxIcon::Error,
                        )));
                        // (Main_MiSTer's configuration left alone: the
                        // login may have failed for want of a network)
                        finish(was_enabled, false, None);
                    }
                }
                settings::save_file();
            })),
        )));
        return;
    }
    if !new_state {
        system_conf::set(ra::TOKEN, "");
    }
    finish(was_enabled, new_state, main.as_deref());
}

/// Stores the state; turned on, indexes the new games silently. With a
/// Main_MiSTer that earns achievements, what changed in the menu goes to
/// its configuration.
fn finish(was_enabled: bool, new_state: bool, main: Option<&MainMister>) {
    let changed = system_conf::set_bool(ra::ENABLED, new_state);
    ra::sync_retroarch_options();
    if let Some(main) = main {
        let after = ra::MisterMenuValues::current();
        ra::write_mister_config(&main.support, &main.file, &main.before, &after);
    }
    if changed && new_state && !was_enabled && !hasher::is_running() {
        ra::start_indexing(IndexType::Cheevos, false, true, None);
    }
}

/// The game list being viewed, if any (its systems are the ones INDEX
/// GAMES preselects).
fn viewed_system() -> Option<SystemDataRef> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        use crate::app::views::view_controller::{self, ViewMode};
        let state = view_controller::get().get_state();
        (state.viewing == ViewMode::GameList).then(|| state.get_system())
    }
}

/// INDEX GAMES (Batocera's `GuiHashStart` for RetroAchievements): which
/// games (all, or only those without a hash) of which systems; START
/// indexes them.
pub fn open_index_games() {
    window::push_gui(gui_component::make(build_index_games()));
}

/// The INDEX GAMES menu.
pub fn build_index_games() -> GuiSettings {
    build_index_games_for(IndexType::Cheevos)
}

/// INDEX GAMES for the hashes of `kind` (Batocera's `GuiHashStart(type)`):
/// the systems with achievements, or with netplay for
/// [`IndexType::Netplay`] (NETPLAY SETTINGS of a Batocera installation).
pub fn build_index_games_for(kind: IndexType) -> GuiSettings {
    // add filters (with first one selected)
    let filters = OptionListComponent::<bool>::new(tr("GAMES TO INDEX"), false);
    {
        let mut f = filters.borrow_mut();
        f.add(tr("ALL"), true, false);
        f.add(tr("ONLY MISSING"), false, true);
    }

    let mut checked: HashSet<String> = HashSet::new();
    if let Some(system) = viewed_system() {
        if system.is_group_system() {
            checked.extend(SystemData::get_group_child_system_names(system.get_name()));
        } else {
            checked.insert(system.get_name().to_owned());
        }
    }

    let systems = OptionListComponent::<String>::new(tr("SYSTEMS INCLUDED"), true);
    {
        let mut l = systems.borrow_mut();
        for sys in system_data::system_vector() {
            let take_netplay = kind != IndexType::Cheevos && sys.is_netplay_supported();
            let take_cheevos = kind != IndexType::Netplay && sys.is_cheevos_supported();
            if !sys.is_game_system() || (!take_netplay && !take_cheevos) {
                continue;
            }
            let has_platforms = !sys.get_platform_ids().is_empty();
            let selected = if checked.is_empty() {
                has_platforms
            } else {
                checked.contains(sys.get_name()) && has_platforms
            };
            l.add(sys.get_full_name(), sys.get_name().to_owned(), selected);
        }
    }

    let start_filters = filters.clone();
    let start_systems = systems.clone();
    let mut s = GuiSettings::new_with_button(
        tr("INDEX GAMES"),
        tr("START"),
        Some(Rc::new(move || {
            if !hasher::check_close_if_running() {
                return;
            }
            let selected: HashSet<String> = start_systems
                .borrow()
                .get_selected_objects()
                .into_iter()
                .collect();
            let all_games = start_filters.borrow().get_selected();
            ra::start_indexing(kind, all_games, false, Some(&selected));
        })),
    );
    s.add_with_label(tr("GAMES TO INDEX"), filters);
    s.add_with_label(tr("SYSTEMS INCLUDED"), systems);
    s
}

#[cfg(test)]
mod tests;
