//! Batocera 43.1's GAME COLLECTION SETTINGS (`GuiCollectionSystemsOptions`,
//! a `GuiSettings`), the menu of a Batocera installation:
//!
//! * COLLECTIONS TO DISPLAY: SYSTEMS DISPLAYED (by manufacturer when the
//!   systems are sorted by manufacturer), AUTOMATIC GAME COLLECTIONS (one
//!   list, its popup grouped: automatic, per genre, arcade systems with
//!   games), CUSTOM GAME COLLECTIONS (editable, then dynamic), GROUPED
//!   SYSTEMS (grouped by group);
//! * CREATE CUSTOM COLLECTION: CREATE NEW EDITABLE COLLECTION, CREATE NEW
//!   DYNAMIC COLLECTION;
//! * OPTIONS: SORT SYSTEMS, START ON SYSTEM, START ON GAMELIST, GROUP
//!   CUSTOM COLLECTIONS, SHOW SYSTEM NAME IN COLLECTIONS, SHOW GAMES OF
//!   HIDDEN SYSTEMS IN COLLECTIONS, SHOW EMPTY SYSTEMS, DON'T SHOW GROUPS
//!   WITH ONLY ONE SYSTEM, GROUP GAME CLONES/VERSIONS, ASK WHICH VERSION
//!   TO LAUNCH (the last two newer than 43.1).
//!
//! Closing it (B, BACK) saves the rows; what the system list is made of
//! reloads the systems, the collection settings reload the collections and
//! the views (Batocera's `reloadSystems` and `reloadAll` variables).
//!
//! Batocera bugs fixed: SORT SYSTEMS and START ON SYSTEM showing a value
//! the list does not offer (the default sort by manufacturer without
//! system metadata, a hidden start system) saved their first entry at
//! every close, reloading the views; START ON SYSTEM forgot the last
//! system at every close. The choice shown when the menu opened is the
//! reference: only a change is saved.

use std::cell::Cell;
use std::rc::Rc;

use super::{
    ManagerData, StringList, actions, create_filter_collection_in, failed_popup,
    group_custom_collections_value, single_list, switch_with, ungroup,
};
use crate::app::collection_system_manager::{self, CollectionSystemType};
use crate::app::file_data::versions;
use crate::app::guis::gui_edit_home;
use crate::app::guis::gui_settings::{GuiSettings, delete_guis_above_view_controller};
use crate::app::system_data;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component;
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::locale::tr;
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

/// Opens the menu.
pub(super) fn open() {
    let mut data = ManagerData::get();
    let grouped = by_manufacturer(&data);
    let systems = system_data::system_vector();
    // the manufacturers only when the lists are grouped by them (the system
    // sort has read them then)
    let manufacturer = |s: &crate::app::system_data::SystemDataRef| {
        if grouped {
            s.get_system_metadata_or_default().manufacturer
        } else {
            String::new()
        }
    };
    if grouped {
        for entry in &mut data.systems {
            if let Some(system) = systems.iter().find(|s| s.get_name() == entry.name) {
                entry.manufacturer = manufacturer(system);
            }
        }
    }
    // START ON SYSTEM: the visible systems (`isVisible`), in order
    let startup_systems = systems
        .iter()
        .filter(|s| s.is_visible())
        .map(|s| (s.get_name().to_owned(), manufacturer(s)))
        .collect();
    window::push_gui(gui_component::make(new(data, startup_systems)));
}

/// The menu's `reloadSystems` and `reloadAll` variables.
#[derive(Default)]
struct Reload {
    systems: Cell<bool>,
    all: Cell<bool>,
}

/// Whether the systems are listed under their manufacturer
/// (`IsManufacturerSupported` and a sort by manufacturer).
fn by_manufacturer(data: &ManagerData) -> bool {
    let sort_mode = settings::get_string("SortSystems");
    data.manufacturer_supported && (sort_mode == "manufacturer" || sort_mode == "subgroup")
}

/// `GuiCollectionSystemsOptions(window)` and `initializeMenu`;
/// `startup_systems` are START ON SYSTEM's systems (name, manufacturer).
pub(super) fn new(data: ManagerData, startup_systems: Vec<(String, String)>) -> GuiSettings {
    let mut s = GuiSettings::new(tr("GAME COLLECTION SETTINGS"));
    let reload = Rc::new(Reload::default());
    let grouped = by_manufacturer(&data);

    s.add_group(tr("COLLECTIONS TO DISPLAY"));

    // SYSTEMS DISPLAYED
    let displayed_systems = OptionListComponent::<String>::new(tr("SYSTEMS DISPLAYED"), true);
    {
        let mut list = displayed_systems.borrow_mut();
        let mut man: Option<&str> = None;
        for system in &data.systems {
            if grouped && man != Some(system.manufacturer.as_str()) {
                list.add_group(&system.manufacturer);
                man = Some(&system.manufacturer);
            }
            list.add(
                &system.full_name,
                system.name.clone(),
                !data.hidden_systems.contains(&system.name),
            );
        }
    }
    s.add_with_label(tr("SYSTEMS DISPLAYED"), displayed_systems.clone());
    {
        let systems: Vec<String> = data.systems.iter().map(|s| s.name.clone()).collect();
        let reload = reload.clone();
        s.add_save_func(move || {
            let sys = displayed_systems.borrow().get_selected_objects();
            let hidden: Vec<&str> = systems
                .iter()
                .filter(|name| !sys.contains(name))
                .map(String::as_str)
                .collect();
            let hidden = hidden.join(";");
            if settings::get_string_or("HiddenSystems", "") != hidden {
                settings::set_string("HiddenSystems", &hidden);
                settings::save_file();
                reload.systems.set(true);
            }
        });
    }

    // get collections
    let (auto_option_list, custom_option_list) = add_systems_to_menu(&mut s, &data);

    // GROUPED SYSTEMS
    if !data.groups.is_empty() {
        let ungrouped_systems = OptionListComponent::<String>::new(tr("GROUPED SYSTEMS"), true);
        {
            let mut list = ungrouped_systems.borrow_mut();
            for group in &data.groups {
                list.add_group(&group.label);
                for (name, label, checked) in &group.systems {
                    list.add(label, name.clone(), *checked);
                }
            }
        }
        s.add_with_label(tr("GROUPED SYSTEMS"), ungrouped_systems.clone());

        let groups = data.groups.clone();
        let reload = reload.clone();
        s.add_save_func(move || {
            let checked_items = ungrouped_systems.borrow().get_selected_objects();
            for group in &groups {
                // (a group is never an item of the list: its own flag is
                // cleared)
                if ungroup(&group.name) {
                    settings::set_bool(&format!("{}.ungroup", group.name), false);
                }
                for system_name in &group.all_systems {
                    if *system_name == group.name {
                        continue;
                    }
                    let un_grouped = !checked_items.contains(system_name);
                    if ungroup(system_name) == un_grouped {
                        continue;
                    }
                    settings::set_bool(&format!("{system_name}.ungroup"), un_grouped);
                    reload.systems.set(true);
                }
            }
        });
    }

    // Degauss's personal folders
    s.add_sub_menu(tr("PERSONAL HOME"), gui_edit_home::open_settings);

    s.add_group(tr("CREATE CUSTOM COLLECTION"));

    let unused_folders = Rc::new(data.unused_folders.clone());
    for (label, dynamic) in [
        (tr("CREATE NEW EDITABLE COLLECTION"), false),
        (tr("CREATE NEW DYNAMIC COLLECTION"), true),
    ] {
        let unused_folders = unused_folders.clone();
        let (auto, custom) = (auto_option_list.clone(), custom_option_list.clone());
        s.add_entry(
            label,
            true,
            Some(Rc::new(move || {
                create_custom_collection(&unused_folders, label, dynamic, &auto, &custom);
            })),
            false,
            false,
        );
    }

    s.add_group(tr("OPTIONS"));

    // SORT COLLECTIONS AND SYSTEMS
    let sort_mode = settings::get_string("SortSystems");
    let sort_type = OptionListComponent::<String>::new(tr("SORT COLLECTIONS AND SYSTEMS"), false);
    {
        let mut list = sort_type.borrow_mut();
        list.add(tr("NO"), String::new(), sort_mode.is_empty());
        list.add(
            tr("ALPHABETICALLY"),
            "alpha".to_owned(),
            sort_mode == "alpha",
        );
        if data.manufacturer_supported {
            for (label, value) in [
                (tr("BY MANUFACTURER"), "manufacturer"),
                (tr("BY HARDWARE TYPE THEN ALPHABETICALLY"), "hardware"),
                (tr("BY HARDWARE TYPE THEN YEAR"), "hardware-year"),
                (tr("BY MANUFACTURER AND TYPE"), "subgroup"),
                (tr("BY RELEASE YEAR"), "releaseDate"),
            ] {
                list.add(label, value.to_owned(), sort_mode == value);
            }
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }
    s.add_with_label(tr("SORT SYSTEMS"), sort_type.clone());
    {
        let shown = sort_type.borrow().get_selected();
        let reload = reload.clone();
        s.add_save_func(move || {
            let selected = sort_type.borrow().get_selected();
            if selected != shown {
                settings::set_string("SortSystems", &selected);
                reload.all.set(true);
            }
        });
    }

    // START ON SYSTEM
    let startup_system = settings::get_string("StartupSystem");
    let systemfocus_list = OptionListComponent::<String>::new(tr("START ON SYSTEM"), false);
    {
        let mut list = systemfocus_list.borrow_mut();
        list.add(tr("NONE"), String::new(), startup_system.is_empty());
        list.add(
            tr("RESTORE LAST SELECTED"),
            "lastsystem".to_owned(),
            startup_system == "lastsystem",
        );
        let mut man: Option<&str> = None;
        for (name, manufacturer) in &startup_systems {
            if grouped && man != Some(manufacturer.as_str()) {
                list.add_group(manufacturer);
                man = Some(manufacturer);
            }
            list.add(name, name.clone(), startup_system == *name);
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }
    s.add_with_label(tr("START ON SYSTEM"), systemfocus_list.clone());
    {
        let shown = systemfocus_list.borrow().get_selected();
        s.add_save_func(move || {
            let selected = systemfocus_list.borrow().get_selected();
            if selected != shown {
                settings::set_string("StartupSystem", &selected);
                settings::set_string("LastSystem", "");
            }
        });
    }

    // START ON GAMELIST
    let start_on_gamelist = switch_with(settings::get_bool("StartupOnGameList"));
    s.add_with_label(tr("START ON GAMELIST"), start_on_gamelist.clone());
    s.add_save_func(move || {
        settings::set_bool("StartupOnGameList", start_on_gamelist.borrow().get_state());
    });

    // GROUP CUSTOM COLLECTIONS (ES's GROUP UNTHEMED CUSTOM COLLECTIONS
    // switch shown as UNTHEMED or NEVER while Batocera's setting is empty)
    let group_shown = group_custom_collections_value();
    let bundle_custom_collections_ex = single_list(
        tr("GROUP CUSTOM COLLECTIONS"),
        &[
            (tr("UNTHEMED"), ""),
            (tr("NEVER"), "false"),
            (tr("ALWAYS"), "true"),
        ],
        &group_shown,
    );
    s.add_with_label(
        tr("GROUP CUSTOM COLLECTIONS"),
        bundle_custom_collections_ex.clone(),
    );
    {
        let reload = reload.clone();
        s.add_save_func(move || {
            let selected = bundle_custom_collections_ex.borrow().get_selected();
            if selected != group_shown {
                settings::set_string("UseCustomCollectionsSystemEx", &selected);
                if selected.is_empty() {
                    // UNTHEMED: ES's own setting groups the unthemed collections
                    settings::set_bool("UseCustomCollectionsSystem", true);
                }
                reload.all.set(true);
            }
        });
    }

    // SHOW SYSTEM NAME IN COLLECTIONS
    let toggle_system_name_in_collections =
        switch_with(settings::get_bool("CollectionShowSystemInfo"));
    s.add_with_label(
        tr("SHOW SYSTEM NAME IN COLLECTIONS"),
        toggle_system_name_in_collections.clone(),
    );
    {
        let reload = reload.clone();
        s.add_save_func(move || {
            let state = toggle_system_name_in_collections.borrow().get_state();
            if settings::get_bool("CollectionShowSystemInfo") != state {
                settings::set_bool("CollectionShowSystemInfo", state);
                // (the collections' names are made again by the reload)
                reload.all.set(true);
            }
        });
    }

    // what the system list is made of
    for (label, key, default) in [
        (
            tr("SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS"),
            "HiddenSystemsShowGames",
            true,
        ),
        (tr("SHOW EMPTY SYSTEMS"), "LoadEmptySystems", false),
        (
            tr("DON'T SHOW GROUPS WITH ONLY ONE SYSTEM"),
            "HideUniqueGroups",
            true,
        ),
    ] {
        let switch = switch_with(settings::get_bool_or(key, default));
        s.add_with_label(label, switch.clone());
        let reload = reload.clone();
        s.add_save_func(move || {
            let state = switch.borrow().get_state();
            if settings::get_bool_or(key, default) != state {
                settings::set_bool(key, state);
                reload.systems.set(true);
            }
        });
    }

    // the versions of a game (`file_data::versions`)
    {
        let reload = reload.clone();
        s.add_switch(
            tr("GROUP GAME CLONES/VERSIONS"),
            tr("Show single entry for games with clones / multiple versions"),
            versions::GROUP,
            true,
            Some(Rc::new(move || reload.all.set(true))),
        );
    }
    s.add_switch(
        tr("ASK WHICH VERSION TO LAUNCH"),
        tr(
            "Show the list of versions when launching a grouped game. When off, the default version chosen in the game options is launched.",
        ),
        versions::ASK,
        true,
        None,
    );

    // (UPDATE GAMELISTS: Windows only)

    {
        let reload = reload.clone();
        s.add_save_func(move || {
            let new_auto_settings = auto_option_list.borrow().get_selected_objects().join(",");
            let new_custom_settings = custom_option_list.borrow().get_selected_objects().join(",");
            if write_collection_lists(&new_auto_settings, &new_custom_settings) {
                reload.all.set(true);
            }
        });
    }

    s.on_finalize(move || {
        if reload.systems.get() {
            actions::reload_systems();
        } else if reload.all.get() {
            settings::save_file();
            actions::refresh_collections();
        }
    });

    s
}

/// `setString("CollectionSystemsAuto")` and `"CollectionSystemsCustom"`:
/// whether one of them changed.
fn write_collection_lists(new_auto_settings: &str, new_custom_settings: &str) -> bool {
    let mut dirty = false;
    for (key, value) in [
        ("CollectionSystemsAuto", new_auto_settings),
        ("CollectionSystemsCustom", new_custom_settings),
    ] {
        if settings::get_string(key) != value {
            settings::set_string(key, value);
            dirty = true;
        }
    }
    dirty
}

/// `addSystemsToMenu`: AUTOMATIC GAME COLLECTIONS and CUSTOM GAME
/// COLLECTIONS; returns `autoOptionList` and `customOptionList`.
fn add_systems_to_menu(s: &mut GuiSettings, data: &ManagerData) -> (StringList, StringList) {
    let auto_option_list = OptionListComponent::<String>::new(tr("SELECT COLLECTIONS"), true);
    {
        let mut list = auto_option_list.borrow_mut();
        list.add_group(tr("AUTOMATIC COLLECTIONS"));

        let mut has_group = false;
        let mut has_genre_group = false;

        // add Auto Systems && preserve order
        for (decl, enabled) in &data.auto_decls {
            if decl.display_if_empty() {
                list.add(&decl.long_name, decl.name.clone(), *enabled);
            } else if decl.r#type.is_genre_collection() {
                // Genre collections
                if !has_genre_group {
                    list.add_group(tr("PER GENRE"));
                    has_genre_group = true;
                }
                list.add(&decl.long_name, decl.name.clone(), *enabled);
            } else if matches!(decl.r#type, CollectionSystemType::ArcadeSystem(_)) {
                // Arcade collections: those with games
                if !data.arcade_boards.contains(&decl.theme_folder) {
                    continue;
                }
                if !has_group {
                    list.add_group(tr("ARCADE SYSTEMS"));
                    has_group = true;
                }
                list.add(&decl.long_name, decl.name.clone(), *enabled);
            }
        }
    }
    s.add_with_label(tr("AUTOMATIC GAME COLLECTIONS"), auto_option_list.clone());

    let custom_option_list = OptionListComponent::<String>::new(tr("SELECT COLLECTIONS"), true);
    {
        let mut list = custom_option_list.borrow_mut();
        for (group, dynamic) in [
            (tr("EDITABLE COLLECTIONS"), false),
            (tr("DYNAMIC COLLECTIONS"), true),
        ] {
            list.add_group(group);
            for sys in data.custom_systems.values() {
                if data.dynamic.contains(&sys.decl.name) == dynamic {
                    list.add(&sys.decl.long_name, sys.decl.name.clone(), sys.is_enabled);
                }
            }
        }
    }
    if custom_option_list.borrow().names().next().is_some() {
        s.add_with_label(tr("CUSTOM GAME COLLECTIONS"), custom_option_list.clone());
    }

    (auto_option_list, custom_option_list)
}

/// The `createCustomCollection(label, dynamicCollection)` lambda: without
/// theme folder left, the name popup; else a menu offering a name or one
/// of the folders.
fn create_custom_collection(
    unused_folders: &Rc<Vec<String>>,
    label: &str,
    dynamic: bool,
    auto: &StringList,
    custom: &StringList,
) {
    let create = {
        let (auto, custom) = (auto.clone(), custom.clone());
        Rc::new(move |name: &str, from_name: bool| {
            if dynamic {
                create_filter_collection_in(Some(&custom), name, from_name);
            } else {
                create_collection(&auto, &custom, name);
            }
        })
    };

    let final_create: OkCallback = {
        let create = create.clone();
        Rc::new(move |new_val: &str| {
            let name = new_val.to_owned();
            let create = create.clone();
            // (Batocera's postToUiThread: once the popup has closed)
            window::defer(move || create(&name, true));
        })
    };
    let open_popup = move || {
        window::push_gui(gui_component::make(GuiTextEditPopup::new(
            tr("New Collection Name"),
            "",
            final_create.clone(),
            false,
        )));
    };

    if unused_folders.is_empty() {
        open_popup();
        return;
    }

    let mut s = GuiSettings::new(label);
    s.add_group(tr("CREATE CUSTOM COLLECTION"));
    s.add_entry(
        tr("ENTER NAME"),
        true,
        Some(Rc::new(open_popup)),
        false,
        false,
    );

    s.add_group(tr("CREATE FROM THEME"));

    // add Custom Systems
    for name in unused_folders.iter() {
        let (create, name) = (create.clone(), name.clone());
        s.add_entry(
            &string_util::to_upper(&name),
            false,
            Some(Rc::new(move || create(&name, false))),
            false,
            false,
        );
    }

    window::push_gui(gui_component::make(s));
}

/// `createCollection(inName)` (Batocera 43.1): the editable collection is
/// created and enabled, the menus closed and its game list shown.
fn create_collection(auto: &StringList, custom: &StringList, in_name: &str) {
    let name = collection_system_manager::get_valid_new_collection_name(in_name, 0);

    let new_sys = collection_system_manager::add_new_custom_collection(&name, true);
    // Make sure the physical file is created
    if !collection_system_manager::save_custom_collection(&new_sys) {
        failed_popup(&name);
        return;
    }
    custom.borrow_mut().add(&name, name.clone(), true);

    // updateSettings
    let out_auto = auto.borrow().get_selected_objects().join(",");
    let out_custom = custom.borrow().get_selected_objects().join(",");
    if write_collection_lists(&out_auto, &out_custom) {
        settings::save_file();
        actions::refresh_collections();
    }

    actions::go_to_system_view(&new_sys);

    delete_guis_above_view_controller();

    actions::go_to_game_list(&new_sys);
}

#[cfg(test)]
mod tests;
