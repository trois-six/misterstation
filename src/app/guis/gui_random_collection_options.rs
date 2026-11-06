//! Port of `es-app/src/guis/GuiRandomCollectionOptions.{h,cpp}`: the
//! "RANDOM COLLECTION" menu and its "INCLUDE GAMES FROM" submenus.
//!
//! ES's lambdas capture `this`; the members they use live in a [`State`]
//! behind an `Rc`, reached through a `Weak`. ES's `mSystem` member is
//! never set nor used and is not ported.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use super::gui_settings::{GuiSettings, delete_gui};
use crate::app::collection_system_manager::{
    self, CollectionSystemData, CollectionSystemDecl, CollectionSystemType,
    DEFAULT_RANDOM_COLLECTIONS_GAMES, DEFAULT_RANDOM_SYSTEM_GAMES, RANDOM_SYSTEM_MAX,
};
use crate::app::system_data::{self, SystemDataRef};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow, menu_position};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font};
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

/// `typedef OptionListComponent<int> NumberList;`
pub type NumberList = OptionListComponent<i32>;

/// `struct SystemGames`.
#[derive(Clone)]
pub struct SystemGames {
    pub name: String,
    pub games_selection: Rc<RefCell<NumberList>>,
}

/// The members the closures use.
struct State {
    /// `this`, for `delete this` and `setSize`.
    id: ComponentId,

    needs_collection_refresh: Cell<bool>,

    custom_collection_lists: Rc<RefCell<Vec<SystemGames>>>,
    auto_collection_lists: Rc<RefCell<Vec<SystemGames>>>,
    system_lists: Rc<RefCell<Vec<SystemGames>>>,
    trim_random: Rc<RefCell<NumberList>>,
    exclusion_collection: Rc<RefCell<OptionListComponent<String>>>,
}

/// `class GuiRandomCollectionOptions`.
pub struct GuiRandomCollectionOptions {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

/// `Font::get(FONT_SIZE_MEDIUM)` (Batocera: the menu theme's `Text.font`,
/// the same font by default).
fn font_medium() -> Rc<Font> {
    menu_theme().text_font()
}

impl GuiRandomCollectionOptions {
    /// `GuiRandomCollectionOptions(window)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self::with_custom_systems(collection_system_manager::get_custom_collection_systems())
    }

    /// The constructor, with `CollectionSystemManager::get()->
    /// getCustomCollectionSystems()` (read by `initializeMenu`).
    pub(crate) fn with_custom_systems(
        custom_systems: BTreeMap<String, CollectionSystemData>,
    ) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new(tr("RANDOM COLLECTION")));

        // customCollectionLists.clear(); autoCollectionLists.clear();
        // systemLists.clear(); mNeedsCollectionRefresh = false;
        let state =
            Rc::new_cyclic(|weak: &Weak<State>| initialize_menu(id, &menu, weak, &custom_systems));
        base.add_child(menu.clone());

        // the end of initializeMenu, after addChild(&mMenu)
        {
            let weak = Rc::downgrade(&state);
            menu.borrow_mut().add_button(tr("OK"), "ok", move || {
                if let Some(state) = weak.upgrade() {
                    save_settings(&state);
                }
            });
        }
        menu.borrow_mut()
            .add_button(tr("CANCEL"), "cancel", move || delete_gui(id));

        // Batocera: centered when menus are full screen
        let pos = menu_position(menu.borrow().get_size());
        menu.borrow_mut().set_position(pos.x, pos.y, 0.0);

        Self { base, menu, state }
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mNeedsCollectionRefresh`.
    pub fn needs_collection_refresh(&self) -> bool {
        self.state.needs_collection_refresh.get()
    }
}

/// `initializeMenu`, up to `addChild(&mMenu)`.
fn initialize_menu(
    id: ComponentId,
    menu: &Rc<RefCell<MenuComponent>>,
    weak: &Weak<State>,
    custom_systems: &BTreeMap<String, CollectionSystemData>,
) -> State {
    // get collections
    {
        let weak = weak.clone();
        add_entry(
            menu,
            tr("INCLUDE SYSTEMS"),
            menu_theme().text_color,
            true,
            move || {
                if let Some(state) = weak.upgrade() {
                    select_systems(&state);
                }
            },
        );
    }
    {
        let weak = weak.clone();
        add_entry(
            menu,
            tr("INCLUDE AUTO COLLECTIONS"),
            menu_theme().text_color,
            true,
            move || {
                if let Some(state) = weak.upgrade() {
                    select_auto_collections(&state);
                }
            },
        );
    }
    {
        let weak = weak.clone();
        add_entry(
            menu,
            tr("INCLUDE CUSTOM COLLECTIONS"),
            menu_theme().text_color,
            true,
            move || {
                if let Some(state) = weak.upgrade() {
                    select_custom_collections(&state);
                }
            },
        );
    }

    // Add option to exclude games from a collection
    let exclusion_collection = OptionListComponent::<String>::new(tr("EXCLUDE GAMES FROM"), false);

    // Add default option
    exclusion_collection.borrow_mut().add(
        tr("<NONE>"),
        String::new(),
        settings::get_string("RandomCollectionExclusionCollection").is_empty(),
    );

    // add all enabled Custom Systems
    for it in custom_systems.values() {
        exclusion_collection.borrow_mut().add(
            &it.decl.long_name,
            it.decl.name.clone(),
            settings::get_string("RandomCollectionExclusionCollection") == it.decl.name,
        );
    }

    menu.borrow_mut().add_with_label(
        tr("EXCLUDE GAMES FROM"),
        exclusion_collection.clone(),
        false,
        true,
    );

    // Add option to trim random collection items
    let trim_random = NumberList::new(tr("MAX GAMES"), false);

    // Add default entry
    let max_games = settings::get_int("RandomCollectionMaxGames");
    trim_random.borrow_mut().add(tr("ALL"), 0, max_games == 0);

    // add limit values for size of random collection
    for i in (5..=50).step_by(5) {
        trim_random
            .borrow_mut()
            .add(&i.to_string(), i, max_games == i);
    }

    menu.borrow_mut()
        .add_with_label(tr("MAX GAMES"), trim_random.clone(), false, true);

    State {
        id,
        needs_collection_refresh: Cell::new(false),
        custom_collection_lists: Rc::default(),
        auto_collection_lists: Rc::default(),
        system_lists: Rc::default(),
        trim_random,
        exclusion_collection,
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
        gui_component::make(TextComponent::with_text(
            name,
            font,
            color,
            Alignment::start(),
        )),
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

/// The systems `selectSystems` offers: every game system that is not a
/// collection.
fn systems_collection() -> BTreeMap<String, CollectionSystemData> {
    let mut systems = BTreeMap::new();
    for sys in system_data::system_vector() {
        // we won't iterate all collections
        if sys.is_game_system() && !sys.is_collection() {
            // ES default-constructs the declaration (type and isCustom
            // uninitialized, never read here)
            let sys_decl = CollectionSystemDecl {
                r#type: CollectionSystemType::AutoAllGames,
                name: sys.get_name().to_owned(),
                long_name: sys.get_full_name().to_owned(),
                default_sort: String::new(),
                theme_folder: String::new(),
                is_custom: false,
            };

            let new_collection_data = CollectionSystemData {
                system: sys.clone(),
                decl: sys_decl,
                is_enabled: true,
                is_populated: false,
                needs_save: false,
            };

            systems.insert(new_collection_data.decl.name.clone(), new_collection_data);
        }
    }
    systems
}

/// `selectSystems`.
fn select_systems(state: &Rc<State>) {
    let systems = systems_collection();
    select_entries(
        state,
        systems,
        "RandomCollectionSystems",
        DEFAULT_RANDOM_SYSTEM_GAMES,
        &state.system_lists,
        collection_system_manager::get_random_collection(),
    );
}

/// `selectAutoCollections`.
fn select_auto_collections(state: &Rc<State>) {
    select_entries(
        state,
        collection_system_manager::get_auto_collection_systems(),
        "RandomCollectionSystemsAuto",
        DEFAULT_RANDOM_COLLECTIONS_GAMES,
        &state.auto_collection_lists,
        collection_system_manager::get_random_collection(),
    );
}

/// `selectCustomCollections`.
fn select_custom_collections(state: &Rc<State>) {
    select_entries(
        state,
        collection_system_manager::get_custom_collection_systems(),
        "RandomCollectionSystemsCustom",
        DEFAULT_RANDOM_COLLECTIONS_GAMES,
        &state.custom_collection_lists,
        collection_system_manager::get_random_collection(),
    );
}

/// `selectEntries(collection, settingsLabel, defaultValue, results)`;
/// `random_collection` is `CollectionSystemManager::get()->
/// getRandomCollection()`, which ES reads for each entry.
fn select_entries(
    state: &Rc<State>,
    collection: BTreeMap<String, CollectionSystemData>,
    settings_label: &str,
    default_value: i32,
    results: &Rc<RefCell<Vec<SystemGames>>>,
    random_collection: Option<SystemDataRef>,
) {
    let mut s = GuiSettings::new(tr("INCLUDE GAMES FROM"));

    let mut init_values = settings::get_map(settings_label);

    results.borrow_mut().clear();

    for csd in collection.values() {
        let is_random = random_collection
            .as_ref()
            .is_some_and(|r| Rc::ptr_eq(r, &csd.system));
        if !is_random {
            let mut row = ComponentListRow::new();

            let label = csd.decl.long_name.clone();
            let mut selected_value = default_value;

            if let Some(&max_for_sys) = init_values.get(&label) {
                // we won't add more than the max and less than 0
                selected_value = RANDOM_SYSTEM_MAX.min(max_for_sys).max(0);
                // force overwrite of outlier in settings
                state
                    .needs_collection_refresh
                    .set(state.needs_collection_refresh.get() | (selected_value != max_for_sys));
            }

            init_values.insert(label.clone(), selected_value);

            let col_items = NumberList::new(&label, false);
            for i in 0..=RANDOM_SYSTEM_MAX {
                col_items
                    .borrow_mut()
                    .add(&i.to_string(), i, i == selected_value);
            }
            row.add_element(
                gui_component::make(TextComponent::with_text(
                    &string_util::to_upper(&label),
                    font_medium(),
                    menu_theme().text_color,
                    Alignment::start(),
                )),
                true,
                true,
            );
            row.add_element(col_items.clone(), false, true);

            s.add_row(&row);
            results.borrow_mut().push(SystemGames {
                name: label,
                games_selection: col_items,
            });
        }
    }

    // setSize on this GUI, which is being dispatched to: right after the event
    let width = renderer::get_screen_width() as f32;
    let height = renderer::get_screen_height() as f32;
    let id = state.id;
    window::defer(move || {
        let gui = window::gui_stack()
            .into_iter()
            .find(|g| g.try_borrow().is_ok_and(|g| g.id() == id));
        if let Some(gui) = gui {
            gui.borrow_mut().set_size(width, height);
        }
    });
    let s_size = s.get_size();
    s.set_position((width - s_size.x) / 2.0, (height - s_size.y) / 2.0, 0.0);
    {
        let weak = Rc::downgrade(state);
        let settings_label = settings_label.to_owned();
        let results = results.clone();
        s.add_save_func(move || {
            if let Some(state) = weak.upgrade() {
                apply_group_settings(&state, &settings_label, &init_values, &results);
            }
        });
    }
    window::push_gui(gui_component::make(s));
}

/// `applyGroupSettings(settingsLabel, initialValues, results)`.
fn apply_group_settings(
    state: &State,
    settings_label: &str,
    initial_values: &BTreeMap<String, i32>,
    results: &RefCell<Vec<SystemGames>>,
) {
    let mut current_values = BTreeMap::new();
    for it in results.borrow().iter() {
        current_values.insert(it.name.clone(), it.games_selection.borrow().get_selected());
    }
    if current_values != *initial_values {
        state.needs_collection_refresh.set(true);
        settings::set_map(settings_label, &current_values);
    }
}

/// `saveSettings`.
fn save_settings(state: &State) {
    let cur_trim = state.trim_random.borrow().get_selected();
    let prev_trim = settings::get_int("RandomCollectionMaxGames");
    settings::set_int("RandomCollectionMaxGames", cur_trim);

    let cur_exclusion = state.exclusion_collection.borrow().get_selected();
    let prev_exclusion = settings::get_string("RandomCollectionExclusionCollection");
    settings::set_string("RandomCollectionExclusionCollection", &cur_exclusion);

    state.needs_collection_refresh.set(
        state.needs_collection_refresh.get()
            | (cur_trim != prev_trim || cur_exclusion != prev_exclusion),
    );

    if state.needs_collection_refresh.get() {
        settings::save_file();
        // ES passes getRandomCollection() unchecked
        if let Some(random) = collection_system_manager::get_random_collection() {
            collection_system_manager::recreate_collection(&random);
        }
    }

    // delete this
    delete_gui(state.id);
}

impl GuiComponent for GuiRandomCollectionOptions {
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

        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            save_settings(&self.state);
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
mod tests {
    use super::super::gui_collection_systems_options::tests::collection;
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    use crate::core::math::Vec2;

    fn set_defaults() {
        settings::set_int("RandomCollectionMaxGames", 0);
        settings::set_string("RandomCollectionExclusionCollection", "");
        settings::set_map("RandomCollectionSystems", &BTreeMap::new());
    }

    fn customs() -> BTreeMap<String, CollectionSystemData> {
        [
            collection("mycoll", "My Collection", true, true),
            collection("other", "Other", true, false),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn rows_and_buttons() {
        let _env = Env::new();
        set_defaults();
        settings::set_int("RandomCollectionMaxGames", 15);
        settings::set_string("RandomCollectionExclusionCollection", "other");
        let mut gui = GuiRandomCollectionOptions::with_custom_systems(customs());
        let menu = gui.menu().clone();
        assert_eq!(menu.borrow().title().borrow().text(), "RANDOM COLLECTION");
        assert_eq!(
            labels(&menu),
            [
                "INCLUDE SYSTEMS",
                "INCLUDE AUTO COLLECTIONS",
                "INCLUDE CUSTOM COLLECTIONS",
                "EXCLUDE GAMES FROM",
                "MAX GAMES",
            ]
        );
        // every custom collection, enabled or not
        assert_eq!(
            options::<String>(&menu, 3),
            (
                vec![
                    "<NONE>".to_owned(),
                    "My Collection".to_owned(),
                    "Other".to_owned()
                ],
                vec!["other".to_owned()]
            )
        );
        let (names, selected) = options::<i32>(&menu, 4);
        assert_eq!(
            names,
            [
                "ALL", "5", "10", "15", "20", "25", "30", "35", "40", "45", "50"
            ]
        );
        assert_eq!(selected, [15]);
        let buttons: Vec<String> = menu
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["OK", "CANCEL"]);
        assert_eq!(
            gui.get_help_prompts().last(),
            Some(&("b".to_owned(), "back".to_owned()))
        );
        set_defaults();
    }

    #[test]
    fn b_without_changes_only_closes() {
        let env = Env::new();
        set_defaults();
        window::push_gui(gui_component::make(
            GuiRandomCollectionOptions::with_custom_systems(customs()),
        ));
        window::flush_deferred();
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        // nothing changed: nothing saved
        assert_eq!(env.settings_file(), "");
    }

    #[test]
    fn cancel_closes_without_saving() {
        let env = Env::new();
        set_defaults();
        let gui = GuiRandomCollectionOptions::with_custom_systems(customs());
        let cancel = gui.menu().borrow().buttons()[1]
            .borrow()
            .get_pressed_func()
            .unwrap();
        window::push_gui(gui_component::make(gui));
        window::flush_deferred();
        // MAX GAMES: ALL -> 5, then CANCEL
        go_to_row(&env, 4);
        env.press(KEY_RIGHT);
        cancel();
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(settings::get_int("RandomCollectionMaxGames"), 0);
    }

    #[test]
    fn systems_offered_are_game_systems() {
        let env = Env::new();
        let roms = env.home.path().join("roms");
        std::fs::create_dir_all(&roms).unwrap();
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: roms.to_str().unwrap().to_owned(),
            search_extensions: vec![".sfc".to_owned()],
            ..SystemEnvironmentData::default()
        });
        let snes = SystemData::new("snes", "Super Nintendo", env_data.clone(), "snes", false);
        let retropie = SystemData::new("retropie", "RetroPie", env_data.clone(), "retropie", false);
        let favorites = SystemData::new("favorites", "Favorites", env_data, "favorites", true);
        system_data::with_system_vector(|v| {
            v.push(retropie);
            v.push(snes.clone());
            v.push(favorites);
        });
        // neither collections nor non-game systems
        let systems = systems_collection();
        assert_eq!(systems.keys().collect::<Vec<_>>(), ["snes"]);
        let snes_data = &systems["snes"];
        assert!(Rc::ptr_eq(&snes_data.system, &snes));
        assert_eq!(snes_data.decl.long_name, "Super Nintendo");
        assert!(snes_data.is_enabled);
        system_data::with_system_vector(Vec::clear);
    }

    #[test]
    fn include_games_from_clamps_and_saves_the_map() {
        let env = Env::new();
        set_defaults();
        let mut init = BTreeMap::new();
        init.insert("Super Nintendo".to_owned(), 9);
        init.insert("Stale".to_owned(), 2);
        settings::set_map("RandomCollectionSystems", &init);

        let gui = gui_component::make(GuiRandomCollectionOptions::with_custom_systems(customs()));
        let state = gui.borrow().state.clone();
        window::push_gui(gui.clone());
        window::flush_deferred();

        let systems: BTreeMap<_, _> = [
            collection("snes", "Super Nintendo", false, true),
            collection("nes", "Nintendo", false, true),
            collection("random", "Random", false, true),
        ]
        .into_iter()
        .collect();
        let random = systems["random"].system.clone();
        select_entries(
            &state,
            systems,
            "RandomCollectionSystems",
            DEFAULT_RANDOM_SYSTEM_GAMES,
            &state.system_lists,
            Some(random),
        );
        window::flush_deferred();
        // the outlier forces a refresh
        assert!(state.needs_collection_refresh.get());
        assert_eq!(gui.borrow().get_size(), Vec2::new(1280.0, 720.0));
        assert!(top_is::<GuiSettings>());
        with_top(|s: &GuiSettings| {
            assert_eq!(
                s.menu().borrow().title().borrow().text(),
                "INCLUDE GAMES FROM"
            );
            // by system name, without the random collection
            assert_eq!(labels(s.menu()), ["NINTENDO", "SUPER NINTENDO"]);
            let (names, selected) = options::<i32>(s.menu(), 0);
            assert_eq!(names, ["0", "1", "2", "3", "4", "5"]);
            assert_eq!(selected, [DEFAULT_RANDOM_SYSTEM_GAMES]);
            assert_eq!(options::<i32>(s.menu(), 1).1, [RANDOM_SYSTEM_MAX]);
        });
        assert_eq!(state.system_lists.borrow().len(), 2);

        // Nintendo: 1 -> 2, back: the map is replaced (the stale entry goes)
        env.press(KEY_RIGHT);
        env.press(KEY_B);
        assert!(top_is::<GuiRandomCollectionOptions>());
        let mut expected = BTreeMap::new();
        expected.insert("Nintendo".to_owned(), 2);
        expected.insert("Super Nintendo".to_owned(), RANDOM_SYSTEM_MAX);
        assert_eq!(settings::get_map("RandomCollectionSystems"), expected);
        assert!(env.settings_file().contains("RandomCollectionSystems"));

        // unchanged values: no new map
        state.needs_collection_refresh.set(false);
        settings::set_map("RandomCollectionSystems", &expected);
        let systems: BTreeMap<_, _> = [collection("nes", "Nintendo", false, true)]
            .into_iter()
            .collect();
        let mut only_nes = BTreeMap::new();
        only_nes.insert("Nintendo".to_owned(), 2);
        settings::set_map("RandomCollectionSystems", &only_nes);
        select_entries(
            &state,
            systems,
            "RandomCollectionSystems",
            DEFAULT_RANDOM_SYSTEM_GAMES,
            &state.system_lists,
            None,
        );
        window::flush_deferred();
        env.press(KEY_B);
        assert!(!state.needs_collection_refresh.get());

        // leave without the refresh (it would recreate the collection)
        clear_stack();
        set_defaults();
    }
}
