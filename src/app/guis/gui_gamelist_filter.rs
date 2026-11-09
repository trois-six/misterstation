//! Port of `es-app/src/guis/GuiGamelistFilter.{h,cpp}`: the "FILTER
//! GAMELIST BY" menu, one multi-select option list per filter type of the
//! system's filter index.
//!
//! What the row and button callbacks use (`this` in ES: the system and
//! `mFilterOptions`) is shared with them through `State`; `delete this` is
//! [`window::remove_gui`].
//!
//! # Batocera (features F9, C5)
//!
//! Batocera's menu, re-implemented from its behavior (Batocera's behavior
//! by default): every filter dimension of
//! [`FileFilterIndex::get_all_filter_data_decls`] (ES's seven keep ES's
//! keys and labels, except GENRE), yes / no labels for the boolean keys,
//! user tags after their icon. GENRE offers Batocera's normalized genres
//! (owner's decision): the localized genre names, sub-genres indented
//! under their parent genre. Batocera's dimensions and the genres are
//! indexed when the menu opens ([`FileFilterIndex::ensure_extended_index`],
//! one pass over the system's games the first time), never at load.
//!
//! The same menu edits a dynamic collection's filter
//! ([`GuiGamelistFilter::new_collection`], "EDIT DYNAMIC COLLECTION
//! FILTERS"): a FIND GAMES text row and a SYSTEMS list come first, the
//! keys offered are those of every game system, and leaving the menu
//! saves the collection's `.xcc` file.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::app::file_filter_index::{CollectionFilter, FileFilterIndex, FilterIndexType};
use crate::app::file_tag;
use crate::app::genres;
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::ui_mode_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::utils::string_util;
use crate::core::window;

/// One filter type's option list.
type FilterOptions = Rc<RefCell<OptionListComponent<String>>>;

/// What the menu filters: a system's index (ES), or a dynamic collection
/// (Batocera).
enum Target {
    System(SystemDataRef),
    Collection {
        filter: Rc<RefCell<CollectionFilter>>,
        /// The keys offered: every game system's, gathered when the menu
        /// opens.
        keys: Box<FileFilterIndex>,
    },
}

/// The members the callbacks reach through `this`.
struct State {
    id: ComponentId,
    target: Target,
    /// `std::map<FilterIndexType, ...> mFilterOptions`, in the map's order
    /// (by filter type).
    filter_options: RefCell<Vec<(FilterIndexType, FilterOptions)>>,
    /// `mTextFilter` (dynamic collections).
    text_filter: RefCell<Option<Rc<RefCell<TextComponent>>>>,
    /// `mSystemFilter` (dynamic collections): system names.
    system_filter: RefCell<Option<Rc<RefCell<OptionListComponent<String>>>>>,
    /// `mOnFinalizeFunc`.
    on_finalize: RefCell<Option<Rc<dyn Fn()>>>,
}

impl State {
    /// Runs `f` on the index whose active filters the menu edits
    /// (`mFilterIndex`).
    fn with_index<R>(&self, f: impl FnOnce(&mut FileFilterIndex) -> R) -> R {
        match &self.target {
            Target::System(system) => f(&mut system.get_index().borrow_mut()),
            Target::Collection { filter, .. } => f(filter.borrow_mut().index_mut()),
        }
    }

    /// Runs `f` on the index whose keys the menu offers, and the index of
    /// the active filters.
    fn with_keys<R>(&self, f: impl FnOnce(&FileFilterIndex, &FileFilterIndex) -> R) -> R {
        match &self.target {
            Target::System(system) => {
                let mut index = system.get_index().borrow_mut();
                index.ensure_indexed();
                f(&index, &index)
            }
            Target::Collection { filter, keys } => f(keys, filter.borrow().index()),
        }
    }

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
        self.with_index(FileFilterIndex::reset_filters);
        for (_, option_list) in self.filter_options.borrow().iter() {
            option_list.borrow_mut().select_none();
        }
    }

    /// `applyFilters`.
    fn apply_filters(&self) {
        if let Some(text) = self.text_filter.borrow().as_ref() {
            let value = text.borrow().get_value();
            self.with_index(|index| index.set_text_filter(&value, false));
        }

        if let (Some(systems), Target::Collection { filter, .. }) =
            (self.system_filter.borrow().as_ref(), &self.target)
        {
            let systems = systems.borrow();
            let selected = systems.get_selected_objects();
            let mut filter = filter.borrow_mut();
            if selected.is_empty() || systems.names().count() == selected.len() {
                filter.reset_system_filter();
            } else {
                for system in game_systems() {
                    let name = system.get_name();
                    filter.set_system_selected(name, selected.iter().any(|s| s == name));
                }
            }
        }

        for (r#type, option_list) in self.filter_options.borrow().iter() {
            let filters = option_list.borrow().get_selected_objects();
            self.with_index(|index| index.set_filter(*r#type, &filters));
        }

        if let Target::Collection { filter, .. } = &self.target {
            filter.borrow().save();
        }

        let finalize = self.on_finalize.borrow().clone();

        // delete this
        window::remove_gui(self.id);

        if let Some(finalize) = finalize {
            finalize();
        }
    }
}

/// The systems a dynamic collection can be limited to: the game systems
/// that are not collections.
fn game_systems() -> Vec<SystemDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| !s.is_collection() && s.is_game_system())
        .collect()
}

/// The label of a filter key: Batocera's yes / no for the boolean keys, a
/// user tag after its icon.
fn key_label(r#type: FilterIndexType, key: &str) -> String {
    match key {
        "UNKNOWN" => return tr("Unknown").to_owned(),
        "TRUE" => return tr("YES").to_owned(),
        "FALSE" => return tr("NO").to_owned(),
        _ => {}
    }

    // a tag with its icon
    if r#type == FilterIndexType::TagFilter
        && let [icon] = file_tag::get_display_icons(key)[..]
    {
        return format!("{icon} {key}");
    }

    key.to_owned()
}

/// Batocera's genre rows: the genre ids of the index as (label, id),
/// ordered by label, the label the localized genre name (`Parent / Child`
/// for a sub-genre), a sub-genre indented under its parent's name when
/// the parent is offered too.
///
/// Batocera quirk: the rows are keyed by label, so two ids with the same
/// name would show once (no two genres of `genres.xml` share one).
fn genre_rows(all_keys: &BTreeMap<String, i32>) -> Vec<(String, String)> {
    let key_values: BTreeMap<String, &String> = all_keys
        .keys()
        .map(|id| (genres::genre_string_from_ids(&[id], true), id))
        .filter(|(label, _)| !label.is_empty())
        .collect();

    key_values
        .iter()
        .map(|(label, &id)| {
            let label = match label.find('/') {
                Some(split) if key_values.contains_key(&string_util::trim(&label[..split])) => {
                    "      ".to_owned() + &string_util::trim(&label[split + 1..])
                }
                _ => label.clone(),
            };
            (label, id.clone())
        })
        .collect()
}

/// Whether a filter type is offered in the current UI mode.
///
/// Batocera bug fixed: Batocera skips the last one (kiosk) or two (kid)
/// declarations by position, as ES does with ES's list (ending with
/// KIDGAME and HIDDEN); its own list ends with TRACKBALL, SPINNER and
/// PUBLISHER / DEVELOPER, which kiosk and kid modes lost instead. HIDDEN
/// (kiosk, kid) and KIDGAME (kid) are left out, as ES intends.
fn is_offered(r#type: FilterIndexType) -> bool {
    match r#type {
        // (ES: kid mode skips two declarations even when `isUIModeFull`)
        FilterIndexType::HiddenFilter => {
            ui_mode_controller::is_ui_mode_full() && !ui_mode_controller::is_ui_mode_kid()
        }
        FilterIndexType::KidgameFilter => !ui_mode_controller::is_ui_mode_kid(),
        _ => true,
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
        // Batocera's dimensions are indexed on first use
        system
            .get_index()
            .borrow_mut()
            .ensure_extended_index(system.get_root_folder());
        Self::build(tr("FILTER GAMELIST BY"), Target::System(system.clone()))
    }

    /// `GuiGamelistFilter(window, filterIndex)` (Batocera): edits the
    /// filter of a dynamic collection, saved when the menu is left.
    pub fn new_collection(filter: Rc<RefCell<CollectionFilter>>) -> Self {
        // the keys of every game system (Batocera: of the "all games"
        // collection)
        let mut keys = Box::new(FileFilterIndex::new());
        for system in game_systems() {
            let mut index = system.get_index().borrow_mut();
            index.ensure_extended_index(system.get_root_folder());
            keys.import_index(&index);
        }
        // the collection's own index learns them, so that the keys
        // selected are accepted (`setFilter` drops unknown keys)
        filter.borrow_mut().index_mut().import_index(&keys);
        Self::build(
            tr("EDIT DYNAMIC COLLECTION FILTERS"),
            Target::Collection { filter, keys },
        )
    }

    fn build(title: &str, target: Target) -> Self {
        let base = GuiComponentBase::new();
        let state = Rc::new(State {
            id: base.id(),
            target,
            filter_options: RefCell::new(Vec::new()),
            text_filter: RefCell::new(None),
            system_filter: RefCell::new(None),
            on_finalize: RefCell::new(None),
        });
        let mut gui = Self {
            base,
            menu: gui_component::make(MenuComponent::new(title)),
            state,
        };
        gui.initialize_menu();
        gui
    }

    /// `setOnFinalize` (Batocera): runs after the filters are applied and
    /// the menu closed.
    pub fn set_on_finalize(&mut self, func: impl Fn() + 'static) {
        *self.state.on_finalize.borrow_mut() = Some(Rc::new(func));
    }

    /// `initializeMenu`.
    fn initialize_menu(&mut self) {
        self.base.add_child(self.menu.clone());

        if matches!(self.state.target, Target::System(_)) {
            // show filtered menu
            let mut row = ComponentListRow::new();
            row.add_element(
                gui_component::make(TextComponent::with_text(
                    tr("RESET ALL FILTERS"),
                    menu_theme().text_font(),
                    menu_theme().text_color,
                    Alignment::start(),
                )),
                true,
                true,
            );
            let state = self.state.clone();
            row.make_accept_input_handler(move || state.reset_all_filters());
            self.menu.borrow_mut().add_row(&row, false);
        } else {
            self.add_text_filter_to_menu();
            self.add_system_filter_to_menu();
        }

        self.add_filters_to_menu();

        let state = self.state.clone();
        self.menu
            .borrow_mut()
            .add_button(tr("BACK"), "back", move || state.apply_filters());

        // Batocera: centered when menus are full screen
        let pos = menu_position(self.menu.borrow().get_size());
        self.menu.borrow_mut().set_position(pos.x, pos.y, 0.0);
    }

    /// `addTextFilterToMenu` (Batocera, dynamic collections).
    fn add_text_filter_to_menu(&mut self) {
        let theme = menu_theme();
        let font = theme.text_font();
        let color = theme.text_color;

        let mut row = ComponentListRow::new();

        let lbl = gui_component::make(TextComponent::with_text(
            tr("FIND GAMES"),
            font.clone(),
            color,
            Alignment::start(),
        ));
        row.add_element(lbl, true, true); // label

        let text = self.state.with_index(|i| i.get_text_filter().to_owned());
        let text_filter = gui_component::make(TextComponent::with_text(
            &text,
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
            b.set_image(&theme.icon_arrow, false);
            b.set_resize(0.0, font.get_letter_height());
        }
        row.add_element(bracket, false, true);

        let target = text_filter.clone();
        let update_val: OkCallback = Rc::new(move |new_val: &str| {
            target
                .borrow_mut()
                .set_value(&string_util::to_upper(new_val));
        });

        let current = text_filter.clone();
        row.make_accept_input_handler(move || {
            let value = current.borrow().get_value();
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                tr("FIND GAMES"),
                &value,
                update_val.clone(),
                false,
            )));
        });

        self.menu.borrow_mut().add_row(&row, false);
        *self.state.text_filter.borrow_mut() = Some(text_filter);
    }

    /// `addSystemFilterToMenu` (Batocera, dynamic collections).
    fn add_system_filter_to_menu(&mut self) {
        let Target::Collection { filter, .. } = &self.state.target else {
            return;
        };

        let systems = OptionListComponent::<String>::new(tr("SYSTEMS"), true);
        {
            let filter = filter.borrow();
            let mut list = systems.borrow_mut();
            for system in game_systems() {
                list.add(
                    system.get_full_name(),
                    system.get_name().to_owned(),
                    filter.is_system_selected(system.get_name())
                        && filter.selected_systems().next().is_some(),
                );
            }
        }

        self.menu
            .borrow_mut()
            .add_with_label(tr("SYSTEMS"), systems.clone(), false, true);
        *self.state.system_filter.borrow_mut() = Some(systems);
    }

    /// `addFiltersToMenu`.
    fn add_filters_to_menu(&mut self) {
        let decls = self.state.with_index(|i| i.get_all_filter_data_decls());

        for it in decls.iter().filter(|d| is_offered(d.r#type)) {
            let r#type = it.r#type; // type of filter
            let menu_label = it.menu_label; // text to show in menu

            // add filters (with first one selected)
            let option_list = OptionListComponent::<String>::new(menu_label, true);
            let has_keys = self.state.with_keys(|keys, index| {
                let all_keys = keys.all_index_keys(r#type); // all possible filters for this type
                let mut list = option_list.borrow_mut();
                if r#type == FilterIndexType::GenreFilter {
                    for (label, key) in genre_rows(all_keys) {
                        let selected = index.is_key_being_filtered_by(&key, r#type);
                        list.add(&label, key, selected);
                    }
                } else {
                    for key in all_keys.keys() {
                        list.add(
                            &key_label(r#type, key),
                            key.clone(),
                            index.is_key_being_filtered_by(key, r#type),
                        );
                    }
                }
                !all_keys.is_empty()
            });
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

        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            self.state.apply_filters();
        }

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
    use super::*;
    use crate::app::file_data::FileDataRef;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture};
    use crate::core::components::i_list::IListComponent;
    use crate::core::settings;
    use std::cell::Cell;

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
        set(
            &test_util::child(root, "Metroid"),
            "genre",
            "Shooter / Vertical",
        );
        set(&test_util::child(root, "Contra"), "players", "2");
        set(&test_util::child(root, "Contra"), "developer", "Konami");
        set(&test_util::child(root, "Metroid"), "favorite", "true");
        set(&test_util::child(root, "Zelda"), "tags", "FINISHED");
        system
    }

    /// The (type, labels) of the option lists that have rows.
    fn options(gui: &GuiGamelistFilter, r#type: FilterIndexType) -> Vec<String> {
        let list = gui
            .filter_options()
            .into_iter()
            .find(|(t, _)| *t == r#type)
            .unwrap()
            .1;
        let list = list.borrow();
        list.names().map(str::to_owned).collect()
    }

    #[test]
    fn one_row_per_filter_type_with_keys() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        assert!(!system.get_index().borrow().is_extended_indexed());
        let mut gui = GuiGamelistFilter::new(&system);
        // Batocera's dimensions indexed when the menu opens
        assert!(system.get_index().borrow().is_extended_indexed());
        assert_eq!(
            gui.menu().borrow().title().borrow().text(),
            "FILTER GAMELIST BY"
        );
        assert_eq!(
            labels(&gui),
            [
                "RESET ALL FILTERS",
                "GENRE",
                "PLAYERS",
                "TAG",
                // no family, rating, year: no row
                "KIDGAME",
                "HIDDEN",
                "ALREADY PLAYED",
                "LANGUAGE",
                "REGION",
                "FAVORITES",
                "HAS ACHIEVEMENTS",
                "VERTICAL",
                "LIGHTGUN",
                "STEERING WHEEL",
                "HAVING MEDIAS",
                "MISSING MEDIAS",
                "TRACKBALL",
                "SPINNER",
                "PUBLISHER / DEVELOPER",
            ]
        );
        // every type gets an option list, in the map's (type) order
        assert_eq!(gui.filter_options().len(), 21);
        assert_eq!(
            options(&gui, FilterIndexType::LangFilter),
            ["Unknown".to_owned()]
        );
        assert_eq!(gui.filter_options()[0].0, FilterIndexType::GenreFilter);
        // sub-genres indented under their parent, yes / no
        assert_eq!(
            options(&gui, FilterIndexType::GenreFilter),
            ["Adventure", "Shooter", "      Vertical"]
        );
        assert_eq!(
            options(&gui, FilterIndexType::FavoritesFilter),
            ["NO", "YES"]
        );
        assert_eq!(
            options(&gui, FilterIndexType::TagFilter),
            ["\u{F11E} FINISHED"]
        );
        let size = gui.menu().borrow().get_size();
        assert_eq!(
            gui.menu().borrow().get_position(),
            crate::core::math::Vec3::new((1280.0 - size.x) / 2.0, 720.0 * 0.15, 0.0)
        );
        let prompts = gui.get_help_prompts();
        assert_eq!(prompts.last(), Some(&("b".to_owned(), "back".to_owned())));
        drop(gui);

        // kiosk: no "hidden"; kid: no "kidgame" either (Batocera bug
        // fixed: by type, not by position)
        settings::set_bool("ForceKiosk", true);
        let gui = GuiGamelistFilter::new(&system);
        assert!(!labels(&gui).contains(&"HIDDEN".to_owned()));
        assert!(labels(&gui).contains(&"KIDGAME".to_owned()));
        assert_eq!(labels(&gui).last().unwrap(), "PUBLISHER / DEVELOPER");
        assert_eq!(gui.filter_options().len(), 20);
        settings::set_bool("ForceKiosk", false);
        settings::set_bool("ForceKid", true);
        let gui = GuiGamelistFilter::new(&system);
        assert!(!labels(&gui).contains(&"KIDGAME".to_owned()));
        assert_eq!(labels(&gui).last().unwrap(), "PUBLISHER / DEVELOPER");
        assert_eq!(gui.filter_options().len(), 19);
        settings::set_bool("ForceKid", false);
    }

    #[test]
    fn selections_are_applied_when_leaving() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        let cfg = test_util::keyboard();
        let gui = gui_component::make(GuiGamelistFilter::new(&system));
        window::push_gui(gui.clone());

        // GENRE: select "Adventure" (genre 13) in the popup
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
        assert!(index.is_key_being_filtered_by("13", FilterIndexType::GenreFilter));
        assert!(!index.is_filtered_by(FilterIndexType::PlayerFilter));
        assert_eq!(index.get_display_label(false), "GENRE : Adventure");
    }

    #[test]
    fn reset_then_back() {
        let fx = Fixture::new();
        let system = fixture(&fx);
        // (the genres are indexed by the menu, or here)
        system
            .get_index()
            .borrow_mut()
            .ensure_extended_index(system.get_root_folder());
        system
            .get_index()
            .borrow_mut()
            .set_filter(FilterIndexType::GenreFilter, &["2646".to_owned()]);
        let cfg = test_util::keyboard();
        let gui = gui_component::make(GuiGamelistFilter::new(&system));
        window::push_gui(gui.clone());
        let genres = gui.borrow().filter_options()[0].1.clone();
        assert_eq!(genres.borrow().get_selected_objects(), ["2646"]);

        // RESET ALL FILTERS: the index and the lists
        test_util::press(&cfg, A);
        assert!(!system.get_index().borrow().is_filtered());
        assert!(genres.borrow().get_selected_objects().is_empty());
        assert_eq!(window::get_gui_stack_size(), 1);

        // BACK applies (nothing) and closes
        system
            .get_index()
            .borrow_mut()
            .set_filter(FilterIndexType::GenreFilter, &["2646".to_owned()]);
        let rows = labels(&gui.borrow()).len();
        for _ in 0..rows {
            test_util::press(&cfg, DOWN);
        }
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(!system.get_index().borrow().is_filtered());
    }

    #[test]
    fn editing_a_dynamic_collection() {
        let fx = Fixture::new();
        let nes = fixture(&fx);
        let snes = fx.system("snes", &[], &["Mario.nes"]);
        set(
            &test_util::child(snes.get_root_folder(), "Mario"),
            "genre",
            "Platform",
        );
        crate::app::system_data::with_system_vector(|v| {
            v.push(nes.clone());
            v.push(snes.clone());
        });
        std::fs::create_dir_all(fx.home.clone() + "/.emulationstation/collections").unwrap();

        let path = CollectionFilter::path_for("shooters");
        std::fs::write(
            &path,
            "<filter name=\"shooters\"><genre>SHOOTER</genre></filter>",
        )
        .unwrap();
        let filter = Rc::new(RefCell::new(CollectionFilter::new()));
        assert!(filter.borrow_mut().load(&path));

        let cfg = test_util::keyboard();
        let mut gui = GuiGamelistFilter::new_collection(filter.clone());
        let finalized = Rc::new(Cell::new(false));
        let f = finalized.clone();
        gui.set_on_finalize(move || f.set(true));
        assert_eq!(
            gui.menu().borrow().title().borrow().text(),
            "EDIT DYNAMIC COLLECTION FILTERS"
        );
        let l = labels(&gui);
        assert_eq!(l[0], "FIND GAMES");
        assert_eq!(l[1], "SYSTEMS");
        assert_eq!(l[2], "GENRE");
        // every game system's keys
        assert_eq!(
            options(&gui, FilterIndexType::GenreFilter),
            ["Adventure", "Platform", "Shooter", "      Vertical"]
        );
        let gui = gui_component::make(gui);
        window::push_gui(gui.clone());

        // FIND GAMES: the text popup
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 2);
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        let text = gui.borrow().state.text_filter.borrow().clone().unwrap();
        text.borrow_mut().set_value("CONTRA");

        // SYSTEMS: select NES only
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        test_util::press(&cfg, A);
        test_util::press(&cfg, B);
        window::flush_deferred();

        // leave: applied, saved, finalized
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert!(finalized.get());
        assert_eq!(window::get_gui_stack_size(), 0);
        let f = filter.borrow();
        assert_eq!(f.selected_systems().collect::<Vec<_>>(), ["nes"]);
        assert!(
            f.index()
                .is_key_being_filtered_by("2646", FilterIndexType::GenreFilter)
        );
        assert_eq!(f.index().get_text_filter(), "CONTRA");
        // the genre saved by name, as Batocera does
        assert!(
            std::fs::read_to_string(CollectionFilter::path_for("shooters"))
                .unwrap()
                .contains("<genre>SHOOTER</genre>")
        );
        let mut loaded = CollectionFilter::new();
        assert!(loaded.load(&CollectionFilter::path_for("shooters")));
        assert_eq!(loaded.selected_systems().collect::<Vec<_>>(), ["nes"]);
        assert_eq!(loaded.index().get_text_filter(), "CONTRA");
    }
}
