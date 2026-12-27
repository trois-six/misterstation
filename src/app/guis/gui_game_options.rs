//! The game menu (Batocera's `GuiGameOptions`), re-implemented
//! from its behavior: what can be done with the selected game or folder,
//! grouped as Batocera groups it (GAME, COLLECTIONS, OPTIONS), in ES's
//! menu look.
//!
//! * DEFAULT VERSION, for a game with several versions
//!   (`file_data::versions`).
//! * GAME MEDIA: VIEW GAME MANUAL, VIEW GAME MAGAZINE, VIEW GAME
//!   MAP, VIEW FULLSCREEN VIDEO, VIEW GAME MEDIA, those the game has
//!   (`gui_image_viewer::game_media_entries`).
//! * GAME: SAVESTATES when the game keeps save states (the SAVESTATE
//!   MANAGER), else LAUNCH (OPEN for an image viewer system), FIND SIMILAR
//!   GAMES..., DELETE GAME (full UI mode).
//! * COLLECTIONS (full UI mode): add to / remove from the favorites
//!   and any enabled custom collection; DELETE COLLECTION on a custom
//!   collection's folder.
//! * OPTIONS (full UI mode): SCRAPE, ADVANCED GAME OPTIONS (the options
//!   engine: `gui_system_options::open_game_options`), EDIT THIS GAME'S
//!   METADATA / EDIT FOLDER METADATA. On a Batocera installation with
//!   `evmapy`, EDIT / CREATE PADTOKEY PROFILE after SCRAPE
//!   (`gui_key_mapping_editor`); VIEW PAD TO KEYBOARD INFORMATION
//!   instead of OPTIONS for a game with a mapping.
//!
//! Entries appear only when their feature is available: the netplay and
//! NFC / Zaparoo entries come with the features providing them.
//!
//! Free when unused: nothing exists until a view opens the menu; opening
//! it lists the custom collections (each populated on its first
//! membership check, like Batocera), reads `es_features.cfg` once per
//! run (the options engine's cache) when the system has emulators,
//! checks the game's media files (one `stat` each, like Batocera) and
//! asks the save-state service whether the game keeps states (layouts
//! cached per system; one `stat` of `es_savestates.cfg` per run without
//! it).
//!
//! What the entries use (`this` in Batocera: the game, its system) is
//! shared with their callbacks through `State`; `delete this` is
//! [`window::remove_gui`]. The constructor reads nothing from the views, so
//! a view may push it from its own input.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::file_filter_index::FileFilterIndex;
use crate::app::file_sorts;
use crate::app::guis::gui_game_scraper::GuiGameScraper;
use crate::app::guis::gui_game_versions;
use crate::app::guis::gui_gamelist_options::is_dynamic_collection;
use crate::app::guis::gui_image_viewer;
use crate::app::guis::gui_key_mapping_editor;
use crate::app::guis::gui_meta_data_ed::{Callback, GuiMetaDataEd};
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::keyboard_mapping::{self, MapContainer};
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::gamelist::hooks;
use crate::app::views::ui_mode_controller;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, MenuTitleImage, make_arrow};
use crate::core::components::menu_theme::{animate_menus, full_screen_menus, menu_theme};
use crate::core::gui_component::{
    self, ComponentId, GuiComponent, GuiComponentBase, animate_flags,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::Vec2;
use crate::core::renderer;
use crate::core::resources::font::DEFAULT_LINE_SPACING;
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

    /// `ViewController::get()->onDefaultVersionChanged(version)`.
    pub fn on_default_version_changed(version: &FileDataRef) {
        view_controller::get().on_default_version_changed(version);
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

    /// `ViewController::get()->launch(game, options)` (Batocera's
    /// netplay).
    pub fn launch_with(
        game: &FileDataRef,
        options: crate::app::file_data::netplay::LaunchGameOptions,
    ) {
        let center = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        view_controller::get().launch_with(game, options, center);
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

    /// `CollectionSystemManager::get()->toggleGameInCollection(file, name)`.
    pub fn toggle_game_in_collection_named(file: &FileDataRef, name: &str) {
        collection_system_manager::toggle_game_in_collection_named(file, name);
    }

    /// `CollectionSystemManager::get()->deleteCustomCollection(name)`.
    pub fn delete_custom_collection(name: &str) -> bool {
        collection_system_manager::delete_custom_collection(name)
    }

    /// `hasFeatures() || hasEmulatorSelection()` of the game's system.
    pub fn has_options(system: &SystemDataRef) -> bool {
        crate::app::guis::gui_system_options::has_options(system)
    }

    /// `GuiMenu::popGameConfigurationGui(game)`.
    pub fn open_game_options(game: &FileDataRef) {
        crate::app::guis::gui_system_options::open_game_options(game);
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

/// `_("ADD TO %s")` / `_("REMOVE FROM %s")` with `collection`, the
/// translated FAVORITES or a custom collection's name in upper case.
fn toggle_label(remove: bool, collection: &str) -> String {
    // (each message in its own `tr`, which the catalog generator extracts)
    let template = if remove {
        tr("REMOVE FROM {}")
    } else {
        tr("ADD TO {}")
    };
    locale::fmt(template, &[&collection])
}

/// Batocera's `game->getName()`: a collection's entry is named as its
/// game, without the collection's decorations (system name, parenthesis
/// removed).
fn game_name(game: &FileDataRef) -> String {
    game.get_source_file_data().get_name()
}

/// `GuiGameOptions::deleteGame(file)`: deletes the game's file(s) and its
/// collection entries, then drops it from its list (ES's deletion, with
/// ES's shared media check).
pub fn delete_game(file: &FileDataRef) {
    // (a game of the RomM server that is not downloaded has no file)
    if file.get_type() != FileType::Game || file.is_remote() {
        return;
    }

    let source_file = file.get_source_file_data();

    let mut sys = source_file.get_system();
    if sys.is_group_child_system() {
        sys = sys.get_parent_group_system();
    }

    // a game the RomM server has: its files go, it stays in the lists, to
    // download again
    if crate::app::romm::library::delete_local(&source_file) {
        ext::on_file_changed(&source_file, FileChangeType::FileMetadataChanged);
        return;
    }

    ext::delete_collection_files(&source_file);
    ext::game_list_view(&sys)
        .borrow_mut()
        .remove(&source_file, true, true);
}

/// The most entries FIND SIMILAR GAMES lists (the most relevant first).
pub const MAX_SIMILAR_GAMES: usize = 100;

/// FIND SIMILAR GAMES: the displayed games of every game system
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

/// Batocera's description of VIEW THIS GAME'S ACHIEVEMENTS when the
/// game's emulator and core lack the `cheevos` feature of `es_features.cfg`
/// (`FileData::isFeatureSupported`): the core (else the emulator) named,
/// then the system's emulators and cores that have it
/// (`getCompatibleCoreNames`). `None` when supported, and without
/// `es_features.cfg` (every feature then, as Batocera without its features
/// loaded).
pub fn cheevos_incompatibility(game: &FileDataRef) -> Option<String> {
    use crate::app::custom_features::{self, Flags};
    let catalog = custom_features::get()?;
    let system = game.get_source_file_data().get_system();
    let (emulator, core) = (game.get_emulator(true), game.get_core(true));
    if catalog.is_feature_supported(system.get_name(), &emulator, &core, Flags::CHEEVOS) {
        return None;
    }
    let mut compatible: Vec<String> = Vec::new();
    for emul in system.get_emulators() {
        let has = |core: &str| {
            let (emul_flags, core_flags) = catalog.flags_for(system.get_name(), &emul.name, core);
            if core.is_empty() {
                emul_flags
            } else {
                core_flags
            }
            .contains(Flags::CHEEVOS)
        };
        if has("") {
            compatible.push(emul.name.clone());
            continue;
        }
        for c in emul.cores.iter().filter(|c| has(&c.name)) {
            compatible.push(if emul.name == c.name {
                c.name.clone()
            } else {
                format!("{}/{}", emul.name, c.name)
            });
        }
    }
    let current = if core.is_empty() { emulator } else { core };
    let mut msg = format!(
        "\u{F06A}  {}: {}",
        tr("CURRENT CORE IS NOT COMPATIBLE"),
        string_util::to_upper(&current)
    );
    if !compatible.is_empty() {
        msg.push_str(&format!(
            "\r\n\u{F05A}  {}: {}",
            tr("COMPATIBLE CORE(S)"),
            string_util::to_upper(&compatible.join(", "))
        ));
    }
    Some(msg)
}

/// The pad-to-keyboard entry of the game's OPTIONS on a Batocera
/// installation with `evmapy`: EDIT PADTOKEY PROFILE for a game with its
/// own mapping, else CREATE PADTOKEY PROFILE when its emulator and core
/// have the `padtokeyboard` feature; none for a folder or elsewhere.
pub fn pad_to_key_entry(game: &FileDataRef) -> Option<&'static str> {
    use crate::app::api_system::{self, ScriptId};
    use crate::app::custom_features::{self, Flags};

    if !crate::core::installation::is_batocera()
        || game.get_type() == FileType::Folder
        || !api_system::is_scripting_supported(ScriptId::Evmapy)
    {
        return None;
    }
    if keyboard_mapping::game_has_keyboard_mapping(game) {
        return Some(tr("EDIT PADTOKEY PROFILE"));
    }
    let system = game.get_source_file_data().get_system();
    custom_features::is_feature_supported(
        system.get_name(),
        &game.get_emulator(true),
        &game.get_core(true),
        Flags::PAD_TO_KEYBOARD,
    )
    .then(|| tr("CREATE PADTOKEY PROFILE"))
}

/// Opens the list of the games similar to `game`; picking one shows it
/// in its system's game list.
/// START A NETPLAY GAME (a Batocera installation): HOST A NETPLAY
/// GAME launches the game hosting a lobby (after the network check), with
/// PUBLICLY ANNOUNCE GAME (`global.netplay_public_announce`), PLAYER
/// PASSWORD and VIEWER PASSWORD (`global.netplay.password`,
/// `global.netplay.spectatepassword`) as options.
fn open_netplay_host(game: &FileDataRef) {
    use crate::app::file_data::netplay::{LaunchGameOptions, NetPlayMode};
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::system_conf;

    let mut msg_box = GuiSettings::new(tr("NETPLAY"));
    msg_box.set_subtitle(&game_name(game));
    let id = msg_box.id();
    msg_box.add_group(tr("START GAME"));
    let g = game.clone();
    msg_box.add_entry(
        &format!("\u{F144} {}", tr("HOST A NETPLAY GAME")),
        false,
        Some(Rc::new(move || {
            if crate::app::api_system::get_ip_address() == crate::app::api_system::NOT_CONNECTED {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    tr("YOU ARE NOT CONNECTED TO A NETWORK"),
                    tr("OK"),
                    None,
                    "",
                    None,
                    "",
                    None,
                )));
                return;
            }
            let g = g.clone();
            // the menu is handling this input
            window::defer(move || {
                ext::launch_with(
                    &g,
                    LaunchGameOptions {
                        net_play_mode: NetPlayMode::Server,
                        ..LaunchGameOptions::default()
                    },
                );
                gui_settings::delete_gui(id);
            });
        })),
        false,
        false,
    );
    msg_box.add_group(tr("OPTIONS"));
    // pubic announce
    let public_announce = gui_component::make(SwitchComponent::new(false));
    public_announce
        .borrow_mut()
        .set_state(system_conf::get_bool(
            "global.netplay_public_announce",
            true,
        ));
    msg_box.add_with_label(tr("PUBLICLY ANNOUNCE GAME"), public_announce.clone());
    msg_box.add_save_func(move || {
        system_conf::set_bool(
            "global.netplay_public_announce",
            public_announce.borrow().get_state(),
        );
    });

    // passwords
    msg_box.add_input_text_config_row(
        tr("PLAYER PASSWORD"),
        "global.netplay.password",
        false,
        false,
        None,
    );
    msg_box.add_input_text_config_row(
        tr("VIEWER PASSWORD"),
        "global.netplay.spectatepassword",
        false,
        false,
        None,
    );
    window::push_gui(gui_component::make(msg_box));
}

fn open_similar_games(game: &FileDataRef) {
    let files = find_similar_games(&game_name(game));
    if files.is_empty() {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr("NO GAMES FOUND"))));
        return;
    }

    let mut gui = GuiSettings::new(tr("FIND SIMILAR GAMES..."));
    gui.set_subtitle(&game_name(game));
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
            tr("ARE YOU SURE YOU WANT TO DELETE THIS ITEM?"),
            tr("YES"),
            Some(Rc::new(move || {
                if ext::delete_custom_collection(&name) {
                    window::defer(ext::reload_collections);
                }
                window::remove_gui(id);
            })),
            tr("NO"),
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
            is_manual_scrape: false,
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

    /// SCRAPE: scrapes the game and merges the result at once.
    fn scrape(&self) {
        let game = self.game.get_source_file_data();
        let params = ScraperSearchParams {
            game: game.clone(),
            system: game.get_system(),
            name_override: String::new(),
            is_manual_scrape: false,
        };

        let scraped = game.clone();
        let scr = GuiGameScraper::new(
            params,
            Rc::new(move |result: &ScraperSearchResult| {
                let system = scraped.get_system();
                system.get_index().borrow_mut().remove_from_index(&scraped);
                crate::app::keyboard_mapping::game_import_p2k(&scraped, &result.p2k);
                {
                    let mut metadata = scraped.metadata.borrow_mut();
                    metadata.import_scraped_metadata(&result.mdl);
                    metadata.set_scrape_date(&settings::get_string("Scraper"), time_util::now());
                }
                scraped.detect_language_and_region(true);
                system.get_index().borrow_mut().add_to_index(&scraped);

                // upstream 48b823f4: the gamelist is written at once (no
                // recovery journal to replay at the next start)
                system.write_meta_data();
                ext::refresh_collection_systems(&scraped);
                ext::on_file_changed(&scraped, FileChangeType::FileMetadataChanged);
            }),
        );

        window::push_gui(gui_component::make(scr));

        self.close();
    }

    /// EDIT / CREATE PADTOKEY PROFILE, VIEW PAD TO KEYBOARD INFORMATION
    /// (`GuiMenu::editKeyboardMappings`): the game's pad-to-keyboard
    /// editor, then the menu closes.
    fn edit_keyboard_mappings(&self, editable: bool) {
        gui_key_mapping_editor::edit_keyboard_mappings(
            &MapContainer::Game(self.game.clone()),
            editable,
        );
        self.close();
    }

    /// ADVANCED GAME OPTIONS (`GuiMenu::popGameConfigurationGui`): the
    /// options menu of the game (`gui_system_options`).
    fn open_game_configuration(&self) {
        ext::open_game_options(&self.game);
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

        // the game's name as title (a collection's entry: its game's); with a
        // `batocera` menu theme, its marquee in place of the title when there
        // is one (Batocera; ES's look is kept with RetroPie themes)
        let menu = gui_component::make(MenuComponent::new(&game_name(game)));
        if menu_theme().themed {
            let logo = game.get_marquee_path();
            if !logo.is_empty() && file_system_util::exists(&logo) {
                let image = gui_component::make(ImageComponent::new());
                image.borrow_mut().set_image(&logo, false);
                let mut m = menu.borrow_mut();
                // a subtitle line under the image's height, hidden by it
                m.set_subtitle("fake");
                m.set_title_image(Some(MenuTitleImage::image(image)), true);
            }
        }
        base.add_child(menu.clone());

        let full = ui_mode_controller::is_ui_mode_full();
        let source = game.get_source_file_data();
        let is_image_viewer = source.get_system().is_image_viewer();

        let entry = |label: &str, func: Rc<dyn Fn()>| {
            menu.borrow_mut()
                .add_entry(label, false, Some(func), false, false, "", true);
        };

        // Batocera: DEFAULT VERSION of a game with several. The version
        // picked stands for the game, and this menu becomes its own
        if game.get_versions().len() > 1 {
            let (s, g) = (state.clone(), game.clone());
            menu.borrow_mut().add_with_description(
                tr("DEFAULT VERSION"),
                &gui_game_versions::version_label(game),
                Some(make_arrow()),
                Some(Rc::new(move || {
                    let (s, shown) = (s.clone(), g.get_source_file_data());
                    gui_game_versions::choose_default_version(&g, move |version| {
                        ext::on_default_version_changed(version);
                        if *version != shown {
                            s.close();
                            window::push_gui(gui_component::make(GuiGameOptions::new(version)));
                        }
                    });
                })),
                false,
                false,
                "",
                true,
            );
        }

        // Batocera's GAME MEDIA: each viewer, then the menu closes
        let media = gui_image_viewer::game_media_entries(game);
        let cheevos = game.get_type() == FileType::Game && game.has_cheevos();
        if !media.is_empty() || cheevos {
            menu.borrow_mut().add_group(tr("GAME MEDIA"), false, true);
            for (label, open) in media {
                let s = state.clone();
                entry(
                    label,
                    Rc::new(move || {
                        open();
                        s.close();
                    }),
                );
            }
            // Batocera: the game's achievements, with why they will
            // not unlock when the game's core lacks the `cheevos` feature
            if cheevos {
                let (s, g) = (state.clone(), game.clone());
                let func: Rc<dyn Fn()> = Rc::new(move || {
                    super::gui_game_achievements::show_for_game(&g);
                    s.close();
                });
                match cheevos_incompatibility(game) {
                    None => entry(tr("VIEW THIS GAME'S ACHIEVEMENTS"), func),
                    Some(msg) => menu.borrow_mut().add_with_description(
                        tr("VIEW THIS GAME'S ACHIEVEMENTS"),
                        &msg,
                        None,
                        Some(func),
                        false,
                        true,
                        "",
                        true,
                    ),
                }
            }
        }

        if game.get_type() == FileType::Game {
            menu.borrow_mut().add_group(tr("GAME"), false, true);

            if hooks::save_states_enabled(game) {
                // Batocera's SAVESTATE MANAGER: it launches the game
                // from the state picked
                let (s, g) = (state.clone(), game.clone());
                entry(
                    tr("SAVESTATES"),
                    Rc::new(move || {
                        if let Some(states) = hooks::save_states() {
                            states.show(&g);
                        }
                        s.close();
                    }),
                );
            } else {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    if is_image_viewer {
                        tr("OPEN")
                    } else {
                        tr("LAUNCH")
                    },
                    Rc::new(move || {
                        let g = g.clone();
                        s.close();
                        window::defer(move || ext::launch(&g));
                    }),
                );
            }

            // Batocera installation: START A NETPLAY GAME
            if crate::app::file_data::netplay::is_netplay_supported(game) {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    tr("START A NETPLAY GAME"),
                    Rc::new(move || {
                        open_netplay_host(&g);
                        s.close();
                    }),
                );
            }

            if !is_image_viewer {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    tr("FIND SIMILAR GAMES..."),
                    Rc::new(move || {
                        s.close();
                        open_similar_games(&g);
                    }),
                );
            }

            // MiSTerStation: a game inside a multi-game zip is not a file
            // of its own (`mister::zip_library`): not deleted from here
            if game.is_remote() {
                // nothing to delete: offered for later, without a network
                let (s, g) = (state.clone(), game.clone());
                entry(
                    tr("DOWNLOAD FROM ROMM"),
                    Rc::new(move || {
                        s.close();
                        crate::app::romm::queue::download(&g);
                    }),
                );
            } else if full
                && crate::app::mister::zip_library::split_member(game.get_path()).is_none()
            {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    if is_image_viewer {
                        tr("DELETE ITEM")
                    } else {
                        tr("DELETE GAME")
                    },
                    Rc::new(move || {
                        let (s, g) = (s.clone(), g.clone());
                        window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                            tr("THIS WILL DELETE THE ACTUAL GAME FILE(S)!\nARE YOU SURE?"),
                            move || {
                                delete_game(&g);
                                s.close();
                            },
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

        // Batocera: ZAPAROO, when Zaparoo Core answers on this machine
        crate::app::zaparoo::add_game_menu_entries(&menu, game);

        if full {
            if is_custom_collection || is_appendable_to_collection {
                menu.borrow_mut().add_group(tr("COLLECTIONS"), false, true);
            }

            if is_appendable_to_collection {
                let (s, g) = (state.clone(), game.clone());
                entry(
                    &toggle_label(game.is_favorite(), tr("FAVORITES")),
                    Rc::new(move || {
                        ext::toggle_game_in_collection_named(&g, "Favorites");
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
                        tr("ADD TO CUSTOM COLLECTION..."),
                        Rc::new(move || {
                            let mut popup = GuiSettings::new(tr("ADD TO CUSTOM COLLECTION..."));
                            let popup_id = popup.id();
                            for name in &candidates {
                                let (s, g, name) = (s.clone(), g.clone(), name.clone());
                                popup.add_entry(
                                    &string_util::to_upper(&name),
                                    false,
                                    Some(Rc::new(move || {
                                        ext::toggle_game_in_collection_named(&g, &name);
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
                        &toggle_label(*exists, &string_util::to_upper(name)),
                        Rc::new(move || {
                            ext::toggle_game_in_collection_named(&g, &n);
                            s.close();
                        }),
                    );
                }
            }

            if is_custom_collection {
                let s = state.clone();
                entry(
                    tr("DELETE COLLECTION"),
                    Rc::new(move || s.delete_collection()),
                );
            }
        }

        let from_placeholder = game.is_place_holder()
            || is_image_viewer
            || (game.get_type() == FileType::Folder && system.is_collection());

        let mut has_advanced_game_options = false;
        if !from_placeholder && !is_custom_collection && full {
            menu.borrow_mut().add_group(tr("OPTIONS"), false, true);

            // (what the RomM server says of a game not on the card is not
            // the user's to edit: never written, read again each time)
            let editable = !game.is_remote();
            if editable {
                let s = state.clone();
                entry(tr("SCRAPE"), Rc::new(move || s.scrape()));
            }

            // Batocera's pad-to-keyboard profiles (evmapy), on a Batocera
            // installation
            if let Some(label) = pad_to_key_entry(game) {
                let s = state.clone();
                entry(label, Rc::new(move || s.edit_keyboard_mappings(true)));
            }

            if game.get_type() != FileType::Folder && ext::has_options(&source.get_system()) {
                has_advanced_game_options = true;
                let s = state.clone();
                entry(
                    tr("ADVANCED GAME OPTIONS"),
                    Rc::new(move || s.open_game_configuration()),
                );
            }

            if editable {
                let s = state.clone();
                entry(
                    if game.get_type() == FileType::Folder {
                        tr("EDIT FOLDER METADATA")
                    } else {
                        tr("EDIT THIS GAME'S METADATA")
                    },
                    Rc::new(move || s.open_meta_data_ed()),
                );
            }
        } else if crate::core::installation::is_batocera()
            && keyboard_mapping::game_has_keyboard_mapping(game)
        {
            let s = state.clone();
            entry(
                tr("VIEW PAD TO KEYBOARD INFORMATION"),
                Rc::new(move || s.edit_keyboard_mappings(false)),
            );
        }

        let mut gui = Self {
            base,
            menu,
            has_advanced_game_options,
            state,
        };

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        gui.set_size(sw, sh);
        if !crate::core::components::menu_theme::batocera_menu_behaviors() {
            // center the menu (ES's option menus)
            let menu_size = gui.menu.borrow().get_size();
            gui.menu.borrow_mut().set_position(
                (sw - menu_size.x) / 2.0,
                (sh - menu_size.y) / 2.0,
                0.0,
            );
        } else if full_screen_menus() {
            // Batocera: a BACK button, centered, opening with a zoom
            let s = gui.state.clone();
            let mut menu = gui.menu.borrow_mut();
            menu.add_button(tr("BACK"), "go back", move || s.close());
            menu.set_max_height(sh * 0.85);
            let menu_size = menu.get_size();
            let center = Vec2::new((sw - menu_size.x) / 2.0, (sh - menu_size.y) / 2.0);
            if animate_menus() {
                menu.animate_to(
                    center,
                    center,
                    animate_flags::OPACITY | animate_flags::SCALE,
                );
            } else {
                menu.set_position(center.x, center.y, 0.0);
            }
        } else {
            // Batocera: a panel along the right edge, sliding in from it
            let w = (sw * 0.5)
                .min(
                    menu_theme()
                        .text_font()
                        .size_text("S", DEFAULT_LINE_SPACING)
                        .x
                        * 33.0,
                )
                .max(sw / 3.0);
            let mut menu = gui.menu.borrow_mut();
            menu.set_size(w, sh + 2.0);
            let to = Vec2::new(sw - w - 1.0, -1.0);
            if animate_menus() {
                menu.animate_to(
                    Vec2::new(sw, -1.0),
                    to,
                    animate_flags::OPACITY | animate_flags::POSITION,
                );
            } else {
                menu.set_position(to.x, to.y, 0.0);
            }
        }
        gui
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mHasAdvancedGameOptions`.
    #[cfg(test)]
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

    /// Batocera's `hitTest`: always hit, as a full-screen GUI, so
    /// that a click outside the menu reaches it.
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &crate::core::math::Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        hits.push_self();
        crate::core::mouse::default_hit_test(self, x, y, parent_trans, hits);
        true
    }

    /// Batocera's `onMouseClick`: a press outside the menu closes
    /// it.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.menu.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || self.state.close())
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if (config.is_mapped_to(crate::core::input_config::button_back(), input)
            || config.is_mapped_to("select", input))
            && input.value != 0
        {
            self.state.close();
            return true;
        }

        if self.has_advanced_game_options
            && config.is_mapped_to(crate::core::input_config::button_x(), input)
            && input.value != 0
        {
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
        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "close".to_owned(),
        ));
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
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
    use crate::core::components::text_component::TextComponent;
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
            custom_collections_bundle, delete_collection_files, game_list_view,
            is_custom_collection, log, refresh_collection_systems,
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

        pub fn on_default_version_changed(version: &FileDataRef) {
            log(format!("default version {}", version.get_name()));
        }

        pub fn launch(game: &FileDataRef) {
            log(format!("launch {}", game.get_name()));
        }

        pub fn go_to_game_list(system: &SystemDataRef) {
            log(format!("go to {}", system.get_name()));
        }

        pub fn launch_with(
            game: &FileDataRef,
            options: crate::app::file_data::netplay::LaunchGameOptions,
        ) {
            log(format!(
                "launch {} netplay {:?}",
                game.get_name(),
                options.net_play_mode
            ));
        }

        pub fn toggle_game_in_collection_named(file: &FileDataRef, name: &str) {
            log(format!("toggle {} in {name}", file.get_name()));
        }

        pub fn delete_custom_collection(name: &str) -> bool {
            log(format!("delete collection {name}"));
            true
        }

        pub fn has_options(system: &SystemDataRef) -> bool {
            crate::app::guis::gui_system_options::has_options(system)
        }

        pub fn open_game_options(game: &FileDataRef) {
            log(format!("game options {}", game.get_name()));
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

    /// Batocera's mouse: a click outside the menu closes it, one on
    /// the menu (its title) does not.
    #[test]
    fn a_click_outside_the_menu_closes_it() {
        use crate::core::mouse::test_util as mouse;
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        ext::set_custom_collections(&[]);
        mouse::init();
        let gui = open(&zelda);
        for _ in 0..20 {
            window::update(50);
        }
        let id = gui.borrow().id();
        let gui_ref: ComponentRef = gui.clone();
        let menu: ComponentRef = gui.borrow().menu().clone();
        let (x, y) = mouse::point_in(&gui_ref, &menu, 0.5, 0.02);
        mouse::move_to(x, y);
        mouse::click(x, y);
        window::flush_deferred();
        assert_eq!(window::peek_gui_id(), Some(id));
        mouse::move_to(1, 1);
        mouse::click(1, 1);
        window::flush_deferred();
        assert!(window::peek_gui_id() != Some(id));
        mouse::deinit();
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
    fn game_media_rows_open_their_viewer() {
        use crate::app::guis::gui_image_viewer::GuiImageViewer;

        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let dir = tempfile::tempdir().unwrap();
        let picture = format!("{}/zelda.png", dir.path().to_str().unwrap());
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&picture, png.into_inner()).unwrap();
        let video = format!("{}/zelda.mp4", dir.path().to_str().unwrap());
        std::fs::write(&video, b"").unwrap();
        {
            let mut md = zelda.metadata.borrow_mut();
            md.set("image", &picture);
            md.set("video", &video);
            // a missing media has no row
            md.set("manual", "/nonexistent/zelda.cbz");
        }

        let cfg = test_util::keyboard();
        let gui = open(&zelda);
        assert_eq!(
            labels(&gui)[..3],
            ["VIEW FULLSCREEN VIDEO", "VIEW GAME MEDIA", "LAUNCH"]
        );
        // the viewer opens, the menu closes
        select(&cfg, &gui, "VIEW GAME MEDIA");
        assert_eq!(window::get_gui_stack_size(), 2);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiImageViewer>());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        assert!(fake::take_log().is_empty());

        // without media: no GAME MEDIA group
        let contra = test_util::child(system.get_root_folder(), "Contra");
        assert_eq!(labels(&open(&contra))[0], "LAUNCH");
    }

    /// A save-state service keeping states for every game.
    struct FakeStates;

    impl hooks::SaveStates for FakeStates {
        fn is_enabled(&self, _game: &FileDataRef) -> bool {
            true
        }
        fn show(&self, game: &FileDataRef) {
            fake::log(format!("save states {}", game.get_name()));
        }
        fn launch(&self, _game: &FileDataRef) -> bool {
            false
        }
        fn has_save_states(&self, _game: &FileDataRef) -> bool {
            false
        }
    }

    #[test]
    fn savestates_replace_launch() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let cfg = test_util::keyboard();

        hooks::set_save_states(Some(Rc::new(FakeStates)));
        let gui = open(&zelda);
        let l = labels(&gui);
        assert_eq!(l[0], "SAVESTATES");
        assert!(!l.contains(&"LAUNCH".to_owned()));
        // the manager opens (it launches the game), the menu closes
        select(&cfg, &gui, "SAVESTATES");
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["save states Zelda"]);
        hooks::set_save_states(None);

        assert_eq!(labels(&open(&zelda))[0], "LAUNCH");
    }

    /// Batocera's DEFAULT VERSION: the version picked stands for the game,
    /// and the menu becomes its own.
    #[test]
    fn default_version_of_a_game_with_several() {
        use crate::app::file_data::versions;
        let fx = Fixture::new();
        let system = nes(&fx);
        let [zelda, other] = {
            let games = system
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false);
            let zelda = games.iter().find(|g| g.get_name() == "Zelda").unwrap();
            let other = games.iter().find(|g| g.get_name() != "Zelda").unwrap();
            [zelda.clone(), other.clone()]
        };
        other
            .metadata
            .borrow_mut()
            .set(versions::PARENT_KEY, zelda.get_path());
        let cfg = test_util::keyboard();
        assert_ne!(labels(&open(&zelda))[0], "DEFAULT VERSION");

        settings::set_bool(versions::GROUP, true);
        window::remove_gui(window::peek_gui().unwrap().borrow().id());
        let gui = open(&zelda);
        assert_eq!(labels(&gui)[0], "DEFAULT VERSION");
        select(&cfg, &gui, "DEFAULT VERSION");
        assert_eq!(
            crate::app::guis::gui_settings::test_util::shown_labels(),
            ["ZELDA", "CONTRA"]
        );
        crate::app::guis::gui_settings::test_util::choose_row("CONTRA");
        window::update(1);
        assert_eq!(
            fake::take_log(),
            [format!("default version {}", other.get_name())]
        );
        assert!(zelda.get_default_version() == other);
        let top = window::peek_gui().unwrap();
        let top = top.borrow();
        let menu = top
            .as_any()
            .downcast_ref::<GuiGameOptions>()
            .expect("the version's menu");
        assert!(menu.state.game == other);
    }

    #[test]
    fn netplay_game_on_a_batocera_installation() {
        use crate::app::api_system::runner;
        use crate::app::system_data::{SystemData, SystemEnvironmentData};

        let fx = Fixture::new();
        let path = format!("{}/nes", fx.roms);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(format!("{path}/Contra.nes"), "").unwrap();
        let system = SystemData::new(
            "nes",
            "NES",
            Rc::new(SystemEnvironmentData {
                start_path: path,
                search_extensions: vec![".nes".to_owned()],
                launch_command: "emulatorlauncher %ROM% %NETPLAY%".to_owned(),
                ..SystemEnvironmentData::default()
            }),
            "nes",
            false,
        );
        crate::app::system_data::with_system_vector(|v| v.push(system.clone()));
        let contra = test_util::child(system.get_root_folder(), "Contra");
        ext::set_custom_collections(&[]);

        // never on a MiSTer; in plain ES mode with netplay on, for a
        // command with %NETPLAY%
        crate::core::system_conf::set("global.netplay", "1");
        crate::app::mister::framebuffer::set_test_is_mister(Some(true));
        assert!(!labels(&open(&contra)).contains(&"START A NETPLAY GAME".to_owned()));
        test_util::clear_stack();
        crate::app::mister::framebuffer::set_test_is_mister(None);
        assert!(labels(&open(&contra)).contains(&"START A NETPLAY GAME".to_owned()));
        test_util::clear_stack();
        crate::core::system_conf::set("global.netplay", "0");
        assert!(!labels(&open(&contra)).contains(&"START A NETPLAY GAME".to_owned()));
        test_util::clear_stack();

        crate::core::installation::set_batocera_for_test(true);
        crate::core::system_conf::set("global.netplay", "1");
        let gui = open(&contra);
        let l = labels(&gui);
        assert_eq!(
            l[..3],
            ["LAUNCH", "START A NETPLAY GAME", "FIND SIMILAR GAMES..."]
        );

        // the confirm button is south (B) there
        let cfg = test_util::keyboard();
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert!(gui_settings::test_util::top_is::<GuiSettings>());
        assert_eq!(
            gui_settings::test_util::labels(&gui_settings::test_util::with_top(
                |s: &GuiSettings| s.menu().clone()
            )),
            [
                "\u{F144} HOST A NETPLAY GAME",
                "PUBLICLY ANNOUNCE GAME",
                "PLAYER PASSWORD",
                "VIEWER PASSWORD"
            ]
        );
        runner::reset();
        runner::set_ip_address("10.0.0.1");
        fake::take_log();
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert_eq!(fake::take_log(), ["launch Contra netplay Server"]);
        runner::reset();
        crate::core::installation::set_batocera_for_test(false);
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
    fn batocera_theme_slides_a_panel_in_from_the_right() {
        use crate::core::components::test_util::use_blur_menu_theme;
        use crate::core::math::Vec3;
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        // ES's look: a centered menu, at once
        use_blur_menu_theme(false);
        let gui = open(&zelda);
        let menu = gui.borrow().menu().clone();
        assert!(!menu.borrow().is_opening());
        let size = menu.borrow().get_size();
        assert_eq!(menu.borrow().get_position().x, (sw - size.x) / 2.0);

        // a `batocera` theme: a full-height panel along the right edge,
        // sliding in from it and fading in; no button
        use_blur_menu_theme(true);
        let gui = open(&zelda);
        let menu = gui.borrow().menu().clone();
        let size = menu.borrow().get_size();
        assert_eq!(size.y, sh + 2.0);
        assert!(size.x >= sw / 3.0 && size.x <= sw * 0.5);
        assert!(menu.borrow().buttons().is_empty());
        assert!(menu.borrow().is_opening());
        assert_eq!(menu.borrow().get_position(), Vec3::new(sw, -1.0, 0.0));
        gui.borrow_mut().update(400);
        assert!(!menu.borrow().is_opening());
        assert_eq!(
            menu.borrow().get_position(),
            Vec3::new(sw - size.x - 1.0, -1.0, 0.0)
        );
        assert_eq!(menu.borrow().get_opacity(), 255);

        // full-screen menus: BACK, opening with a zoom
        settings::set_string("FullScreenMenu", "true");
        let gui = open(&zelda);
        let menu = gui.borrow().menu().clone();
        assert_eq!(menu.borrow().buttons().len(), 1);
        assert!(menu.borrow().is_opening());
        assert_eq!(menu.borrow().get_scale(), 0.0);
        settings::set_string("FullScreenMenu", "");
        use_blur_menu_theme(false);
    }

    #[test]
    fn toggling_favorites() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let cfg = test_util::keyboard();
        let gui = open(&zelda);
        select(&cfg, &gui, "ADD TO FAVORITES");
        assert_eq!(window::get_gui_stack_size(), 1);
        // the collection manager's named toggle (no double press, a toast)
        assert_eq!(fake::take_log(), ["toggle Zelda in Favorites"]);

        zelda.metadata.borrow_mut().set("favorite", "true");
        let gui = open(&zelda);
        assert!(labels(&gui).contains(&"REMOVE FROM FAVORITES".to_owned()));
        select(&cfg, &gui, "REMOVE FROM FAVORITES");
        assert_eq!(fake::take_log(), ["toggle Zelda in Favorites"]);
        drop(system);
    }

    #[test]
    fn a_collection_entry_is_titled_as_its_game() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        ext::set_custom_collections(&[]);
        settings::set_bool("CollectionShowSystemInfo", true);
        let all = crate::app::system_data::SystemData::new(
            "all",
            "all games",
            Rc::new(crate::app::system_data::SystemEnvironmentData::default()),
            "auto-allgames",
            true,
        );
        let entry = crate::app::file_data::FileData::new_collection(&zelda, &all);
        // the list shows the system's name, the menu (Batocera) does not
        assert_eq!(entry.get_name(), "Zelda [NES]");
        let gui = open(&entry);
        assert_eq!(
            gui.borrow().menu().borrow().title().borrow().text(),
            "ZELDA"
        );
    }

    #[test]
    fn collection_entries_are_translated() {
        use crate::core::locale::{self, Catalog};
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        ext::set_custom_collections(&[("rpg", true, &[])]);
        let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
                  msgid \"ADD TO {}\"\nmsgstr \"AJOUTER À {}\"\n\n\
                  msgid \"REMOVE FROM {}\"\nmsgstr \"SUPPRIMER DE {}\"\n\n\
                  msgid \"FAVORITES\"\nmsgstr \"FAVORIS\"\n";
        locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", po)))));
        let gui = open(&zelda);
        let l = labels(&gui);
        locale::set_catalog(None);
        // Batocera: the translated FAVORITES, a collection's name in upper
        // case
        assert!(l.contains(&"AJOUTER À FAVORIS".to_owned()));
        assert!(l.contains(&"AJOUTER À RPG".to_owned()));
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
        // the collection manager's named toggle, whatever is edited
        assert_eq!(fake::take_log(), ["toggle Zelda in rpg"]);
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
        assert_eq!(fake::take_log(), ["toggle Zelda in todo"]);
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
    fn achievements_of_a_game_whose_core_is_not_compatible() {
        use crate::app::custom_features;
        use crate::app::guis::gui_settings::test_util::Env;
        use crate::app::guis::gui_system_options::tests::{load, unload};
        use crate::core::system_conf;

        let env = Env::new();
        let (snes, nes) = load(&env, false);
        let game = snes.get_root_folder().get_children()[0].clone();
        game.metadata.borrow_mut().set("cheevosId", "1");
        // without es_features.cfg: every core is compatible
        assert_eq!(cheevos_incompatibility(&game), None);

        let es = format!("{}/.emulationstation", env.home.path().to_str().unwrap());
        std::fs::write(
            format!("{es}/es_features.cfg"),
            "<features><emulator name=\"libretro\"><cores>\
             <core name=\"snes9x\" features=\"cheevos\"/></cores></emulator>\
             <emulator name=\"mister\" features=\"cheevos\"/></features>",
        )
        .unwrap();
        custom_features::invalidate();
        // the default core (snes9x) has the feature
        assert_eq!(cheevos_incompatibility(&game), None);
        let row = |gui: &Rc<RefCell<GuiGameOptions>>| {
            let menu = gui.borrow().menu().clone();
            let i = labels(gui)
                .iter()
                .position(|l| l == "VIEW THIS GAME'S ACHIEVEMENTS")
                .unwrap();
            entry_description(&first_element(&menu, i))
        };
        assert_eq!(row(&open(&game)), "");

        // another core: why, and the cores that unlock them
        system_conf::set("snes.core", "bsnes_hd");
        let msg = "\u{F06A}  CURRENT CORE IS NOT COMPATIBLE: BSNES_HD\r\n\
                   \u{F05A}  COMPATIBLE CORE(S): LIBRETRO/SNES9X, MISTER";
        assert_eq!(cheevos_incompatibility(&game).as_deref(), Some(msg));
        assert_eq!(row(&open(&game)), msg);
        // the game's own core
        system_conf::set("snes.core", "");
        system_conf::set(
            &format!("{}.core", game.get_configuration_name()),
            "bsnes_hd",
        );
        assert_eq!(cheevos_incompatibility(&game).as_deref(), Some(msg));

        // no compatible core at all: the current one only
        std::fs::write(
            format!("{es}/es_features.cfg"),
            "<features><emulator name=\"libretro\"/></features>",
        )
        .unwrap();
        custom_features::invalidate();
        assert_eq!(
            cheevos_incompatibility(&game).as_deref(),
            Some("\u{F06A}  CURRENT CORE IS NOT COMPATIBLE: BSNES_HD")
        );
        drop(nes);
        unload();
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
}
