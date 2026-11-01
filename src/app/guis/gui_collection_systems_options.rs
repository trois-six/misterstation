//! Port of `es-app/src/guis/GuiCollectionSystemsOptions.{h,cpp}`: the
//! "GAME COLLECTION SETTINGS" menu.
//!
//! ES's lambdas capture `this` and use its members when they run (from a
//! row of this menu, from the theme folder menu or from the name popup).
//! The members they use live in a [`State`] behind an `Rc`, reached
//! through a `Weak` from the closures. ES's `mSystem` member is never set
//! nor used and is not ported.
//!
//! What the menu shows comes from the collection manager; it is read once
//! into a [`ManagerData`] before the menu is built (ES reads the same
//! getters while building it, with nothing changing in between).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use super::gui_info_popup::GuiInfoPopup;
use super::gui_random_collection_options::GuiRandomCollectionOptions;
use super::gui_settings::{GuiSettings, delete_gui, delete_guis_above_view_controller};
use crate::app::collection_system_manager::{self, CollectionSystemData};
use crate::app::system_data;
use crate::app::views::view_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_medium, font_size_small};
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

/// `std::shared_ptr< OptionListComponent<std::string> >`.
type StringList = Rc<RefCell<OptionListComponent<String>>>;

/// What the menu reads from `CollectionSystemManager::get()`.
pub(crate) struct ManagerData {
    /// `getAutoCollectionSystems()`.
    pub auto_systems: BTreeMap<String, CollectionSystemData>,
    /// `getCustomCollectionSystems()`.
    pub custom_systems: BTreeMap<String, CollectionSystemData>,
    /// `getEditingCollection()` when `isEditing()`.
    pub editing: Option<String>,
    /// `getUnusedSystemsFromTheme()`, read when not editing.
    pub unused_folders: Vec<String>,
}

impl ManagerData {
    /// Reads the collection manager.
    fn get() -> Self {
        let auto_systems = collection_system_manager::get_auto_collection_systems();
        let custom_systems = collection_system_manager::get_custom_collection_systems();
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
        Self {
            auto_systems,
            custom_systems,
            editing,
            unused_folders,
        }
    }
}

/// The members the closures use.
struct State {
    /// `this`, for `delete this`.
    id: ComponentId,
    auto_option_list: StringList,
    custom_option_list: StringList,
    default_screen_saver_collection: StringList,
    sort_all_systems_switch: Rc<RefCell<SwitchComponent>>,
    bundle_custom_collections: Rc<RefCell<SwitchComponent>>,
    toggle_system_name_in_collections: Rc<RefCell<SwitchComponent>>,
    toggle_parenthesis_in_collections: Rc<RefCell<SwitchComponent>>,
    double_press_to_remove_favs: Rc<RefCell<SwitchComponent>>,
}

/// `class GuiCollectionSystemsOptions`.
pub struct GuiCollectionSystemsOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

/// `Font::get(FONT_SIZE_MEDIUM)`.
fn font_medium() -> Rc<Font> {
    Font::get(font_size_medium() as i32, Font::get_default_path())
}

/// `std::make_shared<SwitchComponent>(mWindow)` set to the `setting`.
fn switch_for(setting: &str) -> Rc<RefCell<SwitchComponent>> {
    let switch = gui_component::make(SwitchComponent::new(false));
    switch.borrow_mut().set_state(settings::get_bool(setting));
    switch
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
        let menu = gui_component::make(MenuComponent::new("GAME COLLECTION SETTINGS"));

        // initializeMenu
        base.add_child(menu.clone());
        let state = Rc::new_cyclic(|weak: &Weak<State>| initialize_menu(id, &menu, weak, data));

        Self { base, menu, state }
    }

    /// `mMenu`.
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
    // get collections
    let (auto_option_list, custom_option_list) =
        add_systems_to_menu(menu, &data.auto_systems, &data.custom_systems);

    // manage random collection
    add_entry(
        menu,
        "RANDOM GAME COLLECTION SETTINGS",
        0x777777FF,
        true,
        open_random_collection_settings,
    );

    let mut row = ComponentListRow::new();
    if let Some(editing) = &data.editing {
        row.add_element(
            gui_component::make(TextComponent::with_text(
                &format!(
                    "FINISH EDITING '{}' COLLECTION",
                    string_util::to_upper(editing)
                ),
                font_medium(),
                0x777777FF,
                Alignment::Left,
            )),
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
        // add "Create New Custom Collection from Theme"
        let unused_folders = data.unused_folders;
        if !unused_folders.is_empty() {
            let weak = weak.clone();
            add_entry(
                menu,
                "CREATE NEW CUSTOM COLLECTION FROM THEME",
                0x777777FF,
                true,
                move || {
                    let mut s = GuiSettings::new("SELECT THEME FOLDER");
                    // ES quirk: created and never used
                    let _folder_themes =
                        OptionListComponent::<String>::new("SELECT THEME FOLDER", true);

                    // add Custom Systems
                    for name in &unused_folders {
                        let mut row = ComponentListRow::new();
                        let name = name.clone();

                        let weak = weak.clone();
                        let collection_name = name.clone();
                        row.make_accept_input_handler(move || {
                            if let Some(state) = weak.upgrade() {
                                create_collection(&state, &collection_name);
                            }
                        });

                        let theme_folder = gui_component::make(TextComponent::with_text(
                            &string_util::to_upper(&name),
                            Font::get(font_size_small() as i32, Font::get_default_path()),
                            0x777777FF,
                            Alignment::Left,
                        ));
                        row.add_element(theme_folder, true, true);
                        s.add_row(&row);
                    }
                    window::push_gui(gui_component::make(s));
                },
            );
        }

        row.add_element(
            gui_component::make(TextComponent::with_text(
                "CREATE NEW CUSTOM COLLECTION",
                font_medium(),
                0x777777FF,
                Alignment::Left,
            )),
            true,
            true,
        );
        let create_custom_collection = {
            let weak = weak.clone();
            Rc::new(move |new_val: &str| {
                let name = new_val.to_owned();
                // we need to store the first Gui and remove it, as it'll be deleted by the actual Gui
                if let Some(top_gui) = window::peek_gui_id() {
                    window::remove_gui(top_gui);
                }
                if let Some(state) = weak.upgrade() {
                    create_collection(&state, &name);
                }
            })
        };
        row.make_accept_input_handler(move || {
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                "New Collection Name",
                "",
                create_custom_collection.clone(),
                false,
            )));
        });
        menu.borrow_mut().add_row(&row, false);
    }

    let bundle_custom_collections = switch_for("UseCustomCollectionsSystem");
    menu.borrow_mut().add_with_label(
        "GROUP UNTHEMED CUSTOM COLLECTIONS",
        bundle_custom_collections.clone(),
        false,
        true,
    );

    let sort_all_systems_switch = switch_for("SortAllSystems");
    menu.borrow_mut().add_with_label(
        "SORT CUSTOM COLLECTIONS AND SYSTEMS",
        sort_all_systems_switch.clone(),
        false,
        true,
    );

    let toggle_system_name_in_collections = switch_for("CollectionShowSystemInfo");
    menu.borrow_mut().add_with_label(
        "SHOW SYSTEM NAME IN COLLECTIONS",
        toggle_system_name_in_collections.clone(),
        false,
        true,
    );

    let toggle_parenthesis_in_collections = switch_for("CollectionsShowParenthesisData");
    menu.borrow_mut().add_with_label(
        "SHOW PARENTHESIS IN COLLECTIONS",
        toggle_parenthesis_in_collections.clone(),
        false,
        true,
    );

    // double press to remove from favorites
    let double_press_to_remove_favs = switch_for("DoublePressRemovesFromFavs");
    menu.borrow_mut().add_with_label(
        "PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL.",
        double_press_to_remove_favs.clone(),
        false,
        true,
    );

    // Add option to select default collection for screensaver
    let default_screen_saver_collection =
        OptionListComponent::<String>::new("ADD/REMOVE GAMES WHILE SCREENSAVER TO", false);
    // Add default option
    let default_screen_saver_collection_name = settings::get_string("DefaultScreenSaverCollection");
    default_screen_saver_collection.borrow_mut().add(
        "<DEFAULT>",
        String::new(),
        default_screen_saver_collection_name.is_empty(),
    );

    // add all enabled Custom Systems
    for it in data.custom_systems.values() {
        if it.is_enabled {
            default_screen_saver_collection.borrow_mut().add(
                &it.decl.long_name,
                it.decl.name.clone(),
                default_screen_saver_collection_name == it.decl.name,
            );
        }
    }

    menu.borrow_mut().add_with_label(
        "ADD/REMOVE GAMES WHILE SCREENSAVER TO",
        default_screen_saver_collection.clone(),
        false,
        true,
    );

    {
        let weak = weak.clone();
        menu.borrow_mut().add_button("BACK", "back", move || {
            if let Some(state) = weak.upgrade() {
                apply_settings(&state);
            }
        });
    }

    let menu_width = menu.borrow().get_size().x;
    menu.borrow_mut().set_position(
        (renderer::get_screen_width() as f32 - menu_width) / 2.0,
        renderer::get_screen_height() as f32 * 0.15,
        0.0,
    );

    State {
        id,
        auto_option_list,
        custom_option_list,
        default_screen_saver_collection,
        sort_all_systems_switch,
        bundle_custom_collections,
        toggle_system_name_in_collections,
        toggle_parenthesis_in_collections,
        double_press_to_remove_favs,
    }
}

/// `addEntry`.
fn add_entry(
    menu: &Rc<RefCell<MenuComponent>>,
    name: &str,
    color: u32,
    add_arrow: bool,
    func: impl Fn() + 'static,
) {
    let font = font_medium();

    // populate the list
    let mut row = ComponentListRow::new();
    row.add_element(
        gui_component::make(TextComponent::with_text(name, font, color, Alignment::Left)),
        true,
        true,
    );

    if add_arrow {
        let bracket = make_arrow();
        row.add_element(bracket, false, true);
    }

    row.make_accept_input_handler(func);

    menu.borrow_mut().add_row(&row, false);
}

/// `createCollection(inName)`.
fn create_collection(state: &State, in_name: &str) {
    let name = collection_system_manager::get_valid_new_collection_name(in_name, 0);

    let new_sys = collection_system_manager::add_new_custom_collection(&name, true);
    if !collection_system_manager::save_custom_collection(&new_sys) {
        let s = GuiInfoPopup::new(
            &format!(
                "Failed creating '{}' Collection. See log for details.",
                string_util::to_upper(&name)
            ),
            8000,
            500,
            500,
        );
        window::set_info_popup(Some(Rc::new(RefCell::new(s))));
        return;
    }
    state
        .custom_option_list
        .borrow_mut()
        .add(&name, name.clone(), true);
    let out_auto = string_util::vector_to_delimited_string(
        &state.auto_option_list.borrow().get_selected_objects(),
        ",",
    );
    let out_custom = string_util::vector_to_delimited_string(
        &state.custom_option_list.borrow().get_selected_objects(),
        ",",
    );
    update_settings(state, &out_auto, &out_custom);
    view_controller::get().go_to_system_view(&new_sys);

    collection_system_manager::set_edit_mode(&name, false);
    delete_guis_above_view_controller();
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

/// `addSystemsToMenu`: returns `autoOptionList` and `customOptionList`.
fn add_systems_to_menu(
    menu: &Rc<RefCell<MenuComponent>>,
    auto_systems: &BTreeMap<String, CollectionSystemData>,
    custom_systems: &BTreeMap<String, CollectionSystemData>,
) -> (StringList, StringList) {
    let auto_option_list = OptionListComponent::<String>::new("SELECT COLLECTIONS", true);

    // add Auto Systems
    for it in auto_systems.values() {
        auto_option_list
            .borrow_mut()
            .add(&it.decl.long_name, it.decl.name.clone(), it.is_enabled);
    }
    menu.borrow_mut().add_with_label(
        "AUTOMATIC GAME COLLECTIONS",
        auto_option_list.clone(),
        false,
        true,
    );

    let custom_option_list = OptionListComponent::<String>::new("SELECT COLLECTIONS", true);

    // add Custom Systems
    for it in custom_systems.values() {
        custom_option_list.borrow_mut().add(
            &it.decl.long_name,
            it.decl.name.clone(),
            it.is_enabled,
        );
    }
    menu.borrow_mut().add_with_label(
        "CUSTOM GAME COLLECTIONS",
        custom_option_list.clone(),
        false,
        true,
    );

    (auto_option_list, custom_option_list)
}

/// `applySettings`.
fn apply_settings(state: &State) {
    let out_auto = string_util::vector_to_delimited_string(
        &state.auto_option_list.borrow().get_selected_objects(),
        ",",
    );
    let prev_auto = settings::get_string("CollectionSystemsAuto");
    let out_custom = string_util::vector_to_delimited_string(
        &state.custom_option_list.borrow().get_selected_objects(),
        ",",
    );
    let prev_custom = settings::get_string("CollectionSystemsCustom");
    let out_sort = state.sort_all_systems_switch.borrow().get_state();
    let prev_sort = settings::get_bool("SortAllSystems");
    let out_bundle = state.bundle_custom_collections.borrow().get_state();
    let prev_bundle = settings::get_bool("UseCustomCollectionsSystem");
    let prev_show = settings::get_bool("CollectionShowSystemInfo");
    let out_show = state.toggle_system_name_in_collections.borrow().get_state();
    let prev_parenthesis = settings::get_bool("CollectionsShowParenthesisData");
    let out_parenthesis = state.toggle_parenthesis_in_collections.borrow().get_state();

    // check if custom collection is still enabled for 'collection during screensaver'.
    // if not set 'collection during screensaver' to "" which renders as <DEFAULT>
    let mut enabled_collection_name = String::new();
    let selection = state
        .default_screen_saver_collection
        .borrow()
        .get_selected_objects();
    if let Some(selected_collection) = selection.first() {
        if !selected_collection.is_empty() {
            let enabled_collections = state.custom_option_list.borrow().get_selected_objects();
            for name in &enabled_collections {
                if name == selected_collection {
                    enabled_collection_name = selected_collection.clone();
                    break;
                }
            }
        }
    }

    settings::set_string("DefaultScreenSaverCollection", &enabled_collection_name);
    settings::set_bool(
        "DoublePressRemovesFromFavs",
        state.double_press_to_remove_favs.borrow().get_state(),
    );
    settings::set_bool("CollectionsShowParenthesisData", out_parenthesis);

    let need_refresh_collection_settings = prev_auto != out_auto
        || prev_custom != out_custom
        || out_sort != prev_sort
        || out_bundle != prev_bundle
        || prev_show != out_show
        || prev_parenthesis != out_parenthesis;

    if need_refresh_collection_settings {
        update_settings(state, &out_auto, &out_custom);
    } else {
        settings::save_file();
    }
    // delete this
    delete_gui(state.id);
}

/// `updateSettings(newAutoSettings, newCustomSettings)`.
fn update_settings(state: &State, new_auto_settings: &str, new_custom_settings: &str) {
    settings::set_string("CollectionSystemsAuto", new_auto_settings);
    settings::set_string("CollectionSystemsCustom", new_custom_settings);
    settings::set_bool(
        "SortAllSystems",
        state.sort_all_systems_switch.borrow().get_state(),
    );
    settings::set_bool(
        "UseCustomCollectionsSystem",
        state.bundle_custom_collections.borrow().get_state(),
    );
    settings::set_bool(
        "CollectionShowSystemInfo",
        state.toggle_system_name_in_collections.borrow().get_state(),
    );
    settings::set_bool(
        "CollectionsShowParenthesisData",
        state.toggle_parenthesis_in_collections.borrow().get_state(),
    );

    settings::save_file();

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

impl GuiComponent for GuiCollectionSystemsOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        let mut consumed = false;
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                consumed = true;
                break;
            }
        }
        if consumed {
            return true;
        }

        if config.is_mapped_to("b", input) && input.value != 0 {
            apply_settings(&self.state);
        }

        // ES quirk: B is reported as not consumed
        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push(("b".to_owned(), "back".to_owned()));
        prompts
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::app::collection_system_manager::{CollectionSystemDecl, CollectionSystemType};
    use crate::app::system_data::{SystemData, SystemEnvironmentData};

    /// A collection `name` / `long_name`.
    pub(crate) fn collection(
        name: &str,
        long_name: &str,
        custom: bool,
        enabled: bool,
    ) -> (String, CollectionSystemData) {
        let system = SystemData::new(
            name,
            long_name,
            Rc::new(SystemEnvironmentData::default()),
            name,
            true,
        );
        (
            name.to_owned(),
            CollectionSystemData {
                system,
                decl: CollectionSystemDecl {
                    r#type: if custom {
                        CollectionSystemType::CustomCollection
                    } else {
                        CollectionSystemType::AutoAllGames
                    },
                    name: name.to_owned(),
                    long_name: long_name.to_owned(),
                    default_sort: String::new(),
                    theme_folder: name.to_owned(),
                    is_custom: custom,
                },
                is_enabled: enabled,
                is_populated: false,
                needs_save: false,
            },
        )
    }

    fn data(editing: Option<&str>, unused_folders: &[&str]) -> ManagerData {
        ManagerData {
            auto_systems: [
                collection("all", "all games", false, true),
                collection("favorites", "favorites", false, false),
            ]
            .into_iter()
            .collect(),
            custom_systems: [
                collection("mycoll", "My Collection", true, true),
                collection("other", "Other", true, false),
            ]
            .into_iter()
            .collect(),
            editing: editing.map(str::to_owned),
            unused_folders: unused_folders.iter().map(|f| (*f).to_owned()).collect(),
        }
    }

    fn set_defaults() {
        settings::set_string("CollectionSystemsAuto", "all");
        settings::set_string("CollectionSystemsCustom", "mycoll");
        settings::set_bool("UseCustomCollectionsSystem", true);
        settings::set_bool("SortAllSystems", false);
        settings::set_bool("CollectionShowSystemInfo", true);
        settings::set_bool("CollectionsShowParenthesisData", false);
        settings::set_bool("DoublePressRemovesFromFavs", false);
        settings::set_string("DefaultScreenSaverCollection", "");
    }

    #[test]
    fn rows() {
        let _env = Env::new();
        set_defaults();
        let mut gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade"]));
        let menu = gui.menu().clone();
        assert_eq!(
            menu.borrow().title().borrow().text(),
            "GAME COLLECTION SETTINGS"
        );
        assert_eq!(
            labels(&menu),
            [
                "AUTOMATIC GAME COLLECTIONS",
                "CUSTOM GAME COLLECTIONS",
                "RANDOM GAME COLLECTION SETTINGS",
                "CREATE NEW CUSTOM COLLECTION FROM THEME",
                "CREATE NEW CUSTOM COLLECTION",
                "GROUP UNTHEMED CUSTOM COLLECTIONS",
                "SORT CUSTOM COLLECTIONS AND SYSTEMS",
                "SHOW SYSTEM NAME IN COLLECTIONS",
                "SHOW PARENTHESIS IN COLLECTIONS",
                "PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL.",
                "ADD/REMOVE GAMES WHILE SCREENSAVER TO",
            ]
        );
        assert_eq!(
            options::<String>(&menu, 0),
            (
                vec!["all games".to_owned(), "favorites".to_owned()],
                vec!["all".to_owned()]
            )
        );
        assert_eq!(
            options::<String>(&menu, 1),
            (
                vec!["My Collection".to_owned(), "Other".to_owned()],
                vec!["mycoll".to_owned()]
            )
        );
        // only the enabled custom collections
        assert_eq!(
            options::<String>(&menu, 10),
            (
                vec!["<DEFAULT>".to_owned(), "My Collection".to_owned()],
                vec![String::new()]
            )
        );
        assert!(switch_state(&menu, 5));
        assert!(!switch_state(&menu, 6));
        let buttons: Vec<String> = menu
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["BACK"]);
        assert_eq!(
            gui.get_help_prompts().last(),
            Some(&("b".to_owned(), "back".to_owned()))
        );

        // no theme folder left: no "from theme" entry
        let gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &[]));
        assert_eq!(labels(gui.menu())[3], "CREATE NEW CUSTOM COLLECTION");
    }

    #[test]
    fn editing_offers_to_finish() {
        let _env = Env::new();
        set_defaults();
        let gui = GuiCollectionSystemsOptions::with_manager_data(data(Some("mycoll"), &["arcade"]));
        let labels = labels(gui.menu());
        assert_eq!(labels[3], "FINISH EDITING 'MYCOLL' COLLECTION");
        assert_eq!(labels[4], "GROUP UNTHEMED CUSTOM COLLECTIONS");
        assert_eq!(labels.len(), 10);
    }

    #[test]
    fn b_applies_without_refresh() {
        let env = Env::new();
        set_defaults();
        settings::set_string("DefaultScreenSaverCollection", "other");
        window::push_gui(gui_component::make(
            GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade"])),
        ));
        window::flush_deferred();
        // "other" is not enabled: <DEFAULT> is shown, nothing selected
        with_top(|g: &GuiCollectionSystemsOptions| {
            assert!(options::<String>(g.menu(), 10).1.is_empty());
        });
        // double press on, screensaver collection -> My Collection
        go_to_row(&env, 9);
        env.press(KEY_A);
        env.press(KEY_DOWN);
        env.press(KEY_RIGHT);
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(settings::get_bool("DoublePressRemovesFromFavs"));
        assert_eq!(
            settings::get_string("DefaultScreenSaverCollection"),
            "mycoll"
        );
        let file = env.settings_file();
        assert!(file.contains("<bool name=\"DoublePressRemovesFromFavs\" value=\"true\" />"));
        assert!(file.contains("<string name=\"DefaultScreenSaverCollection\" value=\"mycoll\" />"));
        set_defaults();
    }

    #[test]
    fn theme_folder_menu_and_name_popup() {
        let env = Env::new();
        set_defaults();
        window::push_gui(gui_component::make(
            GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade", "nes"])),
        ));
        window::flush_deferred();
        go_to_row(&env, 3);
        env.press(KEY_A);
        assert!(top_is::<GuiSettings>());
        with_top(|s: &GuiSettings| {
            assert_eq!(
                s.menu().borrow().title().borrow().text(),
                "SELECT THEME FOLDER"
            );
            assert_eq!(labels(s.menu()), ["ARCADE", "NES"]);
        });
        env.press(KEY_B);
        assert!(top_is::<GuiCollectionSystemsOptions>());

        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiTextEditPopup>());
        with_top(|p: &GuiTextEditPopup| assert_eq!(p.text().borrow().get_value(), ""));
        // B cancels
        env.press(KEY_B);
        assert!(top_is::<GuiCollectionSystemsOptions>());
    }
}
