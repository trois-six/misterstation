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

use std::cell::{Cell, RefCell};
use std::ffi::c_char;
use std::rc::Rc;

use crate::app::components::text_list_component::REFRESH_LIST_CURSOR_POS;
use crate::app::file_data::{FileChangeType, FileData, FileType};
use crate::app::file_sorts::{SORT_TYPES, SortType};
use crate::app::guis::gui_gamelist_filter::GuiGamelistFilter;
use crate::app::guis::gui_meta_data_ed::{Callback, GuiMetaDataEd};
use crate::app::scrapers::scraper::ScraperSearchParams;
use crate::app::system_data::SystemDataRef;
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::app::views::ui_mode_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_medium};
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

    /// `ViewController::get()->getGameListView(system)`.
    pub fn game_list_view(system: &SystemDataRef) -> IGameListViewRef {
        view_controller::get().get_game_list_view(system)
    }

    /// `ViewController::get()->reloadGameListView(system)`.
    pub fn reload_game_list_view(system: &SystemDataRef) {
        view_controller::get().reload_game_list_view_for(system, false);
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
}
#[cfg(test)]
use crate::app::guis::test_util::ext;

/// `typedef OptionListComponent<char> LetterList`.
type LetterList = OptionListComponent<u8>;

/// `typedef OptionListComponent<const FileData::SortType*> SortList`.
type SortList = OptionListComponent<SortType>;

/// `(char)toupper(c)` in the "C" locale.
fn to_upper_char(c: c_char) -> c_char {
    if (c as u8).is_ascii_lowercase() {
        (c as u8).to_ascii_uppercase() as c_char
    } else {
        c
    }
}

/// `(char)toupper(file->getSortName()[0])`: a `char`, signed or not like
/// the target's (`'\0'` for an empty name).
fn sort_letter(file: &FileData) -> c_char {
    to_upper_char(file.get_sort_name().bytes().next().unwrap_or(0) as c_char)
}

/// `Font::get(FONT_SIZE_MEDIUM)`.
fn font_medium() -> Rc<Font> {
    Font::get(font_size_medium() as i32, Font::get_default_path())
}

/// A row label: `TextComponent(window, text, Font::get(FONT_SIZE_MEDIUM),
/// 0x777777FF)`.
fn label(text: &str) -> Rc<RefCell<TextComponent>> {
    gui_component::make(TextComponent::with_text(
        text,
        font_medium(),
        0x777777FF,
        Alignment::Left,
    ))
}

/// The members the callbacks reach through `this`.
struct State {
    id: ComponentId,
    system: SystemDataRef,
    from_placeholder: Cell<bool>,
    filters_changed: Cell<bool>,
    jump_to_selected: Cell<bool>,
    metadata_changed: Cell<bool>,
}

impl State {
    /// `getGamelist`.
    fn get_gamelist(&self) -> IGameListViewRef {
        ext::game_list_view(&self.system)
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

    /// `jumpToLetter`.
    fn jump_to_letter(&self, letter_list: &Rc<RefCell<LetterList>>) {
        let letter = letter_list.borrow().get_selected() as c_char;
        let gamelist = self.get_gamelist();

        // this is a really shitty way to get a list of files
        let cursor = gamelist.borrow_mut().get_cursor();
        let parent = cursor.get_parent().expect("the cursor has a parent");
        let files = ext::children_list_to_display(&parent);

        let mut min: i64 = 0;
        let mut max: i64 = files.len() as i64 - 1;
        let mut mid: i64 = 0;

        while max >= min {
            mid = ((max - min) / 2) + min;

            // game somehow has no first character to check
            if files[mid as usize].get_name().is_empty() {
                // ES `continue`s without changing the bounds: an endless
                // loop. The port stops on that game instead.
                break;
            }

            let check_letter = sort_letter(&files[mid as usize]);

            if check_letter < letter {
                min = mid + 1;
            } else if check_letter > letter
                || (mid > 0 && letter == sort_letter(&files[(mid - 1) as usize]))
            {
                max = mid - 1;
            } else {
                break; //exact match found
            }
        }

        gamelist
            .borrow_mut()
            .set_cursor(&files[mid as usize], false);

        // flag to force default sort order "name, asc", if user changed the sortorder in the options dialog
        self.jump_to_selected.set(true);

        // delete this
        window::remove_gui(self.id);
    }
}

/// `class GuiGamelistOptions`.
pub struct GuiGamelistOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    jump_to_letter_list: Option<Rc<RefCell<LetterList>>>,

    list_sort: Option<Rc<RefCell<SortList>>>,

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
            filters_changed: Cell::new(false),
            jump_to_selected: Cell::new(false),
            metadata_changed: Cell::new(false),
        });
        let menu = gui_component::make(MenuComponent::new("OPTIONS"));
        base.add_child(menu.clone());

        let mut jump_to_letter_list = None;
        let mut list_sort = None;

        // check it's not a placeholder folder - if it is, only show "Filter Options"
        let file = state.get_gamelist().borrow_mut().get_cursor();
        state.from_placeholder.set(file.is_place_holder());
        let from_placeholder = state.from_placeholder.get();
        let mut row = ComponentListRow::new();

        if !from_placeholder {
            row.elements.clear();

            let current_sort = system.get_root_folder().get_sort_description();
            let req_sort = SORT_TYPES[0].description;

            // "jump to letter" menuitem only available (and correct jumping) on sort order "name, asc"
            if current_sort == req_sort {
                let mut out_of_range = false;
                let cursor = state.get_gamelist().borrow_mut().get_cursor();
                let mut cur_char = sort_letter(&cursor);
                // define supported character range
                // this range includes all numbers, capital letters, and most reasonable symbols
                let start_char = b'!' as c_char;
                let end_char = b'_' as c_char;
                if cur_char < start_char || cur_char > end_char {
                    // most likely 8 bit ASCII or Unicode (Prefix: 0xc2 or 0xe2) value
                    cur_char = start_char;
                    out_of_range = true;
                }

                let letters = LetterList::new("JUMP TO ...", false);
                // check if c is a valid first letter in current list
                // (ES gets the list again for each letter: same list)
                let parent = cursor.get_parent().expect("the cursor has a parent");
                let files = ext::children_list_to_display(&parent);
                for c in start_char..=end_char {
                    for file in &files {
                        let candidate = sort_letter(file);
                        if c == candidate {
                            letters.borrow_mut().add(
                                &(c as u8 as char).to_string(),
                                c as u8,
                                (c == cur_char) || out_of_range,
                            );
                            out_of_range = false; // only override selection on very first c == candidate match
                            break;
                        }
                    }
                }

                row.add_element(label("JUMP TO ..."), true, true);
                row.add_element(letters.clone(), false, true);
                let handler_state = state.clone();
                let handler_letters = letters.clone();
                row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
                    if config.is_mapped_to("a", input) && input.value != 0 {
                        handler_state.jump_to_letter(&handler_letters);
                        return true;
                    } else if handler_letters.borrow_mut().input(config, input) {
                        return true;
                    }
                    false
                }));
                menu.borrow_mut().add_row(&row, false);
                jump_to_letter_list = Some(letters);
            }

            // add launch system screensaver
            let screensaver_behavior = settings::get_string("ScreenSaverBehavior");
            let use_gamelist_media = screensaver_behavior == "random video"
                || (screensaver_behavior == "slideshow"
                    && !settings::get_bool("SlideshowScreenSaverCustomMediaSource"));
            let rp_config_selected = "retropie" == system.get_name();
            let collections_selected =
                ext::custom_collections_bundle().is_some_and(|b| system.get_name() == b.get_name());

            if !rp_config_selected
                && use_gamelist_media
                && (!collections_selected
                    || collections_selected && file.get_type() == FileType::Game)
            {
                row.elements.clear();
                row.add_element(label("LAUNCH SYSTEM SCREENSAVER"), true, true);
                let s = state.clone();
                row.make_accept_input_handler(move || {
                    s.launch_system_screen_saver();
                });
                menu.borrow_mut().add_row(&row, false);
            }

            // "sort list by" menuitem
            let sorts = SortList::new("SORT GAMES BY", false);
            for sort in &SORT_TYPES {
                sorts
                    .borrow_mut()
                    .add(sort.description, *sort, sort.description == current_sort);
            }

            menu.borrow_mut()
                .add_with_label("SORT GAMES BY", sorts.clone(), false, true);
            list_sort = Some(sorts);
        }

        // show filtered menu
        if !settings::get_bool("ForceDisableFilters") {
            row.elements.clear();
            row.add_element(label("FILTER GAMELIST"), true, true);
            row.add_element(make_arrow(), false, true);
            let s = state.clone();
            row.make_accept_input_handler(move || s.open_gamelist_filter());
            menu.borrow_mut().add_row(&row, false);
        }

        let bundle_name = ext::custom_collections_bundle().map(|b| b.get_name().to_owned());

        if ui_mode_controller::is_ui_mode_full()
            && ((ext::is_custom_collection(system.get_name())
                && ext::get_editing_collection() != system.get_name())
                || bundle_name.as_deref() == Some(system.get_name()))
        {
            row.elements.clear();
            row.add_element(
                label("ADD/REMOVE GAMES TO THIS GAME COLLECTION"),
                true,
                true,
            );
            let s = state.clone();
            row.make_accept_input_handler(move || s.start_edit_mode());
            menu.borrow_mut().add_row(&row, false);
        }

        if ui_mode_controller::is_ui_mode_full() && ext::is_editing() {
            row.elements.clear();
            row.add_element(
                label(
                    &("FINISH EDITING '".to_owned()
                        + &string_util::to_upper(&ext::get_editing_collection())
                        + "' COLLECTION"),
                ),
                true,
                true,
            );
            let s = state.clone();
            row.make_accept_input_handler(move || s.exit_edit_mode());
            menu.borrow_mut().add_row(&row, false);
        }

        if ui_mode_controller::is_ui_mode_full()
            && ext::get_random_collection().is_some_and(|r| Rc::ptr_eq(&r, system))
        {
            row.elements.clear();
            row.add_element(label("GET NEW RANDOM GAMES"), true, true);
            let s = state.clone();
            row.make_accept_input_handler(move || s.recreate_collection());
            menu.borrow_mut().add_row(&row, false);
        }

        if ui_mode_controller::is_ui_mode_full()
            && !from_placeholder
            && !(system.is_collection() && file.get_type() == FileType::Folder)
        {
            row.elements.clear();
            let mut lbl_txt = "EDIT THIS ".to_owned();
            lbl_txt += if file.get_type() == FileType::Folder {
                "FOLDER"
            } else {
                "GAME"
            };
            lbl_txt += "'S METADATA";
            row.add_element(label(&lbl_txt), true, true);
            row.add_element(make_arrow(), false, true);
            let s = state.clone();
            row.make_accept_input_handler(move || s.open_meta_data_ed());
            menu.borrow_mut().add_row(&row, false);
        }

        let mut gui = Self {
            base,
            menu,
            jump_to_letter_list,
            list_sort,
            state,
        };

        // center the menu
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let size = gui.base.size();
        let menu_size = gui.menu.borrow().get_size();
        gui.menu.borrow_mut().set_position(
            (size.x - menu_size.x) / 2.0,
            (size.y - menu_size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mJumpToLetterList`.
    pub fn jump_to_letter_list(&self) -> Option<&Rc<RefCell<OptionListComponent<u8>>>> {
        self.jump_to_letter_list.as_ref()
    }

    /// `mListSort`.
    pub fn list_sort(&self) -> Option<&Rc<RefCell<OptionListComponent<SortType>>>> {
        self.list_sort.as_ref()
    }
}

impl Drop for GuiGamelistOptions {
    /// `~GuiGamelistOptions`.
    fn drop(&mut self) {
        let state = &self.state;
        let root = state.system.get_root_folder().clone();
        // apply sort
        if !state.from_placeholder.get() {
            let selected_sort = if state.jump_to_selected.get() {
                SORT_TYPES[0] /* force "name, asc" */
            } else {
                self.list_sort
                    .as_ref()
                    .expect("not a placeholder")
                    .borrow()
                    .get_selected()
            };
            if root.get_sort_description() != selected_sort.description {
                root.sort(&selected_sort); // will also recursively sort children
                // notify that the root folder was sorted
                state
                    .get_gamelist()
                    .borrow_mut()
                    .on_file_changed(&root, FileChangeType::FileSorted);
            }
        }

        if state.filters_changed.get() || state.metadata_changed.get() {
            // force refresh of cursor list position
            ext::game_list_view(&state.system)
                .borrow_mut()
                .set_viewport_top(REFRESH_LIST_CURSOR_POS);
            // re-display the elements for whatever new or renamed game is selected
            ext::reload_game_list_view(&state.system);
            if state.filters_changed.get() {
                // trigger repaint of cursor and list detail
                state
                    .get_gamelist()
                    .borrow_mut()
                    .on_file_changed(&root, FileChangeType::FileSorted);
            }
        }
    }
}

impl GuiComponent for GuiGamelistOptions {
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
        prompts.push(("b".to_owned(), "close".to_owned()));
        prompts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_data::FileDataRef;
    use crate::app::guis::test_util::{
        self, A, B, DOWN, Fixture, LEFT, RIGHT, SELECT, ext as fake,
    };
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    use crate::core::components::i_list::IListComponent;
    use crate::core::gui_component::BasicComponent;
    use crate::core::input_config::InputConfig as Config;
    use crate::core::window::ScreenSaver;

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
            .map(|e| {
                let c = e.data.elements[0].component.borrow();
                c.as_any()
                    .downcast_ref::<TextComponent>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .collect()
    }

    fn letters(gui: &Rc<RefCell<GuiGamelistOptions>>) -> (Vec<String>, String) {
        let gui = gui.borrow();
        let list = gui.jump_to_letter_list().unwrap().borrow();
        (
            list.names().map(str::to_owned).collect(),
            (list.get_selected() as char).to_string(),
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
    fn rows_of_a_game_list_sorted_by_name() {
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
                "JUMP TO ...",
                "SORT GAMES BY",
                "FILTER GAMELIST",
                "EDIT THIS GAME'S METADATA"
            ]
        );
        // the first letters of the list, in the supported range ('!' to
        // '_'), upper-cased; the cursor's is selected
        assert_eq!(
            letters(&gui),
            (
                ["1", "C", "M", "Z", "_"].map(String::from).to_vec(),
                "M".to_owned()
            )
        );
        let sort = gui.borrow().list_sort().unwrap().clone();
        assert_eq!(sort.borrow().names().count(), 20);
        assert_eq!(sort.borrow().get_selected(), SORT_TYPES[0]);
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

        // a cursor outside the range: the first letter is selected
        let tilde = test_util::child(system.get_root_folder(), "~tilde");
        fake::set_view(&system, &tilde);
        let gui = open(&system);
        assert_eq!(letters(&gui).1, "1");
        test_util::clear_stack();

        // no jump outside "name, ascending"; no filters when disabled
        system.get_root_folder().sort(&SORT_TYPES[2]);
        settings::set_bool("ForceDisableFilters", true);
        let gui = open(&system);
        assert_eq!(labels(&gui), ["SORT GAMES BY", "EDIT THIS GAME'S METADATA"]);
        assert_eq!(sort_selected(&gui).description, "rating, ascending");
        settings::set_bool("ForceDisableFilters", false);
        test_util::clear_stack();

        // kiosk: no metadata editing
        settings::set_bool("ForceKiosk", true);
        let gui = open(&system);
        assert_eq!(labels(&gui), ["SORT GAMES BY", "FILTER GAMELIST"]);
        settings::set_bool("ForceKiosk", false);
        // closing without change: nothing happens
        test_util::clear_stack();
        assert!(fake::take_log().is_empty());
    }

    fn sort_selected(gui: &Rc<RefCell<GuiGamelistOptions>>) -> SortType {
        gui.borrow().list_sort().unwrap().borrow().get_selected()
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
        open(&system);
        test_util::press(&cfg, LEFT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["view cursor Castlevania false"]);

        // "_" after choosing another sort: the jump forces "name, ascending"
        fake::set_view(&system, &metroid);
        open(&system);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, crate::app::guis::test_util::UP);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(fake::take_log(), ["view cursor _secret false"]);
        assert_eq!(root.get_sort_description(), "name, ascending");
    }

    #[test]
    fn closing_applies_the_sort() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let root = system.get_root_folder();
        fake::set_view(&system, &test_util::child(root, "metroid"));
        let cfg = test_util::keyboard();

        open(&system);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, SELECT);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(root.get_sort_description(), "name, descending");
        assert_eq!(test_util::names(root)[0], "~tilde");
        assert_eq!(fake::take_log(), ["view changed NES FileSorted"]);

        // the same sort again: nothing to do
        open(&system);
        test_util::press(&cfg, B);
        assert!(fake::take_log().is_empty());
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

        open(&system);
        repeat(&cfg, DOWN, 2);
        test_util::press(&cfg, A);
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
    fn editing_metadata() {
        let fx = Fixture::new();
        let system = nes(&fx);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        fake::set_view(&system, &zelda);
        let cfg = test_util::keyboard();

        // SAVE
        open(&system);
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
        assert!(top_is::<GuiMetaDataEd>());
        repeat(&cfg, DOWN, 16);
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
        open(&system);
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
        repeat(&cfg, DOWN, 16);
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
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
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
        assert_eq!(labels(&gui), ["FILTER GAMELIST"]);
        assert!(gui.borrow().list_sort().is_none());
        drop(gui);
        test_util::clear_stack();
        assert!(fake::take_log().is_empty());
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

        // the bundle, on a collection: edit it; no metadata for folders
        fake::set_collections(Some(bundle.clone()), &["mine"], "", None);
        fake::set_view(&bundle, &mine_folder);
        let gui = open(&bundle);
        assert_eq!(
            labels(&gui),
            [
                "JUMP TO ...",
                "SORT GAMES BY",
                "FILTER GAMELIST",
                "ADD/REMOVE GAMES TO THIS GAME COLLECTION"
            ]
        );
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["edit mode mine"]);

        // the bundle, on a game: edit its system's collection
        fake::set_view(&bundle, &zelda);
        open(&bundle);
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
        assert_eq!(fake::take_log(), ["edit mode nes"]);

        // a custom collection being edited: finish editing only
        fake::set_collections(Some(bundle.clone()), &["mine"], "mine", Some(mine.clone()));
        fake::set_view(&mine, &zelda);
        let gui = open(&mine);
        assert_eq!(
            labels(&gui),
            [
                "JUMP TO ...",
                "SORT GAMES BY",
                "FILTER GAMELIST",
                "FINISH EDITING 'MINE' COLLECTION",
                "GET NEW RANDOM GAMES",
                "EDIT THIS GAME'S METADATA"
            ]
        );
        repeat(&cfg, DOWN, 3);
        test_util::press(&cfg, A);
        assert_eq!(fake::take_log(), ["exit edit mode"]);

        // the random collection
        open(&mine);
        repeat(&cfg, DOWN, 4);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(fake::take_log(), ["recreate mine"]);

        // kiosk: none of these
        settings::set_bool("ForceKiosk", true);
        let gui = open(&mine);
        assert_eq!(
            labels(&gui),
            ["JUMP TO ...", "SORT GAMES BY", "FILTER GAMELIST"]
        );
        settings::set_bool("ForceKiosk", false);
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
        assert_eq!(labels(&gui)[1], "LAUNCH SYSTEM SCREENSAVER");
        drop(gui);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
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
        assert_eq!(labels(&gui)[1], "LAUNCH SYSTEM SCREENSAVER");
        drop(gui);
        saver.borrow_mut().clear();
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(*saver.borrow(), ["start nes", "render"]);
        window::cancel_screen_saver();
    }
}
