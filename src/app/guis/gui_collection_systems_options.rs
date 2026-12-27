//! Port of `es-app/src/guis/GuiCollectionSystemsOptions.{h,cpp}`: the
//! "GAME COLLECTION SETTINGS" menu, with Batocera's entries.
//!
//! ES's lambdas capture `this` and use its members when they run (from a
//! row of this menu, from the theme folder menu or from the name popup).
//! The members they use live in a [`State`] behind an `Rc`, reached
//! through a `Weak` from the closures. ES's `mSystem` member is never set
//! nor used and is not ported.
//!
//! ES's `addEntry(name, color, add_arrow, func)` is
//! [`add_entry_row`](crate::core::components::menu_component::add_entry_row)
//! (shared with the other menus' submenu rows).
//!
//! What the menu shows comes from the collection manager and the systems;
//! it is read once into a [`ManagerData`] before the menu is built (ES
//! reads the same getters while building it, with nothing changing in
//! between).
//!
//! # Batocera's entries
//!
//! The menu keeps ES's look, input and options (random collection,
//! system name and parenthesis in collections, double press, screensaver
//! collection, sort all systems); Batocera's reorganized screen adds, in
//! Batocera's order and under its group headers (shown only when the
//! theme styles them):
//!
//! * COLLECTIONS TO DISPLAY: the systems displayed (`HiddenSystems`), the
//!   automatic collections, those per genre and per arcade board with
//!   games, the editable and dynamic custom collections, the grouped
//!   systems (`<system>.ungroup`);
//! * CREATE CUSTOM COLLECTION: an editable or a dynamic collection, named
//!   or from a theme folder or a `collections.info` entry;
//! * OPTIONS: SORT SYSTEMS, GROUP CUSTOM COLLECTIONS, the games of hidden
//!   systems in collections, SHOW EMPTY SYSTEMS, DON'T SHOW GROUPS WITH
//!   ONLY ONE SYSTEM, GROUP GAME CLONES/VERSIONS, ASK WHICH VERSION TO
//!   LAUNCH.
//!
//! Batocera's option lists have group headers inside their popups; ES's
//! `OptionListComponent` has none, so each Batocera group is a list of
//! its own (automatic, per genre, per arcade board; editable, dynamic).
//!
//! Changing the systems displayed, the grouping, the games of hidden
//! systems, the empty systems or the single-system groups reloads the
//! systems (Batocera's `reloadSystems`); the collection settings refresh
//! the collections as ES does.
//!
//! On a Batocera installation, [`open`] shows Batocera 43.1's menu instead
//! (`batocera`: its rows, order, grouped popups and creation flows).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use super::gui_edit_home;
use super::gui_random_collection_options::GuiRandomCollectionOptions;
use super::gui_settings::{GuiSettings, delete_gui, delete_guis_above_view_controller};
use crate::app::collection_system_manager::{
    self, CollectionSystemData, CollectionSystemDecl, CollectionSystemType,
};
use crate::app::file_data::{FileType, versions};
use crate::app::file_filter_index::CollectionFilter;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{self, SystemData};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, add_entry_row, menu_position};
use crate::core::components::menu_theme::{menu_small_text, menu_text};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

/// `std::shared_ptr< OptionListComponent<std::string> >`.
type StringList = Rc<RefCell<OptionListComponent<String>>>;

/// A switch row.
type SwitchRef = Rc<RefCell<SwitchComponent>>;

/// A game system of the SYSTEMS DISPLAYED list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SystemEntry {
    pub name: String,
    pub full_name: String,
    /// `getSystemMetadata().manufacturer` (Batocera's groups).
    pub manufacturer: String,
}

/// A group of the GROUPED SYSTEMS list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupEntry {
    /// The group's name.
    pub name: String,
    /// Its label: the group system's full name, else its name, upper
    /// case.
    pub label: String,
    /// Its systems (the group itself excepted): name, label, grouped.
    pub systems: Vec<(String, String, bool)>,
    /// Every system of the group (`getGroupChildSystemNames`), for the
    /// save.
    pub all_systems: Vec<String>,
}

/// What the menu reads from `CollectionSystemManager::get()` and the
/// systems.
pub(crate) struct ManagerData {
    /// Every automatic collection declaration and whether it is enabled
    /// (`getAutoCollectionSystems()` with Batocera's genre and arcade
    /// board collections).
    pub auto_decls: Vec<(CollectionSystemDecl, bool)>,
    /// The arcade boards (`arcadesystemname`) of the games of the arcade
    /// systems: an arcade board collection is listed only when it has
    /// games (Batocera).
    pub arcade_boards: BTreeSet<String>,
    /// `getCustomCollectionSystems()`.
    pub custom_systems: BTreeMap<String, CollectionSystemData>,
    /// The dynamic ones among them (Batocera's `filteredIndex`).
    pub dynamic: BTreeSet<String>,
    /// `getEditingCollection()` when `isEditing()`.
    pub editing: Option<String>,
    /// `getUnusedSystemsFromTheme()`, read when not editing.
    pub unused_folders: Vec<String>,
    /// The game systems (`sSystemVector` without the collections).
    pub systems: Vec<SystemEntry>,
    /// `HiddenSystems`.
    pub hidden_systems: Vec<String>,
    /// The groups of systems.
    pub groups: Vec<GroupEntry>,
    /// `SystemData::IsManufacturerSupported`.
    pub manufacturer_supported: bool,
}

impl ManagerData {
    /// Reads the collection manager and the systems.
    fn get() -> Self {
        let auto_decls = collection_system_manager::get_auto_collection_decls();
        let custom_systems = collection_system_manager::get_custom_collection_systems();
        let dynamic = custom_systems
            .keys()
            .filter(|n| collection_system_manager::is_dynamic_collection(n))
            .cloned()
            .collect();
        let (editing, unused_folders) = if collection_system_manager::is_editing() {
            (
                Some(collection_system_manager::get_editing_collection()),
                Vec::new(),
            )
        } else {
            (
                None,
                collection_system_manager::get_unused_systems_from_theme(),
            )
        };

        let systems_vector = system_data::system_vector();
        let systems = systems_vector
            .iter()
            .filter(|s| !s.is_collection())
            .map(|s| SystemEntry {
                name: s.get_name().to_owned(),
                full_name: s.get_full_name().to_owned(),
                // (read by Batocera's menu when it groups the systems)
                manufacturer: String::new(),
            })
            .collect();

        // the boards only matter when there are arcade board collections:
        // one pass over the games of the arcade systems
        let mut arcade_boards = BTreeSet::new();
        if auto_decls
            .iter()
            .any(|(d, _)| d.r#type.is_arcade_sub_system())
        {
            for sys in systems_vector.iter().filter(|s| {
                s.is_game_system() && !s.is_collection() && s.has_platform_id(PlatformId::Arcade)
            }) {
                for game in sys
                    .get_root_folder()
                    .get_files_recursive(FileType::Game.mask(), false)
                {
                    let md = game.metadata.borrow();
                    let board = md.get("arcadesystemname");
                    if !board.is_empty() && !arcade_boards.contains(board) {
                        arcade_boards.insert(board.to_owned());
                    }
                }
            }
        }

        Self {
            auto_decls,
            arcade_boards,
            custom_systems,
            dynamic,
            editing,
            unused_folders,
            systems,
            hidden_systems: system_data::hidden_systems(),
            groups: read_groups(),
            manufacturer_supported: system_data::is_manufacturer_supported(),
        }
    }
}

/// The groups of systems as Batocera's GROUPED SYSTEMS lists them: sorted,
/// their systems sorted, a group of one system without a system of its
/// own left out with `HideUniqueGroups`.
fn read_groups() -> Vec<GroupEntry> {
    let mut group_names = SystemData::get_all_group_names();
    group_names.sort();

    let find = |name: &str| {
        system_data::system_vector()
            .into_iter()
            .find(|s| s.get_name() == name)
    };

    let mut groups = Vec::new();
    for group_name in group_names {
        let mut system_names = SystemData::get_group_child_system_names(&group_name);
        system_names.sort();

        let group_sys = find(&group_name);

        // Don't group if system count is only 1 ?
        if settings::get_bool_or("HideUniqueGroups", true) {
            let count = system_names.iter().filter(|n| **n != group_name).count();
            if count == 1 && group_sys.is_none() {
                continue;
            }
        }

        let label = string_util::to_upper(
            group_sys
                .as_ref()
                .map_or(group_name.as_str(), |s| s.get_full_name()),
        );

        let group_ungrouped = ungroup(&group_name);
        let systems = system_names
            .iter()
            .filter(|n| **n != group_name)
            .map(|n| {
                let checked = !group_ungrouped && !ungroup(n);
                let label = find(n).map_or_else(|| n.clone(), |s| s.get_full_name().to_owned());
                (n.clone(), label, checked)
            })
            .collect();

        groups.push(GroupEntry {
            name: group_name,
            label,
            systems,
            all_systems: system_names,
        });
    }
    groups
}

/// `<name>.ungroup`.
fn ungroup(name: &str) -> bool {
    settings::get_bool_or(&format!("{name}.ungroup"), false)
}

/// The members the closures use.
struct State {
    /// `this`, for `delete this`.
    id: ComponentId,
    /// SYSTEMS DISPLAYED and the systems it lists.
    displayed_systems: StringList,
    systems: Vec<String>,
    /// `autoOptionList`: the automatic, per-genre and per-arcade-board
    /// lists.
    auto_option_lists: Vec<StringList>,
    /// `customOptionList`: the editable collections.
    custom_option_list: StringList,
    /// The dynamic collections (Batocera's second group of
    /// `customOptionList`).
    dynamic_option_list: Option<StringList>,
    /// GROUPED SYSTEMS and its groups.
    grouped_systems: Option<(StringList, Vec<GroupEntry>)>,
    sort_systems: StringList,
    /// The value SORT SYSTEMS showed when the menu opened.
    sort_systems_shown: String,
    group_custom_collections: StringList,
    /// The value GROUP CUSTOM COLLECTIONS showed when the menu opened.
    group_custom_collections_shown: String,
    default_screen_saver_collection: StringList,
    sort_all_systems_switch: SwitchRef,
    toggle_system_name_in_collections: SwitchRef,
    toggle_parenthesis_in_collections: SwitchRef,
    hidden_systems_show_games: SwitchRef,
    load_empty_systems: SwitchRef,
    hide_unique_groups: SwitchRef,
    group_versions: SwitchRef,
    ask_version: SwitchRef,
    double_press_to_remove_favs: SwitchRef,
}

impl State {
    /// The automatic collections selected, in the lists' order.
    fn auto_selected(&self) -> Vec<String> {
        self.auto_option_lists
            .iter()
            .flat_map(|l| l.borrow().get_selected_objects())
            .collect()
    }

    /// The custom collections selected: editable, then dynamic.
    fn custom_selected(&self) -> Vec<String> {
        let mut selected = self.custom_option_list.borrow().get_selected_objects();
        if let Some(list) = &self.dynamic_option_list {
            selected.extend(list.borrow().get_selected_objects());
        }
        selected
    }
}

/// `class GuiCollectionSystemsOptions`.
pub struct GuiCollectionSystemsOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

/// `std::make_shared<SwitchComponent>(mWindow)` set to the `setting`.
fn switch_for(setting: &str) -> SwitchRef {
    switch_with(settings::get_bool(setting))
}

/// A switch set to `state`.
fn switch_with(state: bool) -> SwitchRef {
    let switch = gui_component::make(SwitchComponent::new(false));
    switch.borrow_mut().set_state(state);
    switch
}

/// A multi-select list of `(label, value, selected)`.
fn multi_list<'a>(
    title: &str,
    entries: impl IntoIterator<Item = (&'a str, String, bool)>,
) -> StringList {
    let list = OptionListComponent::<String>::new(title, true);
    for (label, value, selected) in entries {
        list.borrow_mut().add(label, value, selected);
    }
    list
}

/// A list of `(label, value)` with `value` selected (the first one when
/// none is).
fn single_list(title: &str, entries: &[(&str, &str)], value: &str) -> StringList {
    let list = OptionListComponent::<String>::new(title, false);
    list.borrow_mut().add_range(entries, value);
    list
}

mod batocera;

/// `openCollectionSystemSettings`'s push: on a Batocera installation
/// Batocera 43.1's menu, elsewhere ES's with Batocera's entries.
pub fn open() {
    if crate::core::installation::is_batocera() {
        batocera::open();
    } else {
        window::push_gui(gui_component::make(GuiCollectionSystemsOptions::new()));
    }
}

impl GuiCollectionSystemsOptions {
    /// `GuiCollectionSystemsOptions(window)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self::with_manager_data(ManagerData::get())
    }

    /// The constructor, with the collection manager's data.
    pub(crate) fn with_manager_data(data: ManagerData) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new(tr("GAME COLLECTION SETTINGS")));

        // initializeMenu
        base.add_child(menu.clone());
        let state = Rc::new_cyclic(|weak: &Weak<State>| initialize_menu(id, &menu, weak, data));

        Self { base, menu, state }
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

/// `initializeMenu` (after `addChild(&mMenu)`): builds the menu and the
/// members.
fn initialize_menu(
    id: ComponentId,
    menu: &Rc<RefCell<MenuComponent>>,
    weak: &Weak<State>,
    data: ManagerData,
) -> State {
    menu.borrow_mut()
        .add_group(tr("COLLECTIONS TO DISPLAY"), false, true);

    // SYSTEMS DISPLAYED (Batocera)
    let displayed_systems = multi_list(
        tr("SYSTEMS DISPLAYED"),
        data.systems.iter().map(|s| {
            (
                s.full_name.as_str(),
                s.name.clone(),
                !data.hidden_systems.contains(&s.name),
            )
        }),
    );
    menu.borrow_mut().add_with_label(
        tr("SYSTEMS DISPLAYED"),
        displayed_systems.clone(),
        false,
        true,
    );

    // get collections
    let (auto_option_lists, custom_option_list, dynamic_option_list) =
        add_systems_to_menu(menu, &data);

    // GROUPED SYSTEMS (Batocera)
    let grouped_systems = (!data.groups.is_empty()).then(|| {
        let list = multi_list(
            tr("GROUPED SYSTEMS"),
            data.groups.iter().flat_map(|g| {
                g.systems
                    .iter()
                    .map(move |(name, label, checked)| (label.as_str(), name.clone(), *checked))
            }),
        );
        menu.borrow_mut()
            .add_with_label(tr("GROUPED SYSTEMS"), list.clone(), false, true);
        (list, data.groups.clone())
    });

    // manage random collection
    add_entry_row(
        menu,
        tr("RANDOM GAME COLLECTION SETTINGS"),
        true,
        open_random_collection_settings,
    );

    // Degauss's personal folders
    add_entry_row(
        menu,
        tr("PERSONAL HOME"),
        true,
        gui_edit_home::open_settings,
    );

    menu.borrow_mut()
        .add_group(tr("CREATE CUSTOM COLLECTION"), false, true);

    if let Some(editing) = &data.editing {
        let mut row = ComponentListRow::new();
        row.add_element(
            menu_text(
                &locale::fmt(
                    tr("FINISH EDITING '{}' COLLECTION"),
                    &[&string_util::to_upper(editing)],
                ),
                Alignment::start(),
            ),
            true,
            true,
        );
        let weak = weak.clone();
        row.make_accept_input_handler(move || {
            if let Some(state) = weak.upgrade() {
                exit_edit_mode(&state);
            }
        });
        menu.borrow_mut().add_row(&row, false);
    } else {
        let unused_folders = Rc::new(data.unused_folders);
        for (label, dynamic) in [
            (tr("CREATE NEW EDITABLE COLLECTION"), false),
            (tr("CREATE NEW DYNAMIC COLLECTION"), true),
        ] {
            let weak = weak.clone();
            let unused_folders = unused_folders.clone();
            add_entry_row(menu, label, true, move || {
                create_custom_collection(&weak, &unused_folders, label, dynamic);
            });
        }
    }

    menu.borrow_mut().add_group(tr("OPTIONS"), false, true);

    // SORT SYSTEMS (Batocera)
    let mut sort_entries = vec![(tr("NO"), ""), (tr("ALPHABETICALLY"), "alpha")];
    if data.manufacturer_supported {
        sort_entries.extend([
            (tr("BY MANUFACTURER"), "manufacturer"),
            (tr("BY HARDWARE TYPE THEN ALPHABETICALLY"), "hardware"),
            (tr("BY HARDWARE TYPE THEN YEAR"), "hardware-year"),
            (tr("BY MANUFACTURER AND TYPE"), "subgroup"),
            (tr("BY RELEASE YEAR"), "releaseDate"),
        ]);
    }
    let sort_systems = single_list(
        tr("SORT COLLECTIONS AND SYSTEMS"),
        &sort_entries,
        &settings::get_string("SortSystems"),
    );
    menu.borrow_mut()
        .add_with_label(tr("SORT SYSTEMS"), sort_systems.clone(), false, true);
    let sort_systems_shown = sort_systems.borrow().get_selected();

    let sort_all_systems_switch = switch_for("SortAllSystems");
    menu.borrow_mut().add_with_label(
        tr("SORT CUSTOM COLLECTIONS AND SYSTEMS"),
        sort_all_systems_switch.clone(),
        false,
        true,
    );

    // GROUP CUSTOM COLLECTIONS (Batocera): replaces ES's GROUP
    // UNTHEMED CUSTOM COLLECTIONS switch, whose "off" it shows as NEVER
    let group_custom_collections_shown = group_custom_collections_value();
    let group_custom_collections = single_list(
        tr("GROUP CUSTOM COLLECTIONS"),
        &[
            (tr("UNTHEMED"), ""),
            (tr("NEVER"), "false"),
            (tr("ALWAYS"), "true"),
        ],
        &group_custom_collections_shown,
    );
    menu.borrow_mut().add_with_label(
        tr("GROUP CUSTOM COLLECTIONS"),
        group_custom_collections.clone(),
        false,
        true,
    );

    let toggle_system_name_in_collections = switch_for("CollectionShowSystemInfo");
    menu.borrow_mut().add_with_label(
        tr("SHOW SYSTEM NAME IN COLLECTIONS"),
        toggle_system_name_in_collections.clone(),
        false,
        true,
    );

    let toggle_parenthesis_in_collections = switch_for("CollectionsShowParenthesisData");
    menu.borrow_mut().add_with_label(
        tr("SHOW PARENTHESIS IN COLLECTIONS"),
        toggle_parenthesis_in_collections.clone(),
        false,
        true,
    );

    // Batocera
    let hidden_systems_show_games =
        switch_with(settings::get_bool_or("HiddenSystemsShowGames", true));
    menu.borrow_mut().add_with_label(
        tr("SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS"),
        hidden_systems_show_games.clone(),
        false,
        true,
    );
    let load_empty_systems = switch_with(settings::get_bool_or("LoadEmptySystems", false));
    menu.borrow_mut().add_with_label(
        tr("SHOW EMPTY SYSTEMS"),
        load_empty_systems.clone(),
        false,
        true,
    );
    let hide_unique_groups = switch_with(settings::get_bool_or("HideUniqueGroups", true));
    menu.borrow_mut().add_with_label(
        tr("DON'T SHOW GROUPS WITH ONLY ONE SYSTEM"),
        hide_unique_groups.clone(),
        false,
        true,
    );

    // Batocera: the versions of a game (`file_data::versions`)
    let version_switch = |label: &str, description: &str, key: &str| {
        let switch = switch_for(key);
        menu.borrow_mut().add_with_description(
            label,
            description,
            Some(switch.clone()),
            None,
            false,
            false,
            "",
            true,
        );
        switch
    };
    let group_versions = version_switch(
        tr("GROUP GAME CLONES/VERSIONS"),
        tr("Show single entry for games with clones / multiple versions"),
        versions::GROUP,
    );
    let ask_version = version_switch(
        tr("ASK WHICH VERSION TO LAUNCH"),
        tr(
            "Show the list of versions when launching a grouped game. When off, the default version chosen in the game options is launched.",
        ),
        versions::ASK,
    );

    // Batocera: UPDATE GAMELISTS is in GAME SETTINGS, and here too when
    // there is no options catalog (GAME SETTINGS then only holds tools
    // and accounts)
    if crate::app::custom_features::get().is_none() {
        add_entry_row(menu, tr("UPDATE GAMELISTS"), false, || {
            super::gui_menu::update_game_lists(true)
        });
    }

    // double press to remove from favorites
    let double_press_to_remove_favs = switch_for("DoublePressRemovesFromFavs");
    menu.borrow_mut().add_with_label(
        tr("PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL."),
        double_press_to_remove_favs.clone(),
        false,
        true,
    );

    // Add option to select default collection for screensaver
    let default_screen_saver_collection =
        OptionListComponent::<String>::new(tr("ADD/REMOVE GAMES WHILE SCREENSAVER TO"), false);
    // Add default option
    let default_screen_saver_collection_name = settings::get_string("DefaultScreenSaverCollection");
    default_screen_saver_collection.borrow_mut().add(
        tr("<DEFAULT>"),
        String::new(),
        default_screen_saver_collection_name.is_empty(),
    );

    // add all enabled Custom Systems (Batocera: dynamic collections cannot
    // be edited)
    for it in data.custom_systems.values() {
        if it.is_enabled && !data.dynamic.contains(&it.decl.name) {
            default_screen_saver_collection.borrow_mut().add(
                &it.decl.long_name,
                it.decl.name.clone(),
                default_screen_saver_collection_name == it.decl.name,
            );
        }
    }

    menu.borrow_mut().add_with_label(
        tr("ADD/REMOVE GAMES WHILE SCREENSAVER TO"),
        default_screen_saver_collection.clone(),
        false,
        true,
    );

    {
        let weak = weak.clone();
        menu.borrow_mut().add_button(tr("BACK"), "back", move || {
            if let Some(state) = weak.upgrade() {
                apply_settings(&state);
            }
        });
    }

    // Batocera: centered when menus are full screen
    let pos = menu_position(menu.borrow().get_size());
    menu.borrow_mut().set_position(pos.x, pos.y, 0.0);

    State {
        id,
        displayed_systems,
        systems: data.systems.into_iter().map(|s| s.name).collect(),
        auto_option_lists,
        custom_option_list,
        dynamic_option_list,
        grouped_systems,
        sort_systems,
        sort_systems_shown,
        group_custom_collections,
        group_custom_collections_shown,
        default_screen_saver_collection,
        sort_all_systems_switch,
        toggle_system_name_in_collections,
        toggle_parenthesis_in_collections,
        hidden_systems_show_games,
        load_empty_systems,
        hide_unique_groups,
        group_versions,
        ask_version,
        double_press_to_remove_favs,
    }
}

/// The value GROUP CUSTOM COLLECTIONS shows: `UseCustomCollectionsSystemEx`,
/// or, when it is empty, ES's `UseCustomCollectionsSystem` (`""` when on,
/// NEVER when off).
fn group_custom_collections_value() -> String {
    let ex = settings::get_string_or("UseCustomCollectionsSystemEx", "");
    if ex.is_empty() && !settings::get_bool("UseCustomCollectionsSystem") {
        return "false".to_owned();
    }
    ex
}

/// Batocera's `createCustomCollection(label, dynamicCollection)`: without
/// theme folder left, the name popup; else a menu offering a name or one
/// of the folders.
fn create_custom_collection(
    weak: &Weak<State>,
    unused_folders: &Rc<Vec<String>>,
    label: &str,
    dynamic: bool,
) {
    let final_create = {
        let weak = weak.clone();
        Rc::new(move |new_val: &str| {
            let name = new_val.to_owned();
            // we need to store the first Gui and remove it, as it'll be deleted by the actual Gui
            if let Some(top_gui) = window::peek_gui_id() {
                window::remove_gui(top_gui);
            }
            if let Some(state) = weak.upgrade() {
                if dynamic {
                    create_filter_collection(&state, &name, true);
                } else {
                    create_collection(&state, &name);
                }
            }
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
        let mut row = ComponentListRow::new();

        let weak = weak.clone();
        let collection_name = name.clone();
        row.make_accept_input_handler(move || {
            if let Some(state) = weak.upgrade() {
                if dynamic {
                    create_filter_collection(&state, &collection_name, false);
                } else {
                    create_collection(&state, &collection_name);
                }
            }
        });

        let theme_folder = menu_small_text(&string_util::to_upper(name), Alignment::start());
        row.add_element(theme_folder, true, true);
        s.add_row(&row);
    }
    window::push_gui(gui_component::make(s));
}

/// `createCollection(inName)`.
fn create_collection(state: &State, in_name: &str) {
    let name = collection_system_manager::get_valid_new_collection_name(in_name, 0);

    let new_sys = collection_system_manager::add_new_custom_collection(&name, true);
    if !collection_system_manager::save_custom_collection(&new_sys) {
        failed_popup(&name);
        return;
    }
    state
        .custom_option_list
        .borrow_mut()
        .add(&name, name.clone(), true);
    let out_auto = string_util::vector_to_delimited_string(&state.auto_selected(), ",");
    let out_custom = string_util::vector_to_delimited_string(&state.custom_selected(), ",");
    update_settings(state, &out_auto, &out_custom);
    actions::go_to_system_view(&new_sys);

    collection_system_manager::set_edit_mode(&name, false);
    delete_guis_above_view_controller();
}

/// Batocera's `createFilterCollection(inName, editFilters)`: a dynamic
/// collection, enabled at once. From a theme folder, its filter
/// searches the folder's name (upper case); from a name, it starts empty
/// (every game), to be edited.
fn create_filter_collection(state: &State, in_name: &str, edit_filters: bool) {
    create_filter_collection_in(state.dynamic_option_list.as_ref(), in_name, edit_filters);
}

/// [`create_filter_collection`] adding the new collection, enabled, to
/// `list` (the menu's list of dynamic collections, if it has one).
fn create_filter_collection_in(list: Option<&StringList>, in_name: &str, edit_filters: bool) {
    let name = collection_system_manager::get_valid_new_collection_name(in_name, 0);
    if name.is_empty() {
        return;
    }

    let mut cf = CollectionFilter::new();
    if !edit_filters {
        cf.index_mut()
            .set_text_filter(&string_util::to_upper(&name), false);
    }
    if !cf.create(&name) {
        failed_popup(&name);
        return;
    }

    let new_sys = collection_system_manager::add_new_dynamic_collection(&name);

    if let Some(list) = list {
        list.borrow_mut().add(&name, name.clone(), true);
    }
    let mut setting = settings::get_string("CollectionSystemsCustom");
    if setting.is_empty() {
        setting = name.clone();
    } else {
        setting = setting + "," + &name;
    }
    settings::set_string("CollectionSystemsCustom", &setting);
    settings::save_file();

    actions::show_new_collection(&new_sys);
    delete_guis_above_view_controller();

    // Batocera: a collection created from a name opens its filter editor;
    // leaving it populates the collection and shows its games
    if edit_filters {
        actions::edit_new_collection_filters(&name, &new_sys);
    }
}

/// The message of a collection that could not be written: ES's popup,
/// shown as Batocera's notification (a toast) for ES's 8 seconds, like the
/// collection edit messages.
fn failed_popup(name: &str) {
    window::display_notification_message(
        &locale::fmt(
            tr("Failed creating '{}' Collection. See log for details."),
            &[&string_util::to_upper(name)],
        ),
        8000,
    );
}

/// `openRandomCollectionSettings`.
fn open_random_collection_settings() {
    window::push_gui(gui_component::make(GuiRandomCollectionOptions::new()));
}

/// `exitEditMode`.
fn exit_edit_mode(state: &State) {
    collection_system_manager::exit_edit_mode(false);
    apply_settings(state);
}

/// `addSystemsToMenu`: returns `autoOptionList` (here the automatic,
/// per-genre and per-arcade-board lists), `customOptionList` (the
/// editable collections) and the dynamic collections' list.
fn add_systems_to_menu(
    menu: &Rc<RefCell<MenuComponent>>,
    data: &ManagerData,
) -> (Vec<StringList>, StringList, Option<StringList>) {
    let mut auto_option_lists = Vec::new();

    let fixed = data.auto_decls.iter().filter(|(d, _)| d.display_if_empty());
    let genres = data
        .auto_decls
        .iter()
        .filter(|(d, _)| d.r#type.is_genre_collection());
    // Batocera: an arcade board collection is offered when it has games
    let boards = data.auto_decls.iter().filter(|(d, _)| {
        matches!(d.r#type, CollectionSystemType::ArcadeSystem(_))
            && data.arcade_boards.contains(&d.theme_folder)
    });

    // add Auto Systems
    let auto_option_list = multi_list(
        tr("SELECT COLLECTIONS"),
        fixed.map(|(d, enabled)| (d.long_name.as_str(), d.name.clone(), *enabled)),
    );
    menu.borrow_mut().add_with_label(
        tr("AUTOMATIC GAME COLLECTIONS"),
        auto_option_list.clone(),
        false,
        true,
    );
    auto_option_lists.push(auto_option_list);

    for (label, decls) in [
        (tr("COLLECTIONS PER GENRE"), genres.collect::<Vec<_>>()),
        (
            tr("COLLECTIONS PER ARCADE SYSTEM"),
            boards.collect::<Vec<_>>(),
        ),
    ] {
        if decls.is_empty() {
            continue;
        }
        let list = multi_list(
            tr("SELECT COLLECTIONS"),
            decls
                .into_iter()
                .map(|(d, enabled)| (d.long_name.as_str(), d.name.clone(), *enabled)),
        );
        menu.borrow_mut()
            .add_with_label(label, list.clone(), false, true);
        auto_option_lists.push(list);
    }

    // add Custom Systems
    let custom_option_list = multi_list(
        tr("SELECT COLLECTIONS"),
        data.custom_systems
            .values()
            .filter(|it| !data.dynamic.contains(&it.decl.name))
            .map(|it| {
                (
                    it.decl.long_name.as_str(),
                    it.decl.name.clone(),
                    it.is_enabled,
                )
            }),
    );
    menu.borrow_mut().add_with_label(
        tr("CUSTOM GAME COLLECTIONS"),
        custom_option_list.clone(),
        false,
        true,
    );

    // Batocera: the dynamic collections
    let dynamic_option_list = (!data.dynamic.is_empty()).then(|| {
        let list = multi_list(
            tr("SELECT COLLECTIONS"),
            data.custom_systems
                .values()
                .filter(|it| data.dynamic.contains(&it.decl.name))
                .map(|it| {
                    (
                        it.decl.long_name.as_str(),
                        it.decl.name.clone(),
                        it.is_enabled,
                    )
                }),
        );
        menu.borrow_mut()
            .add_with_label(tr("DYNAMIC GAME COLLECTIONS"), list.clone(), false, true);
        list
    });

    (auto_option_lists, custom_option_list, dynamic_option_list)
}

/// `applySettings`.
fn apply_settings(state: &State) {
    let out_auto = string_util::vector_to_delimited_string(&state.auto_selected(), ",");
    let prev_auto = settings::get_string("CollectionSystemsAuto");
    let out_custom = string_util::vector_to_delimited_string(&state.custom_selected(), ",");
    let prev_custom = settings::get_string("CollectionSystemsCustom");
    let out_sort = state.sort_all_systems_switch.borrow().get_state();
    let prev_sort = settings::get_bool("SortAllSystems");
    let prev_show = settings::get_bool("CollectionShowSystemInfo");
    let out_show = state.toggle_system_name_in_collections.borrow().get_state();
    let prev_parenthesis = settings::get_bool("CollectionsShowParenthesisData");
    let out_parenthesis = state.toggle_parenthesis_in_collections.borrow().get_state();
    let out_sort_systems = state.sort_systems.borrow().get_selected();
    // Batocera bug fixed: a sort the list does not offer (BY MANUFACTURER,
    // the default, without system metadata) showed NO and was saved as NO
    // at every close, reloading the systems: the choice shown when the
    // menu opened is the reference
    let sort_systems_changed = out_sort_systems != state.sort_systems_shown;
    let out_group = state.group_custom_collections.borrow().get_selected();
    let group_changed = out_group != state.group_custom_collections_shown;

    // check if custom collection is still enabled for 'collection during screensaver'.
    // if not set 'collection during screensaver' to "" which renders as <DEFAULT>
    let mut enabled_collection_name = String::new();
    let selection = state
        .default_screen_saver_collection
        .borrow()
        .get_selected_objects();
    if let Some(selected_collection) = selection.first()
        && !selected_collection.is_empty()
    {
        let enabled_collections = state.custom_option_list.borrow().get_selected_objects();
        for name in &enabled_collections {
            if name == selected_collection {
                enabled_collection_name = selected_collection.clone();
                break;
            }
        }
    }

    settings::set_string("DefaultScreenSaverCollection", &enabled_collection_name);
    settings::set_bool(
        "DoublePressRemovesFromFavs",
        state.double_press_to_remove_favs.borrow().get_state(),
    );
    settings::set_bool("CollectionsShowParenthesisData", out_parenthesis);
    if sort_systems_changed {
        settings::set_string("SortSystems", &out_sort_systems);
    }
    if group_changed {
        settings::set_string("UseCustomCollectionsSystemEx", &out_group);
        if out_group.is_empty() {
            // UNTHEMED: ES's own setting groups the unthemed collections
            settings::set_bool("UseCustomCollectionsSystem", true);
        }
    }

    // the versions of a game: grouping them makes the lists again
    let group_versions = state.group_versions.borrow().get_state();
    let versions_changed = settings::get_bool(versions::GROUP) != group_versions;
    settings::set_bool(versions::GROUP, group_versions);
    settings::set_bool(versions::ASK, state.ask_version.borrow().get_state());

    // Batocera: what the system list is made of reloads the systems
    let reload_systems = save_systems_settings(state);

    let need_refresh_collection_settings = prev_auto != out_auto
        || prev_custom != out_custom
        || out_sort != prev_sort
        || prev_show != out_show
        || prev_parenthesis != out_parenthesis
        || sort_systems_changed
        || group_changed
        || versions_changed;

    if reload_systems {
        write_collection_settings(state, &out_auto, &out_custom);
        settings::save_file();
        // delete this
        delete_gui(state.id);
        actions::reload_systems();
        return;
    }

    if need_refresh_collection_settings {
        update_settings(state, &out_auto, &out_custom);
    } else {
        settings::save_file();
    }
    // delete this
    delete_gui(state.id);
}

/// Saves SYSTEMS DISPLAYED, GROUPED SYSTEMS and the switches that change
/// the system list (Batocera); returns whether the systems must be
/// reloaded.
fn save_systems_settings(state: &State) -> bool {
    let mut reload = false;

    // SYSTEMS DISPLAYED
    let displayed = state.displayed_systems.borrow().get_selected_objects();
    let hidden: Vec<String> = state
        .systems
        .iter()
        .filter(|s| !displayed.contains(s))
        .cloned()
        .collect();
    let hidden = hidden.join(";");
    if settings::get_string_or("HiddenSystems", "") != hidden {
        settings::set_string("HiddenSystems", &hidden);
        reload = true;
    }

    // GROUPED SYSTEMS
    if let Some((list, groups)) = &state.grouped_systems {
        let checked_items = list.borrow().get_selected_objects();
        for group in groups {
            // (a group is never an item of the list: its own ungroup flag
            // is cleared, as in Batocera)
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
                reload = true;
            }
        }
    }

    for (key, default, switch) in [
        (
            "HiddenSystemsShowGames",
            true,
            &state.hidden_systems_show_games,
        ),
        ("LoadEmptySystems", false, &state.load_empty_systems),
        ("HideUniqueGroups", true, &state.hide_unique_groups),
    ] {
        let value = switch.borrow().get_state();
        if settings::get_bool_or(key, default) != value {
            settings::set_bool(key, value);
            reload = true;
        }
    }

    reload
}

/// The settings `updateSettings` writes.
fn write_collection_settings(state: &State, new_auto_settings: &str, new_custom_settings: &str) {
    settings::set_string("CollectionSystemsAuto", new_auto_settings);
    settings::set_string("CollectionSystemsCustom", new_custom_settings);
    settings::set_bool(
        "SortAllSystems",
        state.sort_all_systems_switch.borrow().get_state(),
    );
    settings::set_bool(
        "CollectionShowSystemInfo",
        state.toggle_system_name_in_collections.borrow().get_state(),
    );
    settings::set_bool(
        "CollectionsShowParenthesisData",
        state.toggle_parenthesis_in_collections.borrow().get_state(),
    );
}

/// `updateSettings(newAutoSettings, newCustomSettings)`.
fn update_settings(state: &State, new_auto_settings: &str, new_custom_settings: &str) {
    write_collection_settings(state, new_auto_settings, new_custom_settings);

    settings::save_file();

    actions::refresh_collections();
}

/// What the menu asks of the collection manager and the views once the
/// settings are written. A seam: the tests record the calls.
mod actions {
    use crate::app::system_data::SystemDataRef;

    #[cfg(not(test))]
    use crate::app::collection_system_manager;
    #[cfg(not(test))]
    use crate::app::guis::gui_settings::delete_guis_above_view_controller;
    #[cfg(not(test))]
    use crate::app::system_data;
    #[cfg(not(test))]
    use crate::app::views::view_controller;
    #[cfg(not(test))]
    use crate::core::window;

    /// The rest of ES's `updateSettings`: the collections enabled again,
    /// their entries refreshed, the views rebuilt.
    #[cfg(not(test))]
    pub(super) fn refresh_collections() {
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();

        // Invalidating all collections cache after the changes
        for system in system_data::system_vector() {
            if system.is_collection() {
                for file in system.get_root_folder().get_children().iter() {
                    if file.is_collection_file_data() {
                        file.refresh_metadata();
                    }
                }
            }
        }

        view_controller::get().go_to_start();
        view_controller::get().reload_all(false);
    }

    /// `ViewController::get()->goToSystemView(system)`.
    #[cfg(not(test))]
    pub(super) fn go_to_system_view(system: &SystemDataRef) {
        view_controller::get().go_to_system_view(system);
    }

    /// `ViewController::get()->goToGameList(system)`.
    #[cfg(not(test))]
    pub(super) fn go_to_game_list(system: &SystemDataRef) {
        view_controller::get().go_to_game_list(system);
    }

    /// The end of Batocera's `createFilterCollection`: the collections
    /// enabled again, the views rebuilt, the new collection shown.
    #[cfg(not(test))]
    pub(super) fn show_new_collection(system: &SystemDataRef) {
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();
        view_controller::get().reload_all(false);
        view_controller::get().go_to_start();
        let to_view = collection_system_manager::get_system_to_view(system);
        view_controller::get().go_to_system_view(&to_view);
    }

    /// The end of Batocera's `createFilterCollection(name, true)`: the
    /// filter editor of the new collection (`filteredIndex`); leaving it
    /// populates the collection again and shows its games.
    #[cfg(not(test))]
    pub(super) fn edit_new_collection_filters(name: &str, system: &SystemDataRef) {
        use crate::app::guis::gui_gamelist_filter::GuiGamelistFilter;
        use crate::core::gui_component;

        let Some(filter) = collection_system_manager::get_collection_filter(name) else {
            return;
        };
        let mut ggf = GuiGamelistFilter::new_collection(filter);
        let system = system.clone();
        ggf.set_on_finalize(move || {
            window::render_loading_screen("", -1.0, 255);
            collection_system_manager::recreate_collection(&system);
            view_controller::get().go_to_game_list(&system);
            window::close_splash_screen();
        });
        window::push_gui(gui_component::make(ggf));
    }

    /// Batocera's `reloadSystems` (the menu's finalize): the menus closed,
    /// the view controller, the collections and the systems built again,
    /// right after the current event (the menu handling it is dropped
    /// with the others).
    #[cfg(not(test))]
    pub(super) fn reload_systems() {
        window::defer(|| {
            window::render_loading_screen("Loading...", -1.0, 255);

            view_controller::get().go_to_start();
            delete_guis_above_view_controller();
            // (the collection manager's deinit takes its views out of the
            // new view controller, as in Batocera)
            view_controller::deinit();
            view_controller::init();
            collection_system_manager::deinit();
            collection_system_manager::init();
            // ES bug fixed: no system left aborted the program (the
            // start view is the first system); the error is shown as at
            // startup, with QUIT
            if !crate::app::es_main::reload_system_config_file() {
                return;
            }

            view_controller::get().preload();
            view_controller::get().go_to_start();
            window::close_splash_screen();
        });
    }

    #[cfg(test)]
    thread_local! {
        pub(super) static CALLS: std::cell::RefCell<Vec<String>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    #[cfg(test)]
    fn record(call: String) {
        CALLS.with(|c| c.borrow_mut().push(call));
    }

    #[cfg(test)]
    pub(super) fn refresh_collections() {
        record("refresh".to_owned());
    }

    #[cfg(test)]
    pub(super) fn go_to_system_view(system: &SystemDataRef) {
        record(format!("system view {}", system.get_name()));
    }

    #[cfg(test)]
    pub(super) fn go_to_game_list(system: &SystemDataRef) {
        record(format!("game list {}", system.get_name()));
    }

    #[cfg(test)]
    pub(super) fn show_new_collection(system: &SystemDataRef) {
        record(format!("show {}", system.get_name()));
    }

    #[cfg(test)]
    pub(super) fn reload_systems() {
        record("reload systems".to_owned());
    }

    #[cfg(test)]
    pub(super) fn edit_new_collection_filters(name: &str, system: &SystemDataRef) {
        record(format!("edit filters {name} {}", system.get_name()));
    }
}

impl GuiComponent for GuiCollectionSystemsOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        if self.base.input_children(config, input) {
            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            apply_settings(&self.state);
        }

        // ES quirk: B is reported as not consumed
        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "back".to_owned(),
        ));
        prompts
    }
}

#[cfg(test)]
pub(crate) mod tests;
