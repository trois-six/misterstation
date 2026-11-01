//! The game menu (Batocera's `GuiGameOptions`, feature G-1), re-implemented
//! from its behavior: what can be done with the selected game or folder,
//! grouped as Batocera groups it (GAME, COLLECTIONS, OPTIONS), in ES's
//! menu look.
//!
//! * GAME: LAUNCH (OPEN for an image viewer system), FIND SIMILAR GAMES...
//!   (F8), DELETE GAME (full UI mode).
//! * COLLECTIONS (full UI mode, C7): add to / remove from the favorites
//!   and any enabled custom collection; DELETE COLLECTION on a custom
//!   collection's folder.
//! * OPTIONS (full UI mode): SCRAPE (G-7), ADVANCED GAME OPTIONS (the
//!   options engine, E4/E5, see [`open_configuration`]), EDIT THIS GAME'S
//!   METADATA / EDIT FOLDER METADATA.
//!
//! Entries appear only when their feature is available: the GAME MEDIA
//! viewers, save states, netplay and NFC / Zaparoo entries come with the
//! features providing them.
//!
//! Free when unused: nothing exists until a view opens the menu; opening
//! it lists the custom collections (each populated on its first
//! membership check, like Batocera) and reads `es_features.cfg` once per
//! run (the options engine's cache) when the system has emulators.
//!
//! What the entries use (`this` in Batocera: the game, its system) is
//! shared with their callbacks through `State`; `delete this` is
//! [`window::remove_gui`]. The constructor reads nothing from the views, so
//! a view may push it from its own input.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::app::custom_features::{self, Feature, Preset, SliderParams};
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::file_filter_index::FileFilterIndex;
use crate::app::file_sorts;
use crate::app::guis::gui_file_browser::FileTypes;
use crate::app::guis::gui_game_scraper::GuiGameScraper;
use crate::app::guis::gui_gamelist_options::is_dynamic_collection;
use crate::app::guis::gui_meta_data_ed::{Callback, GuiMetaDataEd};
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::meta_data::{MetaDataList, MetaDataType};
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::ui_mode_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::system_conf;
use crate::core::utils::{file_system_util, string_util, time_util};
use crate::core::{settings, window};

/// What this GUI calls on `ViewController` and `CollectionSystemManager`;
/// the unit tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::collection_system_manager;
    use crate::app::file_data::{FileChangeType, FileDataRef};
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
    use crate::app::views::view_controller;
    use crate::core::math::Vec3;
    use crate::core::renderer;

    /// `ViewController::get()->getGameListView(system)`.
    pub fn game_list_view(system: &SystemDataRef) -> IGameListViewRef {
        view_controller::get().get_game_list_view(system)
    }

    /// `ViewController::get()->onFileChanged(file, change)`.
    pub fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
        view_controller::get().on_file_changed(file, change);
    }

    /// `ViewController::get()->launch(game)`.
    pub fn launch(game: &FileDataRef) {
        let center = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        view_controller::get().launch(game, center);
    }

    /// `ViewController::get()->goToGameList(system)`.
    pub fn go_to_game_list(system: &SystemDataRef) {
        view_controller::get().go_to_game_list(system);
    }

    /// The custom collections (`getCustomCollectionSystems()`, custom
    /// declarations only): name and `isEnabled`.
    pub fn custom_collections() -> Vec<(String, bool)> {
        collection_system_manager::get_custom_collection_systems()
            .into_iter()
            .filter(|(_, d)| d.decl.is_custom)
            .map(|(name, d)| (name, d.is_enabled))
            .collect()
    }

    /// `CollectionSystemManager::get()->isCustomCollection(name)`.
    pub fn is_custom_collection(name: &str) -> bool {
        collection_system_manager::is_custom_collection(name)
    }

    /// `CollectionSystemManager::get()->inInCustomCollection(file, name)`.
    pub fn is_in_custom_collection(file: &FileDataRef, name: &str) -> bool {
        collection_system_manager::is_in_custom_collection(file, name)
    }

    /// `CollectionSystemManager::get()->getCustomCollectionsBundle()`.
    pub fn custom_collections_bundle() -> Option<SystemDataRef> {
        collection_system_manager::get_custom_collections_bundle()
    }

    /// `CollectionSystemManager::get()->refreshCollectionSystems(file)`.
    pub fn refresh_collection_systems(file: &FileDataRef) {
        collection_system_manager::refresh_collection_systems(file);
    }

    /// `CollectionSystemManager::get()->deleteCollectionFiles(file)`.
    pub fn delete_collection_files(file: &FileDataRef) {
        collection_system_manager::delete_collection_files(file);
    }

    /// `CollectionSystemManager::get()->isEditing()`.
    pub fn is_editing() -> bool {
        collection_system_manager::is_editing()
    }

    /// `CollectionSystemManager::get()->getEditingCollection()`.
    pub fn get_editing_collection() -> String {
        collection_system_manager::get_editing_collection()
    }

    /// `CollectionSystemManager::get()->setEditMode(name, quiet)`.
    pub fn set_edit_mode(name: &str) {
        collection_system_manager::set_edit_mode(name, true);
    }

    /// `CollectionSystemManager::get()->exitEditMode(quiet)`.
    pub fn exit_edit_mode() {
        collection_system_manager::exit_edit_mode(true);
    }

    /// `CollectionSystemManager::get()->toggleGameInCollection(file)`.
    pub fn toggle_game_in_collection(file: &FileDataRef) {
        collection_system_manager::toggle_game_in_collection(file);
    }

    /// `CollectionSystemManager::get()->deleteCustomCollection(name)`.
    pub fn delete_custom_collection(name: &str) -> bool {
        collection_system_manager::delete_custom_collection(name)
    }

    /// What Batocera does after deleting a collection:
    /// `loadEnabledListFromSettings`, `updateSystemsList`, `goToStart`,
    /// `reloadAll`.
    pub fn reload_collections() {
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();
        let vc = view_controller::get();
        vc.go_to_start();
        vc.reload_all(false);
    }
}
#[cfg(test)]
use tests::ext;

/// `_("ADD TO %s")` / `_("REMOVE FROM %s")`.
fn toggle_label(remove: bool, collection: &str) -> String {
    format!(
        "{} {}",
        if remove { "REMOVE FROM" } else { "ADD TO" },
        string_util::to_upper(collection)
    )
}

/// Whether the system is shown in MiSTer mode: a `<mister>` spec and the
/// MiSTer framebuffer driver (one `stat`, as the launch checks it).
fn is_mister_mode(system: &SystemDataRef) -> bool {
    system.get_mister_spec().is_some() && crate::app::mister::framebuffer::is_mister()
}

/// `game->getMetadata().importScrappedMetadata(result.mdl)` (merge only):
/// the scraped values replace the game's, except its own flags (favorite,
/// hidden, kid game), its tags, the statistics (but the scraper's game
/// id) and the media the result has none of.
fn import_scraped_metadata(metadata: &mut MetaDataList, result: &MetaDataList) {
    let keep = |key: &str| matches!(key, "favorite" | "hidden" | "kidgame" | "tags");
    for decl in result.get_mdd() {
        if decl.is_statistic || keep(decl.key) {
            continue;
        }
        let value = result.get(decl.key);
        if decl.r#type == MetaDataType::MdPath && value.is_empty() {
            continue;
        }
        metadata.set(decl.key, value.to_owned());
    }
    for (decl, value) in result.sparse_values() {
        if (decl.is_statistic && decl.key != "id") || keep(decl.key) {
            continue;
        }
        metadata.set(decl.key, value.to_owned());
    }
}

/// Toggles the favorite flag of a game from the menu (Batocera's
/// `toggleGameInCollection(game, "Favorites")`: no double press, a toast).
fn toggle_favorite(game: &FileDataRef) {
    let source = game.get_source_file_data();
    let system = source.get_system();
    system.get_index().borrow_mut().remove_from_index(&source);
    let adding = source.metadata.borrow().get("favorite") != "true";
    source
        .metadata
        .borrow_mut()
        .set("favorite", if adding { "true" } else { "false" });
    system.get_index().borrow_mut().add_to_index(&source);

    system.on_meta_data_save_point();
    crate::app::gamelist::save_to_gamelist_recovery(&source);
    ext::refresh_collection_systems(&source);
    ext::on_file_changed(&source, FileChangeType::FileMetadataChanged);

    let name = string_util::remove_parenthesis(&source.get_name());
    window::display_notification_message(
        &if adding {
            format!("Added '{name}' to 'FAVORITES'")
        } else {
            format!("Removed '{name}' from 'FAVORITES'")
        },
        4000,
    );
}

/// Adds a game to, or removes it from, the custom collection `name`
/// (Batocera's `toggleGameInCollection(game, name)`).
///
/// Through ES's edit mode, which does the bookkeeping (collection entry,
/// filter indexes, bundle, sort, folder description, saving): the
/// collection is edited quietly for this one toggle, then the previous
/// edit mode comes back (leaving it saves the collection file). Runs after
/// the current event, as ES's toggle does. The double press ES may ask
/// for before a removal is not asked from a menu entry.
fn toggle_in_custom_collection(game: &FileDataRef, name: &str) {
    let game = game.get_source_file_data();
    let name = name.to_owned();
    window::defer(move || {
        let previous = ext::is_editing().then(ext::get_editing_collection);
        let double_press = settings::get_bool("DoublePressRemovesFromFavs");
        settings::set_bool("DoublePressRemovesFromFavs", false);
        ext::set_edit_mode(&name);
        // the toggle itself runs next (deferred by the manager)
        ext::toggle_game_in_collection(&game);
        window::defer(move || {
            settings::set_bool("DoublePressRemovesFromFavs", double_press);
            match previous {
                Some(previous) if previous == name => {}
                Some(previous) => {
                    // saves the collection toggled
                    ext::exit_edit_mode();
                    ext::set_edit_mode(&previous);
                }
                None => ext::exit_edit_mode(),
            }
        });
    });
}

/// `GuiGameOptions::deleteGame(file)`: deletes the game's file(s) and its
/// collection entries, then drops it from its list (ES's deletion, with
/// ES's shared media check).
pub fn delete_game(file: &FileDataRef) {
    if file.get_type() != FileType::Game {
        return;
    }

    let source_file = file.get_source_file_data();

    let mut sys = source_file.get_system();
    if sys.is_group_child_system() {
        sys = sys.get_parent_group_system();
    }

    ext::delete_collection_files(&source_file);
    ext::game_list_view(&sys)
        .borrow_mut()
        .remove(&source_file, true, true);
}

/// The most entries FIND SIMILAR GAMES lists (the most relevant first).
pub const MAX_SIMILAR_GAMES: usize = 100;

/// FIND SIMILAR GAMES (F8): the displayed games of every game system
/// similar to `name` (Batocera's relevance search), most relevant first,
/// then by name.
pub fn find_similar_games(name: &str) -> Vec<FileDataRef> {
    let mut index = FileFilterIndex::new();
    index.set_text_filter(name, true);

    let mut files = Vec::new();
    let mut scores = Vec::new();
    for system in system_data::system_vector() {
        if system.is_collection() || !system.is_game_system() {
            continue;
        }
        for game in system
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask(), true)
        {
            let score = index.show_file_score(&game);
            if score > 0 {
                files.push(game);
                scores.push(score);
            }
        }
    }

    file_sorts::sort_by_relevance(&mut files, &scores, &file_sorts::get_sort_type(0));
    files.truncate(MAX_SIMILAR_GAMES);
    files
}

/// Opens the list of the games similar to `game`; picking one shows it
/// in its system's game list.
fn open_similar_games(game: &FileDataRef) {
    let files = find_similar_games(&game.get_name());
    if files.is_empty() {
        window::push_gui(gui_component::make(GuiMsgBox::new("NO GAMES FOUND")));
        return;
    }

    let mut gui = GuiSettings::new("FIND SIMILAR GAMES...");
    gui.set_subtitle(&game.get_name());
    for file in files {
        let label = format!(
            "{} [{}]",
            file.get_name(),
            string_util::to_upper(&file.get_system_name())
        );
        let target = file.clone();
        gui.add_entry(
            &label,
            false,
            Some(Rc::new(move || {
                let target = target.clone();
                gui_settings::delete_guis_above_view_controller();
                window::defer(move || {
                    let system = target.get_system();
                    ext::go_to_game_list(&system);
                    ext::game_list_view(&system)
                        .borrow_mut()
                        .set_cursor(&target, true);
                });
            })),
            false,
            false,
        );
    }
    window::push_gui(gui_component::make(gui));
}

// ---------------------------------------------------------------------------
// ADVANCED GAME OPTIONS / ADVANCED SYSTEM OPTIONS (options engine, E5)
// ---------------------------------------------------------------------------

/// Whether a system has options to show: an emulator or core to choose,
/// or options in `es_features.cfg` for one of its emulators
/// (`hasFeatures() || hasEmulatorSelection()`).
pub fn has_configuration(system: &SystemDataRef) -> bool {
    if system.has_emulator_selection() {
        return true;
    }
    if system.get_emulators().is_empty() {
        return false;
    }
    let Some(catalog) = custom_features::get() else {
        return false;
    };
    system.get_emulators().iter().any(|emulator| {
        let cores: Vec<&str> = emulator.cores.iter().map(|c| c.name.as_str()).collect();
        catalog.has_features(system.get_name(), &emulator.name, &cores)
    })
}

/// The choices of the EMULATOR row: `(label, "emulator/core")`, AUTO
/// first (Batocera's list: one entry per core, the emulator alone when it
/// has no core or a core of its name).
pub fn emulator_choices(system: &SystemDataRef) -> Vec<(String, String)> {
    let mut choices = vec![("AUTO".to_owned(), String::new())];
    for emul in system.get_emulators() {
        if emul.cores.is_empty() {
            choices.push((emul.name.clone(), emul.name.clone()));
            continue;
        }
        for core in &emul.cores {
            let value = format!("{}/{}", emul.name, core.name);
            if emul.name == core.name {
                choices.push((emul.name.clone(), value));
            } else {
                choices.push((
                    format!("{}: {}", emul.name, core.name.replace('_', " ")),
                    value,
                ));
            }
        }
    }
    choices
}

/// Adds the editor of one option (`GuiMenu::addFeatureItem`), bound to
/// the `system_conf` key of `config_name`.
pub fn add_feature_item(settings: &mut GuiSettings, feat: &Feature, config_name: &str) {
    let kind = feat.kind();
    if kind == Preset::Hidden {
        return;
    }

    let storage_name = custom_features::storage_name(config_name, &feat.value);

    let browser = match kind {
        Preset::Input | Preset::Password => {
            settings.add_input_text_config_row(
                &feat.name,
                &storage_name,
                kind == Preset::Password,
                false,
                None,
            );
            return;
        }
        Preset::Image => Some(FileTypes::IMAGES),
        Preset::Video => Some(FileTypes::VIDEO),
        Preset::Folder => Some(FileTypes::DIRECTORY),
        Preset::Document => Some(FileTypes::MANUALS),
        Preset::Files => Some(FileTypes::FILES),
        _ => None,
    };
    if let Some(types) = browser {
        settings.add_file_browser(&feat.name, &storage_name, types, false);
        return;
    }

    let stored_value = system_conf::get(&storage_name);
    let inherited_value = custom_features::inherited_value(&storage_name, &stored_value);

    let mut description = feat.description.clone();
    if !inherited_value.is_empty() {
        let current = format!("Current setting : {}", feat.display_value(&inherited_value));
        description = if description.is_empty() {
            current
        } else {
            description + "\n" + &current
        };
    }

    match kind {
        Preset::Switch | Preset::SwitchOn | Preset::SwitchOff => {
            let (on, _) = kind.switch_state(&stored_value).unwrap_or_default();
            let switch = gui_component::make(SwitchComponent::new(on));
            add_labelled(settings, &feat.name, &description, switch.clone());
            settings.add_save_func(move || {
                let value = kind
                    .switch_value(switch.borrow().get_state(), false)
                    .unwrap_or_default();
                system_conf::set(&storage_name, value);
            });
        }
        Preset::SwitchAuto => {
            // a three-state switch: AUTO, ON, OFF
            settings.add_option_list(
                &feat.name,
                &description,
                &[("AUTO", ""), ("ON", "1"), ("OFF", "0")],
                &storage_name,
                false,
                None,
            );
        }
        Preset::Slider | Preset::SliderAuto => {
            let params = feat.slider().expect("a slider preset");
            let slider = gui_component::make(SliderComponent::new(
                params.from,
                params.to,
                params.step,
                &params.suffix,
            ));
            let initial = params.value_of(&stored_value).unwrap_or(params.from);
            slider.borrow_mut().set_value(initial);
            add_labelled(settings, &feat.name, &description, slider.clone());
            settings.add_save_func(move || {
                let value = slider.borrow().get_value();
                // lean: an untouched slider stores nothing (Batocera
                // writes its value at every close)
                if value != initial {
                    system_conf::set(&storage_name, &SliderParams::stored(value));
                }
            });
        }
        _ => {
            let mut values = vec![("AUTO".to_owned(), String::new())];
            for choice in feat.available_choices() {
                values.push((choice.name.clone(), choice.value.clone()));
            }
            let values: Vec<(&str, &str)> = values
                .iter()
                .map(|(n, v)| (n.as_str(), v.as_str()))
                .collect();
            settings.add_option_list(
                &feat.name,
                &description,
                &values,
                &storage_name,
                false,
                None,
            );
        }
    }
}

/// `addWithDescription` when there is a description, `addWithLabel`
/// otherwise.
fn add_labelled(
    settings: &mut GuiSettings,
    title: &str,
    description: &str,
    comp: crate::core::gui_component::ComponentRef,
) {
    if description.is_empty() {
        settings.add_with_label(title, comp);
    } else {
        settings.add_with_description(title, description, Some(comp), None, false, false);
    }
}

/// `getFeatureMenuDescription`: the options of a submenu that are set.
fn feature_menu_description(config_name: &str, items: &[&Feature]) -> String {
    let mut description = String::new();
    for item in items {
        let stored = system_conf::get(&custom_features::storage_name(config_name, &item.value));
        if stored.is_empty() {
            continue;
        }
        let text = format!("{} : {}", item.name, item.display_value(&stored));
        if !description.is_empty() {
            description.push('\n');
        }
        description += &text;
    }
    description
}

/// `GuiMenu::addFeatures`: the options, grouped by `group` (group names
/// in order, ungrouped first), options of a `submenu` behind one entry.
pub fn add_features(settings: &mut GuiSettings, features: &[&Feature], config_name: &str) {
    let mut groups: BTreeMap<&str, Vec<&Feature>> = BTreeMap::new();
    for feat in features {
        groups.entry(feat.group.as_str()).or_default().push(feat);
    }

    for (group, items) in groups {
        settings.remove_last_row_if_group();
        if !group.is_empty() {
            settings.add_group(group);
        }

        let mut processed: Vec<&str> = Vec::new();
        for feat in &items {
            if feat.submenu.is_empty() {
                add_feature_item(settings, feat, config_name);
                continue;
            }
            if processed.contains(&feat.submenu.as_str()) {
                continue;
            }
            processed.push(&feat.submenu);

            let sub: Vec<Feature> = features
                .iter()
                .filter(|x| x.kind() != Preset::Hidden && x.submenu == feat.submenu)
                .map(|x| (*x).clone())
                .collect();
            if sub.is_empty() {
                continue;
            }
            let refs: Vec<&Feature> = sub.iter().collect();
            let description = feature_menu_description(config_name, &refs);
            let title = feat.submenu.clone();
            let config_name = config_name.to_owned();
            settings.add_with_description(
                &string_util::to_upper(&feat.submenu),
                &description,
                Some(make_arrow()),
                Some(Rc::new(move || {
                    let mut group_settings = GuiSettings::new(&title);
                    for feat in &sub {
                        add_feature_item(&mut group_settings, feat, &config_name);
                    }
                    window::push_gui(gui_component::make(group_settings));
                })),
                false,
                false,
            );
        }
    }
}

/// `GuiMenu::popSpecificConfigurationGui`: the options of a game
/// (`game`, config `<system>["<rom>"]`, ADVANCED GAME OPTIONS) or of a
/// system (config `<system>`, ADVANCED SYSTEM OPTIONS): the emulator and
/// core, then the options `es_features.cfg` declares for them that are
/// available and offered in the current mode (no RetroArch option in
/// MiSTer mode, MGL options only there).
pub fn open_configuration(
    title: &str,
    config_name: &str,
    system: &SystemDataRef,
    game: Option<&FileDataRef>,
) {
    window::push_gui(gui_component::make(configuration_gui(
        title,
        config_name,
        system,
        game,
    )));
}

/// The menu [`open_configuration`] pushes.
pub fn configuration_gui(
    title: &str,
    config_name: &str,
    system: &SystemDataRef,
    game: Option<&FileDataRef>,
) -> GuiSettings {
    let mut gui = GuiSettings::new(title);
    if game.is_some() {
        gui.set_subtitle(system.get_full_name());
    }

    let (emulator, core) = match game {
        Some(game) => (game.get_emulator(true), game.get_core(true)),
        None => (system.get_emulator(true), system.get_core(true)),
    };

    if system.has_emulator_selection() {
        let (stored_emulator, stored_core) = match game {
            Some(game) => (game.get_emulator(false), game.get_core(false)),
            None => (system.get_emulator(false), system.get_core(false)),
        };
        let choices = emulator_choices(system);
        let current = if stored_emulator.is_empty() {
            String::new()
        } else if system
            .get_emulators()
            .iter()
            .any(|e| e.name == stored_emulator && e.cores.is_empty())
        {
            stored_emulator.clone()
        } else {
            format!("{stored_emulator}/{stored_core}")
        };
        let shown = choices
            .iter()
            .find(|(_, v)| *v == current)
            .map_or("AUTO", |(n, _)| n.as_str())
            .to_owned();

        let theme = menu_theme();
        let mut row = ComponentListRow::new();
        row.add_element(
            gui_component::make(TextComponent::with_text(
                "EMULATOR",
                theme.text_font(),
                theme.text_color,
                Alignment::Left,
            )),
            true,
            true,
        );
        row.add_element(
            gui_component::make(TextComponent::with_text(
                &string_util::to_upper(&shown),
                theme.text_font(),
                theme.text_color,
                Alignment::Right,
            )),
            false,
            true,
        );
        row.add_element(make_arrow(), false, true);

        let id = gui.id();
        let title = title.to_owned();
        let config_name = config_name.to_owned();
        let system = system.clone();
        let game = game.cloned();
        row.make_accept_input_handler(move || {
            let mut chooser = GuiSettings::new("EMULATOR");
            for (label, value) in &choices {
                let (title, config_name, system, game) = (
                    title.clone(),
                    config_name.clone(),
                    system.clone(),
                    game.clone(),
                );
                let value = value.clone();
                chooser.add_entry(
                    &string_util::to_upper(label),
                    false,
                    Some(Rc::new(move || {
                        let mut parts = value.splitn(2, '/');
                        let new_emul = parts.next().unwrap_or("");
                        let new_core = parts.next().unwrap_or("");
                        match &game {
                            Some(game) => {
                                game.set_emulator(new_emul);
                                game.set_core(new_core);
                            }
                            None => {
                                system_conf::set(&format!("{config_name}.emulator"), new_emul);
                                system_conf::set(&format!("{config_name}.core"), new_core);
                            }
                        }
                        // the chooser and the options it changes are replaced
                        // by the options of the new emulator
                        if let Some(top) = window::peek_gui_id() {
                            window::remove_gui(top);
                        }
                        gui_settings::delete_gui(id);
                        open_configuration(&title, &config_name, &system, game.as_ref());
                    })),
                    false,
                    false,
                );
            }
            window::push_gui(gui_component::make(chooser));
        });
        gui.add_row(&row);
    }

    if let Some(catalog) = custom_features::get() {
        let mister = is_mister_mode(system);
        let features: Vec<&Feature> = catalog
            .features_for(system.get_name(), &emulator, &core)
            .into_iter()
            .filter(|f| f.is_available() && f.is_offered(mister))
            .collect();
        add_features(&mut gui, &features, config_name);
    }

    gui
}

// ---------------------------------------------------------------------------
// GuiGameOptions
// ---------------------------------------------------------------------------

/// The members the entries reach through `this`.
struct State {
    id: ComponentId,
    game: FileDataRef,
    system: SystemDataRef,
}

impl State {
    /// `close`.
    fn close(&self) {
        window::remove_gui(self.id);
    }

    /// The custom collection a folder of a collection stands for
    /// (`getCustomCollectionName`).
    fn get_custom_collection_name(&self) -> String {
        let editing_system = self.system.get_name().to_owned();
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == editing_system) {
            if self.game.get_type() == FileType::Folder {
                return self.game.get_name();
            }
            return self.game.get_system().get_name().to_owned();
        }
        editing_system
    }

    /// `deleteCollection`.
    fn delete_collection(self: &Rc<Self>) {
        let name = self.get_custom_collection_name();
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == name) {
            return;
        }

        let id = self.id;
        let no_id = self.id;
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            "ARE YOU SURE YOU WANT TO DELETE THIS ITEM?",
            "YES",
            Some(Rc::new(move || {
                if ext::delete_custom_collection(&name) {
                    window::defer(ext::reload_collections);
                }
                window::remove_gui(id);
            })),
            "NO",
            Some(Rc::new(move || window::remove_gui(no_id))),
            "",
            None,
        )));
    }

    /// `openMetaDataEd`.
    fn open_meta_data_ed(&self) {
        // open metadata editor
        // get the FileData that hosts the original metadata
        let file = self.game.get_source_file_data();
        let p = ScraperSearchParams {
            game: file.clone(),
            system: file.get_system(),
            name_override: String::new(),
        };

        let delete_btn_func: Option<Callback> = if file.get_type() == FileType::Game {
            let source = file.clone();
            Some(Rc::new(move || delete_game(&source)))
        } else {
            None
        };

        let saved = file.clone();
        let save_callback: Callback =
            Rc::new(move || ext::on_file_changed(&saved, FileChangeType::FileMetadataChanged));

        let mdd = file.metadata.borrow().get_mdd();
        window::push_gui(gui_component::make(GuiMetaDataEd::new(
            &file,
            mdd,
            p,
            &file_system_util::get_file_name(file.get_path()),
            Some(save_callback),
            delete_btn_func,
        )));

        self.close();
    }

    /// SCRAPE (G-7): scrapes the game and merges the result at once.
    fn scrape(&self) {
        let game = self.game.get_source_file_data();
        let params = ScraperSearchParams {
            game: game.clone(),
            system: game.get_system(),
            name_override: String::new(),
        };

        let scraped = game.clone();
        let scr = GuiGameScraper::new(
            params,
            Rc::new(move |result: &ScraperSearchResult| {
                let system = scraped.get_system();
                system.get_index().borrow_mut().remove_from_index(&scraped);
                {
                    let mut metadata = scraped.metadata.borrow_mut();
                    import_scraped_metadata(&mut metadata, &result.mdl);
                    metadata.set_scrape_date(&settings::get_string("Scraper"), time_util::now());
                }
                scraped.detect_language_and_region(true);
                system.get_index().borrow_mut().add_to_index(&scraped);

                system.on_meta_data_save_point();
                crate::app::gamelist::save_to_gamelist_recovery(&scraped);
                ext::refresh_collection_systems(&scraped);
                ext::on_file_changed(&scraped, FileChangeType::FileMetadataChanged);
            }),
        );

        window::push_gui(gui_component::make(scr));

        self.close();
    }

    /// ADVANCED GAME OPTIONS (`GuiMenu::popGameConfigurationGui`).
    fn open_game_configuration(&self) {
        let source = self.game.get_source_file_data();
        open_configuration(
            &self.game.get_name(),
            &source.get_configuration_name(),
            &source.get_system(),
            Some(&source),
        );
        self.close();
    }
}

/// Batocera's `class GuiGameOptions`.
pub struct GuiGameOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    has_advanced_game_options: bool,

    state: Rc<State>,
}

impl GuiGameOptions {
    /// `GuiGameOptions(window, game)`.
    pub fn new(game: &FileDataRef) -> Self {
        let mut base = GuiComponentBase::new();
        let system = game.get_system();
        let state = Rc::new(State {
            id: base.id(),
            game: game.clone(),
            system: system.clone(),
        });

        // the game's name as title (Batocera shows its marquee instead
        // when there is one: a restyle, ES's look is kept)
        let menu = gui_component::make(MenuComponent::new(&game.get_name()));
        base.add_child(menu.clone());

        let full = ui_mode_controller::is_ui_mode_full();
        let source = game.get_source_file_data();
        let is_image_viewer = source.get_system().is_image_viewer();

        let entry = |label: &str, func: Rc<dyn Fn()>| {
            menu.borrow_mut()
                .add_entry(label, false, Some(func), false, false, "", true);
        };

        if game.get_type() == FileType::Game {
            menu.borrow_mut().add_group("GAME", false, true);

            let (s, g) = (state.clone(), game.clone());
            entry(
                if is_image_viewer { "OPEN" } else { "LAUNCH" },
                Rc::new(move || {
                    let g = g.clone();
                    s.close();
                    window::defer(move || ext::launch(&g));
                }),
            );

            if !is_image_viewer {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    "FIND SIMILAR GAMES...",
                    Rc::new(move || {
                        s.close();
                        open_similar_games(&g);
                    }),
                );
            }

            if full {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    if is_image_viewer {
                        "DELETE ITEM"
                    } else {
                        "DELETE GAME"
                    },
                    Rc::new(move || {
                        let (s, g) = (s.clone(), g.clone());
                        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                            "THIS WILL DELETE THE ACTUAL GAME FILE(S)!\nARE YOU SURE?",
                            "YES",
                            Some(Rc::new(move || {
                                delete_game(&g);
                                s.close();
                            })),
                            "NO",
                            None,
                            "",
                            None,
                        )));
                    }),
                );
            }
        }

        let is_custom_collection = system.is_collection()
            && game.get_type() == FileType::Folder
            && ext::is_custom_collection(system.get_name());
        let is_appendable_to_collection = game.get_type() == FileType::Game
            && (system.is_game_system() || system.is_group_system());

        if full {
            if is_custom_collection || is_appendable_to_collection {
                menu.borrow_mut().add_group("COLLECTIONS", false, true);
            }

            if is_appendable_to_collection {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    &toggle_label(game.is_favorite(), "FAVORITES"),
                    Rc::new(move || {
                        toggle_favorite(&g);
                        s.close();
                    }),
                );

                // the static custom collections that are enabled, with
                // whether the game is in each
                let collections: Vec<(String, bool)> = ext::custom_collections()
                    .into_iter()
                    .filter(|(name, enabled)| *enabled && !is_dynamic_collection(name))
                    .map(|(name, _)| {
                        let present = ext::is_in_custom_collection(game, &name);
                        (name, present)
                    })
                    .collect();
                let add_to_collection_count = collections.iter().filter(|(_, p)| !p).count();

                if add_to_collection_count > 1 {
                    let (s, g) = (state.clone(), game.clone());
                    let candidates: Vec<String> = collections
                        .iter()
                        .filter(|(_, present)| !present)
                        .map(|(name, _)| name.clone())
                        .collect();
                    entry(
                        "ADD TO CUSTOM COLLECTION...",
                        Rc::new(move || {
                            let mut popup = GuiSettings::new("ADD TO CUSTOM COLLECTION...");
                            let popup_id = popup.id();
                            for name in &candidates {
                                let (s, g, name) = (s.clone(), g.clone(), name.clone());
                                popup.add_entry(
                                    &string_util::to_upper(&name),
                                    false,
                                    Some(Rc::new(move || {
                                        toggle_in_custom_collection(&g, &name);
                                        window::remove_gui(popup_id);
                                        s.close();
                                    })),
                                    false,
                                    false,
                                );
                            }
                            window::push_gui(gui_component::make(popup));
                        }),
                    );
                }

                for (name, exists) in &collections {
                    if !exists && add_to_collection_count > 1 {
                        continue;
                    }
                    let (s, g, n) = (state.clone(), game.clone(), name.clone());
                    entry(
                        &toggle_label(*exists, name),
                        Rc::new(move || {
                            toggle_in_custom_collection(&g, &n);
                            s.close();
                        }),
                    );
                }
            }

            if is_custom_collection {
                let s = state.clone();
                entry("DELETE COLLECTION", Rc::new(move || s.delete_collection()));
            }
        }

        let from_placeholder = game.is_place_holder()
            || is_image_viewer
            || (game.get_type() == FileType::Folder && system.is_collection());

        let mut has_advanced_game_options = false;
        if !from_placeholder && !is_custom_collection && full {
            menu.borrow_mut().add_group("OPTIONS", false, true);

            let s = state.clone();
            entry("SCRAPE", Rc::new(move || s.scrape()));

            if game.get_type() != FileType::Folder && has_configuration(&source.get_system()) {
                has_advanced_game_options = true;
                let s = state.clone();
                entry(
                    "ADVANCED GAME OPTIONS",
                    Rc::new(move || s.open_game_configuration()),
                );
            }

            let s = state.clone();
            entry(
                if game.get_type() == FileType::Folder {
                    "EDIT FOLDER METADATA"
                } else {
                    "EDIT THIS GAME'S METADATA"
                },
                Rc::new(move || s.open_meta_data_ed()),
            );
        }

        let mut gui = Self {
            base,
            menu,
            has_advanced_game_options,
            state,
        };

        // center the menu (ES's option menus)
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let menu_size = gui.menu.borrow().get_size();
        gui.menu.borrow_mut().set_position(
            (renderer::get_screen_width() as f32 - menu_size.x) / 2.0,
            (renderer::get_screen_height() as f32 - menu_size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mHasAdvancedGameOptions`.
    pub fn has_advanced_game_options(&self) -> bool {
        self.has_advanced_game_options
    }
}

impl GuiComponent for GuiGameOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if (config.is_mapped_to("b", input) || config.is_mapped_to("select", input))
            && input.value != 0
        {
            self.state.close();
            return true;
        }

        if self.has_advanced_game_options && config.is_mapped_to("x", input) && input.value != 0 {
            self.state.open_game_configuration();
            return true;
        }

        self.menu.borrow_mut().input(config, input)
    }

    fn get_help_style(&mut self) -> HelpStyle {
        let mut style = HelpStyle::new();
        style.apply_theme(&self.state.system.get_theme(), "system");
        style
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push(("b".to_owned(), "close".to_owned()));
        if self.has_advanced_game_options {
            prompts.push(("x".to_owned(), "advanced game options".to_owned()));
        }
        prompts
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture};
    use crate::app::meta_data::GameMetadata;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
    use crate::core::gui_component::{BasicComponent, ComponentRef};

    /// The label of a row's first element (a text or a label with a
    /// description).
    pub(crate) fn entry_text(c: &ComponentRef) -> String {
        let c = c.borrow();
        if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
            return t.text().to_owned();
        }
        c.as_any()
            .downcast_ref::<MultiLineMenuEntry>()
            .map(|m| m.get_text().to_owned())
            .unwrap_or_default()
    }

    /// The description of a row's first element, if it has one.
    pub(crate) fn entry_description(c: &ComponentRef) -> String {
        c.borrow()
            .as_any()
            .downcast_ref::<MultiLineMenuEntry>()
            .map(|m| m.get_description().to_owned())
            .unwrap_or_default()
    }

    /// The first element of row `i` of `menu`.
    pub(crate) fn first_element(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> ComponentRef {
        let menu = menu.borrow();
        let list = menu.list().borrow();
        list.ilist().entries[i].data.elements[0].component.clone()
    }

    /// The fakes of the `ext` module: the shared gamelist fakes, plus
    /// custom collections and launches, logged.
    pub(crate) mod ext {
        use std::cell::RefCell;

        use crate::app::file_data::{FileChangeType, FileDataRef};
        pub use crate::app::guis::test_util::ext::{
            custom_collections_bundle, delete_collection_files, exit_edit_mode, game_list_view,
            get_editing_collection, is_custom_collection, is_editing, log,
            refresh_collection_systems, set_edit_mode,
        };
        use crate::app::system_data::SystemDataRef;

        thread_local! {
            /// name, enabled, members (file names)
            static COLLECTIONS: RefCell<Vec<(String, bool, Vec<String>)>> =
                const { RefCell::new(Vec::new()) };
        }

        pub fn set_custom_collections(list: &[(&str, bool, &[&str])]) {
            COLLECTIONS.with(|c| {
                *c.borrow_mut() = list
                    .iter()
                    .map(|(n, e, m)| {
                        (
                            (*n).to_owned(),
                            *e,
                            m.iter().map(|s| (*s).to_owned()).collect(),
                        )
                    })
                    .collect();
            });
        }

        pub fn custom_collections() -> Vec<(String, bool)> {
            COLLECTIONS.with(|c| c.borrow().iter().map(|(n, e, _)| (n.clone(), *e)).collect())
        }

        pub fn is_in_custom_collection(file: &FileDataRef, name: &str) -> bool {
            COLLECTIONS.with(|c| {
                c.borrow()
                    .iter()
                    .any(|(n, _, m)| n == name && m.contains(&file.get_name()))
            })
        }

        pub fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
            log(format!("changed {} {change:?}", file.get_name()));
        }

        pub fn launch(game: &FileDataRef) {
            log(format!("launch {}", game.get_name()));
        }

        pub fn go_to_game_list(system: &SystemDataRef) {
            log(format!("go to {}", system.get_name()));
        }

        pub fn toggle_game_in_collection(file: &FileDataRef) {
            log(format!("toggle {}", file.get_name()));
        }

        pub fn delete_custom_collection(name: &str) -> bool {
            log(format!("delete collection {name}"));
            true
        }

        pub fn reload_collections() {
            log("reload collections".to_owned());
        }
    }

    use crate::app::guis::test_util::ext as fake;

    fn labels(gui: &Rc<RefCell<GuiGameOptions>>) -> Vec<String> {
        let gui = gui.borrow();
        let menu = gui.menu().borrow();
        let list = menu.list().borrow();
        list.ilist()
            .entries
            .iter()
            .map(|e| entry_text(&e.data.elements[0].component))
            .collect()
    }

    fn open(game: &FileDataRef) -> Rc<RefCell<GuiGameOptions>> {
        // the ViewController's place
        if window::get_gui_stack_size() == 0 {
            window::push_gui(gui_component::make(BasicComponent::default()));
        }
        let gui = gui_component::make(GuiGameOptions::new(game));
        window::push_gui(gui.clone());
        gui
    }

    fn nes(fx: &Fixture) -> SystemDataRef {
        let system = fx.system("nes", &[], &["Zelda.nes", "Contra.nes", "sub/Metroid.nes"]);
        crate::app::system_data::with_system_vector(|v| v.push(system.clone()));
        system
    }

    fn select(cfg: &InputConfig, gui: &Rc<RefCell<GuiGameOptions>>, label: &str) {
        let i = labels(gui).iter().position(|l| l == label).unwrap();
        for _ in 0..i {
            test_util::press(cfg, DOWN);
        }
        test_util::press(cfg, A);
        window::flush_deferred();
    }

    #[test]
    fn rows_of_a_game() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        ext::set_custom_collections(&[]);
        let gui = open(&zelda);
        assert_eq!(
            gui.borrow().menu().borrow().title().borrow().text(),
            "ZELDA"
        );
        assert_eq!(
            labels(&gui),
            [
                "LAUNCH",
                "FIND SIMILAR GAMES...",
                "DELETE GAME",
                "ADD TO FAVORITES",
                "SCRAPE",
                "EDIT THIS GAME'S METADATA"
            ]
        );
        assert!(!gui.borrow().has_advanced_game_options());
        let prompts = gui.borrow_mut().get_help_prompts();
        assert_eq!(prompts.last(), Some(&("b".to_owned(), "close".to_owned())));

        // a folder
        let sub = test_util::child(system.get_root_folder(), "sub");
        let gui = open(&sub);
        assert_eq!(labels(&gui), ["SCRAPE", "EDIT FOLDER METADATA"]);

        // kiosk: no deletion, no collections, no options
        settings::set_bool("ForceKiosk", true);
        let gui = open(&zelda);
        assert_eq!(labels(&gui), ["LAUNCH", "FIND SIMILAR GAMES..."]);
        settings::set_bool("ForceKiosk", false);
    }

    #[test]
    fn launching_and_closing() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let cfg = test_util::keyboard();
        let gui = open(&zelda);
        select(&cfg, &gui, "LAUNCH");
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["launch Zelda"]);

        open(&zelda);
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        open(&zelda);
        test_util::press(&cfg, test_util::SELECT);
        assert_eq!(window::get_gui_stack_size(), 1);
    }

    #[test]
    fn toggling_favorites() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let cfg = test_util::keyboard();
        let gui = open(&zelda);
        select(&cfg, &gui, "ADD TO FAVORITES");
        assert!(zelda.is_favorite());
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(
            system
                .get_index()
                .borrow()
                .all_index_keys(crate::app::file_filter_index::FilterIndexType::FavoritesFilter)
                .contains_key("TRUE")
        );
        let log = fake::take_log();
        assert!(log.contains(&"refresh collections Zelda".to_owned()));
        assert!(log.contains(&"changed Zelda FileMetadataChanged".to_owned()));

        let gui = open(&zelda);
        assert!(labels(&gui).contains(&"REMOVE FROM FAVORITES".to_owned()));
        select(&cfg, &gui, "REMOVE FROM FAVORITES");
        assert!(!zelda.is_favorite());
    }

    #[test]
    fn custom_collections() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let cfg = test_util::keyboard();

        // one collection without the game: a direct entry
        ext::set_custom_collections(&[("rpg", true, &[]), ("off", false, &[])]);
        let gui = open(&zelda);
        assert!(labels(&gui).contains(&"ADD TO RPG".to_owned()));
        assert!(!labels(&gui).iter().any(|l| l.contains("OFF")));
        select(&cfg, &gui, "ADD TO RPG");
        // edited quietly for the toggle, then left
        assert_eq!(
            fake::take_log(),
            ["edit mode rpg", "toggle Zelda", "exit edit mode"]
        );
        assert_eq!(window::get_gui_stack_size(), 1);

        // several: one entry opening a list, the removals listed
        ext::set_custom_collections(&[
            ("rpg", true, &["Zelda"]),
            ("best", true, &[]),
            ("todo", true, &[]),
        ]);
        let gui = open(&zelda);
        let l = labels(&gui);
        assert!(l.contains(&"ADD TO CUSTOM COLLECTION...".to_owned()));
        assert!(l.contains(&"REMOVE FROM RPG".to_owned()));
        assert!(!l.contains(&"ADD TO BEST".to_owned()));
        select(&cfg, &gui, "ADD TO CUSTOM COLLECTION...");
        assert_eq!(window::get_gui_stack_size(), 3);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(
            fake::take_log(),
            ["edit mode todo", "toggle Zelda", "exit edit mode"]
        );
    }

    #[test]
    fn deleting_a_game() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let contra = test_util::child(system.get_root_folder(), "Contra");
        fake::set_view(&system, &contra);
        let cfg = test_util::keyboard();
        let gui = open(&contra);
        select(&cfg, &gui, "DELETE GAME");
        assert_eq!(window::get_gui_stack_size(), 3);
        // YES
        test_util::press(&cfg, A);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(
            fake::take_log(),
            [
                "delete collection files Contra",
                "view remove Contra true true"
            ]
        );
    }

    #[test]
    fn similar_games() {
        let fx = Fixture::new();
        let system = fx.system(
            "nes",
            &[],
            &[
                "Super Mario Bros.nes",
                "Super Mario Bros 3.nes",
                "Mario Kart.nes",
                "Zelda.nes",
            ],
        );
        crate::app::system_data::with_system_vector(|v| v.push(system.clone()));
        let names: Vec<String> = find_similar_games("Super Mario Bros")
            .iter()
            .map(|f| f.get_name())
            .collect();
        assert_eq!(names[0], "Super Mario Bros");
        assert!(names.contains(&"Super Mario Bros 3".to_owned()));
        assert!(!names.contains(&"Zelda".to_owned()));

        // the list, then a game shown in its list
        let cfg = test_util::keyboard();
        let mario = test_util::child(system.get_root_folder(), "Super Mario Bros");
        fake::set_view(&system, &mario);
        let gui = open(&mario);
        select(&cfg, &gui, "FIND SIMILAR GAMES...");
        assert_eq!(window::get_gui_stack_size(), 2);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        let log = fake::take_log();
        assert_eq!(log[0], "go to nes");
        assert!(log[1].starts_with("view cursor Super Mario Bros"));
    }

    #[test]
    fn importing_scraped_metadata() {
        let mut md = MetaDataList::new(GameMetadata);
        md.set("name", "mine");
        md.set("favorite", "true");
        md.set("image", "/a.png");
        md.set("tags", "LIKED");
        md.set("playcount", "3");
        let mut result = MetaDataList::new(GameMetadata);
        result.set("name", "Scraped");
        result.set("desc", "text");
        result.set("playcount", "9");
        result.set("id", "42");
        result.set("md5", "x");
        import_scraped_metadata(&mut md, &result);
        assert_eq!(md.get("name"), "Scraped");
        assert_eq!(md.get("desc"), "text");
        // the user's flags, tags, statistics, and media kept
        assert_eq!(md.get("favorite"), "true");
        assert_eq!(md.get("tags"), "LIKED");
        assert_eq!(md.get("playcount"), "3");
        assert_eq!(md.get("image"), "/a.png");
        assert_eq!(md.get("md5"), "");
        // the scraper's id
        assert_eq!(md.get("id"), "42");
    }

    fn feature(name: &str, value: &str, preset: &str, choices: &[(&str, &str)]) -> Feature {
        Feature {
            name: name.to_owned(),
            value: value.to_owned(),
            preset: preset.to_owned(),
            choices: choices
                .iter()
                .map(|(n, v)| custom_features::Choice {
                    name: (*n).to_owned(),
                    value: (*v).to_owned(),
                })
                .collect(),
            ..Feature::default()
        }
    }

    #[test]
    fn feature_items() {
        let _fx = Fixture::new();
        system_conf::set("global.ratio", "4/3");
        let ratio = feature("RATIO", "ratio", "", &[("4:3", "4/3"), ("16:9", "16/9")]);
        let smooth = feature("SMOOTH", "smooth", "switchon", &[]);
        let hidden = feature("SECRET", "secret", "hidden", &[]);
        let mut sub = feature("SHADER", "shader", "", &[("CRT", "crt")]);
        sub.submenu = "VIDEO".to_owned();
        system_conf::set("nes.shader", "crt");
        let features = [&ratio, &smooth, &hidden, &sub];

        let gui = gui_component::make(GuiSettings::new("OPTIONS"));
        add_features(&mut gui.borrow_mut(), &features, "nes");
        let menu = gui.borrow().menu().clone();
        let labels: Vec<String> = (0..3)
            .map(|i| entry_text(&first_element(&menu, i)))
            .collect();
        assert_eq!(labels, ["RATIO", "SMOOTH", "VIDEO"]);
        assert_eq!(menu.borrow().size(), 3);
        // the inherited global value, the submenu's values
        assert_eq!(
            entry_description(&first_element(&menu, 0)),
            "Current setting : 4:3"
        );
        assert_eq!(entry_description(&first_element(&menu, 2)), "SHADER : CRT");
        let (names, selected) = gui_settings::test_util::options::<String>(&menu, 0);
        assert_eq!(names, ["AUTO", "4:3", "16:9"]);
        assert_eq!(selected, [String::new()]);

        // switches store their kind's values when the menu closes
        assert!(gui_settings::test_util::switch_state(&menu, 1));
        let switch = gui_settings::test_util::row_component(&menu, 1);
        switch
            .borrow_mut()
            .as_any_mut()
            .downcast_mut::<SwitchComponent>()
            .unwrap()
            .set_state(false);
        gui.borrow().save();
        assert_eq!(system_conf::get("nes.smooth"), "0");
        assert_eq!(system_conf::get("nes.ratio"), "");
        system_conf::set("nes.smooth", "");
        system_conf::set("global.ratio", "");
        system_conf::set("nes.shader", "");
    }
}
