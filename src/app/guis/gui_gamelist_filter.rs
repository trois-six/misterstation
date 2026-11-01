//! Port of `es-app/src/guis/GuiGamelistFilter.{h,cpp}`: the "FILTER
//! GAMELIST BY" menu, one multi-select option list per filter type of the
//! system's filter index.
//!
//! What the row and button callbacks use (`this` in ES: the system and
//! `mFilterOptions`) is shared with them through `State`; `delete this` is
//! [`window::remove_gui`].

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_filter_index::FilterIndexType;
use crate::app::system_data::SystemDataRef;
use crate::app::views::ui_mode_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_medium};
use crate::core::window;

/// One filter type's option list.
type FilterOptions = Rc<RefCell<OptionListComponent<String>>>;

/// The members the callbacks reach through `this`.
struct State {
    id: ComponentId,
    system: SystemDataRef,
    /// `std::map<FilterIndexType, ...> mFilterOptions`, in the map's order
    /// (by filter type).
    filter_options: RefCell<Vec<(FilterIndexType, FilterOptions)>>,
}

impl State {
    /// `mFilterOptions[type] = optionList`.
    fn insert_filter_options(&self, r#type: FilterIndexType, options: FilterOptions) {
        let mut map = self.filter_options.borrow_mut();
        match map.iter().position(|(t, _)| *t as usize >= r#type as usize) {
            Some(i) if map[i].0 == r#type => map[i].1 = options,
            Some(i) => map.insert(i, (r#type, options)),
            None => map.push((r#type, options)),
        }
    }

    /// `resetAllFilters`.
    fn reset_all_filters(&self) {
        self.system.get_index().borrow_mut().reset_filters();
        for (_, option_list) in self.filter_options.borrow().iter() {
            option_list.borrow_mut().select_none();
        }
    }

    /// `applyFilters`.
    fn apply_filters(&self) {
        for (r#type, option_list) in self.filter_options.borrow().iter() {
            let filters = option_list.borrow().get_selected_objects();
            self.system
                .get_index()
                .borrow_mut()
                .set_filter(*r#type, &filters);
        }

        // delete this
        window::remove_gui(self.id);
    }
}

/// `class GuiGamelistFilter`.
pub struct GuiGamelistFilter {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    state: Rc<State>,
}

impl GuiGamelistFilter {
    /// `GuiGamelistFilter(window, system)`.
    pub fn new(system: &SystemDataRef) -> Self {
        let base = GuiComponentBase::new();
        let state = Rc::new(State {
            id: base.id(),
            system: system.clone(),
            filter_options: RefCell::new(Vec::new()),
        });
        let mut gui = Self {
            base,
            menu: gui_component::make(MenuComponent::new("FILTER GAMELIST BY")),
            state,
        };
        gui.initialize_menu();
        gui
    }

    /// `initializeMenu`.
    fn initialize_menu(&mut self) {
        self.base.add_child(self.menu.clone());

        // get filters from system
        // (mFilterIndex = mSystem->getIndex(): reached through the system)

        let mut row = ComponentListRow::new();

        // show filtered menu
        row.elements.clear();
        row.add_element(
            gui_component::make(TextComponent::with_text(
                "RESET ALL FILTERS",
                Font::get(font_size_medium() as i32, Font::get_default_path()),
                0x777777FF,
                Alignment::Left,
            )),
            true,
            true,
        );
        let state = self.state.clone();
        row.make_accept_input_handler(move || state.reset_all_filters());
        self.menu.borrow_mut().add_row(&row, false);
        row.elements.clear();

        self.add_filters_to_menu();

        let state = self.state.clone();
        self.menu
            .borrow_mut()
            .add_button("BACK", "back", move || state.apply_filters());

        let menu_size = self.menu.borrow().get_size();
        self.menu.borrow_mut().set_position(
            (renderer::get_screen_width() as f32 - menu_size.x) / 2.0,
            renderer::get_screen_height() as f32 * 0.15,
            0.0,
        );
    }

    /// `addFiltersToMenu`.
    fn add_filters_to_menu(&mut self) {
        let decls = self
            .state
            .system
            .get_index()
            .borrow()
            .get_filter_data_decls();

        let mut skip = 0;
        if !ui_mode_controller::is_ui_mode_full() {
            skip = 1;
        }
        if ui_mode_controller::is_ui_mode_kid() {
            skip = 2;
        }

        for it in &decls[..decls.len() - skip] {
            let r#type = it.r#type; // type of filter
            let menu_label = it.menu_label; // text to show in menu

            // add filters (with first one selected)

            // add genres
            let option_list = OptionListComponent::<String>::new(menu_label, true);
            let has_keys = {
                let index = self.state.system.get_index().borrow();
                let all_keys = index.all_index_keys(r#type); // all possible filters for this type
                let mut list = option_list.borrow_mut();
                for key in all_keys.keys() {
                    list.add(
                        key,
                        key.clone(),
                        index.is_key_being_filtered_by(key, r#type),
                    );
                }
                !all_keys.is_empty()
            };
            if has_keys {
                self.menu
                    .borrow_mut()
                    .add_with_label(menu_label, option_list.clone(), false, true);
            }

            self.state.insert_filter_options(r#type, option_list);
        }
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mFilterOptions`, in the map's order.
    pub fn filter_options(&self) -> Vec<(FilterIndexType, FilterOptions)> {
        self.state.filter_options.borrow().clone()
    }
}

impl Drop for GuiGamelistFilter {
    /// `~GuiGamelistFilter`.
    fn drop(&mut self) {
        self.state.filter_options.borrow_mut().clear();
    }
}

impl GuiComponent for GuiGamelistFilter {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }

        if config.is_mapped_to("b", input) && input.value != 0 {
            self.state.apply_filters();
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push(("b".to_owned(), "back".to_owned()));
        prompts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_data::FileDataRef;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture};
    use crate::core::components::i_list::IListComponent;
    use crate::core::settings;

    fn labels(gui: &GuiGamelistFilter) -> Vec<String> {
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

    /// Re-indexes `game` after setting `key` to `value`.
    fn set(game: &FileDataRef, key: &str, value: &str) {
        let system = game.get_system();
        system.get_index().borrow_mut().remove_from_index(game);
        game.metadata.borrow_mut().set(key, value);
        system.get_index().borrow_mut().add_to_index(game);
    }

    fn fixture(fx: &Fixture) -> SystemDataRef {
        let system = fx.system("nes", &[], &["Zelda.nes", "Contra.nes", "Metroid.nes"]);
        let root = system.get_root_folder();
        set(&test_util::child(root, "Zelda"), "genre", "Adventure");
        set(&test_util::child(root, "Contra"), "genre", "Shooter");
        set(&test_util::child(root, "Contra"), "players", "2");
        set(&test_util::child(root, "Contra"), "developer", "Konami");
        set(&test_util::child(root, "Metroid"), "favorite", "true");
        system
    }

    #[test]
    fn one_row_per_filter_type_with_keys() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        let mut gui = GuiGamelistFilter::new(&system);
        assert_eq!(
            gui.menu().borrow().title().borrow().text(),
            "FILTER GAMELIST BY"
        );
        assert_eq!(
            labels(&gui),
            [
                "RESET ALL FILTERS",
                "FAVORITES",
                "GENRE",
                "PLAYERS",
                "PUBLISHER / DEVELOPER",
                // no rating: no row
                "KIDGAME",
                "HIDDEN"
            ]
        );
        // every type gets an option list, in the map's (type) order
        let types: Vec<FilterIndexType> = gui.filter_options().iter().map(|(t, _)| *t).collect();
        use FilterIndexType::*;
        assert_eq!(
            types,
            [
                GenreFilter,
                PlayerFilter,
                PubdevFilter,
                RatingsFilter,
                FavoritesFilter,
                HiddenFilter,
                KidgameFilter
            ]
        );
        let genres = gui.filter_options()[0].1.clone();
        assert_eq!(
            genres.borrow().names().collect::<Vec<_>>(),
            ["ADVENTURE", "SHOOTER"]
        );
        let size = gui.menu().borrow().get_size();
        assert_eq!(
            gui.menu().borrow().get_position(),
            crate::core::math::Vec3::new((1280.0 - size.x) / 2.0, 720.0 * 0.15, 0.0)
        );
        let prompts = gui.get_help_prompts();
        assert_eq!(prompts.last(), Some(&("b".to_owned(), "back".to_owned())));
        drop(gui);

        // kiosk: no "hidden"; kid: no "kidgame" either
        // (the UI mode is read once per thread; the Force settings live)
        settings::set_bool("ForceKiosk", true);
        let gui = GuiGamelistFilter::new(&system);
        assert_eq!(labels(&gui).last().unwrap(), "KIDGAME");
        assert_eq!(gui.filter_options().len(), 6);
        settings::set_bool("ForceKiosk", false);
        settings::set_bool("ForceKid", true);
        let gui = GuiGamelistFilter::new(&system);
        assert_eq!(labels(&gui).last().unwrap(), "PUBLISHER / DEVELOPER");
        assert_eq!(gui.filter_options().len(), 5);
        settings::set_bool("ForceKid", false);
    }

    #[test]
    fn selections_are_applied_when_leaving() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        let cfg = test_util::keyboard();
        let gui = gui_component::make(GuiGamelistFilter::new(&system));
        window::push_gui(gui.clone());

        // GENRE: select "ADVENTURE" in the popup
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 2);
        test_util::press(&cfg, A);
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        let genres = gui.borrow().filter_options()[0].1.clone();
        assert_eq!(genres.borrow().text().borrow().text(), "1 SELECTED");
        // not applied yet
        assert!(!system.get_index().borrow().is_filtered());

        // B applies and closes
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 0);
        let index = system.get_index().borrow();
        assert!(index.is_filtered());
        assert!(index.is_key_being_filtered_by("ADVENTURE", FilterIndexType::GenreFilter));
        assert!(!index.is_filtered_by(FilterIndexType::PlayerFilter));
    }

    #[test]
    fn reset_then_back() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        system
            .get_index()
            .borrow_mut()
            .set_filter(FilterIndexType::GenreFilter, &["SHOOTER".to_owned()]);
        let cfg = test_util::keyboard();
        let gui = gui_component::make(GuiGamelistFilter::new(&system));
        window::push_gui(gui.clone());
        let genres = gui.borrow().filter_options()[0].1.clone();
        assert_eq!(genres.borrow().get_selected_objects(), ["SHOOTER"]);

        // RESET ALL FILTERS: the index and the lists
        test_util::press(&cfg, A);
        assert!(!system.get_index().borrow().is_filtered());
        assert!(genres.borrow().get_selected_objects().is_empty());
        assert_eq!(window::get_gui_stack_size(), 1);

        // BACK applies (nothing) and closes
        system
            .get_index()
            .borrow_mut()
            .set_filter(FilterIndexType::GenreFilter, &["SHOOTER".to_owned()]);
        for _ in 0..8 {
            test_util::press(&cfg, DOWN);
        }
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(!system.get_index().borrow().is_filtered());
    }
}
