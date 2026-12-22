//! Port of `es-app/src/guis/GuiGamelistOptions.{h,cpp}`: the "OPTIONS"
//! menu of a gamelist (select button): jump to a letter, launch the
//! system screensaver, sort, filter, collection editing and the metadata
//! editor. Closing it applies the chosen sort and refreshes the view when
//! the filters or the metadata changed (ES's destructor, here `Drop`).
//!
//! What the row callbacks use (`this` in ES: the system, the flags) is
//! shared with them through `State`; `delete this` is
//! [`window::remove_gui`]. The constructor borrows the system's gamelist
//! view (`getGamelist()->getCursor()`), so it must not run while that view
//! is borrowed: a view opening it from its own input defers the push.
//!
//! # Batocera (features G-4, F2, F11, N3, N4, C5)
//!
//! Batocera's menu, re-implemented from its behavior, in ES's look, with
//! ES's entries kept:
//!
//! * NAVIGATION: RESET FILTERS (when filtered), FILTER GAMES BY TEXT,
//!   FILTER GAMELIST with the active filters under it (F11), SELECT
//!   RANDOM GAME among the displayed entries (N4), JUMP TO ... under any
//!   sort (N3: switches to "name, ascending"; Unicode and Hangul
//!   initials, display names), ES's LAUNCH SYSTEM SCREENSAVER, SORT GAMES
//!   BY with Batocera's sorts and icons, remembered per system (F2);
//! * COLLECTION: ES's collection edit entries, then Batocera's dynamic
//!   collection entries (C5): EDIT DYNAMIC COLLECTION FILTERS and DELETE
//!   COLLECTION in a custom collection, CREATE NEW DYNAMIC COLLECTION from
//!   the current filters of a game system;
//! * OPTIONS: ADVANCED SYSTEM OPTIONS (options engine), ES's metadata
//!   editor entry; on a Batocera installation, VIEW PAD TO KEYBOARD
//!   INFORMATION before it when the game or its system has a
//!   pad-to-keyboard mapping (the system's file is read when the menu
//!   opens, as Batocera does).
//!
//! Group headers show only with a theme styling them (menu framework).
//!
//! On a Batocera installation the screen is Batocera 43.1's: titled VIEW
//! OPTIONS with a BACK button, OTHER FILTERS and JUMP TO GAME BEGINNING
//! WITH THE LETTER under their Batocera names, SORT GAMES BY from a
//! placeholder too (saved from the collections bundle's folders), and
//! none of ES's entries (LAUNCH SYSTEM SCREENSAVER, the collection edit
//! mode and random collection entries, the metadata editor, which
//! Batocera has in the game menu); the collection entries are Batocera's
//! in every UI mode, under DYNAMIC COLLECTION, CUSTOM COLLECTION or
//! COLLECTION.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rand::Rng;

use crate::app::components::text_list_component::REFRESH_LIST_CURSOR_POS;
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::file_filter_index::CollectionFilter;
use crate::app::file_sorts::{self, SORT_TYPES};
use crate::app::guis::gui_gamelist_filter::GuiGamelistFilter;
use crate::app::guis::gui_meta_data_ed::{Callback, GuiMetaDataEd};
use crate::app::guis::{gui_edit_home, gui_system_options, gui_theme_configuration};
use crate::app::personal_home;
use crate::app::scrapers::scraper::ScraperSearchParams;
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::app::views::gamelist::i_simple_game_list_view::{
    letter_position, letters_of, name_letter,
};
use crate::app::views::{ui_mode_controller, view_controller};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, add_entry_row, make_arrow};
use crate::core::components::menu_theme::{animate_menus, menu_text, menu_theme};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, ComponentRef, GuiComponent, GuiComponentBase, animate_flags,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::Vec2;
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// What this GUI calls on `ViewController` and `CollectionSystemManager`
/// (ported separately); the unit tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::collection_system_manager;
    use crate::app::file_data::{FileData, FileDataRef};
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
    use crate::app::views::view_controller;
    use crate::core::settings;

    /// `ViewController::get()->getGameListView(system)`.
    pub fn game_list_view(system: &SystemDataRef) -> IGameListViewRef {
        view_controller::get().get_game_list_view(system)
    }

    /// `ViewController::get()->reloadGameListView(system)`.
    pub fn reload_game_list_view(system: &SystemDataRef) {
        view_controller::get().reload_game_list_view_for(system, false);
    }

    /// `getCustomCollectionSystems()[name].filteredIndex`: the filter of
    /// a dynamic collection.
    pub fn collection_filter(
        name: &str,
    ) -> Option<std::rc::Rc<std::cell::RefCell<crate::app::file_filter_index::CollectionFilter>>>
    {
        collection_system_manager::get_collection_filter(name)
    }

    /// The system of the custom collection `name`.
    pub fn collection_system(name: &str) -> Option<SystemDataRef> {
        collection_system_manager::get_custom_collection_systems()
            .get(name)
            .map(|d| d.system.clone())
    }

    /// The view rebuilt for a new view style, its theme reloaded
    /// (Batocera's `loadTheme` and `reloadGameListView`).
    pub fn reload_game_list_view_with_theme(system: &SystemDataRef) {
        view_controller::get().reload_game_list_view_for(system, true);
    }

    /// `folder->getChildrenListToDisplay()`.
    pub fn children_list_to_display(folder: &FileData) -> Vec<FileDataRef> {
        folder.get_children_list_to_display().clone()
    }

    /// `CollectionSystemManager::get()->getCustomCollectionsBundle()`.
    pub fn custom_collections_bundle() -> Option<SystemDataRef> {
        collection_system_manager::get_custom_collections_bundle()
    }

    /// `customCollections.find(name) != customCollections.cend()` on
    /// `CollectionSystemManager::get()->getCustomCollectionSystems()`.
    pub fn is_custom_collection(name: &str) -> bool {
        collection_system_manager::get_custom_collection_systems().contains_key(name)
    }

    /// `CollectionSystemManager::get()->getEditingCollection()`.
    pub fn get_editing_collection() -> String {
        collection_system_manager::get_editing_collection()
    }

    /// `CollectionSystemManager::get()->isEditing()`.
    pub fn is_editing() -> bool {
        collection_system_manager::is_editing()
    }

    /// `CollectionSystemManager::get()->getRandomCollection()`.
    pub fn get_random_collection() -> Option<SystemDataRef> {
        collection_system_manager::get_random_collection()
    }

    /// `CollectionSystemManager::get()->recreateCollection(system)`.
    pub fn recreate_collection(system: &SystemDataRef) {
        collection_system_manager::recreate_collection(system);
    }

    /// `CollectionSystemManager::get()->setEditMode(name)`.
    pub fn set_edit_mode(name: &str) {
        collection_system_manager::set_edit_mode(name, false);
    }

    /// `CollectionSystemManager::get()->exitEditMode()`.
    pub fn exit_edit_mode() {
        collection_system_manager::exit_edit_mode(false);
    }

    /// `CollectionSystemManager::get()->deleteCollectionFiles(file)`.
    pub fn delete_collection_files(file: &FileDataRef) {
        collection_system_manager::delete_collection_files(file);
    }

    /// `CollectionSystemManager::get()->deleteCustomCollection(name)`.
    pub fn delete_custom_collection(name: &str) -> bool {
        collection_system_manager::delete_custom_collection(name)
    }

    /// `getValidNewCollectionName(name)`.
    pub fn get_valid_new_collection_name(name: &str) -> String {
        collection_system_manager::get_valid_new_collection_name(name, 0)
    }

    /// After a collection was added or deleted (Batocera):
    /// `loadEnabledListFromSettings`, `updateSystemsList`, `goToStart`,
    /// `reloadAll`, then the new collection's system view.
    pub fn reload_collections(go_to: Option<&str>) {
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();
        let vc = view_controller::get();
        vc.go_to_start();
        vc.reload_all(false);
        if let Some(name) = go_to
            && let Some(system) = collection_system_manager::get_custom_collection_systems()
                .get(name)
                .map(|d| d.system.clone())
        {
            vc.go_to_system_view(&system);
        }
    }

    /// `addNewCustomCollection(name)`, with the name added to
    /// `CollectionSystemsCustom` (and the settings saved).
    pub fn add_new_custom_collection(name: &str) {
        let setting = settings::get_string("CollectionSystemsCustom");
        let setting = if setting.is_empty() {
            name.to_owned()
        } else {
            setting + "," + name
        };
        settings::set_string("CollectionSystemsCustom", &setting);
        settings::save_file();
        collection_system_manager::add_new_custom_collection(name, false);
    }
}
#[cfg(test)]
use tests::ext;

/// `typedef OptionListComponent<std::string> LetterList` (Batocera: the
/// letters are strings, a Hangul initial is three bytes).
type LetterList = OptionListComponent<String>;

/// `typedef OptionListComponent<unsigned int> SortList` (Batocera: sort
/// ids).
type SortList = OptionListComponent<u32>;

/// Whether the custom collection `name` is a dynamic one (Batocera's
/// `filteredIndex != nullptr`): it has a `<name>.xcc` filter file (one
/// `stat`).
pub(crate) fn is_dynamic_collection(name: &str) -> bool {
    file_system_util::exists(&CollectionFilter::path_for(name))
}

/// The letter a name is listed under in JUMP TO (Batocera's
/// `getEntriesLetters`): the initial consonant of a Hangul syllable or
/// consonant (`None` for a vowel), else the first character, upper-cased
/// (the quick jump's [`name_letter`]).
///
/// Batocera bug fixed: Batocera took the first byte (`toupper(name[0])`),
/// so a name starting with a non-ASCII letter gave an invalid one-byte
/// letter; the first character is taken, upper-cased like the Unicode
/// sort (F3).
pub fn initial_letter(name: &str) -> Option<String> {
    name_letter(name)
}

/// `getEntriesLetters()`: the initials of the games listed, sorted (each
/// name read in place, one allocation per letter).
pub fn entries_letters(files: &[FileDataRef]) -> Vec<String> {
    letters_of(files)
}

/// The translated description of a sort (`_("...")` in Batocera's sort
/// table), each message in its own `tr` so that it is extracted for the
/// catalogs; ES's English.
fn sort_label(description: &'static str) -> &'static str {
    match description {
        "name, ascending" => tr("name, ascending"),
        "name, descending" => tr("name, descending"),
        "rating, ascending" => tr("rating, ascending"),
        "rating, descending" => tr("rating, descending"),
        "times played, ascending" => tr("times played, ascending"),
        "times played, descending" => tr("times played, descending"),
        "last played, ascending" => tr("last played, ascending"),
        "last played, descending" => tr("last played, descending"),
        "number players, ascending" => tr("number players, ascending"),
        "number players, descending" => tr("number players, descending"),
        "release date, ascending" => tr("release date, ascending"),
        "release date, descending" => tr("release date, descending"),
        "genre, ascending" => tr("genre, ascending"),
        "genre, descending" => tr("genre, descending"),
        "developer, ascending" => tr("developer, ascending"),
        "developer, descending" => tr("developer, descending"),
        "publisher, ascending" => tr("publisher, ascending"),
        "publisher, descending" => tr("publisher, descending"),
        "system, ascending" => tr("system, ascending"),
        "system, descending" => tr("system, descending"),
        "file creation date, ascending" => tr("file creation date, ascending"),
        "file creation date, descending" => tr("file creation date, descending"),
        "game time, ascending" => tr("game time, ascending"),
        "game time, descending" => tr("game time, descending"),
        "system, release year, ascending" => tr("system, release year, ascending"),
        "system, release year, descending" => tr("system, release year, descending"),
        "release year, system, ascending" => tr("release year, system, ascending"),
        "release year, system, descending" => tr("release year, system, descending"),
        _ => tr(description),
    }
}

/// The filters of the dynamic collection `name`, as its entry describes
/// them (empty when it filters nothing).
fn dynamic_collection_filter_info(name: &str) -> String {
    let mut filter = CollectionFilter::new();
    if filter.load(&CollectionFilter::path_for(name)) && filter.is_filtered() {
        filter.index().get_display_label(true)
    } else {
        String::new()
    }
}

/// The members the callbacks reach through `this`.
/// Degauss's FOLDER SCREEN ROTATION row: the open folder and its list.
type FolderRotationRow = (FileDataRef, Rc<RefCell<OptionListComponent<String>>>);

struct State {
    id: ComponentId,
    system: SystemDataRef,
    from_placeholder: Cell<bool>,
    /// Batocera: the sort is saved from the collections bundle's folders
    /// too (`saveSort`).
    save_sort_in_bundle: Cell<bool>,
    filters_changed: Cell<bool>,
    jump_to_selected: Cell<bool>,
    metadata_changed: Cell<bool>,
    /// `mListSort`.
    list_sort: RefCell<Option<Rc<RefCell<SortList>>>>,
    /// Batocera's `mViewMode`: GAMELIST VIEW STYLE, when the theme has
    /// more than two views.
    view_mode: RefCell<Option<Rc<RefCell<OptionListComponent<String>>>>>,
    /// Degauss's folder rotation: the folder open in the list and its
    /// FOLDER SCREEN ROTATION row.
    folder_rotation: RefCell<Option<FolderRotationRow>>,
    /// Degauss's FOLDER POSITION and GAME NAME DISPLAY of the list's folder.
    folder_choices: RefCell<Option<FolderChoices>>,
}

impl State {
    /// `getGamelist`.
    fn get_gamelist(&self) -> IGameListViewRef {
        ext::game_list_view(&self.system)
    }

    /// The entries of the list shown (`getFileDataEntries`): the
    /// displayed children of the cursor's folder.
    fn displayed_entries(&self) -> Vec<FileDataRef> {
        let cursor = self.get_gamelist().borrow_mut().get_cursor();
        match cursor.get_parent() {
            Some(parent) => ext::children_list_to_display(&parent),
            None => Vec::new(),
        }
    }

    /// `getCustomCollectionName` (Batocera): the custom collection the
    /// list shows (in the bundle: the one under the cursor).
    fn get_custom_collection_name(&self) -> String {
        let editing_system = self.system.get_name().to_owned();
        // need to check if we're editing the collections bundle, as we will want to edit the selected collection within
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == editing_system) {
            let file = self.get_gamelist().borrow_mut().get_cursor();
            // do we have the cursor on a specific collection?
            if file.get_type() == FileType::Folder {
                return file.get_name();
            }
            return file.get_system().get_name().to_owned();
        }
        editing_system
    }

    /// `launchSystemScreenSaver`.
    ///
    /// `Window::startScreenSaver` tells every GUI of the stack, this one
    /// included, which is being dispatched to: the screensaver starts, and
    /// this GUI closes, right after the current input.
    fn launch_system_screen_saver(&self) -> bool {
        let mut system = self.system.clone();
        let system_name = system.get_name().to_owned();
        // need to check if we're in a folder inside the collections bundle, to launch from there
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == system_name) {
            let file = self.get_gamelist().borrow_mut().get_cursor(); // is GAME otherwise menuentry would have been hidden
            // we are inside a specific collection. We want to launch for that one.
            system = file.get_system();
        }
        let id = self.id;
        window::defer(move || {
            window::start_screen_saver(Some(system));
            window::render_screen_saver();

            // delete this
            window::remove_gui(id);
        });
        true
    }

    /// `openGamelistFilter`.
    fn open_gamelist_filter(&self) {
        self.filters_changed.set(true);
        let ggf = GuiGamelistFilter::new(&self.system);
        window::push_gui(gui_component::make(ggf));
    }

    /// The text filter row's popup result (Batocera's `updateVal`).
    fn set_text_filter(&self, new_val: &str) {
        self.filters_changed.set(true);
        self.system
            .get_index()
            .borrow_mut()
            .set_text_filter(new_val, false);
        // delete this
        window::remove_gui(self.id);
    }

    /// RESET FILTERS (Batocera's `deleteIndex`: the UI mode's filters
    /// stay).
    fn reset_filters(&self) {
        self.system.get_index().borrow_mut().reset_filters();
        self.filters_changed.set(true);
        // delete this
        window::remove_gui(self.id);
    }

    /// SELECT RANDOM GAME (`ISimpleGameListView::moveToRandomGame`): a
    /// random entry of the list shown.
    fn move_to_random_game(&self) {
        let list = self.displayed_entries();
        if !list.is_empty() {
            let target = system_data::with_urng(|rng| rng.random_range(0..list.len()));
            self.get_gamelist()
                .borrow_mut()
                .set_cursor(&list[target], false);
        }
        // delete this
        window::remove_gui(self.id);
    }

    /// `recreateCollection`.
    fn recreate_collection(&self) {
        ext::recreate_collection(&self.system);
        // delete this
        window::remove_gui(self.id);
    }

    /// `startEditMode`.
    fn start_edit_mode(&self) {
        let mut editing_system = self.system.get_name().to_owned();
        // need to check if we're editing the collections bundle, as we will want to edit the selected collection within
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == editing_system) {
            let file = self.get_gamelist().borrow_mut().get_cursor();
            // do we have the cursor on a specific collection?
            if file.get_type() == FileType::Folder {
                editing_system = file.get_name();
            } else {
                // we are inside a specific collection. We want to edit that one.
                editing_system = file.get_system().get_name().to_owned();
            }
        }
        ext::set_edit_mode(&editing_system);
        // delete this
        window::remove_gui(self.id);
    }

    /// `exitEditMode`.
    fn exit_edit_mode(&self) {
        ext::exit_edit_mode();
        // delete this
        window::remove_gui(self.id);
    }

    /// `editCollectionFilters` (Batocera).
    fn edit_collection_filters(&self) {
        let name = self.get_custom_collection_name();
        // the collection's own filter (`filteredIndex`)
        let Some(filter) = ext::collection_filter(&name) else {
            return;
        };

        self.filters_changed.set(true);
        let mut ggf = GuiGamelistFilter::new_collection(filter);
        // the collection is evaluated again (Batocera's reloadCollection)
        ggf.set_on_finalize(move || {
            if let Some(system) = ext::collection_system(&name) {
                ext::recreate_collection(&system);
            }
        });
        window::push_gui(gui_component::make(ggf));
    }

    /// `createNewCollectionFilter` (Batocera).
    fn create_new_collection_filter(self: &Rc<Self>) {
        let def_name = string_util::to_lower(self.system.get_index().borrow().get_text_filter());

        let this = self.clone();
        let ok: OkCallback = Rc::new(move |val: &str| this.create_collection(val));
        window::push_gui(gui_component::make(GuiTextEditPopup::new(
            tr("New Collection Name"),
            &def_name,
            ok,
            false,
        )));
    }

    /// `createCollection` (Batocera): a dynamic collection holding the
    /// current filters of the list.
    fn create_collection(&self, in_name: &str) {
        let name = ext::get_valid_new_collection_name(in_name);
        if name.is_empty() {
            return;
        }

        let mut cf = CollectionFilter::new();
        cf.create_from_system(&name, &self.system);

        ext::add_new_custom_collection(&name);

        self.filters_changed.set(false);
        self.metadata_changed.set(false);

        crate::app::guis::gui_settings::delete_guis_above_view_controller();
        window::defer(move || ext::reload_collections(Some(&name)));
    }

    /// Nothing for the destructor to apply: the list the menu changed is
    /// gone.
    fn forget_changes(&self) {
        self.filters_changed.set(false);
        self.metadata_changed.set(false);
        *self.list_sort.borrow_mut() = None;
        *self.view_mode.borrow_mut() = None;
    }

    /// `deleteCollection` (Batocera).
    fn delete_collection(self: &Rc<Self>) {
        let name = self.get_custom_collection_name();
        if ext::custom_collections_bundle().is_some_and(|b| b.get_name() == name) {
            return;
        }

        let this = self.clone();
        window::push_gui(gui_component::make(GuiMsgBox::yes_no(
            tr("ARE YOU SURE YOU WANT TO DELETE THIS ITEM?"),
            move || {
                if ext::delete_custom_collection(&name) {
                    // Batocera bug fixed: the destructor then applied the
                    // menu's sort, view style and filter changes to the
                    // deleted collection (its sort saved under its name, a
                    // view of it rebuilt); there is nothing left to apply
                    this.forget_changes();
                    window::defer(|| ext::reload_collections(None));
                    // delete this
                    window::remove_gui(this.id);
                }
            },
        )));
    }

    /// `openMetaDataEd`.
    fn open_meta_data_ed(self: &Rc<Self>) {
        // open metadata editor
        // get the FileData that hosts the original metadata
        let file = self
            .get_gamelist()
            .borrow_mut()
            .get_cursor()
            .get_source_file_data();
        let p = ScraperSearchParams {
            game: file.clone(),
            system: file.get_system(),
            name_override: String::new(),
            is_manual_scrape: false,
        };

        let this = self.clone();
        let save_file = file.clone();
        let save_btn_func: Callback = Rc::new(move || {
            ext::game_list_view(&this.system)
                .borrow_mut()
                .set_cursor(&save_file, true);
            this.metadata_changed.set(true);
            ext::game_list_view(&save_file.get_system())
                .borrow_mut()
                .on_file_changed(&save_file, FileChangeType::FileMetadataChanged);
        });

        let delete_btn_func: Option<Callback> = if file.get_type() == FileType::Folder {
            None
        } else {
            let delete_file = file.clone();
            Some(Rc::new(move || {
                ext::delete_collection_files(&delete_file);
                ext::game_list_view(&delete_file.get_system())
                    .borrow_mut()
                    .remove(&delete_file, true, true);
            }))
        };

        let mdd = file.metadata.borrow().get_mdd();
        window::push_gui(gui_component::make(GuiMetaDataEd::new(
            &file,
            mdd,
            p,
            &file_system_util::get_file_name(file.get_path()),
            Some(save_btn_func),
            delete_btn_func,
        )));
    }

    /// `jumpToLetter` (Batocera): under another sort, the list is sorted
    /// by name first; the cursor goes to the first entry of the letter.
    fn jump_to_letter(&self, letter_list: &Rc<RefCell<LetterList>>) {
        let letter = letter_list.borrow().get_selected();
        let gamelist = self.get_gamelist();

        let root = self.system.get_root_folder().clone();
        if root.get_sort_description() != SORT_TYPES[0].description {
            file_sorts::set_system_sort_id(self.system.get_name(), 0);
            settings::save_file();
            root.sort(&SORT_TYPES[0]);
            gamelist
                .borrow_mut()
                .on_file_changed(&root, FileChangeType::FileSorted);
        }
        // flag to force default sort order "name, asc", if user changed the sortorder in the options dialog
        self.jump_to_selected.set(true);

        let files = self.displayed_entries();
        if let Some(i) = letter_position(&files, &letter) {
            gamelist.borrow_mut().set_cursor(&files[i], false);
        }

        // delete this
        window::remove_gui(self.id);
    }
}

/// `class GuiGamelistOptions`.
pub struct GuiGamelistOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    jump_to_letter_list: Option<Rc<RefCell<LetterList>>>,

    text_filter: Option<Rc<RefCell<TextComponent>>>,

    state: Rc<State>,
}

impl GuiGamelistOptions {
    /// `GuiGamelistOptions(Window*, SystemData* system)`.
    pub fn new(system: &SystemDataRef) -> Self {
        let mut base = GuiComponentBase::new();
        let state = Rc::new(State {
            id: base.id(),
            system: system.clone(),
            from_placeholder: Cell::new(false),
            save_sort_in_bundle: Cell::new(false),
            filters_changed: Cell::new(false),
            jump_to_selected: Cell::new(false),
            metadata_changed: Cell::new(false),
            list_sort: RefCell::new(None),
            view_mode: RefCell::new(None),
            folder_rotation: RefCell::new(None),
            folder_choices: RefCell::new(None),
        });
        // a Batocera installation: Batocera 43.1's screen (title, BACK,
        // rows); elsewhere ES's with Batocera's entries
        let batocera = crate::core::installation::is_batocera();
        let menu = gui_component::make(MenuComponent::new(if batocera {
            tr("VIEW OPTIONS")
        } else {
            tr("OPTIONS")
        }));
        base.add_child(menu.clone());
        if batocera {
            let id = base.id();
            menu.borrow_mut()
                .add_button(tr("BACK"), "go back", move || window::remove_gui(id));
        }

        let mut jump_to_letter_list = None;
        let mut text_filter = None;
        let full = ui_mode_controller::is_ui_mode_full();

        // check it's not a placeholder folder - if it is, only show "Filter Options"
        let file = state.get_gamelist().borrow_mut().get_cursor();
        state.from_placeholder.set(file.is_place_holder());
        let from_placeholder = state.from_placeholder.get();
        let is_in_relevancy_mode = system.get_index().borrow().has_relevancy();

        let entry = |label: &str, add_arrow: bool, func: Rc<dyn Fn()>| {
            menu.borrow_mut()
                .add_entry(label, add_arrow, Some(func), false, false, "", true);
        };

        if !is_in_relevancy_mode {
            menu.borrow_mut().add_group(tr("NAVIGATION"), false, true);

            // show filtered menu
            if !settings::get_bool("ForceDisableFilters") {
                let filter_info = {
                    let index = system.get_index().borrow();
                    if index.is_filtered() {
                        index.get_display_label(false)
                    } else {
                        String::new()
                    }
                };

                if system.get_index().borrow().is_filtered() {
                    let s = state.clone();
                    entry(
                        tr("RESET FILTERS"),
                        false,
                        Rc::new(move || s.reset_filters()),
                    );
                }

                text_filter = Some(Self::add_text_filter_to_menu(&menu, &state));

                // the active filters under the entry (F11)
                let s = state.clone();
                let open: Rc<dyn Fn()> = Rc::new(move || s.open_gamelist_filter());
                let label = if batocera {
                    tr("OTHER FILTERS")
                } else {
                    tr("FILTER GAMELIST")
                };
                if filter_info.is_empty() {
                    entry(label, true, open);
                } else {
                    menu.borrow_mut().add_with_description(
                        label,
                        &filter_info,
                        // (Batocera: no arrow)
                        (!batocera).then(|| make_arrow() as ComponentRef),
                        Some(open),
                        false,
                        false,
                        "",
                        true,
                    );
                }
            }

            let s = state.clone();
            entry(
                tr("SELECT RANDOM GAME"),
                false,
                Rc::new(move || s.move_to_random_game()),
            );

            if !from_placeholder {
                // jump to letter, under any sort
                let letters = entries_letters(&state.displayed_entries());
                if !letters.is_empty() {
                    let mut cur_char = initial_letter(&file.get_name()).unwrap_or_default();
                    if !letters.contains(&cur_char) {
                        cur_char = letters[0].clone();
                    }

                    let jump_label = if batocera {
                        tr("JUMP TO GAME BEGINNING WITH THE LETTER")
                    } else {
                        tr("JUMP TO ...")
                    };
                    let list = LetterList::new(jump_label, false);
                    for letter in &letters {
                        list.borrow_mut()
                            .add(letter, letter.clone(), *letter == cur_char);
                    }

                    let mut row = ComponentListRow::new();
                    row.add_element(menu_text(jump_label, Alignment::start()), true, true);
                    row.add_element(list.clone(), false, true);
                    let handler_state = state.clone();
                    let handler_letters = list.clone();
                    row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
                        if config.is_mapped_to(crate::core::input_config::button_ok(), input)
                            && input.value != 0
                        {
                            handler_state.jump_to_letter(&handler_letters);
                            return true;
                        } else if handler_letters.borrow_mut().input(config, input) {
                            return true;
                        }
                        false
                    }));
                    menu.borrow_mut().add_row(&row, false);
                    jump_to_letter_list = Some(list);
                }

                // add launch system screensaver
                let screensaver_behavior = settings::get_string("ScreenSaverBehavior");
                let use_gamelist_media = screensaver_behavior == "random video"
                    || (screensaver_behavior == "slideshow"
                        && !settings::get_bool("SlideshowScreenSaverCustomMediaSource"));
                let rp_config_selected = "retropie" == system.get_name();
                let collections_selected = ext::custom_collections_bundle()
                    .is_some_and(|b| system.get_name() == b.get_name());

                // (not in Batocera's menu)
                if !batocera
                    && !rp_config_selected
                    && use_gamelist_media
                    && (!collections_selected
                        || collections_selected && file.get_type() == FileType::Game)
                {
                    let mut row = ComponentListRow::new();
                    row.add_element(
                        menu_text(tr("LAUNCH SYSTEM SCREENSAVER"), Alignment::start()),
                        true,
                        true,
                    );
                    let s = state.clone();
                    row.make_accept_input_handler(move || {
                        s.launch_system_screen_saver();
                    });
                    menu.borrow_mut().add_row(&row, false);
                }
            }

            // Batocera: SORT GAMES BY from a placeholder too
            if !from_placeholder || batocera {
                // "sort list by" menuitem: Batocera's sorts, the current one selected
                let current_sort = system.get_root_folder().get_sort_description();
                let sorts = SortList::new(tr("SORT GAMES BY"), false);
                for sort in file_sorts::get_sort_types() {
                    let name = sort.icon.to_owned() + sort_label(sort.description);
                    sorts
                        .borrow_mut()
                        .add(&name, sort.id, sort.description == current_sort);
                }
                if sorts.borrow().get_selected_objects().is_empty() {
                    // a sort that is not in the table (a collection's
                    // default): the remembered one
                    let id = file_sorts::get_system_sort_id(system.get_name());
                    let rebuilt = SortList::new(tr("SORT GAMES BY"), false);
                    for sort in file_sorts::get_sort_types() {
                        let name = sort.icon.to_owned() + sort_label(sort.description);
                        rebuilt.borrow_mut().add(&name, sort.id, sort.id == id);
                    }
                    *state.list_sort.borrow_mut() = Some(rebuilt);
                } else {
                    *state.list_sort.borrow_mut() = Some(sorts);
                }

                let sorts = state.list_sort.borrow().clone().expect("set above");
                menu.borrow_mut()
                    .add_with_label(tr("SORT GAMES BY"), sorts, false, true);
            }
        }

        let bundle_name = ext::custom_collections_bundle().map(|b| b.get_name().to_owned());
        let in_bundle = bundle_name.as_deref() == Some(system.get_name());
        // (Batocera: the bundle's sort is saved from its folders)
        state.save_sort_in_bundle.set(batocera && in_bundle);

        if batocera {
            if !is_in_relevancy_mode {
                Self::add_batocera_collection_entries(&menu, &state, bundle_name.as_deref());
            }
        } else if full {
            menu.borrow_mut().add_group(tr("COLLECTION"), false, true);
        }

        let full_es = full && !batocera;

        if full_es
            && ((ext::is_custom_collection(system.get_name())
                && ext::get_editing_collection() != system.get_name())
                || bundle_name.as_deref() == Some(system.get_name()))
        {
            let s = state.clone();
            entry(
                tr("ADD/REMOVE GAMES TO THIS GAME COLLECTION"),
                false,
                Rc::new(move || s.start_edit_mode()),
            );
        }

        if full_es && ext::is_editing() {
            let s = state.clone();
            entry(
                &locale::fmt(
                    tr("FINISH EDITING '{}' COLLECTION"),
                    &[&string_util::to_upper(&ext::get_editing_collection())],
                ),
                false,
                Rc::new(move || s.exit_edit_mode()),
            );
        }

        if full_es && ext::get_random_collection().is_some_and(|r| Rc::ptr_eq(&r, system)) {
            let s = state.clone();
            entry(
                tr("GET NEW RANDOM GAMES"),
                false,
                Rc::new(move || s.recreate_collection()),
            );
        }

        // Degauss's personal folders (off by default)
        if full && !is_in_relevancy_mode && personal_home::is_enabled() {
            let (system, open) = (system.clone(), state.get_gamelist().borrow().open_folder());
            let game = (!from_placeholder).then(|| file.clone());
            entry(
                tr("ADD TO A PERSONAL FOLDER"),
                true,
                Rc::new(move || gui_edit_home::open_add(&system, open.as_ref(), game.as_ref())),
            );
        }

        // Batocera's dynamic collections (C5)
        if full_es && !is_in_relevancy_mode && !settings::get_bool("ForceDisableFilters") {
            let collection_name = state.get_custom_collection_name();
            if ext::is_custom_collection(&collection_name)
                && bundle_name.as_deref() != Some(collection_name.as_str())
            {
                if is_dynamic_collection(&collection_name) {
                    let filter_info = dynamic_collection_filter_info(&collection_name);
                    let s = state.clone();
                    menu.borrow_mut().add_with_description(
                        tr("EDIT DYNAMIC COLLECTION FILTERS"),
                        &filter_info,
                        None,
                        Some(Rc::new(move || s.edit_collection_filters())),
                        false,
                        false,
                        "",
                        true,
                    );
                }
                let s = state.clone();
                entry(
                    tr("DELETE COLLECTION"),
                    false,
                    Rc::new(move || s.delete_collection()),
                );
            } else if (!system.is_collection() || system.get_name() == "all")
                && system.get_index().borrow().is_filtered()
            {
                let s = state.clone();
                entry(
                    tr("CREATE NEW DYNAMIC COLLECTION"),
                    false,
                    Rc::new(move || s.create_new_collection_filter()),
                );
            }
        }

        // Batocera (V2, M26): the system's view style and the theme's
        // options for the view shown
        if full && !is_in_relevancy_mode {
            menu.borrow_mut().remove_last_row_if_group(true);
            menu.borrow_mut().add_group(tr("VIEW OPTIONS"), false, true);

            let theme = system.get_theme();
            if theme.get_views_of_theme().len() > 2 {
                let current = view_controller::system_view_mode(system);
                let styles = gui_theme_configuration::gamelist_view_styles(Some(&theme));
                let is_current =
                    |value: &str| (current.is_empty() && value == "automatic") || current == value;
                // a style the list lacks: the first one (`selectFirstItem`)
                let found = styles.iter().any(|(value, _)| is_current(value));
                let list = OptionListComponent::<String>::new(tr("GAMELIST VIEW STYLE"), false);
                for (i, (value, label)) in styles.into_iter().enumerate() {
                    let sel = if found { is_current(&value) } else { i == 0 };
                    list.borrow_mut().add(&label, value, sel);
                }
                menu.borrow_mut().add_with_label(
                    tr("GAMELIST VIEW STYLE"),
                    list.clone(),
                    false,
                    true,
                );
                *state.view_mode.borrow_mut() = Some(list);
            }

            let view_name = state.get_gamelist().borrow().get_name();
            let target = system.clone();
            entry(
                tr("VIEW CUSTOMIZATION"),
                true,
                Rc::new(move || {
                    gui_theme_configuration::open_view_customization(&target, view_name)
                }),
            );

            // Degauss's Folder Options: the open folder's own choices
            let open = state.get_gamelist().borrow().open_folder();
            add_folder_choices(&menu, &state, system, open.as_ref());
            if let Some(folder) = open {
                use crate::app::views::folder_rotation;
                let current = folder_rotation::folder_rotation(&folder)
                    .map(|r| r.to_string())
                    .unwrap_or_default();
                let list = OptionListComponent::<String>::new(tr("FOLDER SCREEN ROTATION"), false);
                list.borrow_mut()
                    .add_range(&folder_rotation::choices(), &current);
                menu.borrow_mut().add_with_label(
                    tr("FOLDER SCREEN ROTATION"),
                    list.clone(),
                    false,
                    true,
                );
                *state.folder_rotation.borrow_mut() = Some((folder, list));
            }
        }

        if full {
            menu.borrow_mut().remove_last_row_if_group(true);
            menu.borrow_mut().add_group(tr("OPTIONS"), false, true);
        }

        // ADVANCED SYSTEM OPTIONS (Batocera): the options of the list's
        // system, or of the game's for a collection or a group
        let mut options_placeholder = from_placeholder;
        if file.get_type() == FileType::Folder && bundle_name.as_deref() == Some(system.get_name())
        {
            options_placeholder = true;
        }
        if full && !options_placeholder {
            let src_system = file.get_source_file_data().get_system();
            let sys_options = if !system.is_game_system() || system.is_group_system() {
                src_system.clone()
            } else {
                system.clone()
            };
            if gui_system_options::has_options(&sys_options) {
                // Batocera's pad-to-keyboard information (evmapy), on a
                // Batocera installation: the game's mapping, else its
                // system's
                if let Some(container) = pad_to_key_information(&file, &src_system) {
                    entry(
                        tr("VIEW PAD TO KEYBOARD INFORMATION"),
                        true,
                        Rc::new(move || {
                            crate::app::guis::gui_key_mapping_editor::edit_keyboard_mappings(
                                &container, false,
                            )
                        }),
                    );
                }
                entry(
                    tr("ADVANCED SYSTEM OPTIONS"),
                    true,
                    Rc::new(move || gui_system_options::open_system_options(&sys_options)),
                );
            }
        }

        // (Batocera: in the game menu)
        if full_es
            && !from_placeholder
            && !(system.is_collection() && file.get_type() == FileType::Folder)
        {
            // Batocera (T2): one message per case, ES's text in English
            let lbl_txt = tr(if file.get_type() == FileType::Folder {
                "EDIT THIS FOLDER'S METADATA"
            } else {
                "EDIT THIS GAME'S METADATA"
            });
            let s = state.clone();
            add_entry_row(&menu, lbl_txt, true, move || s.open_meta_data_ed());
        }

        if full {
            menu.borrow_mut().remove_last_row_if_group(true);
        }

        if batocera {
            menu.borrow_mut()
                .set_max_height(renderer::get_screen_height() as f32 * 0.85);
        }

        // `~GuiGamelistOptions` runs when the menu is deleted, as in ES,
        // not when its memory is released after the event (a full reload
        // dropped it after the view controller was gone: abort)
        let close_state = state.clone();
        window::set_close_hook(base.id(), Rc::new(move || close_state.close()));

        let mut gui = Self {
            base,
            menu,
            jump_to_letter_list,
            text_filter,
            state,
        };

        // center the menu
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let size = gui.base.size();
        let menu_size = gui.menu.borrow().get_size();
        let center = Vec2::new((size.x - menu_size.x) / 2.0, (size.y - menu_size.y) / 2.0);
        if animate_menus() {
            // Batocera: `mMenu.animateTo(center)`, a zoom and a fade
            gui.menu.borrow_mut().animate_to(
                center,
                center,
                animate_flags::OPACITY | animate_flags::SCALE,
            );
        } else {
            gui.menu.borrow_mut().set_position(center.x, center.y, 0.0);
        }
        gui
    }

    /// Batocera 43.1's collection entries: in a custom collection (in the
    /// bundle: the one under the cursor), DYNAMIC COLLECTION with EDIT
    /// DYNAMIC COLLECTION FILTERS or CUSTOM COLLECTION, then DELETE
    /// COLLECTION; in a filtered game system or the all-games collection,
    /// COLLECTION with CREATE NEW DYNAMIC COLLECTION.
    fn add_batocera_collection_entries(
        menu: &Rc<RefCell<MenuComponent>>,
        state: &Rc<State>,
        bundle_name: Option<&str>,
    ) {
        let system = &state.system;
        let entry = |label: &str, func: Rc<dyn Fn()>| {
            menu.borrow_mut()
                .add_entry(label, false, Some(func), false, false, "", true);
        };
        let collection_name = state.get_custom_collection_name();
        if ext::is_custom_collection(&collection_name) && bundle_name != Some(&collection_name) {
            if is_dynamic_collection(&collection_name) {
                menu.borrow_mut()
                    .add_group(tr("DYNAMIC COLLECTION"), false, true);
                let filter_info = dynamic_collection_filter_info(&collection_name);
                let s = state.clone();
                let edit: Rc<dyn Fn()> = Rc::new(move || s.edit_collection_filters());
                if filter_info.is_empty() {
                    entry(tr("EDIT DYNAMIC COLLECTION FILTERS"), edit);
                } else {
                    menu.borrow_mut().add_with_description(
                        tr("EDIT DYNAMIC COLLECTION FILTERS"),
                        &filter_info,
                        None,
                        Some(edit),
                        false,
                        false,
                        "",
                        true,
                    );
                }
            } else {
                menu.borrow_mut()
                    .add_group(tr("CUSTOM COLLECTION"), false, true);
            }
            let s = state.clone();
            entry(
                tr("DELETE COLLECTION"),
                Rc::new(move || s.delete_collection()),
            );
        } else if (!system.is_collection() || system.get_name() == "all")
            && system.get_index().borrow().is_filtered()
        {
            menu.borrow_mut().add_group(tr("COLLECTION"), false, true);
            let s = state.clone();
            entry(
                tr("CREATE NEW DYNAMIC COLLECTION"),
                Rc::new(move || s.create_new_collection_filter()),
            );
        }
    }

    /// The magnifier of FILTER GAMES BY TEXT: the menu theme's
    /// `searchIcon`, else Batocera's `:/search.svg`. That picture is not
    /// bundled (its licence is unknown): it is Batocera's own resource,
    /// found on a Batocera installation (Batocera's images are looked up
    /// first there); elsewhere, or when it is missing, the menu's arrow.
    fn search_icon(arrow: &str) -> String {
        let themed = crate::core::theme_data::menu::get_menu_theme()
            .get_menu_icon("searchIcon")
            .to_owned();
        if !themed.is_empty() {
            return themed;
        }
        if crate::core::installation::is_batocera()
            && crate::core::resources::resource_manager::file_exists(":/search.svg")
        {
            return ":/search.svg".to_owned();
        }
        arrow.to_owned()
    }

    /// `addTextFilterToMenu` (Batocera): FILTER GAMES BY TEXT, showing
    /// the current text; the popup's text filters the list at once.
    fn add_text_filter_to_menu(
        menu: &Rc<RefCell<MenuComponent>>,
        state: &Rc<State>,
    ) -> Rc<RefCell<TextComponent>> {
        let theme = menu_theme();
        let font = theme.text_font();
        let color = theme.text_color;

        let mut row = ComponentListRow::new();

        let lbl = gui_component::make(TextComponent::with_text(
            tr("FILTER GAMES BY TEXT"),
            font.clone(),
            color,
            Alignment::start(),
        ));
        row.add_element(lbl, true, true); // label

        let search_text = state
            .system
            .get_index()
            .borrow()
            .get_text_filter()
            .to_owned();
        let text_filter = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(&search_text),
            font.clone(),
            color,
            Alignment::Right,
        ));
        row.add_element(text_filter.clone(), true, true);

        let spacer = gui_component::make(BasicComponent::default());
        spacer
            .borrow_mut()
            .set_size(renderer::get_screen_width() as f32 * 0.005, 0.0);
        row.add_element(spacer, false, true);

        let bracket = gui_component::make(ImageComponent::new());
        {
            let mut b = bracket.borrow_mut();
            b.set_image(&Self::search_icon(&theme.icon_arrow), false);
            b.set_resize(0.0, font.get_letter_height());
        }
        row.add_element(bracket, false, true);

        let s = state.clone();
        let target = text_filter.clone();
        let update_val: OkCallback = Rc::new(move |new_val: &str| {
            target
                .borrow_mut()
                .set_value(&string_util::to_upper(new_val));
            s.set_text_filter(new_val);
        });

        row.make_accept_input_handler(move || {
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                tr("FILTER GAMES BY TEXT"),
                &search_text,
                update_val.clone(),
                false,
            )));
        });

        menu.borrow_mut().add_row(&row, false);
        text_filter
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mJumpToLetterList`.
    pub fn jump_to_letter_list(&self) -> Option<&Rc<RefCell<OptionListComponent<String>>>> {
        self.jump_to_letter_list.as_ref()
    }

    /// `mListSort`.
    #[cfg(test)]
    pub fn list_sort(&self) -> Option<Rc<RefCell<OptionListComponent<u32>>>> {
        self.state.list_sort.borrow().clone()
    }

    /// `mTextFilter` (Batocera).
    pub fn text_filter(&self) -> Option<&Rc<RefCell<TextComponent>>> {
        self.text_filter.as_ref()
    }
}

/// The rows of [`add_folder_choices`]: the folder, and each option's key
/// and list.
type FolderChoices = (
    FileDataRef,
    Vec<(&'static str, Rc<RefCell<OptionListComponent<String>>>)>,
);

/// Degauss's Folder Options in VIEW OPTIONS: FOLDER POSITION and GAME NAME
/// DISPLAY of the folder the list shows, the system's own at its top
/// (`folder_options`), USE GLOBAL by default. No FOLDER POSITION where
/// folders are never listed (SHOW FOLDERS): it would change nothing.
fn add_folder_choices(
    menu: &Rc<RefCell<MenuComponent>>,
    state: &State,
    system: &SystemDataRef,
    open: Option<&FileDataRef>,
) {
    use crate::app::views::folder_options::{self, FOLDERS_KEY, NAMES_KEY};
    use crate::app::views::gamelist::name_tags::NameTags;
    let folder = open.unwrap_or(system.get_root_folder()).clone();
    let row = |title: &'static str, key: &'static str, choices: &[(&str, &str)]| {
        let current = folder_options::get(&folder, key);
        let list = OptionListComponent::<String>::new(title, false);
        for &(label, value) in choices {
            list.borrow_mut()
                .add(label, value.to_owned(), value == current);
        }
        menu.borrow_mut()
            .add_with_label(title, list.clone(), false, true);
        (key, list)
    };
    let places = folder_options::folder_place_choices();
    let mut names = vec![(tr("USE GLOBAL"), "")];
    names.extend(NameTags::choices());
    let mut rows = Vec::with_capacity(2);
    if system.get_folder_view_mode() != "never" {
        rows.push(row(tr("FOLDER POSITION"), FOLDERS_KEY, &places));
    }
    rows.push(row(tr("GAME NAME DISPLAY"), NAMES_KEY, &names));
    *state.folder_choices.borrow_mut() = Some((folder, rows));
}

impl State {
    /// Saves the open folder's changed choices and shows them.
    fn save_folder_choices(&self) {
        use crate::app::views::folder_options;
        let Some((folder, rows)) = self.folder_choices.borrow_mut().take() else {
            return;
        };
        let mut changed = false;
        for (key, list) in rows {
            let value = list.borrow().get_selected();
            if value != folder_options::get(&folder, key) {
                folder_options::set(&folder, key, &value);
                changed = true;
            }
        }
        if changed {
            crate::core::system_conf::save();
            self.get_gamelist()
                .borrow_mut()
                .on_file_changed(self.system.get_root_folder(), FileChangeType::FileSorted);
        }
    }

    /// `~GuiGamelistOptions`: run when the menu is deleted (a window close
    /// hook, see [`window::set_close_hook`]), while the view controller
    /// and the system still exist, as in ES.
    fn close(&self) {
        // Degauss's folder rotation: a new choice previewed (the display
        // turned once the menu is gone, saved if kept)
        if let Some((folder, list)) = self.folder_rotation.borrow_mut().take() {
            use crate::app::views::folder_rotation;
            let selected = list.borrow().get_selected();
            let rotation = selected.parse::<i32>().ok();
            if rotation == folder_rotation::folder_rotation(&folder) {
                folder_rotation::apply_for(Some(&folder));
            } else {
                folder_rotation::preview(&folder, rotation);
            }
        }

        self.save_folder_choices();

        let root = self.system.get_root_folder().clone();
        // apply sort (Batocera: remembered for the system)
        let list_sort = self.list_sort.borrow().clone();
        let save_sort = !self.from_placeholder.get() || self.save_sort_in_bundle.get();
        if let (true, false, Some(list_sort)) = (save_sort, self.jump_to_selected.get(), list_sort)
        {
            let selected_id = list_sort.borrow().get_selected();
            let selected_sort = file_sorts::get_sort_type(selected_id);
            if root.get_sort_description() != selected_sort.description {
                file_sorts::set_system_sort_id(self.system.get_name(), selected_id);
                settings::save_file();
                root.sort(&selected_sort); // will also recursively sort children
                // notify that the root folder was sorted
                self.get_gamelist()
                    .borrow_mut()
                    .on_file_changed(&root, FileChangeType::FileSorted);
            }
        }

        // Batocera (V2): the system's view style; a new style forgets the
        // theme options chosen for the system's view, and the view is
        // rebuilt with its theme
        if let Some(view_mode) = self.view_mode.borrow().as_ref() {
            let selected = view_mode.borrow().get_selected();
            let wanted = if selected == "automatic" {
                ""
            } else {
                selected.as_str()
            };
            if view_controller::system_view_mode(&self.system) != wanted {
                let prefix = format!("subset.{}.", self.system.get_theme_folder());
                for key in settings::string_keys_starting_with(&prefix) {
                    settings::set_string(&key, "");
                }
            }
            let grid_size = view_controller::system_grid_size_override(&self.system);
            if view_controller::set_system_view_mode(&self.system, &selected, grid_size) {
                settings::save_file();
                ext::reload_game_list_view_with_theme(&self.system);
                return;
            }
        }

        if self.filters_changed.get() || self.metadata_changed.get() {
            // force refresh of cursor list position
            ext::game_list_view(&self.system)
                .borrow_mut()
                .set_viewport_top(REFRESH_LIST_CURSOR_POS);
            // re-display the elements for whatever new or renamed game is selected
            ext::reload_game_list_view(&self.system);
            if self.filters_changed.get() {
                // trigger repaint of cursor and list detail
                self.get_gamelist()
                    .borrow_mut()
                    .on_file_changed(&root, FileChangeType::FileSorted);
            }
        }
    }
}

impl Drop for GuiGamelistOptions {
    /// `~GuiGamelistOptions`, for a menu dropped without being removed
    /// from the window (it has already run otherwise).
    fn drop(&mut self) {
        window::run_close_hook(self.base.id());
    }
}

impl GuiComponent for GuiGamelistOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `onMouseClick` (I8): a click outside the menu closes it
    /// (`delete this`).
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.menu.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || {
            window::remove_gui(self.base.id());
        })
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if (config.is_mapped_to(crate::core::input_config::button_back(), input)
            || config.is_mapped_to("select", input))
            && input.value != 0
        {
            // delete this
            window::remove_gui(self.id());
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
        prompts
    }
}

/// What VIEW PAD TO KEYBOARD INFORMATION shows on a Batocera
/// installation: the game's mapping, else its system's when valid; `None`
/// elsewhere (no file read).
fn pad_to_key_information(
    file: &FileDataRef,
    src_system: &SystemDataRef,
) -> Option<crate::app::keyboard_mapping::MapContainer> {
    use crate::app::keyboard_mapping::{self, MapContainer};

    if !crate::core::installation::is_batocera() {
        return None;
    }
    if keyboard_mapping::game_has_keyboard_mapping(file) {
        return Some(MapContainer::Game(file.clone()));
    }
    keyboard_mapping::system_keyboard_mapping(src_system)
        .is_valid()
        .then(|| MapContainer::System(src_system.clone()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::file_data::FileData;
    use crate::app::file_filter_index::FilterIndexType;
    use crate::app::guis::gui_game_options::tests::{entry_description, entry_text, first_element};
    use crate::app::guis::test_util::{
        self, A, B, DOWN, Fixture, LEFT, RIGHT, SELECT, UP, ext as fake,
    };
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    use crate::core::components::i_list::IListComponent;
    use crate::core::gui_component::BasicComponent;
    use crate::core::input_config::InputConfig as Config;
    use crate::core::window::ScreenSaver;

    /// The fakes of the `ext` module: the shared gamelist fakes, plus the
    /// dynamic collection calls, logged.
    pub(crate) mod ext {
        pub use crate::app::guis::test_util::ext::{
            children_list_to_display, custom_collections_bundle, delete_collection_files,
            exit_edit_mode, game_list_view, get_editing_collection, get_random_collection,
            is_custom_collection, is_editing, log, recreate_collection, reload_game_list_view,
            set_edit_mode,
        };

        pub fn delete_custom_collection(name: &str) -> bool {
            log(format!("delete collection {name}"));
            true
        }

        /// The filter file of the collection, as the manager loads it.
        pub fn collection_filter(
            name: &str,
        ) -> Option<std::rc::Rc<std::cell::RefCell<crate::app::file_filter_index::CollectionFilter>>>
        {
            let mut filter = crate::app::file_filter_index::CollectionFilter::new();
            filter
                .load(&crate::app::file_filter_index::CollectionFilter::path_for(
                    name,
                ))
                .then(|| std::rc::Rc::new(std::cell::RefCell::new(filter)))
        }

        /// A collection system named `name`.
        pub fn collection_system(name: &str) -> Option<crate::app::system_data::SystemDataRef> {
            let env = std::rc::Rc::new(crate::app::system_data::SystemEnvironmentData::default());
            Some(crate::app::system_data::SystemData::new(
                name, name, env, name, true,
            ))
        }

        pub fn reload_game_list_view_with_theme(system: &crate::app::system_data::SystemDataRef) {
            log(format!("reload view and theme {}", system.get_name()));
        }

        pub fn get_valid_new_collection_name(name: &str) -> String {
            name.to_owned()
        }

        pub fn reload_collections(go_to: Option<&str>) {
            log(format!("reload collections {}", go_to.unwrap_or("-")));
        }

        pub fn add_new_custom_collection(name: &str) {
            log(format!("new collection {name}"));
        }
    }

    fn open(system: &SystemDataRef) -> Rc<RefCell<GuiGamelistOptions>> {
        // the ViewController's place
        if window::get_gui_stack_size() == 0 {
            window::push_gui(gui_component::make(BasicComponent::default()));
        }
        let gui = gui_component::make(GuiGamelistOptions::new(system));
        window::push_gui(gui.clone());
        window::flush_deferred();
        gui
    }

    fn labels(gui: &Rc<RefCell<GuiGamelistOptions>>) -> Vec<String> {
        let gui = gui.borrow();
        let menu = gui.menu().borrow();
        let list = menu.list().borrow();
        list.ilist()
            .entries
            .iter()
            .map(|e| entry_text(&e.data.elements[0].component))
            .collect()
    }

    fn row_of(gui: &Rc<RefCell<GuiGamelistOptions>>, label: &str) -> usize {
        labels(gui)
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("no row {label}"))
    }

    /// Moves to the row `label` (from the first row) and presses A.
    fn select(cfg: &Config, gui: &Rc<RefCell<GuiGamelistOptions>>, label: &str) {
        repeat(cfg, DOWN, row_of(gui, label));
        test_util::press(cfg, A);
    }

    fn letters(gui: &Rc<RefCell<GuiGamelistOptions>>) -> (Vec<String>, String) {
        let gui = gui.borrow();
        let list = gui.jump_to_letter_list().unwrap().borrow();
        (
            list.names().map(str::to_owned).collect(),
            list.get_selected(),
        )
    }

    fn top_is<T: 'static>() -> bool {
        window::peek_gui().is_some_and(|g| g.borrow().as_any().is::<T>())
    }

    fn nes(fx: &Fixture) -> SystemDataRef {
        fx.system(
            "nes",
            &[],
            &[
                "1942.nes",
                "Castlevania.nes",
                "Contra.nes",
                "metroid.nes",
                "Zelda.nes",
                "_secret.nes",
                "~tilde.nes",
            ],
        )
    }

    /// A collection system (no ROM folder) holding `children`.
    fn collection(name: &str, children: &[&FileDataRef]) -> SystemDataRef {
        crate::app::collection_system_manager::ensure_init_for_tests();
        let env = Rc::new(SystemEnvironmentData::default());
        let system = SystemData::new(name, name, env, name, true);
        let root = system.get_root_folder();
        for c in children {
            root.add_child(c);
        }
        root.sort(&SORT_TYPES[0]);
        system
    }

    /// Presses `id` `n` times.
    fn repeat(cfg: &Config, id: i32, n: usize) {
        for _ in 0..n {
            test_util::press(cfg, id);
        }
    }

    #[test]
    fn initial_letters() {
        assert_eq!(initial_letter("Zelda").as_deref(), Some("Z"));
        assert_eq!(initial_letter("metroid").as_deref(), Some("M"));
        // Unicode letters (Batocera bug fixed: not their first byte)
        assert_eq!(initial_letter("été").as_deref(), Some("É"));
        // Hangul: the initial consonant; vowels have none
        assert_eq!(initial_letter("가나다").as_deref(), Some("ㄱ"));
        assert_eq!(initial_letter("한국").as_deref(), Some("ㅎ"));
        assert_eq!(initial_letter("ㅋㅋ").as_deref(), Some("ㅋ"));
        assert_eq!(initial_letter("ㅏ"), None);
        assert_eq!(initial_letter(""), None);
    }

    /// The letters and the jump read the names in place: the same
    /// answers as from `get_name()`.
    #[test]
    fn letters_and_jumps_of_a_list() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let files = system.get_root_folder().get_children().clone();
        let mut expected: Vec<String> = files
            .iter()
            .filter_map(|f| initial_letter(&f.get_name()))
            .collect();
        expected.sort();
        expected.dedup();
        assert_eq!(entries_letters(&files), expected);
        for letter in &expected {
            // the first entry of the last run of the letter
            let i = letter_position(&files, letter).unwrap();
            assert_eq!(initial_letter(&files[i].get_name()).as_ref(), Some(letter));
            assert!(i == 0 || initial_letter(&files[i - 1].get_name()).as_ref() != Some(letter));
        }
        assert_eq!(letter_position(&files, "Q"), None);
    }

    /// Degauss's Folder Options: FOLDER SCREEN ROTATION inside a folder
    /// only, saved for that folder when the menu closes, the display then
    /// asked to turn.
    #[test]
    fn folder_screen_rotation_row() {
        use crate::app::guis::gui_rotation_preview;
        use crate::app::views::folder_rotation;
        const ROW: &str = "FOLDER SCREEN ROTATION";
        let fx = Fixture::new();
        let system = fx.system("arcade", &[], &["vert/a.nes", "b.nes"]);
        let vert = test_util::child(system.get_root_folder(), "vert");
        let a = test_util::child(&vert, "a");
        let view = fake::set_view(&system, &a);
        // at the system's top: none
        let gui = open(&system);
        assert!(!labels(&gui).iter().any(|l| l == ROW));
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();

        view.borrow_mut().open = Some(vert.clone());
        let gui = open(&system);
        let labels = labels(&gui);
        let row = labels.iter().position(|l| l == ROW).unwrap();
        assert_eq!(labels[row - 1], "GAME NAME DISPLAY");
        let list = gui
            .borrow()
            .state
            .folder_rotation
            .borrow()
            .as_ref()
            .unwrap()
            .1
            .clone();
        // USE GLOBAL selected
        assert_eq!(list.borrow().get_selected(), "");
        list.borrow_mut().clear();
        list.borrow_mut()
            .add_range(&folder_rotation::choices(), "1");
        let _ = folder_rotation::take_request();
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        // previewed (Degauss): turned at once, saved only when kept
        assert_eq!(folder_rotation::folder_rotation(&vert), None);
        assert_eq!(folder_rotation::wanted(Some(&vert)), 1);
        assert_eq!(folder_rotation::take_request(), Some(1));
        gui_rotation_preview::on_turned(true);
        gui_rotation_preview::show_ready();
        // reverted: the saved choice shown again, nothing saved
        assert!(gui_rotation_preview::answer_shown(false));
        assert_eq!(folder_rotation::folder_rotation(&vert), None);
        assert_eq!(folder_rotation::wanted(Some(&vert)), 0);

        // chosen again and kept
        let gui = open(&system);
        let list = gui
            .borrow()
            .state
            .folder_rotation
            .borrow()
            .as_ref()
            .unwrap()
            .1
            .clone();
        assert_eq!(list.borrow().get_selected(), "");
        list.borrow_mut().clear();
        list.borrow_mut()
            .add_range(&folder_rotation::choices(), "1");
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        assert_eq!(folder_rotation::take_request(), Some(1));
        gui_rotation_preview::on_turned(true);
        gui_rotation_preview::show_ready();
        assert!(gui_rotation_preview::answer_shown(true));
        assert_eq!(folder_rotation::folder_rotation(&vert), Some(1));
        // opened again: the folder's choice selected
        let gui = open(&system);
        let list = gui
            .borrow()
            .state
            .folder_rotation
            .borrow()
            .as_ref()
            .unwrap()
            .1
            .clone();
        assert_eq!(list.borrow().get_selected(), "1");
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        assert_eq!(folder_rotation::folder_rotation(&vert), Some(1));
        set_folder_rotation_back(&vert);
    }

    /// A folder choice that does not turn the screen (OFF while the
    /// global rotation is 0) is saved at once, without a question.
    #[test]
    fn a_folder_rotation_that_does_not_turn_is_saved_at_once() {
        use crate::app::guis::gui_rotation_preview;
        use crate::app::views::folder_rotation;
        let fx = Fixture::new();
        let system = fx.system("arcade", &[], &["vert/a.nes", "b.nes"]);
        let vert = test_util::child(system.get_root_folder(), "vert");
        let a = test_util::child(&vert, "a");
        let view = fake::set_view(&system, &a);
        view.borrow_mut().open = Some(vert.clone());
        let gui = open(&system);
        let list = gui
            .borrow()
            .state
            .folder_rotation
            .borrow()
            .as_ref()
            .unwrap()
            .1
            .clone();
        list.borrow_mut().clear();
        list.borrow_mut()
            .add_range(&folder_rotation::choices(), "0");
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        assert_eq!(folder_rotation::take_request(), None);
        assert!(!gui_rotation_preview::is_pending());
        assert_eq!(folder_rotation::folder_rotation(&vert), Some(0));
        set_folder_rotation_back(&vert);
    }

    /// Degauss's FOLDER POSITION and GAME NAME DISPLAY: USE GLOBAL at
    /// first, saved for the folder shown when the menu closes.
    #[test]
    fn folder_choices_are_saved_for_the_folder_shown() {
        use crate::app::views::folder_options::{self, FOLDERS_KEY, NAMES_KEY};
        let fx = Fixture::new();
        let system = fx.system("arcade", &[], &["vert/a.nes", "b.nes"]);
        // folders never listed (the default): no FOLDER POSITION
        fake::set_view(&system, &test_util::child(system.get_root_folder(), "b"));
        let gui = open(&system);
        assert!(!labels(&gui).iter().any(|l| l == "FOLDER POSITION"));
        assert!(labels(&gui).iter().any(|l| l == "GAME NAME DISPLAY"));
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        settings::set_string("FolderViewMode", "always");
        let root = system.get_root_folder().clone();
        let vert = test_util::child(&root, "vert");
        let view = fake::set_view(&system, &test_util::child(&vert, "a"));
        view.borrow_mut().open = Some(vert.clone());
        let choose = |row: usize, value: &str| {
            let gui = open(&system);
            let (folder, rows) = gui.borrow().state.folder_choices.borrow().clone().unwrap();
            assert!(folder == vert);
            rows[row].1.borrow_mut().clear();
            rows[row]
                .1
                .borrow_mut()
                .add_range(&[("chosen", value)], value);
            window::remove_gui(gui.borrow().id());
            window::flush_deferred();
        };
        // untouched: nothing saved
        choose(0, "");
        assert_eq!(folder_options::get(&vert, FOLDERS_KEY), "");
        choose(0, "last");
        choose(1, "region");
        assert_eq!(folder_options::get(&vert, FOLDERS_KEY), "last");
        assert_eq!(folder_options::get(&vert, NAMES_KEY), "region");
        assert_eq!(folder_options::get(&root, FOLDERS_KEY), "");
        choose(0, "");
        choose(1, "");
        assert_eq!(folder_options::get(&vert, FOLDERS_KEY), "");
        assert_eq!(folder_options::get(&vert, NAMES_KEY), "");
        settings::set_string("FolderViewMode", "never");
    }

    fn set_folder_rotation_back(folder: &FileDataRef) {
        crate::app::views::folder_rotation::set_folder_rotation(folder, None);
    }

    #[test]
    fn rows_of_a_game_list() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let metroid = test_util::child(system.get_root_folder(), "metroid");
        fake::set_view(&system, &metroid);

        let gui = open(&system);
        assert_eq!(
            gui.borrow().menu().borrow().title().borrow().text(),
            "OPTIONS"
        );
        assert_eq!(
            labels(&gui),
            [
                "FILTER GAMES BY TEXT",
                "FILTER GAMELIST",
                "SELECT RANDOM GAME",
                "JUMP TO ...",
                "SORT GAMES BY",
                "VIEW CUSTOMIZATION",
                "GAME NAME DISPLAY",
                "EDIT THIS GAME'S METADATA"
            ]
        );
        // the initials of the list (any character), upper-cased; the
        // cursor's is selected
        assert_eq!(
            letters(&gui),
            (
                ["1", "C", "M", "Z", "_", "~"].map(String::from).to_vec(),
                "M".to_owned()
            )
        );
        // Batocera's sorts, with their icons
        let sort = gui.borrow().list_sort().unwrap();
        assert_eq!(sort.borrow().names().count(), 28);
        assert_eq!(sort.borrow().get_selected(), 0);
        let first = file_sorts::get_sort_type(0);
        assert_eq!(
            sort.borrow().names().next().unwrap(),
            first.icon.to_owned() + tr(first.description)
        );
        // centered
        let menu_size = gui.borrow().menu().borrow().get_size();
        assert_eq!(
            gui.borrow().menu().borrow().get_position(),
            crate::core::math::Vec3::new(
                (1280.0 - menu_size.x) / 2.0,
                (720.0 - menu_size.y) / 2.0,
                0.0
            )
        );
        let prompts = gui.borrow_mut().get_help_prompts();
        assert_eq!(prompts.last(), Some(&("b".to_owned(), "close".to_owned())));
        assert_eq!(
            gui.borrow_mut().get_help_style().position,
            HelpStyle::new().position
        );
        test_util::clear_stack();

        // under another sort: jump offered, the sort selected
        system.get_root_folder().sort(&SORT_TYPES[2]);
        settings::set_bool("ForceDisableFilters", true);
        let gui = open(&system);
        assert_eq!(
            labels(&gui),
            [
                "SELECT RANDOM GAME",
                "JUMP TO ...",
                "SORT GAMES BY",
                "VIEW CUSTOMIZATION",
                "GAME NAME DISPLAY",
                "EDIT THIS GAME'S METADATA"
            ]
        );
        assert_eq!(gui.borrow().list_sort().unwrap().borrow().get_selected(), 2);
        settings::set_bool("ForceDisableFilters", false);
        test_util::clear_stack();
        system.get_root_folder().sort(&SORT_TYPES[0]);

        // kiosk: no collection or metadata entries
        settings::set_bool("ForceKiosk", true);
        let gui = open(&system);
        let l = labels(&gui);
        assert_eq!(l.last().unwrap(), "SORT GAMES BY");
        assert!(!l.contains(&"EDIT THIS GAME'S METADATA".to_owned()));
        settings::set_bool("ForceKiosk", false);
        // closing without change: nothing happens
        test_util::clear_stack();
        assert!(fake::take_log().is_empty());
    }

    #[test]
    fn jumping_to_a_letter() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let root = system.get_root_folder();
        let metroid = test_util::child(root, "metroid");
        fake::set_view(&system, &metroid);
        let cfg = test_util::keyboard();

        // "C": the first game starting with C
        let gui = open(&system);
        repeat(&cfg, DOWN, row_of(&gui, "JUMP TO ..."));
        test_util::press(&cfg, LEFT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["view cursor Castlevania false"]);

        // under another sort: sorted by name first, remembered
        root.sort(&SORT_TYPES[2]);
        file_sorts::set_system_sort_id("nes", 2);
        fake::set_view(&system, &metroid);
        let gui = open(&system);
        repeat(&cfg, DOWN, row_of(&gui, "JUMP TO ..."));
        repeat(&cfg, RIGHT, 2);
        test_util::press(&cfg, A);
        assert_eq!(
            fake::take_log(),
            ["view changed NES FileSorted", "view cursor _secret false"]
        );
        assert_eq!(root.get_sort_description(), "name, ascending");
        assert_eq!(file_sorts::get_system_sort_id("nes"), 0);
    }

    #[test]
    fn opens_with_a_zoom_with_a_batocera_theme_only() {
        use crate::core::components::test_util::use_blur_menu_theme;
        let fx = Fixture::new();
        let system = nes(&fx);
        fake::set_view(
            &system,
            &test_util::child(system.get_root_folder(), "metroid"),
        );

        use_blur_menu_theme(false);
        let gui = open(&system);
        assert!(!gui.borrow().menu().borrow().is_opening());
        drop(gui);

        use_blur_menu_theme(true);
        let gui = open(&system);
        let menu = gui.borrow().menu().clone();
        assert!(menu.borrow().is_opening());
        assert_eq!(menu.borrow().get_scale(), 0.0);
        gui.borrow_mut().update(400);
        let size = menu.borrow().get_size();
        assert!(!menu.borrow().is_opening());
        assert_eq!(menu.borrow().get_scale(), 1.0);
        assert_eq!(
            menu.borrow().get_position().x,
            (renderer::get_screen_width() as f32 - size.x) / 2.0
        );
        use_blur_menu_theme(false);
    }

    #[test]
    fn closing_applies_and_remembers_the_sort() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let root = system.get_root_folder();
        fake::set_view(&system, &test_util::child(root, "metroid"));
        let cfg = test_util::keyboard();

        let gui = open(&system);
        repeat(&cfg, DOWN, row_of(&gui, "SORT GAMES BY"));
        drop(gui);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, SELECT);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(root.get_sort_description(), "name, descending");
        assert_eq!(test_util::names(root)[0], "~tilde");
        assert_eq!(fake::take_log(), ["view changed NES FileSorted"]);
        assert_eq!(file_sorts::get_system_sort_id("nes"), 1);

        // the same sort again: nothing to do
        open(&system);
        test_util::press(&cfg, B);
        assert!(fake::take_log().is_empty());

        // a Batocera sort
        let gui = open(&system);
        repeat(&cfg, DOWN, row_of(&gui, "SORT GAMES BY"));
        drop(gui);
        test_util::press(&cfg, LEFT);
        test_util::press(&cfg, LEFT);
        test_util::press(&cfg, B);
        assert_eq!(file_sorts::get_system_sort_id("nes"), 27);
        assert_eq!(
            root.get_sort_description(),
            file_sorts::get_sort_type(27).description
        );
        file_sorts::set_system_sort_id("nes", 0);
    }

    /// The destructor runs when the menu is deleted, before anything the
    /// event deferred (a full reload deletes the menus, then drops the
    /// view controller the destructor reaches).
    #[test]
    fn closing_applies_the_sort_when_the_menu_is_deleted() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let root = system.get_root_folder();
        fake::set_view(&system, &test_util::child(root, "metroid"));
        let cfg = test_util::keyboard();

        let gui = open(&system);
        repeat(&cfg, DOWN, row_of(&gui, "SORT GAMES BY"));
        test_util::press(&cfg, RIGHT);
        let late = Rc::new(RefCell::new(Vec::new()));
        let l = late.clone();
        window::defer(move || l.borrow_mut().push(fake::take_log()));
        crate::app::guis::gui_settings::delete_guis_above_view_controller();
        // applied now, the memory released later
        assert_eq!(fake::take_log(), ["view changed NES FileSorted"]);
        assert_eq!(file_sorts::get_system_sort_id("nes"), 1);
        assert_eq!(Rc::strong_count(&gui), 2);
        window::flush_deferred();
        assert_eq!(Rc::strong_count(&gui), 1);
        assert_eq!(*late.borrow(), [Vec::<String>::new()]);
        // dropping it runs nothing more
        drop(gui);
        assert!(fake::take_log().is_empty());
        file_sorts::set_system_sort_id("nes", 0);
    }

    #[test]
    fn view_style_is_stored_and_rebuilds_the_view() {
        let fx = Fixture::new();
        std::fs::create_dir_all(format!("{}/bato", fx.roms)).unwrap();
        std::fs::write(
            format!("{}/bato/theme.xml", fx.roms),
            "<theme><formatVersion>7</formatVersion>\
             <view name=\"basic\"><text name=\"t\"/></view>\
             <view name=\"detailed\"><text name=\"t\"/></view>\
             <view name=\"grid\"><imagegrid name=\"gamegrid\"/></view>\
             <customView name=\"Boxes\" inherits=\"grid\"/></theme>",
        )
        .unwrap();
        let system = fx.system("bato", &[], &["a.nes", "b.nes"]);
        let root = system.get_root_folder();
        fake::set_view(&system, &test_util::child(root, "a"));
        settings::set_string("subset.bato.colorset", "dark");
        let cfg = test_util::keyboard();

        let gui = open(&system);
        let l = labels(&gui);
        let style = row_of(&gui, "GAMELIST VIEW STYLE");
        assert_eq!(l[style + 1], "VIEW CUSTOMIZATION");
        repeat(&cfg, DOWN, style);
        drop(gui);
        // automatic -> the theme's first view
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        let stored = view_controller::system_view_mode(&system);
        assert!(!stored.is_empty());
        // the system's theme options are forgotten, the view rebuilt
        assert_eq!(settings::get_string_or("subset.bato.colorset", ""), "");
        assert_eq!(fake::take_log(), ["reload view and theme bato"]);

        // unchanged: nothing done
        open(&system);
        test_util::press(&cfg, B);
        assert!(fake::take_log().is_empty());
        view_controller::set_system_view_mode(&system, "automatic", crate::core::math::Vec2::ZERO);
    }

    #[test]
    fn filtering_refreshes_the_view() {
        let fx = Fixture::new();
        let system = nes(&fx);
        fake::set_view(
            &system,
            &test_util::child(system.get_root_folder(), "Zelda"),
        );
        let cfg = test_util::keyboard();

        let gui = open(&system);
        select(&cfg, &gui, "FILTER GAMELIST");
        drop(gui);
        assert!(top_is::<GuiGamelistFilter>());
        test_util::press(&cfg, B);
        assert!(top_is::<GuiGamelistOptions>());
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(
            fake::take_log(),
            [
                "view viewport -1",
                "reload nes",
                "view changed NES FileSorted"
            ]
        );
    }

    #[test]
    fn text_filter_summary_and_reset() {
        let fx = Fixture::new();
        let system = nes(&fx);
        fake::set_view(
            &system,
            &test_util::child(system.get_root_folder(), "Zelda"),
        );
        let cfg = test_util::keyboard();

        // the popup's text filters the list at once
        let gui = open(&system);
        test_util::press(&cfg, A);
        assert!(top_is::<GuiTextEditPopup>());
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        let state = gui.borrow().state.clone();
        drop(gui);
        state.set_text_filter("zel");
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(system.get_index().borrow().get_text_filter(), "zel");
        assert_eq!(
            fake::take_log(),
            [
                "view viewport -1",
                "reload nes",
                "view changed NES FileSorted"
            ]
        );

        // filtered: RESET FILTERS, the text, the active filters under
        // FILTER GAMELIST (F11), CREATE NEW DYNAMIC COLLECTION
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        system.get_index().borrow_mut().remove_from_index(&zelda);
        zelda.metadata.borrow_mut().set("genre", "Adventure");
        system.get_index().borrow_mut().add_to_index(&zelda);
        // (Batocera's genre 13; the genres are indexed when a menu asks)
        system
            .get_index()
            .borrow_mut()
            .ensure_extended_index(system.get_root_folder());
        system
            .get_index()
            .borrow_mut()
            .set_filter(FilterIndexType::GenreFilter, &["13".to_owned()]);
        let gui = open(&system);
        let l = labels(&gui);
        assert_eq!(l[0], "RESET FILTERS");
        assert_eq!(l[1], "FILTER GAMES BY TEXT");
        assert_eq!(gui.borrow().text_filter().unwrap().borrow().text(), "ZEL");
        let menu = gui.borrow().menu().clone();
        assert_eq!(entry_text(&first_element(&menu, 2)), "FILTER GAMELIST");
        assert_eq!(
            entry_description(&first_element(&menu, 2)),
            "GENRE : Adventure"
        );
        assert!(l.contains(&"CREATE NEW DYNAMIC COLLECTION".to_owned()));

        // RESET FILTERS
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(!system.get_index().borrow().is_filtered());
        fake::take_log();
    }

    /// FILTER GAMES BY TEXT ends with Batocera's magnifier on a Batocera
    /// installation (its own `search.svg`, not bundled), the arrow
    /// elsewhere or when the picture is missing.
    #[test]
    fn the_text_filter_shows_batocera_s_magnifier() {
        let _fx = Fixture::new();
        let arrow = ":/arrow.svg";
        assert_eq!(GuiGamelistOptions::search_icon(arrow), arrow);
        crate::core::installation::set_batocera_for_test(true);
        let resources = format!("{}/resources", crate::core::paths::user_es());
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(format!("{resources}/search.svg"), "<svg/>").unwrap();
        assert_eq!(GuiGamelistOptions::search_icon(arrow), ":/search.svg");
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(GuiGamelistOptions::search_icon(arrow), arrow);
    }

    #[test]
    fn selecting_a_random_game() {
        let fx = Fixture::new();
        let system = nes(&fx);
        fake::set_view(
            &system,
            &test_util::child(system.get_root_folder(), "Zelda"),
        );
        let cfg = test_util::keyboard();
        let gui = open(&system);
        select(&cfg, &gui, "SELECT RANDOM GAME");
        assert_eq!(window::get_gui_stack_size(), 1);
        let log = fake::take_log();
        assert_eq!(log.len(), 1);
        assert!(log[0].starts_with("view cursor "), "{log:?}");
        assert!(log[0].ends_with(" false"));
    }

    #[test]
    fn editing_metadata() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        fake::set_view(&system, &zelda);
        let cfg = test_util::keyboard();

        let to_buttons = |cfg: &Config| {
            let editor = window::peek_gui().unwrap();
            let rows = {
                let editor = editor.borrow();
                let editor = editor.as_any().downcast_ref::<GuiMetaDataEd>().unwrap();
                editor.list().borrow().size() as usize
            };
            repeat(cfg, DOWN, rows);
        };

        // SAVE
        let gui = open(&system);
        select(&cfg, &gui, "EDIT THIS GAME'S METADATA");
        drop(gui);
        assert!(top_is::<GuiMetaDataEd>());
        to_buttons(&cfg);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert!(top_is::<GuiGamelistOptions>());
        assert_eq!(
            fake::take_log(),
            [
                "view cursor Zelda true",
                "view changed Zelda FileMetadataChanged",
                "refresh collections Zelda"
            ]
        );
        test_util::press(&cfg, B);
        assert_eq!(fake::take_log(), ["view viewport -1", "reload nes"]);

        // DELETE
        let gui = open(&system);
        select(&cfg, &gui, "EDIT THIS GAME'S METADATA");
        drop(gui);
        to_buttons(&cfg);
        repeat(&cfg, RIGHT, 3);
        test_util::press(&cfg, A);
        test_util::press(&cfg, A); // YES
        assert!(top_is::<GuiGamelistOptions>());
        assert_eq!(
            fake::take_log(),
            [
                "delete collection files Zelda",
                "view remove Zelda true true"
            ]
        );
        test_util::press(&cfg, B);
        // not a metadata change
        assert!(fake::take_log().is_empty());

        // a folder: no DELETE
        let fx_folder = fx.system("snes", &[], &["rpg/Mother.zip"]);
        let rpg = test_util::child(fx_folder.get_root_folder(), "rpg");
        fake::set_view(&fx_folder, &rpg);
        let gui = open(&fx_folder);
        assert_eq!(labels(&gui).last().unwrap(), "EDIT THIS FOLDER'S METADATA");
        select(&cfg, &gui, "EDIT THIS FOLDER'S METADATA");
        drop(gui);
        let editor = window::peek_gui().unwrap();
        let editor = editor.borrow();
        let editor = editor.as_any().downcast_ref::<GuiMetaDataEd>().unwrap();
        assert_eq!(editor.button_grid().borrow().base().get_child_count(), 2);
    }

    #[test]
    fn placeholders_only_offer_the_filters() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let env = system.get_system_env_data().clone();
        let placeholder = FileData::new(FileType::Placeholder, "<no entries>", &env, &system);
        system.get_root_folder().add_child(&placeholder);
        fake::set_view(&system, &placeholder);

        let gui = open(&system);
        assert_eq!(
            labels(&gui),
            [
                "FILTER GAMES BY TEXT",
                "FILTER GAMELIST",
                "SELECT RANDOM GAME",
                // Batocera's VIEW OPTIONS (no view style: the theme has two
                // views at most)
                "VIEW CUSTOMIZATION",
                "GAME NAME DISPLAY"
            ]
        );
        assert!(gui.borrow().list_sort().is_none());
        drop(gui);
        test_util::clear_stack();
        assert!(fake::take_log().is_empty());
    }

    #[test]
    fn batocera_43_screen() {
        let fx = Fixture::new();
        crate::core::installation::set_batocera_for_test(true);
        let system = nes(&fx);
        let metroid = test_util::child(system.get_root_folder(), "metroid");
        fake::set_view(&system, &metroid);
        // (ES's screensaver row would be offered)
        settings::set_string("ScreenSaverBehavior", "random video");

        let gui = open(&system);
        let menu = gui.borrow().menu().clone();
        assert_eq!(menu.borrow().title().borrow().text(), "VIEW OPTIONS");
        assert_eq!(
            labels(&gui),
            [
                "FILTER GAMES BY TEXT",
                "OTHER FILTERS",
                "SELECT RANDOM GAME",
                "JUMP TO GAME BEGINNING WITH THE LETTER",
                "SORT GAMES BY",
                "VIEW CUSTOMIZATION",
                "GAME NAME DISPLAY"
            ]
        );
        let buttons: Vec<String> = menu
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["BACK"]);
        // BACK closes
        let cfg = test_util::keyboard();
        repeat(&cfg, UP, 1);
        test_util::press(&cfg, A);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        test_util::clear_stack();

        // a placeholder: SORT GAMES BY too
        let env = system.get_system_env_data().clone();
        let placeholder = FileData::new(FileType::Placeholder, "<no entries>", &env, &system);
        system.get_root_folder().add_child(&placeholder);
        fake::set_view(&system, &placeholder);
        let gui = open(&system);
        assert_eq!(
            labels(&gui),
            [
                "FILTER GAMES BY TEXT",
                "OTHER FILTERS",
                "SELECT RANDOM GAME",
                "SORT GAMES BY",
                "VIEW CUSTOMIZATION",
                "GAME NAME DISPLAY"
            ]
        );
        drop(gui);
        test_util::clear_stack();
        settings::set_string("ScreenSaverBehavior", "dim");
        fake::take_log();
    }

    #[test]
    fn sorts_are_translated() {
        use crate::core::locale::{self, Catalog};
        let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
                  msgid \"name, ascending\"\nmsgstr \"NOM DU JEU, CROISSANT\"\n";
        let _lock = crate::core::test_lock::lock();
        locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", po)))));
        let label = sort_label(SORT_TYPES[0].description);
        locale::set_catalog(None);
        assert_eq!(label, "NOM DU JEU, CROISSANT");
        // ES's English otherwise
        for sort in file_sorts::get_sort_types() {
            assert_eq!(sort_label(sort.description), sort.description);
        }
    }

    #[test]
    fn batocera_43_collection_rows() {
        let fx = Fixture::new();
        crate::core::installation::set_batocera_for_test(true);
        let nes = nes(&fx);
        let zelda = test_util::child(nes.get_root_folder(), "Zelda");
        let env = Rc::new(SystemEnvironmentData::default());
        let mine_folder = FileData::new(FileType::Folder, "mine", &env, &nes);
        let bundle = collection("collections", &[&mine_folder]);
        let mine = collection("mine", &[]);

        // the bundle, on a collection: delete it, no ES edit mode
        fake::set_collections(Some(bundle.clone()), &["mine"], "", None);
        fake::set_view(&bundle, &mine_folder);
        let gui = open(&bundle);
        let l = labels(&gui);
        assert!(l.contains(&"DELETE COLLECTION".to_owned()));
        assert!(!l.contains(&"ADD/REMOVE GAMES TO THIS GAME COLLECTION".to_owned()));
        drop(gui);
        test_util::clear_stack();

        // a custom collection being edited, the random one: none of ES's
        // entries, no metadata editor
        fake::set_collections(Some(bundle.clone()), &["mine"], "mine", Some(mine.clone()));
        fake::set_view(&mine, &zelda);
        let gui = open(&mine);
        let l = labels(&gui);
        assert_eq!(l[l.len() - 2], "VIEW CUSTOMIZATION");
        assert_eq!(l[l.len() - 3], "DELETE COLLECTION");
        assert!(!l.iter().any(|l| l.starts_with("FINISH EDITING")));
        assert!(!l.contains(&"GET NEW RANDOM GAMES".to_owned()));
        assert!(!l.contains(&"EDIT THIS GAME'S METADATA".to_owned()));
        drop(gui);
        test_util::clear_stack();
        fake::take_log();
    }

    #[test]
    fn collection_rows() {
        let fx = Fixture::new();
        let nes = nes(&fx);
        let zelda = test_util::child(nes.get_root_folder(), "Zelda");
        let env = Rc::new(SystemEnvironmentData::default());
        let mine_folder = FileData::new(FileType::Folder, "mine", &env, &nes);
        let bundle = collection("collections", &[&mine_folder]);
        let mine = collection("mine", &[]);
        let cfg = test_util::keyboard();

        // the bundle, on a collection: edit it, delete it; no metadata
        // for folders
        fake::set_collections(Some(bundle.clone()), &["mine"], "", None);
        fake::set_view(&bundle, &mine_folder);
        let gui = open(&bundle);
        let l = labels(&gui);
        assert!(l.contains(&"ADD/REMOVE GAMES TO THIS GAME COLLECTION".to_owned()));
        assert_eq!(l[l.len() - 3], "DELETE COLLECTION");
        assert_eq!(l[l.len() - 2], "VIEW CUSTOMIZATION");
        select(&cfg, &gui, "ADD/REMOVE GAMES TO THIS GAME COLLECTION");
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["edit mode mine"]);

        // DELETE COLLECTION: asked first
        let gui = open(&bundle);
        select(&cfg, &gui, "DELETE COLLECTION");
        drop(gui);
        test_util::press(&cfg, A); // YES
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(
            fake::take_log(),
            ["delete collection mine", "reload collections -"]
        );

        // the bundle, on a game: edit its system's collection
        fake::set_view(&bundle, &zelda);
        let gui = open(&bundle);
        select(&cfg, &gui, "ADD/REMOVE GAMES TO THIS GAME COLLECTION");
        assert_eq!(fake::take_log(), ["edit mode nes"]);

        // a custom collection being edited: finish editing only
        fake::set_collections(Some(bundle.clone()), &["mine"], "mine", Some(mine.clone()));
        fake::set_view(&mine, &zelda);
        let gui = open(&mine);
        let l = labels(&gui);
        assert!(l.contains(&"FINISH EDITING 'MINE' COLLECTION".to_owned()));
        assert!(l.contains(&"GET NEW RANDOM GAMES".to_owned()));
        assert!(!l.contains(&"ADD/REMOVE GAMES TO THIS GAME COLLECTION".to_owned()));
        assert_eq!(l.last().unwrap(), "EDIT THIS GAME'S METADATA");
        select(&cfg, &gui, "FINISH EDITING 'MINE' COLLECTION");
        assert_eq!(fake::take_log(), ["exit edit mode"]);

        // the random collection
        let gui = open(&mine);
        select(&cfg, &gui, "GET NEW RANDOM GAMES");
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["recreate mine"]);

        // kiosk: none of these
        settings::set_bool("ForceKiosk", true);
        let gui = open(&mine);
        let l = labels(&gui);
        assert!(!l.iter().any(|l| l.contains("COLLECTION")));
        assert!(!l.contains(&"GET NEW RANDOM GAMES".to_owned()));
        settings::set_bool("ForceKiosk", false);
    }

    #[test]
    fn dynamic_collections() {
        let fx = Fixture::new();
        let nes = nes(&fx);
        let zelda = test_util::child(nes.get_root_folder(), "Zelda");
        let shooters = collection("shooters", &[]);
        let cfg = test_util::keyboard();
        std::fs::create_dir_all(fx.home.clone() + "/.emulationstation/collections").unwrap();
        std::fs::write(
            CollectionFilter::path_for("shooters"),
            "<filter name=\"shooters\"><text>contra</text></filter>",
        )
        .unwrap();

        // a dynamic collection: its filters (with a summary), deletion
        fake::set_collections(None, &["shooters"], "", None);
        fake::set_view(&shooters, &zelda);
        let gui = open(&shooters);
        let i = row_of(&gui, "EDIT DYNAMIC COLLECTION FILTERS");
        let menu = gui.borrow().menu().clone();
        assert_eq!(
            entry_description(&first_element(&menu, i)),
            "SEARCH : contra"
        );
        assert_eq!(labels(&gui)[i + 1], "DELETE COLLECTION");
        select(&cfg, &gui, "EDIT DYNAMIC COLLECTION FILTERS");
        assert!(top_is::<GuiGamelistFilter>());
        // leaving the filters saves them and populates the collection again
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert!(top_is::<GuiGamelistOptions>());
        assert!(fake::take_log().contains(&"recreate shooters".to_owned()));
        test_util::clear_stack();
        fake::take_log();

        // deleting it: the menu's changes are not applied to the deleted
        // collection (Batocera bug fixed)
        let gui = open(&shooters);
        gui.borrow().state.filters_changed.set(true);
        repeat(&cfg, DOWN, row_of(&gui, "SORT GAMES BY"));
        test_util::press(&cfg, RIGHT);
        repeat(&cfg, UP, row_of(&gui, "SORT GAMES BY"));
        select(&cfg, &gui, "DELETE COLLECTION");
        drop(gui);
        assert!(top_is::<GuiMsgBox>());
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(
            fake::take_log(),
            ["delete collection shooters", "reload collections -"]
        );
        assert_eq!(file_sorts::get_system_sort_id("shooters"), 0);
        test_util::clear_stack();

        // a filtered game list: a new dynamic collection from its filters
        nes.get_index().borrow_mut().set_text_filter("zel", false);
        fake::set_view(&nes, &zelda);
        let gui = open(&nes);
        select(&cfg, &gui, "CREATE NEW DYNAMIC COLLECTION");
        drop(gui);
        assert!(top_is::<GuiTextEditPopup>());
        let popup = window::peek_gui().unwrap();
        let value = {
            let popup = popup.borrow();
            let popup = popup.as_any().downcast_ref::<GuiTextEditPopup>().unwrap();
            popup.text().borrow().get_value()
        };
        assert_eq!(value, "zel");
        drop(popup);
        test_util::clear_stack();
        let gui = gui_component::make(GuiGamelistOptions::new(&nes));
        let state = gui.borrow().state.clone();
        drop(gui);
        fake::take_log();
        state.create_collection("zel games");
        window::flush_deferred();
        assert_eq!(
            fake::take_log(),
            ["new collection zel games", "reload collections zel games"]
        );
        let mut created = CollectionFilter::new();
        assert!(created.load(&CollectionFilter::path_for("zel games")));
        assert_eq!(created.index().get_text_filter(), "zel");
        assert_eq!(created.selected_systems().collect::<Vec<_>>(), ["nes"]);
        nes.get_index().borrow_mut().set_text_filter("", false);
    }

    /// Records the screensaver calls.
    struct FakeSaver(Rc<RefCell<Vec<String>>>);

    impl ScreenSaver for FakeSaver {
        fn start_screen_saver(&mut self, system: Option<SystemDataRef>) {
            let name = system.map(|s| s.get_name().to_owned()).unwrap_or_default();
            self.0.borrow_mut().push(format!("start {name}"));
        }
        fn stop_screen_saver(&mut self, _to_resume: bool) {}
        fn render_screen_saver(&mut self) {
            self.0.borrow_mut().push("render".to_owned());
        }
        fn allow_sleep(&mut self) -> bool {
            true
        }
        fn update(&mut self, _delta_time: i32) {}
        fn is_screen_saver_active(&mut self) -> bool {
            false
        }
        fn get_current_game(&mut self) -> Option<FileDataRef> {
            None
        }
        fn select_game(&mut self, _launch: bool) {}
        fn input_during_screensaver(&mut self, _config: &Config, _input: Input) -> bool {
            false
        }
    }

    #[test]
    fn launching_the_system_screensaver() {
        let fx = Fixture::new();
        let saver = Rc::new(RefCell::new(Vec::new()));
        window::set_screen_saver(Rc::new(RefCell::new(FakeSaver(saver.clone()))));
        let nes = nes(&fx);
        let zelda = test_util::child(nes.get_root_folder(), "Zelda");
        fake::set_view(&nes, &zelda);
        let cfg = test_util::keyboard();

        for (behavior, custom_media, shown) in [
            ("dim", false, false),
            ("black", false, false),
            ("random video", false, true),
            ("slideshow", false, true),
            ("slideshow", true, false),
        ] {
            settings::set_string("ScreenSaverBehavior", behavior);
            settings::set_bool("SlideshowScreenSaverCustomMediaSource", custom_media);
            let gui = open(&nes);
            assert_eq!(
                labels(&gui).contains(&"LAUNCH SYSTEM SCREENSAVER".to_owned()),
                shown,
                "{behavior} {custom_media}"
            );
            drop(gui);
            test_util::clear_stack();
        }

        settings::set_string("ScreenSaverBehavior", "random video");
        let gui = open(&nes);
        select(&cfg, &gui, "LAUNCH SYSTEM SCREENSAVER");
        drop(gui);
        assert_eq!(*saver.borrow(), ["start nes", "render"]);
        assert_eq!(window::get_gui_stack_size(), 1);
        test_util::clear_stack();
        // the next key press stops it
        window::cancel_screen_saver();

        // "retropie" never offers it
        let retropie = fx.system("retropie", &[], &["setup.nes"]);
        fake::set_view(
            &retropie,
            &test_util::child(retropie.get_root_folder(), "setup"),
        );
        let gui = open(&retropie);
        assert!(!labels(&gui).contains(&"LAUNCH SYSTEM SCREENSAVER".to_owned()));
        drop(gui);
        test_util::clear_stack();

        // in the bundle: only on a game, for the game's system
        let env = Rc::new(SystemEnvironmentData::default());
        let mine_folder = FileData::new(FileType::Folder, "mine", &env, &nes);
        let bundle = collection("collections", &[&mine_folder]);
        fake::set_collections(Some(bundle.clone()), &[], "", None);
        fake::set_view(&bundle, &mine_folder);
        let gui = open(&bundle);
        assert!(!labels(&gui).contains(&"LAUNCH SYSTEM SCREENSAVER".to_owned()));
        drop(gui);
        test_util::clear_stack();
        fake::set_view(&bundle, &zelda);
        let gui = open(&bundle);
        saver.borrow_mut().clear();
        select(&cfg, &gui, "LAUNCH SYSTEM SCREENSAVER");
        drop(gui);
        assert_eq!(*saver.borrow(), ["start nes", "render"]);
        window::cancel_screen_saver();
        let _ = UP;
    }
}
