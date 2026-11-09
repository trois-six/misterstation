//! NETPLAY SETTINGS of a Batocera installation (Batocera 43.1's
//! `GuiNetPlaySettings`, feature R1 of the Batocera inventory),
//! re-implemented from its behavior. Not part of RetroPie ES.
//!
//! * SETTINGS: ENABLE NETPLAY (`global.netplay`), NICKNAME
//!   (`global.netplay.nickname`);
//! * OPTIONS: PORT (`global.netplay.port`, 55435 when unset), USE RELAY
//!   SERVER (none, RetroArch's four official relays, the community relays
//!   of Batocera's `community_relay_servers.xml`, a custom one), CUSTOM
//!   RELAY SERVER, AUTOMATICALLY CREATE LOBBY, SHOW RELAY SERVER GAMES
//!   ONLY, SHOW UNAVAILABLE GAMES;
//! * GAME INDEXES: INDEX NEW GAMES AT STARTUP, INDEX GAMES (the netplay
//!   CRC32 of the games, which the lobby matches).
//!
//! The keys live in `batocera.conf`, where Batocera's `emulatorlauncher`
//! reads them. Turning netplay on indexes the games not indexed yet,
//! silently.
//!
//! The community relays come from Batocera's own resource file
//! (`/usr/share/emulationstation/resources/community_relay_servers.xml`,
//! found through the resource folders): read the first time the menu
//! opens, then kept, as Batocera does. Cost: nothing until the menu opens.

use std::cell::RefCell;
use std::rc::Rc;

use super::gui_retro_achievements_settings::build_index_games_for;
use super::gui_settings::{self, GuiSettings};
use crate::app::hasher;
use crate::app::retro_achievements::{self as ra, IndexType};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::{n_, tr};
use crate::core::resources::resource_manager;
use crate::core::utils::{file_system_util, pugixml::XmlDocument, string_util};
use crate::core::{system_conf, window};

// Batocera's community relay names, for the translations
const _FAKE_GETTEXT: [&str; 3] = [n_("PARIS"), n_("OSAKA"), n_("SEOUL")];

/// The default netplay port.
const DEFAULT_PORT: &str = "55435";

thread_local! {
    /// `communityRelayServers`: id and address, loaded once.
    static COMMUNITY_RELAY_SERVERS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// `loadCommunityRelayServers`: the `<server id address>` entries of
/// `xml_path` (both attributes non-empty).
pub fn load_community_relay_servers(xml_path: &str) -> Vec<(String, String)> {
    let mut servers = Vec::new();
    if !file_system_util::exists(xml_path) {
        return servers;
    }

    log::info!("Parsing XML file \"{xml_path}\"...");

    let mut doc = XmlDocument::new();
    let result = doc.load_file(xml_path);
    if !result.ok() {
        log::error!(
            "Error parsing XML file \"{xml_path}\"!\n\t{}",
            result.description()
        );
        return servers;
    }

    let Some(root) = doc.child("community_relay_servers") else {
        log::error!("Could not find <community_relay_servers> node in \"{xml_path}\"!");
        return servers;
    };

    for server in root.children_named("server") {
        let Some(id) = server.attribute("id").map(|a| a.value().to_owned()) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let Some(address) = server.attribute("address").map(|a| a.value().to_owned()) else {
            continue;
        };
        if address.is_empty() {
            continue;
        }
        log::info!("Loaded community relay server: id=\"{id}\", address=\"{address}\"");
        servers.push((id, address));
    }
    servers
}

/// The community relays, loaded from Batocera's resources when not yet.
fn community_relay_servers() -> Vec<(String, String)> {
    COMMUNITY_RELAY_SERVERS.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_empty() {
            *c = load_community_relay_servers(&resource_manager::get_resource_path(
                ":/community_relay_servers.xml",
            ));
        }
        c.clone()
    })
}

/// Replaces the community relays (tests).
#[cfg(test)]
pub(crate) fn set_community_relay_servers(servers: &[(&str, &str)]) {
    COMMUNITY_RELAY_SERVERS.with(|c| {
        *c.borrow_mut() = servers
            .iter()
            .map(|(i, a)| ((*i).to_owned(), (*a).to_owned()))
            .collect();
    });
}

/// `openNetplaySettings`: NETPLAY SETTINGS.
pub fn open() {
    window::push_gui(gui_component::make(build(0)));
}

/// `GuiNetPlaySettings(window, selectItem)`: `select_item` 1 puts the
/// cursor on USE RELAY SERVER (the menu opened again after a change).
pub fn build(select_item: i32) -> GuiSettings {
    let port = system_conf::get("global.netplay.port");
    if port.is_empty() {
        system_conf::set("global.netplay.port", DEFAULT_PORT);
    }

    let mut s = GuiSettings::new(tr("NETPLAY SETTINGS"));

    s.add_group(tr("SETTINGS"));

    let enable_netplay = gui_component::make(SwitchComponent::new(false));
    enable_netplay
        .borrow_mut()
        .set_state(system_conf::get_bool("global.netplay", false));
    s.add_with_label(tr("ENABLE NETPLAY"), enable_netplay.clone());
    s.add_input_text_config_row(
        tr("NICKNAME"),
        "global.netplay.nickname",
        false,
        false,
        None,
    );

    s.add_group(tr("OPTIONS"));

    s.add_input_text_config_row(tr("PORT"), "global.netplay.port", false, false, None);

    add_relay_server_options(&mut s, select_item);

    s.add_switch(
        tr("AUTOMATICALLY CREATE LOBBY"),
        tr("Automatically creates a Netplay lobby when starting a game."),
        "NetPlayAutomaticallyCreateLobby",
        true,
        None,
    );
    s.add_switch(
        tr("SHOW RELAY SERVER GAMES ONLY"),
        tr("Relay server games have a higher chance of successful entry."),
        "NetPlayShowOnlyRelayServerGames",
        true,
        None,
    );
    s.add_switch(
        tr("SHOW UNAVAILABLE GAMES"),
        tr("Show rooms for games not present on this machine."),
        "NetPlayShowMissingGames",
        true,
        None,
    );

    s.add_group(tr("GAME INDEXES"));

    s.add_switch(
        tr("INDEX NEW GAMES AT STARTUP"),
        "",
        "NetPlayCheckIndexesAtStart",
        true,
        None,
    );
    s.add_entry(
        tr("INDEX GAMES"),
        true,
        Some(Rc::new(|| {
            if hasher::check_close_if_running() {
                window::push_gui(gui_component::make(build_index_games_for(
                    IndexType::Netplay,
                )));
            }
        })),
        false,
        false,
    );

    s.add_save_func(move || {
        let state = enable_netplay.borrow().get_state();
        if system_conf::set_bool("global.netplay", state) && !hasher::is_running() && state {
            ra::start_indexing(IndexType::Netplay, false, true, None);
        }
    });

    s
}

/// `addRelayServerOptions(selectItem)`: USE RELAY SERVER, and CUSTOM
/// RELAY SERVER for a custom address that is not a community relay.
fn add_relay_server_options(s: &mut GuiSettings, select_item: i32) {
    let community = community_relay_servers();

    let custom_relay_server_address = system_conf::get("global.netplay.customserver");
    let mut selected_relay_server = system_conf::get("global.netplay.relay");
    if selected_relay_server == "custom"
        && let Some((id, _)) = community
            .iter()
            .find(|(_, address)| *address == custom_relay_server_address)
    {
        selected_relay_server = id.clone();
    }

    let relay_server = OptionListComponent::<String>::new(tr("USE RELAY SERVER"), false);
    {
        let mut r = relay_server.borrow_mut();
        r.add(tr("NONE"), String::new(), selected_relay_server.is_empty());

        // Official RetroArch relay servers
        for (name, id) in [
            (tr("NEW YORK"), "nyc"),
            (tr("MADRID"), "madrid"),
            (tr("MONTREAL"), "montreal"),
            (tr("SAO PAULO"), "saopaulo"),
        ] {
            r.add(name, id.to_owned(), selected_relay_server == id);
        }

        // User Community relay servers
        for (id, _) in &community {
            let upper_name = string_util::to_upper(id);
            r.add(tr(&upper_name), id.clone(), selected_relay_server == *id);
        }

        // Custom relay server
        r.add(
            tr("CUSTOM"),
            "custom".to_owned(),
            selected_relay_server == "custom",
        );

        if !r.has_selection() {
            r.select_first_item();
        }
    }

    s.add_with_label_ex(
        tr("USE RELAY SERVER"),
        Some(relay_server.clone()),
        select_item == 1,
        None,
    );

    let id = s.id();
    let servers = community.clone();
    relay_server
        .borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |new_relay_server: &String| {
            on_relay_server_changed(&servers, new_relay_server);
            // `delete this; pushGui(new GuiNetPlaySettings(window, 1))`:
            // after the list's event
            window::defer(move || {
                gui_settings::delete_gui(id);
                window::push_gui(gui_component::make(build(1)));
            });
        })));

    if selected_relay_server == "custom"
        && !community
            .iter()
            .any(|(_, address)| *address == custom_relay_server_address)
    {
        s.add_input_text_config_row(
            tr("CUSTOM RELAY SERVER"),
            "global.netplay.customserver",
            false,
            false,
            None,
        );
    }
}

/// The relay keys after USE RELAY SERVER changed: a community relay is
/// stored as a custom one (its address in `global.netplay.customserver`,
/// a user's own custom address kept in `.backup`); CUSTOM brings that
/// address back (or clears a community one); an official relay is its id.
pub fn on_relay_server_changed(community: &[(String, String)], new_relay_server: &str) {
    let original_custom_server_address = system_conf::get("global.netplay.customserver");
    let backup_custom_server_address = system_conf::get("global.netplay.customserver.backup");
    let is_community_address = |address: &str| community.iter().any(|(_, a)| a == address);

    if let Some((_, address)) = community.iter().find(|(id, _)| id == new_relay_server) {
        system_conf::set("global.netplay.relay", "custom");
        system_conf::set("global.netplay.customserver", address);

        if !is_community_address(&original_custom_server_address) {
            system_conf::set(
                "global.netplay.customserver.backup",
                &original_custom_server_address,
            );
        }
    } else if new_relay_server == "custom" {
        system_conf::set("global.netplay.relay", new_relay_server);

        if !backup_custom_server_address.is_empty() {
            system_conf::set("global.netplay.customserver", &backup_custom_server_address);
        } else if is_community_address(&original_custom_server_address) {
            system_conf::set("global.netplay.customserver", "");
        }
    } else {
        system_conf::set("global.netplay.relay", new_relay_server);
    }
}

#[cfg(test)]
mod tests;
