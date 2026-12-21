//! Port of `es-core/src/components/OptionListComponent.h`.
//!
//! Used to display a list of options.
//! Can select one or multiple options.
//!
//! ```text
//! if !multiSelect
//! * <- curEntry ->
//!
//! always
//! * press a -> open full list
//! ```
//!
//! ES always creates it with `std::make_shared`; [`OptionListComponent::new`]
//! returns the shared handle too, because its popup (`OptionListPopup`,
//! which ES gives a raw `mParent` pointer) keeps a weak reference to it.
//! The popup's row handlers capture that weak reference and the entry
//! index (ES captures a reference to the entry).
//!
//! `mParent->onSizeChanged()` (the "no on child size changed callback"
//! hack) goes through
//! [`component_list::notify_parent_size_changed`].

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::component_list::{self, ComponentListRow};
use super::image_component::ImageComponent;
use super::menu_component::{MenuComponent, menu_position};
use super::menu_theme::menu_theme;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, font_size_medium,
};
use crate::core::utils::string_util;
use crate::core::window;

pub const CHECKED_PATH: &str = ":/checkbox_checked.svg";
pub const UNCHECKED_PATH: &str = ":/checkbox_unchecked.svg";

/// `OptionListComponent::OptionListData`.
struct OptionListData<T> {
    name: String,
    object: T,
    selected: bool,
    /// Batocera's `group`: the header shown before the entry in the popup
    /// (empty: none).
    group: String,
}

/// `OptionListComponent::OptionListPopup` (only its constructor depends
/// on `T`).
struct OptionListPopup {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
}

impl OptionListPopup {
    /// `OptionListPopup(window, parent, title)`.
    fn new<T: Clone + 'static>(parent: &OptionListComponent<T>, title: &str) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let mut menu = MenuComponent::new(title);
        let multi_select = parent.multi_select;

        // Batocera: the menu theme's text font and color (ES's by default)
        let theme = menu_theme();
        let font = theme.text_font();
        let mut row = ComponentListRow::new();

        // for select all/none
        let mut checkboxes: Vec<Rc<RefCell<ImageComponent>>> = Vec::new();

        for (i, it) in parent.entries.iter().enumerate() {
            row.elements.clear();
            // Batocera's row template (`setRowTemplate`) builds the row's
            // elements from the entry's object
            if let Some(template) = &parent.row_template {
                template(&it.object, &mut row);
            } else {
                row.add_element(
                    gui_component::make(TextComponent::with_text(
                        &string_util::to_upper(&it.name),
                        font.clone(),
                        theme.text_color,
                        Alignment::Left,
                    )),
                    true,
                    true,
                );
            }

            let weak_parent = parent.self_weak.clone();
            if multi_select {
                // add checkbox
                let checkbox = gui_component::make(ImageComponent::new());
                {
                    let mut c = checkbox.borrow_mut();
                    c.set_image(
                        if it.selected {
                            CHECKED_PATH
                        } else {
                            UNCHECKED_PATH
                        },
                        false,
                    );
                    c.set_resize(0.0, font.get_letter_height());
                }
                row.add_element(checkbox.clone(), false, true);

                // input handler
                // update checkbox state & selected value
                let cb = checkbox.clone();
                row.make_accept_input_handler(move || {
                    let Some(parent) = weak_parent.upgrade() else {
                        return;
                    };
                    let mut parent = parent.borrow_mut();
                    let e = &mut parent.entries[i];
                    e.selected = !e.selected;
                    let selected = e.selected;
                    cb.borrow_mut().set_image(
                        if selected {
                            CHECKED_PATH
                        } else {
                            UNCHECKED_PATH
                        },
                        false,
                    );
                    parent.on_selected_changed();
                });

                // for select all/none
                checkboxes.push(checkbox);
            } else {
                // input handler for non-multiselect
                // update selected value and close
                row.make_accept_input_handler(move || {
                    if let Some(parent) = weak_parent.upgrade() {
                        let mut parent = parent.borrow_mut();
                        let selected_id = parent.get_selected_id() as usize;
                        if let Some(e) = parent.entries.get_mut(selected_id) {
                            e.selected = false;
                        }
                        parent.entries[i].selected = true;
                        parent.on_selected_changed();
                    }
                    // delete this
                    window::remove_gui(id);
                });
            }

            if !it.group.is_empty() {
                menu.add_group(&it.group, false, true);
            }

            // also set cursor to this row if we're not multi-select and this row is selected
            menu.add_row(&row, !multi_select && it.selected);
        }

        menu.add_button(tr("BACK"), "accept", move || window::remove_gui(id));

        if multi_select {
            let weak_parent = parent.self_weak.clone();
            let boxes = checkboxes.clone();
            menu.add_button(tr("SELECT ALL"), "select all", move || {
                let Some(parent) = weak_parent.upgrade() else {
                    return;
                };
                let mut parent = parent.borrow_mut();
                for (e, checkbox) in parent.entries.iter_mut().zip(&boxes) {
                    e.selected = true;
                    checkbox.borrow_mut().set_image(CHECKED_PATH, false);
                }
                parent.on_selected_changed();
            });

            let weak_parent = parent.self_weak.clone();
            let boxes = checkboxes;
            menu.add_button(tr("SELECT NONE"), "select none", move || {
                let Some(parent) = weak_parent.upgrade() else {
                    return;
                };
                let mut parent = parent.borrow_mut();
                for (e, checkbox) in parent.entries.iter_mut().zip(&boxes) {
                    e.selected = false;
                    checkbox.borrow_mut().set_image(UNCHECKED_PATH, false);
                }
                parent.on_selected_changed();
            });
        }

        // Batocera: centered when menus are full screen
        let pos = menu_position(menu.get_size());
        menu.set_position(pos.x, pos.y, 0.0);
        let menu = gui_component::make(menu);
        base.add_child(menu.clone());

        Self { base, menu }
    }
}

impl GuiComponent for OptionListPopup {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        // GuiComponent::input
        self.base.input_children(config, input)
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

/// Batocera's `setSelectedChangedCallback` function: called with the
/// selected object.
pub type SelectedChangedCallback<T> = Rc<dyn Fn(&T)>;

/// Batocera's row template: fills a popup row from an entry's object.
pub type RowTemplate<T> = Rc<dyn Fn(&T, &mut ComponentListRow)>;

/// `template<typename T> class OptionListComponent`.
pub struct OptionListComponent<T: Clone + 'static> {
    base: GuiComponentBase,

    multi_select: bool,

    name: String,
    text: Rc<RefCell<TextComponent>>,
    left_arrow: Rc<RefCell<ImageComponent>>,
    right_arrow: Rc<RefCell<ImageComponent>>,

    entries: Vec<OptionListData<T>>,

    self_weak: Weak<RefCell<OptionListComponent<T>>>,

    /// Batocera's `mSelectedChangedCallback`.
    selected_changed: Option<SelectedChangedCallback<T>>,
    /// Batocera's `mAddRowCallback` (`setRowTemplate`).
    row_template: Option<RowTemplate<T>>,
    /// Batocera's `mGroup`: the group header of the next entry added.
    group: String,
}

impl<T: Clone + 'static> OptionListComponent<T> {
    /// `OptionListComponent(window, name, multiSelect = false)`, shared
    /// (see the module docs).
    pub fn new(name: &str, multi_select: bool) -> Rc<RefCell<Self>> {
        let list = Rc::new_cyclic(|self_weak| {
            RefCell::new(Self {
                base: GuiComponentBase::new(),
                multi_select,
                name: name.to_owned(),
                text: gui_component::make(TextComponent::new()),
                left_arrow: gui_component::make(ImageComponent::new()),
                right_arrow: gui_component::make(ImageComponent::new()),
                entries: Vec::new(),
                self_weak: self_weak.clone(),
                selected_changed: None,
                row_template: None,
                group: String::new(),
            })
        });
        list.borrow_mut().init();
        list
    }

    /// The body of ES's constructor.
    ///
    /// Batocera: the menu theme's text font and color, its arrow images
    /// tinted with the text color. With a RetroPie theme: ES's light font
    /// and untinted arrows.
    fn init(&mut self) {
        let theme = menu_theme();
        let font = if theme.themed {
            theme.text_font()
        } else {
            Font::get(font_size_medium() as i32, FONT_PATH_LIGHT)
        };
        {
            let mut text = self.text.borrow_mut();
            text.set_font(Some(font.clone()));
            text.set_color(theme.text_color);
            text.set_horizontal_alignment(Alignment::Center);
        }
        self.base.add_child(self.text.clone());

        let letter_height = self.text_letter_height();
        self.left_arrow.borrow_mut().set_resize(0.0, letter_height);
        self.right_arrow.borrow_mut().set_resize(0.0, letter_height);
        if theme.themed {
            for arrow in [&self.left_arrow, &self.right_arrow] {
                arrow.borrow_mut().set_color_shift(theme.text_color);
            }
        }

        if self.multi_select {
            self.right_arrow
                .borrow_mut()
                .set_image(&theme.icons.arrow, false);
            self.base.add_child(self.right_arrow.clone());
        } else {
            {
                let mut left = self.left_arrow.borrow_mut();
                left.set_image(&theme.icons.option_arrow, false);
                left.set_flip_x(true);
            }
            self.base.add_child(self.left_arrow.clone());

            self.right_arrow
                .borrow_mut()
                .set_image(&theme.icons.option_arrow, false);
            self.base.add_child(self.right_arrow.clone());
        }

        let w = self.left_arrow.borrow().get_size().x + self.right_arrow.borrow().get_size().x;
        self.set_size(w, font.get_height(DEFAULT_LINE_SPACING));
    }

    /// `mText.getFont()->getLetterHeight()`.
    fn text_letter_height(&self) -> f32 {
        self.text
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height())
    }

    /// `mText.getFont()->getHeight()`.
    fn text_font_height(&self) -> f32 {
        self.text
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING))
    }

    /// `getSelectedObjects`.
    pub fn get_selected_objects(&self) -> Vec<T> {
        self.entries
            .iter()
            .filter(|e| e.selected)
            .map(|e| e.object.clone())
            .collect()
    }

    /// `getSelected`.
    ///
    /// ES bug fixed: with nothing selected (e.g. a setting whose value is
    /// not one of the options) ES aborts; the first entry is taken, as
    /// `getSelectedId` and the display do (Batocera selects it).
    ///
    /// # Panics
    ///
    /// When the list is empty.
    pub fn get_selected(&self) -> T {
        debug_assert!(!self.multi_select);
        self.entries
            .iter()
            .find(|e| e.selected)
            .or_else(|| self.entries.first())
            .map(|e| e.object.clone())
            .expect("OptionListComponent::getSelected: empty list")
    }

    /// `add`.
    pub fn add(&mut self, name: &str, obj: T, selected: bool) {
        self.entries.push(OptionListData {
            name: name.to_owned(),
            object: obj,
            selected,
            group: std::mem::take(&mut self.group),
        });
        self.on_selected_changed();
    }

    /// `addGroup(name)` (Batocera): the next entry added is preceded in
    /// the popup by a group header (shown when the menu theme styles
    /// groups, like every menu group).
    pub fn add_group(&mut self, name: &str) {
        name.clone_into(&mut self.group);
    }

    /// `addRange(values, selectedValue)` (Batocera) for the lists whose
    /// objects are the values: each `(name, value)`, `current` selected,
    /// the first one when no value is `current`.
    pub fn add_range(&mut self, values: &[(&str, &str)], current: &str)
    where
        T: From<String>,
    {
        let found = values.iter().any(|(_, v)| *v == current);
        for (i, (name, v)) in values.iter().enumerate() {
            self.add(
                name,
                T::from((*v).to_owned()),
                *v == current || (!found && i == 0),
            );
        }
    }

    /// `selectAll`.
    #[cfg(test)]
    pub fn select_all(&mut self) {
        for e in &mut self.entries {
            e.selected = true;
        }
        self.on_selected_changed();
    }

    /// `selectNone`.
    pub fn select_none(&mut self) {
        for e in &mut self.entries {
            e.selected = false;
        }
        self.on_selected_changed();
    }

    /// `selectFirstItem` (Batocera).
    pub fn select_first_item(&mut self) {
        for (i, e) in self.entries.iter_mut().enumerate() {
            e.selected = i == 0;
        }
        self.on_selected_changed();
    }

    /// `hasSelection` (Batocera).
    pub fn has_selection(&self) -> bool {
        self.entries.iter().any(|e| e.selected)
    }

    /// `remove(name)` (Batocera): removes the first entry named `name`;
    /// when it was selected, the first entry is selected instead.
    pub fn remove(&mut self, name: &str) {
        if let Some(i) = self.entries.iter().position(|e| e.name == name) {
            let was_selected = self.entries.remove(i).selected;
            if was_selected {
                self.select_first_item();
            }
        }
    }

    /// `clear` (Batocera): no entry left (the text keeps the last one
    /// until an entry is added or [`invalidate`](Self::invalidate)).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// `setRowTemplate(callback)` (Batocera): the popup's rows are built
    /// by `template` from each entry's object instead of its name.
    pub fn set_row_template(&mut self, template: Option<RowTemplate<T>>) {
        self.row_template = template;
    }

    /// `setSelectedChangedCallback` (Batocera): `callback` runs with the
    /// selected object after each selection change of a single-select
    /// list (input, popup, [`add`](Self::add)...), while the list is
    /// borrowed: it must not use the list itself.
    pub fn set_selected_changed_callback(&mut self, callback: Option<SelectedChangedCallback<T>>) {
        self.selected_changed = callback;
    }

    /// `getSelectedId`.
    fn get_selected_id(&self) -> u32 {
        debug_assert!(!self.multi_select);
        if let Some(i) = self.entries.iter().position(|e| e.selected) {
            return i as u32;
        }

        log::warn!(
            "OptionListComponent::getSelectedId() - no selected element found, defaulting to 0"
        );
        0
    }

    /// `open`.
    fn open(&mut self) {
        let popup = OptionListPopup::new(self, &self.name);
        window::push_gui(gui_component::make(popup));
    }

    /// `onSelectedChanged`.
    fn on_selected_changed(&mut self) {
        if self.multi_select {
            // display # selected
            let count = self.entries.iter().filter(|e| e.selected).count();
            let mut text = self.text.borrow_mut();
            text.set_text(&locale::fmt(
                locale::ngettext("{} SELECTED", "{} SELECTED", count as u64),
                &[&count],
            ));
            let h = text.get_size().y;
            text.set_size(0.0, h);
            let text_size = text.get_size();
            drop(text);
            let w = text_size.x + self.right_arrow.borrow().get_size().x + 24.0;
            self.set_size(w, text_size.y);
            // hack since theres no "on child size changed" callback atm...
            component_list::notify_parent_size_changed(self.id());
        } else {
            // display currently selected + l/r cursors
            // ES bug fixed: with nothing selected, the first entry (the
            // one `getSelected` and `getSelectedId` take) instead of an
            // empty text
            if let Some(e) = self
                .entries
                .iter()
                .find(|e| e.selected)
                .or_else(|| self.entries.first())
            {
                let mut text = self.text.borrow_mut();
                text.set_text(&string_util::to_upper(&e.name));
                let h = text.get_size().y;
                text.set_size(0.0, h);
                let text_size = text.get_size();
                drop(text);
                let w = text_size.x
                    + self.left_arrow.borrow().get_size().x
                    + self.right_arrow.borrow().get_size().x
                    + 24.0;
                self.set_size(w, text_size.y);
                // hack since theres no "on child size changed" callback atm...
                component_list::notify_parent_size_changed(self.id());
            }

            // Batocera: the selected object to the callback
            if let Some(callback) = self.selected_changed.clone()
                && let Some(e) = self
                    .entries
                    .iter()
                    .find(|e| e.selected)
                    .or_else(|| self.entries.first())
            {
                callback(&e.object);
            }
        }
    }

    /// `mText`.
    #[cfg(test)]
    pub fn text(&self) -> &Rc<RefCell<TextComponent>> {
        &self.text
    }

    /// The option names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }
}

impl<T: Clone + 'static> GuiComponent for OptionListComponent<T> {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `setColor`: the text and the arrows' tint.
    fn set_menu_color(&mut self, color: u32) {
        self.text.borrow_mut().set_menu_color(color);
        self.left_arrow.borrow_mut().set_menu_color(color);
        self.right_arrow.borrow_mut().set_menu_color(color);
    }

    /// handles positioning/resizing of text and arrows
    fn on_size_changed(&mut self) {
        let letter_height = self.text_letter_height();
        self.left_arrow.borrow_mut().set_resize(0.0, letter_height);
        self.right_arrow.borrow_mut().set_resize(0.0, letter_height);

        let size = self.base.size();
        let left_size = self.left_arrow.borrow().get_size();
        let right_size = self.right_arrow.borrow().get_size();
        if size.x < left_size.x + right_size.x {
            log::warn!("OptionListComponent too narrow!");
        }

        let font_height = self.text_font_height();
        self.text
            .borrow_mut()
            .set_size(size.x - left_size.x - right_size.x, font_height);

        // position
        self.left_arrow
            .borrow_mut()
            .set_position(0.0, (size.y - left_size.y) / 2.0, 0.0);
        let left_pos = self.left_arrow.borrow().get_position();
        let mut text = self.text.borrow_mut();
        let text_size = text.get_size();
        text.set_position(left_pos.x + left_size.x, (size.y - text_size.y) / 2.0, 0.0);
        let text_pos = text.get_position();
        drop(text);
        self.right_arrow.borrow_mut().set_position(
            text_pos.x + text_size.x,
            (size.y - right_size.y) / 2.0,
            0.0,
        );
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 {
            if config.is_mapped_to(crate::core::input_config::button_ok(), input) {
                self.open();
                return true;
            }
            // ES throws (std::out_of_range) on left/right without entries;
            // the input is ignored here.
            if !self.multi_select && !self.entries.is_empty() {
                if config.is_mapped_like("left", input) {
                    // move selection to previous
                    let i = self.get_selected_id();
                    let mut next = i as i32 - 1;
                    if next < 0 {
                        next += self.entries.len() as i32;
                    }

                    self.entries[i as usize].selected = false;
                    self.entries[next as usize].selected = true;
                    self.on_selected_changed();
                    // upstream 8b294705: the new value is said
                    crate::core::text_to_speech::say_value(|| self.speech_text());
                    return true;
                } else if config.is_mapped_like("right", input) {
                    // move selection to next
                    let i = self.get_selected_id();
                    let next = (i as usize + 1) % self.entries.len();
                    self.entries[i as usize].selected = false;
                    self.entries[next].selected = true;
                    self.on_selected_changed();
                    crate::core::text_to_speech::say_value(|| self.speech_text());
                    return true;
                }
            }
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        if !self.multi_select {
            prompts.push(("left/right".to_owned(), "change".to_owned()));
        }

        prompts.push((
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        ));
        prompts
    }

    /// The selected entry's name; the selected names of a multi-select
    /// list, separated by commas (Batocera says their values).
    fn speech_text(&self) -> Option<String> {
        let names: Vec<&str> = self
            .entries
            .iter()
            .filter(|e| e.selected)
            .map(|e| e.name.as_str())
            .collect();
        Some(names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{SDLK_LEFT, SDLK_RIGHT, SDLK_a, SDLK_b};
    use crate::core::components::component_list::ComponentList;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::test_util;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::renderer;

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("a", SDLK_a),
            ("b", SDLK_b),
            ("left", SDLK_LEFT),
            ("right", SDLK_RIGHT),
        ] {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn arrows_width(o: &OptionListComponent<i32>) -> f32 {
        o.left_arrow.borrow().get_size().x + o.right_arrow.borrow().get_size().x
    }

    fn top_popup() -> Rc<RefCell<dyn GuiComponent>> {
        window::peek_gui().expect("no popup")
    }

    fn popup_menu(popup: &Rc<RefCell<dyn GuiComponent>>) -> Rc<RefCell<MenuComponent>> {
        let p = popup.borrow();
        p.as_any()
            .downcast_ref::<OptionListPopup>()
            .unwrap()
            .menu
            .clone()
    }

    #[test]
    fn the_screen_reader_says_the_new_choice() {
        use crate::core::text_to_speech::test_support as tts;
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("speed", false);
        let mut o = ol.borrow_mut();
        o.add("slow", 1, false);
        o.add("normal", 2, true);
        // upstream 8b294705
        tts::start(None);
        assert!(o.input(&cfg, key(SDLK_RIGHT, 1)));
        assert!(o.input(&cfg, key(SDLK_LEFT, 1)));
        assert_eq!(tts::take_texts(), ["slow", "normal"]);
        tts::finish();
    }

    #[test]
    fn add_range_selects_the_current_value_else_the_first() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let values = [("Slow", "1"), ("Normal", "2"), ("Fast", "3")];
        for (current, selected) in [("2", "2"), ("9", "1"), ("", "1")] {
            let ol = OptionListComponent::<String>::new("speed", false);
            let mut o = ol.borrow_mut();
            o.add_range(&values, current);
            assert_eq!(o.names().collect::<Vec<_>>(), ["Slow", "Normal", "Fast"]);
            assert_eq!(o.get_selected_objects(), [selected.to_owned()]);
        }
    }

    #[test]
    fn single_select_cycles_and_sizes_itself() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("speed", false);
        let mut o = ol.borrow_mut();
        let font = Font::get(font_size_medium() as i32, FONT_PATH_LIGHT);
        assert_eq!(o.get_size().y, font.get_height(1.5));
        o.add("slow", 1, false);
        o.add("normal", 2, true);
        o.add("fast", 3, false);
        assert_eq!(o.text().borrow().text(), "NORMAL");
        assert_eq!(o.get_selected(), 2);
        // the text's natural width + arrows + 24; the text then gets
        // everything between the arrows
        let natural = font.size_text("NORMAL", 1.5).x;
        assert_eq!(o.get_size().x, natural + arrows_width(&o) + 24.0);
        let text_w = o.text().borrow().get_size().x;
        assert_eq!(text_w, natural + 24.0);
        // the arrows are around the text
        let tp = o.text().borrow().get_position();
        assert_eq!(tp.x, o.left_arrow.borrow().get_size().x);
        assert_eq!(o.right_arrow.borrow().get_position().x, tp.x + text_w);

        assert!(o.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(o.get_selected(), 3);
        assert!(o.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(o.get_selected(), 1);
        assert!(o.input(&cfg, key(SDLK_LEFT, 1)));
        assert_eq!(o.get_selected(), 3);
        assert_eq!(o.text().borrow().text(), "FAST");
        assert!(!o.input(&cfg, key(SDLK_LEFT, 0)));

        assert_eq!(
            o.get_help_prompts(),
            vec![
                ("left/right".to_owned(), "change".to_owned()),
                ("a".to_owned(), "select".to_owned())
            ]
        );

        // nothing selected: defaults to entry 0
        o.select_none();
        assert_eq!(o.get_selected_id(), 0);
        assert!(o.get_selected_objects().is_empty());
        // ES bug fixed: shown and returned (ES aborts in getSelected)
        assert_eq!(o.get_selected(), 1);
        assert_eq!(o.text().borrow().text(), "SLOW");
        // right goes to the second entry, as in ES
        assert!(o.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(o.get_selected_objects(), vec![2]);
    }

    #[test]
    fn single_select_without_a_selected_entry() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        // e.g. a setting whose value is not one of the options
        let ol = OptionListComponent::<String>::new("mode", false);
        let mut o = ol.borrow_mut();
        o.add("first", "a".to_owned(), false);
        assert_eq!(o.text().borrow().text(), "FIRST");
        o.add("second", "b".to_owned(), false);
        assert_eq!(o.text().borrow().text(), "FIRST");
        assert_eq!(o.get_selected(), "a");
        // a selected entry added later is shown
        o.add("third", "c".to_owned(), true);
        assert_eq!(o.text().borrow().text(), "THIRD");
        assert_eq!(o.get_selected(), "c");
    }

    #[test]
    fn multi_select_counts_and_selects_all_or_none() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("systems", true);
        let mut o = ol.borrow_mut();
        o.add("nes", 1, true);
        o.add("snes", 2, false);
        o.add("psx", 3, true);
        assert_eq!(o.text().borrow().text(), "2 SELECTED");
        assert_eq!(o.get_selected_objects(), vec![1, 3]);
        let font = Font::get(font_size_medium() as i32, FONT_PATH_LIGHT);
        let natural = font.size_text("2 SELECTED", 1.5).x;
        assert_eq!(
            o.get_size().x,
            natural + o.right_arrow.borrow().get_size().x + 24.0
        );
        o.select_all();
        assert_eq!(o.text().borrow().text(), "3 SELECTED");
        o.select_none();
        assert_eq!(o.text().borrow().text(), "0 SELECTED");
        // left/right do nothing in multi-select
        assert!(!o.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(
            o.get_help_prompts(),
            vec![("a".to_owned(), "select".to_owned())]
        );
    }

    #[test]
    fn popup_single_select_picks_and_closes() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("speed", false);
        {
            let mut o = ol.borrow_mut();
            o.add("slow", 1, false);
            o.add("normal", 2, true);
            o.add("fast", 3, false);
        }
        let stack = window::get_gui_stack_size();
        assert!(ol.borrow_mut().input(&cfg, key(SDLK_a, 1)));
        assert_eq!(window::get_gui_stack_size(), stack + 1);

        let popup = top_popup();
        let menu = popup_menu(&popup);
        {
            let m = menu.borrow();
            assert_eq!(m.title().borrow().text(), "SPEED");
            // the cursor starts on the selected row
            assert_eq!(m.list().borrow().get_cursor_id(), 1);
            assert_eq!(m.list().borrow().size(), 3);
            assert_eq!(m.buttons().len(), 1);
            assert_eq!(
                m.get_position().x,
                (renderer::get_screen_width() as f32 - m.get_size().x) / 2.0
            );
        }
        assert_eq!(
            popup.borrow_mut().get_help_prompts().last().unwrap(),
            &("b".to_owned(), "back".to_owned())
        );

        // move down and accept
        menu.borrow().list().borrow_mut().move_cursor(1);
        assert!(popup.borrow_mut().input(&cfg, key(SDLK_a, 1)));
        window::flush_deferred();
        assert_eq!(ol.borrow().get_selected(), 3);
        assert_eq!(window::get_gui_stack_size(), stack);

        // b closes without changing anything
        ol.borrow_mut().input(&cfg, key(SDLK_a, 1));
        let popup = top_popup();
        assert!(popup.borrow_mut().input(&cfg, key(SDLK_b, 1)));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        assert_eq!(ol.borrow().get_selected(), 3);
    }

    #[test]
    fn popup_shows_the_groups_the_menu_theme_styles() {
        use crate::core::components::menu_theme::{MenuGroup, MenuTheme, set_menu_theme};
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("collections", true);
        {
            let mut o = ol.borrow_mut();
            o.add_group("AUTOMATIC");
            o.add("all", 1, true);
            o.add("favorites", 2, false);
            o.add_group("PER GENRE");
            o.add("shooter", 3, false);
            // the groups are not entries
            assert_eq!(
                o.names().collect::<Vec<_>>(),
                ["all", "favorites", "shooter"]
            );
            assert_eq!(o.get_selected_objects(), [1]);
        }
        let open_rows = || {
            ol.borrow_mut().input(&cfg, key(SDLK_a, 1));
            let popup = top_popup();
            let menu = popup_menu(&popup);
            let rows = menu.borrow().list().borrow().size();
            assert!(popup.borrow_mut().input(&cfg, key(SDLK_b, 1)));
            window::flush_deferred();
            rows
        };
        // hidden without a menu theme styling groups
        assert_eq!(open_rows(), 3);
        set_menu_theme(Some(MenuTheme {
            group: MenuGroup {
                visible: true,
                ..MenuTheme::default().group
            },
            ..MenuTheme::default()
        }));
        assert_eq!(open_rows(), 5);
        set_menu_theme(None);
    }

    #[test]
    fn popup_multi_select_toggles_and_select_all_none() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let ol = OptionListComponent::<i32>::new("systems", true);
        {
            let mut o = ol.borrow_mut();
            o.add("nes", 1, false);
            o.add("snes", 2, true);
        }
        ol.borrow_mut().input(&cfg, key(SDLK_a, 1));
        let popup = top_popup();
        let menu = popup_menu(&popup);
        assert_eq!(menu.borrow().buttons().len(), 3);
        let checkbox = |row: usize| {
            let m = menu.borrow();
            let list = m.list().borrow();
            let c = list.ilist().entries[row].data.elements[1].component.clone();
            let c = c.borrow();
            let img = c.as_any().downcast_ref::<ImageComponent>().unwrap();
            img.get_texture().unwrap()
        };
        // SVG textures aren't shared: every setImage makes a new one
        let row0 = checkbox(0);
        let row1 = checkbox(1);

        // toggle row 0: stays open
        assert!(popup.borrow_mut().input(&cfg, key(SDLK_a, 1)));
        window::flush_deferred();
        assert_eq!(ol.borrow().get_selected_objects(), vec![1, 2]);
        assert!(!Rc::ptr_eq(&checkbox(0), &row0));
        assert!(Rc::ptr_eq(&checkbox(1), &row1));
        assert!(Rc::ptr_eq(&top_popup(), &popup));

        let press = |i: usize| {
            let f = menu.borrow().buttons()[i]
                .borrow()
                .get_pressed_func()
                .unwrap();
            f();
        };
        press(2); // SELECT NONE
        assert!(ol.borrow().get_selected_objects().is_empty());
        assert!(!Rc::ptr_eq(&checkbox(1), &row1));
        press(1); // SELECT ALL
        assert_eq!(ol.borrow().get_selected_objects(), vec![1, 2]);
        assert_eq!(ol.borrow().text().borrow().text(), "2 SELECTED");
        press(0); // BACK
        window::flush_deferred();
        assert!(window::peek_gui().is_none_or(|g| !Rc::ptr_eq(&g, &popup)));
    }

    #[test]
    fn selection_change_relayouts_the_parent_list() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let list = ComponentList::new();
        list.borrow_mut().set_size(600.0, 400.0);
        let ol = OptionListComponent::<i32>::new("x", false);
        {
            let mut o = ol.borrow_mut();
            o.add("a", 1, true);
            o.add("a much longer option", 2, false);
        }
        let label = gui_component::make(TextComponent::new());
        let mut row = ComponentListRow::new();
        row.add_element(label.clone(), true, true);
        row.add_element(ol.clone(), false, true);
        list.borrow_mut().add_row(&row, false);
        let before = label.borrow().get_size().x;
        assert_eq!(before, 580.0 - ol.borrow().get_size().x);

        ol.borrow_mut().input(&cfg, key(SDLK_RIGHT, 1));
        window::flush_deferred();
        let after = label.borrow().get_size().x;
        assert!(after < before);
        assert_eq!(after, 580.0 - ol.borrow().get_size().x);
    }
}
