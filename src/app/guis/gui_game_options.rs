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
//!   options engine, E4/E5: `gui_system_options::open_game_options`),
//!   EDIT THIS GAME'S METADATA / EDIT FOLDER METADATA.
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
use std::rc::Rc;

use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::file_filter_index::FileFilterIndex;
use crate::app::file_sorts;
use crate::app::guis::gui_game_scraper::GuiGameScraper;
use crate::app::guis::gui_gamelist_options::is_dynamic_collection;
use crate::app::guis::gui_meta_data_ed::{Callback, GuiMetaDataEd};
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::meta_data::{MetaDataList, MetaDataType};
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::ui_mode_controller;
use crate::core::components::menu_component::MenuComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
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

/// `_("ADD TO %s")` / `_("REMOVE FROM %s")`.
fn toggle_label(remove: bool, collection: &str) -> String {
    format!(
        "{} {}",
        if remove { "REMOVE FROM" } else { "ADD TO" },
        string_util::to_upper(collection)
    )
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
                        &toggle_label(*exists, name),
                        Rc::new(move || {
                            ext::toggle_game_in_collection_named(&g, &n);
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

            if game.get_type() != FileType::Folder && ext::has_options(&source.get_system()) {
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

        pub fn launch(game: &FileDataRef) {
            log(format!("launch {}", game.get_name()));
        }

        pub fn go_to_game_list(system: &SystemDataRef) {
            log(format!("go to {}", system.get_name()));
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
}
