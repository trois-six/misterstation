//! Port of `es-app/src/guis/GuiSettings.{h,cpp}`.
//!
//! This is just a really simple template for a GUI that calls some save
//! functions when closed.
//!
//! # `delete gui` and destructors
//!
//! ES deletes a settings GUI (`delete this`, or `delete window->peekGui()`
//! in the "close everything" loop) and its destructor runs `save()` right
//! there: save functions may push a message box, which the loop then
//! deletes too. Here [`window::remove_gui`] only drops the GUI after the
//! current event, so the GUIs whose ES destructor does work register it
//! with [`register_destructor`] (a window close hook): removing the GUI
//! ([`delete_gui`], [`window::remove_gui`]) runs it first, like ES, then
//! takes the GUI off the stack. A GUI dropped without being removed still
//! runs it from its `Drop` ([`run_destructor`] runs it at most once).
//!
//! # The `ViewController` in the GUI stack
//!
//! ES's loops stop at `ViewController::get()`. `main.cpp` pushes the view
//! controller first, right after creating it, and never removes it, so it
//! is always the bottom of the stack: "the top GUI is not the view
//! controller" is "the stack holds more than one GUI" (see
//! [`delete_guis_above_view_controller`]).
//!
//! # Settings-menu framework (Batocera)
//!
//! Batocera builds every new menu from this template, with one-line
//! helpers: rows bound to a setting ([`GuiSettings::add_switch`],
//! [`GuiSettings::add_option_list`], [`GuiSettings::add_slider`],
//! [`GuiSettings::add_input_text_config_row`] with password masking,
//! [`GuiSettings::add_file_browser`]), submenu entries with an arrow, rows
//! with a description line, group headers, tabs, a custom button, a
//! finalize function and a configurable "close everything" button. The
//! settings are written when the menu closes, as for ES's menus; the rows
//! are only built when a menu opens. ES's menus use none of it and keep
//! their look and behavior.
//!
//! Batocera's `storeInSettings = false` stores into `batocera.conf`
//! (`SystemConf`); the port's system-level keys live in `es_settings.cfg`
//! too ([`system_conf`]).

use std::cell::{Cell, RefCell};
#[cfg(test)]
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::app::guis::gui_file_browser::{
    FileTypes, GuiFileBrowser, OkCallback as BrowserOkCallback,
};
use crate::app::views::view_controller;
use crate::core::components::component_list::{ComponentListRow, UpdateType};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, add_entry_row, menu_position};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::text_edit_component::PASSWORD_MASK;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// A save function (`std::function<void()>`).
pub type SaveFunc = Rc<dyn Fn()>;

/// Registers what ES's destructor of the GUI `id` does (see the module
/// docs): [`window::set_close_hook`].
pub(crate) fn register_destructor(id: ComponentId, destructor: Rc<dyn Fn()>) {
    window::set_close_hook(id, destructor);
}

/// Runs the destructor registered for `id`, if it has not run yet.
pub(crate) fn run_destructor(id: ComponentId) {
    window::run_close_hook(id);
}

/// `delete gui` for a GUI on the window stack: its destructor runs now (it
/// may push GUIs), then it leaves the stack (`~GuiComponent` calls
/// `Window::removeGui`) and is dropped once the current event has been
/// handled. [`window::remove_gui`] does all of it.
pub fn delete_gui(id: ComponentId) {
    window::remove_gui(id);
}

/// `while(window->peekGui() && window->peekGui() != ViewController::get())
/// delete window->peekGui();` (the view controller is the bottom GUI, see
/// the module docs).
pub fn delete_guis_above_view_controller() {
    while let Some(top) = window::peek_gui_id() {
        if window::get_gui_stack_size() <= 1 {
            break;
        }
        delete_gui(top);
    }
}

/// `HelpStyle style = HelpStyle(); style.applyTheme(ViewController::get()->
/// getState().getSystem()->getTheme(), "system");`, the help style of the
/// menus.
///
/// Unit tests run without a view controller (another module): they get the
/// default style. ES bug fixed: so does a controller showing no system
/// (a reload that found none), where ES dereferences a null system.
pub(crate) fn system_help_style() -> HelpStyle {
    let mut style = HelpStyle::new();
    if !cfg!(test)
        && let Some(system) = view_controller::get().get_state().system().cloned()
    {
        style.apply_theme(&system.get_theme(), "system");
    }
    style
}

/// `mSaveFuncs`, shared with the destructor and the closures calling
/// `save()` (ES's lambdas keep the `GuiSettings*`).
pub struct SaveFuncs {
    funcs: RefCell<Vec<SaveFunc>>,
    /// `mDoSave` (Batocera): `setSave(false)` turns `save` off.
    do_save: Cell<bool>,
}

impl Default for SaveFuncs {
    fn default() -> Self {
        Self {
            funcs: RefCell::new(Vec::new()),
            do_save: Cell::new(true),
        }
    }
}

impl SaveFuncs {
    /// `addSaveFunc`.
    pub fn add(&self, func: SaveFunc) {
        self.funcs.borrow_mut().push(func);
    }

    /// `clearSaveFuncs` (Batocera).
    pub fn clear(&self) {
        self.funcs.borrow_mut().clear();
    }

    /// `save`.
    pub fn save(&self) {
        if !self.do_save.get() {
            return;
        }

        let funcs = self.funcs.borrow().clone();
        if funcs.is_empty() {
            return;
        }

        for f in &funcs {
            f();
        }

        settings::save_file();
    }
}

/// The editor a text row opens instead of the text popup (Batocera's
/// `customEditor`): called with the row title, the current value and the
/// callback taking the new value.
pub type CustomEditor = Rc<dyn Fn(&str, &str, OkCallback)>;

/// A function receiving a row's new value (Batocera's `onsave`).
pub type SaveValueFunc = Rc<dyn Fn(&str)>;

/// What a slider row stores (`Settings::setInt` or `setFloat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderStore {
    Int,
    Float,
}

/// Where a row's value lives (Batocera's `storeInSettings`): a setting
/// (`Settings`), or a system-level key (`SystemConf`, `"1"` / `"0"` for
/// booleans), both kept in `es_settings.cfg`.
fn get_string_value(id: &str, store_in_settings: bool) -> String {
    if store_in_settings {
        settings::get_string(id)
    } else {
        system_conf::get(id)
    }
}

/// Stores a string value; returns whether it changed.
fn set_string_value(id: &str, value: &str, store_in_settings: bool) -> bool {
    if store_in_settings {
        let changed = settings::get_string(id) != value;
        settings::set_string(id, value);
        changed
    } else {
        // (a key never set and AUTO are the same)
        let unset = |v: &str| v.is_empty() || v == "auto";
        let was_unset = unset(&system_conf::get(id));
        system_conf::set(id, value) && !(was_unset && unset(value))
    }
}

/// `std::function<void()>` of `onFinalize`, shared with the BACK button.
type FinalizeFunc = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// `GuiSettings::close`: `save()`, then the finalize function, then
/// `delete this`.
fn close_gui(id: ComponentId, on_finalize: &FinalizeFunc) {
    // ~GuiSettings: just calls save()
    run_destructor(id);

    let finalize = on_finalize.borrow().clone();
    if let Some(finalize) = finalize {
        finalize();
    }

    window::remove_gui(id);
}

/// `mMenu.updateSize()` from a value callback: now, or right after the
/// event when the menu is handling it (an editor calling back at once).
fn update_menu_size(menu: &Weak<RefCell<MenuComponent>>) {
    let Some(m) = menu.upgrade() else {
        return;
    };
    if let Ok(mut m) = m.try_borrow_mut() {
        m.update_size();
        return;
    }
    let menu = menu.clone();
    window::defer(move || {
        if let Some(m) = menu.upgrade() {
            m.borrow_mut().update_size();
        }
    });
}

/// `class GuiSettings`.
pub struct GuiSettings {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    save_funcs: Rc<SaveFuncs>,

    /// `mOnFinalizeFunc` (Batocera).
    on_finalize: FinalizeFunc,
    /// `mCloseButton` (Batocera): the button closing every menu.
    close_button: String,
    /// Whether the help bar shows the menu's prompts before BACK and
    /// CLOSE (a few Batocera screens override `getHelpPrompts` with only
    /// these two).
    menu_help_prompts: bool,
    /// `mVariableMap` (Batocera).
    #[cfg(test)]
    variables: HashMap<String, bool>,
}

impl GuiSettings {
    /// `GuiSettings(window, title)`.
    pub fn new(title: &str) -> Self {
        Self::build(MenuComponent::new(title), "", None)
    }

    /// `GuiSettings(window, title, tabbedUI = true)` (Batocera): a
    /// settings menu with tabs (see [`add_tab`](Self::add_tab)).
    pub fn new_tabbed(title: &str) -> Self {
        Self::build(MenuComponent::new_tabbed(title), "", None)
    }

    /// `GuiSettings(window, title, customButton, func)` (Batocera): a
    /// button before BACK running `func`; `"-----"` makes a menu without
    /// buttons.
    pub fn new_with_button(title: &str, custom_button: &str, func: Option<Rc<dyn Fn()>>) -> Self {
        Self::build(MenuComponent::new(title), custom_button, func)
    }

    fn build(menu: MenuComponent, custom_button: &str, func: Option<Rc<dyn Fn()>>) -> Self {
        let base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(menu);
        let save_funcs = Rc::new(SaveFuncs::default());
        let on_finalize: FinalizeFunc = Rc::new(RefCell::new(None));

        let mut gui = Self {
            base,
            menu,
            save_funcs,
            on_finalize,
            close_button: "start".to_owned(),
            menu_help_prompts: true,
            #[cfg(test)]
            variables: HashMap::new(),
        };
        gui.base.add_child(gui.menu.clone());

        if !custom_button.is_empty()
            && custom_button != "-----"
            && let Some(func) = func
        {
            gui.menu
                .borrow_mut()
                .add_button(custom_button, custom_button, move || func());
        }

        if custom_button != "-----" {
            gui.add_back_button();
        }

        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        // Batocera: centered when menus are full screen
        let pos = menu_position(gui.menu.borrow().get_size());
        gui.menu.borrow_mut().set_position(pos.x, pos.y, 0.0);

        // ~GuiSettings: just calls save()
        let save_funcs = gui.save_funcs.clone();
        register_destructor(id, Rc::new(move || save_funcs.save()));
        gui
    }

    /// `save`.
    pub fn save(&self) {
        self.save_funcs.save();
    }

    /// `close` (Batocera): saves, runs the finalize function, closes.
    pub fn close(&self) {
        close_gui(self.base.id(), &self.on_finalize);
    }

    /// `close` for the callbacks (ES's lambdas keeping the
    /// `GuiSettings*`): saves, runs the finalize function, closes.
    pub fn close_handle(&self) -> Rc<dyn Fn()> {
        let id = self.base.id();
        let on_finalize = self.on_finalize.clone();
        Rc::new(move || close_gui(id, &on_finalize))
    }

    /// `mMenu.addButton(_("BACK"), _("go back"), [this] { close(); })`.
    pub fn add_back_button(&mut self) {
        let close = self.close_handle();
        self.menu
            .borrow_mut()
            .add_button(tr("BACK"), "go back", move || close());
    }

    /// `mMenu.clearButtons()` (Batocera).
    pub fn clear_buttons(&mut self) {
        self.menu.borrow_mut().clear_buttons();
    }

    /// Whether the help bar shows the menu's prompts (`true` by default);
    /// `false` leaves only BACK and CLOSE, as the Batocera screens whose
    /// `getHelpPrompts` gives only these.
    pub fn set_menu_help_prompts(&mut self, show: bool) {
        self.menu_help_prompts = show;
    }

    /// The `GuiSettings*` ES's lambdas keep to call `save()`.
    pub fn save_handle(&self) -> Rc<SaveFuncs> {
        self.save_funcs.clone()
    }

    /// `setSave` (Batocera): `false` turns saving off.
    #[cfg(test)]
    pub fn set_save(&mut self, save: bool) {
        self.save_funcs.do_save.set(save);
    }

    /// `onFinalize` (Batocera): runs when the menu is closed with B or
    /// BACK, after saving.
    pub fn on_finalize(&mut self, func: impl Fn() + 'static) {
        *self.on_finalize.borrow_mut() = Some(Rc::new(func));
    }

    /// `setCloseButton` (Batocera): the button closing every menu
    /// (`"start"` by default).
    pub fn set_close_button(&mut self, name: &str) {
        name.clone_into(&mut self.close_button);
    }

    /// `getVariable` (Batocera).
    #[cfg(test)]
    pub fn get_variable(&self, name: &str) -> bool {
        self.variables.get(name).copied().unwrap_or(false)
    }

    /// `setVariable` (Batocera).
    #[cfg(test)]
    pub fn set_variable(&mut self, name: &str, value: bool) {
        self.variables.insert(name.to_owned(), value);
    }

    /// `setSubTitle` (Batocera).
    pub fn set_subtitle(&mut self, text: &str) {
        self.menu.borrow_mut().set_subtitle(text);
    }

    /// `setUpdateType` (Batocera).
    pub fn set_update_type(&mut self, update_type: UpdateType) {
        self.menu
            .borrow()
            .list()
            .borrow_mut()
            .set_update_type(update_type);
    }

    /// `clear` (Batocera): removes every row.
    pub fn clear(&mut self) {
        self.menu.borrow_mut().clear();
    }

    /// `clearSaveFuncs` (Batocera).
    pub fn clear_save_funcs(&mut self) {
        self.save_funcs.clear();
    }

    /// `updateSize` (Batocera).
    pub fn update_size(&mut self) {
        self.menu.borrow_mut().update_size();
    }

    /// `addRow(row)`.
    pub fn add_row(&mut self, row: &ComponentListRow) {
        self.menu.borrow_mut().add_row(row, false);
    }

    /// `addWithLabel(label, comp)`.
    pub fn add_with_label(&mut self, label: &str, comp: ComponentRef) {
        self.menu
            .borrow_mut()
            .add_with_label(label, comp, false, true);
    }

    /// `addWithLabel(label, comp, setCursorHere, func)` (Batocera).
    pub fn add_with_label_ex(
        &mut self,
        label: &str,
        comp: Option<ComponentRef>,
        set_cursor_here: bool,
        func: Option<Rc<dyn Fn()>>,
    ) {
        self.menu
            .borrow_mut()
            .add_with_label_func(label, comp, func, set_cursor_here);
    }

    /// `addWithDescription(label, description, comp, func, iconName,
    /// setCursorHere, multiLine)` (Batocera): the label with a description
    /// line under it (or a plain label when `description` is empty).
    pub fn add_with_description(
        &mut self,
        label: &str,
        description: &str,
        comp: Option<ComponentRef>,
        func: Option<Rc<dyn Fn()>>,
        set_cursor_here: bool,
        multi_line: bool,
    ) {
        self.menu.borrow_mut().add_with_description(
            label,
            description,
            comp,
            func,
            set_cursor_here,
            multi_line,
            "",
            true,
        );
    }

    /// `addSaveFunc(func)`.
    pub fn add_save_func(&mut self, func: impl Fn() + 'static) {
        self.save_funcs.add(Rc::new(func));
    }

    /// `addEntry(name, add_arrow, func, iconName, onButtonRelease,
    /// setCursorHere)` (Batocera).
    pub fn add_entry(
        &mut self,
        name: &str,
        add_arrow: bool,
        func: Option<Rc<dyn Fn()>>,
        on_button_release: bool,
        set_cursor_here: bool,
    ) {
        self.menu.borrow_mut().add_entry(
            name,
            add_arrow,
            func,
            set_cursor_here,
            on_button_release,
            "",
            true,
        );
    }

    /// `addGroup(label)` (Batocera): a group header (shown when the menu
    /// theme styles groups).
    pub fn add_group(&mut self, label: &str) {
        self.menu.borrow_mut().add_group(label, false, true);
    }

    /// `removeLastRowIfGroup` (Batocera).
    pub fn remove_last_row_if_group(&mut self) {
        self.menu.borrow_mut().remove_last_row_if_group(true);
    }

    /// `addSubMenu(label, func)` (Batocera): an entry with a submenu
    /// arrow; A runs `func`.
    pub fn add_sub_menu(&mut self, label: &str, func: impl Fn() + 'static) {
        add_entry_row(&self.menu, label, true, func);
    }

    /// The label, value, spacer and arrow of a text or file row; returns
    /// the row and the value component.
    fn value_row(
        &self,
        label: TextComponent,
        label_resizes: bool,
        value: TextComponent,
        value_resizes: bool,
    ) -> (ComponentListRow, Rc<RefCell<TextComponent>>) {
        let theme = menu_theme();
        let letter_height = label.get_font().map_or(0.0, |f| f.get_letter_height());

        let mut row = ComponentListRow::new();
        row.add_element(gui_component::make(label), label_resizes, true);

        let ed = gui_component::make(value);
        row.add_element(ed.clone(), value_resizes, true);

        let spacer = gui_component::make(BasicComponent::default());
        spacer
            .borrow_mut()
            .set_size(renderer::get_screen_width() as f32 * 0.005, 0.0);
        row.add_element(spacer, false, true);

        let bracket = gui_component::make(ImageComponent::new());
        {
            let mut b = bracket.borrow_mut();
            b.set_image(&theme.icon_arrow, false);
            b.set_resize(0.0, letter_height);
        }
        row.add_element(bracket, false, true);

        (row, ed)
    }

    /// The text a text row shows for `value`.
    fn displayed_text(value: &str, password: bool) -> &str {
        if password && !value.is_empty() {
            PASSWORD_MASK
        } else {
            value
        }
    }

    /// `addInputTextRow(title, value, password, customEditor, onsave)`
    /// (Batocera): the title, then the value (masked for a password) and
    /// an arrow; A opens the text popup (or `custom_editor`), whose new
    /// value goes to `on_save`.
    pub fn add_input_text_row(
        &mut self,
        title: &str,
        value: &str,
        password: bool,
        custom_editor: Option<CustomEditor>,
        on_save: Option<SaveValueFunc>,
    ) {
        let on_save = on_save.unwrap_or_else(|| Rc::new(|_: &str| {}));
        let value = value.to_owned();
        self.add_text_row(
            title,
            password,
            custom_editor,
            Rc::new(move || value.clone()),
            on_save,
        );
    }

    /// `addInputTextConfigRow(title, settingsID, password, storeInSettings,
    /// customEditor)` (Batocera): a text row bound to the string setting
    /// (or system-level key) `settings_id`.
    ///
    /// Batocera bug fixed: the new value was set but only written to
    /// `es_settings.cfg` if another row of the menu had a save function;
    /// the row now has one.
    pub fn add_input_text_config_row(
        &mut self,
        title: &str,
        settings_id: &str,
        password: bool,
        store_in_settings: bool,
        custom_editor: Option<CustomEditor>,
    ) {
        let id = settings_id.to_owned();
        let store = settings_id.to_owned();
        self.add_text_row(
            title,
            password,
            custom_editor,
            Rc::new(move || get_string_value(&id, store_in_settings)),
            Rc::new(move |v: &str| {
                set_string_value(&store, v, store_in_settings);
            }),
        );
        self.add_save_func(|| {});
    }

    /// The body of `addInputTextRow` / `addInputTextConfigRow`: `current`
    /// gives the value the editor starts from.
    fn add_text_row(
        &mut self,
        title: &str,
        password: bool,
        custom_editor: Option<CustomEditor>,
        current: Rc<dyn Fn() -> String>,
        on_save: SaveValueFunc,
    ) {
        let theme = menu_theme();
        let font = theme.text_font();
        let color = theme.text_color;

        let value = current();
        let text = Self::displayed_text(&value, password).to_owned();

        // LABEL
        let label = TextComponent::with_text(title, font.clone(), color, Alignment::start());
        let mut ed = TextComponent::with_text(&text, font.clone(), color, Alignment::Right);
        ed.set_size(
            font.size_text(&format!("{text}  "), DEFAULT_LINE_SPACING).x,
            0.0,
        );
        let (mut row, ed) = self.value_row(label, true, ed, false);

        let menu = Rc::downgrade(&self.menu);
        let update_val: OkCallback = Rc::new(move |new_val: &str| {
            // Batocera bug fixed: a password cleared in the editor showed
            // the mask, as if one was still set
            let shown = Self::displayed_text(new_val, password);
            {
                let mut ed = ed.borrow_mut();
                ed.set_value(shown);
                ed.set_size(
                    font.size_text(&format!("{shown}  "), DEFAULT_LINE_SPACING)
                        .x,
                    0.0,
                );
            }
            update_menu_size(&menu);

            on_save(new_val);
        }); // ok callback (apply new value to ed)

        let title = title.to_owned();
        row.make_accept_input_handler(move || {
            let data = current();
            match &custom_editor {
                Some(editor) => editor(&title, &data, update_val.clone()),
                None => window::push_gui(gui_component::make(
                    GuiTextEditPopup::new(&title, &data, update_val.clone(), false)
                        .with_password(password),
                )),
            }
        });

        self.menu.borrow_mut().add_row(&row, false);
    }

    /// `addFileBrowser(title, settingsID, type, storeInSettings)`
    /// (Batocera): a row showing the path in the string setting (or
    /// system-level key) `settings_id`; A opens the file browser in its
    /// folder.
    ///
    /// Batocera bug fixed: as for the text rows, the row has a save
    /// function, so the new path is written.
    pub fn add_file_browser(
        &mut self,
        title: &str,
        settings_id: &str,
        types: FileTypes,
        store_in_settings: bool,
    ) {
        let theme = menu_theme();
        let font = theme.text_font();
        let color = theme.text_color;

        let value = get_string_value(settings_id, store_in_settings);

        let upper = string_util::to_upper(title);
        let mut label = TextComponent::with_text(&upper, font.clone(), color, Alignment::start());
        label.set_size(
            font.size_text(&format!("{upper}  "), DEFAULT_LINE_SPACING)
                .x,
            0.0,
        );
        let ed = TextComponent::with_text("", font, color, Alignment::Right);
        let (mut row, ed) = self.value_row(label, false, ed, true);

        let menu = Rc::downgrade(&self.menu);
        let id = settings_id.to_owned();
        let value_cmp = ed.clone();
        let update_val: BrowserOkCallback = Rc::new(move |new_val: &str| {
            value_cmp.borrow_mut().set_value(new_val);
            update_menu_size(&menu);

            set_string_value(&id, new_val, store_in_settings);
        });

        let title = title.to_owned();
        let value_cmp = ed.clone();
        row.make_accept_input_handler(move || {
            let value = value_cmp.borrow().get_value();
            let parent = file_system_util::get_parent(&value);
            window::push_gui(gui_component::make(GuiFileBrowser::new(
                &parent,
                &value,
                types,
                Some(update_val.clone()),
                &title,
            )));
        });

        ed.borrow_mut().set_value(&value);

        self.menu.borrow_mut().add_row(&row, false);
        self.add_save_func(|| {});
    }

    /// `addSwitch(title, description, settingsID, storeInSettings,
    /// onChanged)` (Batocera): a switch bound to the bool setting (or
    /// system-level key) `settings_id`, saved when the menu closes; `on_changed` runs then
    /// if the value changed.
    pub fn add_switch(
        &mut self,
        title: &str,
        description: &str,
        settings_id: &str,
        store_in_settings: bool,
        on_changed: Option<Rc<dyn Fn()>>,
    ) -> Rc<RefCell<SwitchComponent>> {
        let value = if store_in_settings {
            settings::get_bool(settings_id)
        } else {
            system_conf::get_bool(settings_id, false)
        };

        let comp = gui_component::make(SwitchComponent::new(false));
        comp.borrow_mut().set_state(value);

        self.add_labelled(title, description, comp.clone());

        let id = settings_id.to_owned();
        let switch = comp.clone();
        self.add_save_func(move || {
            let state = switch.borrow().get_state();
            let changed = if store_in_settings {
                let changed = settings::get_bool(&id) != state;
                settings::set_bool(&id, state);
                changed
            } else {
                // (a key never set is off)
                let changed = system_conf::get_bool(&id, false) != state;
                system_conf::set_bool(&id, state);
                changed
            };
            if changed && let Some(on_changed) = &on_changed {
                on_changed();
            }
        });

        comp
    }

    /// `addOptionList(title, description, values, settingsID,
    /// storeInSettings, onChanged)` (Batocera): a list of `(name, value)`
    /// bound to the string setting (or system-level key) `settings_id`
    /// (the first entry when the value matches none), saved when the menu
    /// closes.
    pub fn add_option_list(
        &mut self,
        title: &str,
        description: &str,
        values: &[(&str, &str)],
        settings_id: &str,
        store_in_settings: bool,
        on_changed: Option<Rc<dyn Fn()>>,
    ) -> Rc<RefCell<OptionListComponent<String>>> {
        let value = get_string_value(settings_id, store_in_settings);

        let comp = OptionListComponent::<String>::new(title, false);
        comp.borrow_mut().add_range(values, &value);

        self.add_labelled(title, description, comp.clone());

        let id = settings_id.to_owned();
        let list = comp.clone();
        self.add_save_func(move || {
            let selected = list.borrow().get_selected();
            let changed = set_string_value(&id, &selected, store_in_settings);
            if changed && let Some(on_changed) = &on_changed {
                on_changed();
            }
        });

        comp
    }

    /// A slider bound to the setting `settings_id` (an int, rounded, or a
    /// float), saved when the menu closes; `on_changed` runs then if the
    /// value changed. Batocera writes this by hand in each menu.
    #[allow(clippy::too_many_arguments)]
    pub fn add_slider(
        &mut self,
        title: &str,
        description: &str,
        settings_id: &str,
        store: SliderStore,
        min: f32,
        max: f32,
        increment: f32,
        suffix: &str,
        on_changed: Option<Rc<dyn Fn()>>,
    ) -> Rc<RefCell<SliderComponent>> {
        let value = match store {
            SliderStore::Int => settings::get_int(settings_id) as f32,
            SliderStore::Float => settings::get_float(settings_id),
        };

        let comp = gui_component::make(SliderComponent::new(min, max, increment, suffix));
        comp.borrow_mut().set_value(value);

        self.add_labelled(title, description, comp.clone());

        let id = settings_id.to_owned();
        let slider = comp.clone();
        self.add_save_func(move || {
            let value = slider.borrow().get_value();
            let changed = match store {
                SliderStore::Int => {
                    let value = value.round() as i32;
                    let changed = settings::get_int(&id) != value;
                    settings::set_int(&id, value);
                    changed
                }
                SliderStore::Float => {
                    let changed = settings::get_float(&id) != value;
                    settings::set_float(&id, value);
                    changed
                }
            };
            if changed && let Some(on_changed) = &on_changed {
                on_changed();
            }
        });

        comp
    }

    /// `addWithDescription(title, description, comp)` when there is a
    /// description (Batocera's three-argument form: the description wraps
    /// to as many lines as it needs, `multiLine`), `addWithLabel`
    /// otherwise.
    pub fn add_labelled(&mut self, title: &str, description: &str, comp: ComponentRef) {
        if description.is_empty() {
            self.add_with_label(title, comp);
        } else {
            self.add_with_description(title, description, Some(comp), None, false, true);
        }
    }

    /// `addTab(label, value, setCursorHere)` (Batocera): only in a menu
    /// built with [`new_tabbed`](Self::new_tabbed).
    pub fn add_tab(&mut self, label: &str, value: &str, set_cursor_here: bool) {
        self.menu
            .borrow_mut()
            .add_tab(label, value, set_cursor_here);
    }

    /// `setOnTabIndexChanged` (Batocera): `callback` runs right after the
    /// event that changed the tab, when the menu can be rebuilt.
    pub fn set_on_tab_index_changed(&mut self, callback: impl Fn() + 'static) {
        self.menu
            .borrow_mut()
            .set_on_tab_index_changed(Some(Rc::new(callback)));
    }

    /// `getTabIndex` (Batocera).
    pub fn get_tab_index(&self) -> i32 {
        self.menu.borrow().get_tab_index()
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

impl Drop for GuiSettings {
    fn drop(&mut self) {
        // ~GuiSettings: just calls save(), unless deleted already
        run_destructor(self.base.id());
    }
}

impl GuiComponent for GuiSettings {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `onMouseClick`: a click outside the menu closes it.
    ///
    /// It closes as BACK does (`close()`: saved, then the finalize step),
    /// so what the menu changed is applied and written. Batocera's `delete
    /// this` discarded it (its `~GuiSettings` is empty), while RetroPie's
    /// destructor saves without finalizing: the collections menu, the
    /// scraper settings or the keyboard-to-pads menu were left half
    /// applied.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.menu.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || self.close())
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            self.close();
            return true;
        }

        if config.is_mapped_to(&self.close_button, input) && input.value != 0 {
            // close everything
            delete_guis_above_view_controller();
            return true;
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = if self.menu_help_prompts {
            self.menu.borrow_mut().get_help_prompts()
        } else {
            Vec::new()
        };

        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "back".to_owned(),
        ));
        prompts.push((self.close_button.clone(), "close".to_owned()));

        prompts
    }
}

/// Helpers shared by the tests of the app menus.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::core::backend::keycodes::{
        SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_UP, SDLK_x,
    };
    use crate::core::components::component_list::ComponentList;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::menu_component::MenuComponent;
    use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
    use crate::core::components::option_list_component::OptionListComponent;
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::components::test_util;
    use crate::core::components::text_component::TextComponent;
    use crate::core::gui_component::{self, BasicComponent, ComponentRef};
    use crate::core::guis::gui_msg_box::GuiMsgBox;
    use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
    use crate::core::utils::file_system_util;
    use crate::core::window;

    pub use crate::core::backend::keycodes::SDLK_RETURN as KEY_A;
    pub const KEY_B: i32 = SDLK_BACKSPACE;
    pub const KEY_START: i32 = SDLK_ESCAPE;
    pub const KEY_X: i32 = SDLK_x;
    pub use crate::core::backend::keycodes::{
        SDLK_DOWN as KEY_DOWN, SDLK_LEFT as KEY_LEFT, SDLK_RIGHT as KEY_RIGHT,
    };

    /// A test environment: the settings lock, a 1280x720 screen, a
    /// temporary home folder and a window stack holding only a stand-in
    /// for the view controller.
    pub struct Env {
        pub home: tempfile::TempDir,
        pub config: InputConfig,
        _lock: crate::core::test_lock::TestLock,
    }

    impl Env {
        pub fn new() -> Self {
            test_util::screen();
            let lock = test_util::settings_lock();
            let home = tempfile::tempdir().unwrap();
            file_system_util::set_home_path(home.path().to_str().unwrap());
            std::fs::create_dir_all(home.path().join(".emulationstation")).unwrap();
            clear_stack();
            // the view controller stand-in
            window::push_gui(gui_component::make(BasicComponent::default()));
            window::flush_deferred();
            Self {
                home,
                config: keyboard(),
                _lock: lock,
            }
        }

        /// Presses and releases `key`.
        pub fn press(&self, key: i32) {
            window::input(
                &self.config,
                Input::new(DEVICE_KEYBOARD, InputType::Key, key, 1, false),
            );
            window::input(
                &self.config,
                Input::new(DEVICE_KEYBOARD, InputType::Key, key, 0, false),
            );
        }

        /// `es_settings.cfg`.
        pub fn settings_file(&self) -> String {
            std::fs::read_to_string(self.home.path().join(".emulationstation/es_settings.cfg"))
                .unwrap_or_default()
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            clear_stack();
        }
    }

    pub fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        cfg.map_input("up", key(SDLK_UP));
        cfg.map_input("down", key(SDLK_DOWN));
        cfg.map_input("left", key(SDLK_LEFT));
        cfg.map_input("right", key(SDLK_RIGHT));
        cfg.map_input("a", key(SDLK_RETURN));
        cfg.map_input("b", key(SDLK_BACKSPACE));
        cfg.map_input("start", key(SDLK_ESCAPE));
        cfg.map_input("x", key(SDLK_x));
        cfg
    }

    /// Empties the window stack (dropping, hence saving, what it holds).
    pub fn clear_stack() {
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
    }

    /// The top GUI.
    pub fn top() -> ComponentRef {
        window::peek_gui().expect("a GUI on the stack")
    }

    /// Whether the top GUI is a `T`.
    pub fn top_is<T: 'static>() -> bool {
        top().borrow().as_any().is::<T>()
    }

    /// Runs `f` on the top GUI as a `T`.
    pub fn with_top<T: 'static, R>(f: impl FnOnce(&T) -> R) -> R {
        let top = top();
        let top = top.borrow();
        f(top.as_any().downcast_ref::<T>().expect("top GUI type"))
    }

    /// The text of a row element, if it is a `TextComponent`.
    fn text_of(c: &ComponentRef) -> Option<String> {
        c.borrow()
            .as_any()
            .downcast_ref::<TextComponent>()
            .map(|t| t.text().to_owned())
    }

    /// The label of a row element, one with a description included.
    fn label_of(c: &ComponentRef) -> Option<String> {
        text_of(c).or_else(|| {
            c.borrow()
                .as_any()
                .downcast_ref::<MultiLineMenuEntry>()
                .map(|e| e.get_text().to_owned())
        })
    }

    /// The label (first element's text) of each row of `list`.
    pub fn list_labels(list: &Rc<RefCell<ComponentList>>) -> Vec<String> {
        let list = list.borrow();
        (0..list.size())
            .map(|i| {
                let row = &list.ilist().entries[i as usize].data;
                text_of(&row.elements[0].component).unwrap_or_default()
            })
            .collect()
    }

    /// The labels of `menu`'s rows, those with a description included.
    pub fn labels_with_descriptions(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
        let menu = menu.borrow();
        let list = menu.list().borrow();
        let rows = list.ilist().entries.iter();
        rows.map(|e| label_of(&e.data.elements[0].component).unwrap_or_default())
            .collect()
    }

    /// The labels of `menu`'s rows.
    pub fn labels(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
        list_labels(menu.borrow().list())
    }

    /// The last element of row `i` of `menu`.
    pub fn row_component(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> ComponentRef {
        let menu = menu.borrow();
        let list = menu.list().borrow();
        list.ilist().entries[i]
            .data
            .elements
            .last()
            .unwrap()
            .component
            .clone()
    }

    /// The state of the switch of row `i`.
    pub fn switch_state(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> bool {
        let c = row_component(menu, i);
        let c = c.borrow();
        c.as_any()
            .downcast_ref::<SwitchComponent>()
            .unwrap()
            .get_state()
    }

    /// The option names and selection of the `OptionListComponent<T>` of
    /// row `i`.
    pub fn options<T: Clone + 'static>(
        menu: &Rc<RefCell<MenuComponent>>,
        i: usize,
    ) -> (Vec<String>, Vec<T>) {
        let c = row_component(menu, i);
        let c = c.borrow();
        let list = c
            .as_any()
            .downcast_ref::<OptionListComponent<T>>()
            .expect("option list");
        (
            list.names().map(str::to_owned).collect(),
            list.get_selected_objects(),
        )
    }

    /// The label of each row of the top [`super::GuiSettings`], the rows
    /// with a description included.
    pub fn shown_labels() -> Vec<String> {
        with_top::<super::GuiSettings, _>(|s| labels_with_descriptions(s.menu()))
    }

    /// Presses and releases `button` (`ok` for the confirm button) on the
    /// top GUI, then lets what it asked for happen.
    pub fn press_button(button: &str) {
        let button = if button == "ok" {
            crate::core::input_config::button_ok()
        } else {
            button
        };
        let config = keyboard();
        let input = config.get_input_by_name(button).expect("a mapped button");
        for value in [1, 0] {
            window::input(&config, Input { value, ..input });
        }
        window::flush_deferred();
    }

    /// Puts the cursor of the top [`super::GuiSettings`] on the row
    /// `label` and confirms.
    pub fn choose_row(label: &str) {
        let rows = shown_labels();
        let row = rows.iter().position(|l| l == label);
        let row = row.unwrap_or_else(|| panic!("no row {label}: {rows:?}"));
        let at = || {
            with_top::<super::GuiSettings, _>(|s| {
                let menu = s.menu().borrow();
                let list = menu.list().borrow();
                list.ilist().cursor
            })
        };
        for _ in 0..rows.len() * 2 {
            let at = usize::try_from(at()).unwrap_or(0);
            if at == row {
                press_button("ok");
                return;
            }
            press_button(if at < row { "down" } else { "up" });
        }
        panic!("the cursor does not reach {label}");
    }

    /// The text of the message box on top.
    pub fn box_text() -> String {
        with_top::<GuiMsgBox, _>(|b| b.msg().borrow().text().to_owned())
    }

    /// Presses the button `label` of the message box on top.
    pub fn choose_button(label: &str) {
        let names: Vec<String> = with_top::<GuiMsgBox, _>(|b| {
            let names = b.buttons().iter().map(|b| b.borrow().get_text().to_owned());
            names.collect()
        });
        let i = names.iter().position(|n| n == label);
        let i = i.unwrap_or_else(|| panic!("no button {label}: {names:?}"));
        for _ in 0..i {
            press_button("right");
        }
        press_button("ok");
    }

    /// Moves the cursor of the top GUI's list to row `i` (from row 0).
    pub fn go_to_row(env: &Env, i: usize) {
        for _ in 0..i {
            env.press(KEY_DOWN);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::test_util::*;
    use super::*;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::components::text_component::TextComponent;
    use crate::core::guis::gui_msg_box::GuiMsgBox;

    /// A settings GUI with one switch saved to `QuickSystemSelect` and a
    /// save function counting its calls.
    fn settings_gui(calls: &Rc<Cell<u32>>) -> GuiSettings {
        let mut s = GuiSettings::new("test settings");
        let switch = gui_component::make(SwitchComponent::new(false));
        switch
            .borrow_mut()
            .set_state(settings::get_bool("QuickSystemSelect"));
        s.add_with_label("quick system select", switch.clone());
        s.add_save_func(move || {
            settings::set_bool("QuickSystemSelect", switch.borrow().get_state())
        });
        let calls = calls.clone();
        s.add_save_func(move || calls.set(calls.get() + 1));
        s
    }

    #[test]
    fn layout_and_help_prompts() {
        let _env = Env::new();
        let mut s = GuiSettings::new("my title");
        assert_eq!(s.get_size(), crate::core::math::Vec2::new(1280.0, 720.0));
        let menu = s.menu().clone();
        assert_eq!(menu.borrow().title().borrow().text(), "MY TITLE");
        let buttons: Vec<String> = menu
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["BACK"]);
        let w = menu.borrow().get_size().x;
        assert_eq!(
            menu.borrow().get_position(),
            crate::core::math::Vec3::new((1280.0 - w) / 2.0, 720.0 * 0.15, 0.0)
        );

        let mut row = ComponentListRow::new();
        row.add_element(gui_component::make(TextComponent::new()), true, true);
        s.add_row(&row);
        assert_eq!(labels(&menu), [""]);
        let prompts = s.get_help_prompts();
        assert_eq!(
            prompts.last().unwrap(),
            &("start".to_owned(), "close".to_owned())
        );
        assert_eq!(
            prompts[prompts.len() - 2],
            ("b".to_owned(), "back".to_owned())
        );
    }

    #[test]
    fn b_saves_and_closes() {
        let env = Env::new();
        settings::set_bool("QuickSystemSelect", true);
        let calls = Rc::new(Cell::new(0));
        window::push_gui(gui_component::make(settings_gui(&calls)));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 2);

        // toggle the switch, then B
        env.press(KEY_A);
        assert_eq!(calls.get(), 0);
        env.press(KEY_B);
        assert_eq!(calls.get(), 1);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(!settings::get_bool("QuickSystemSelect"));
        assert!(
            env.settings_file()
                .contains("<bool name=\"QuickSystemSelect\" value=\"false\" />")
        );
        // dropping it does not save again
        window::flush_deferred();
        assert_eq!(calls.get(), 1);
        settings::set_bool("QuickSystemSelect", true);
    }

    /// The mouse: a click outside the menu closes it as BACK does: saved
    /// and finalized; a click on it (its title) does not.
    #[test]
    fn a_click_outside_saves_finalizes_and_closes() {
        use crate::core::mouse::test_util as mouse;
        let _env = Env::new();
        mouse::init();
        let calls = Rc::new(Cell::new(0));
        let finalized = Rc::new(Cell::new(0));
        let mut s = settings_gui(&calls);
        let f = finalized.clone();
        s.on_finalize(move || f.set(f.get() + 1));
        let gui = gui_component::make(s);
        window::push_gui(gui.clone());
        window::flush_deferred();
        let id = gui.borrow().id();
        let gui_ref: ComponentRef = gui.clone();
        let menu: ComponentRef = gui.borrow().menu().clone();
        let (x, y) = mouse::point_in(&gui_ref, &menu, 0.5, 0.02);
        mouse::move_to(x, y);
        mouse::click(x, y);
        assert_eq!(window::peek_gui_id(), Some(id));
        assert_eq!((calls.get(), finalized.get()), (0, 0));
        mouse::move_to(1, 1);
        mouse::click(1, 1);
        window::flush_deferred();
        assert!(window::peek_gui_id() != Some(id));
        assert_eq!((calls.get(), finalized.get()), (1, 1));
        mouse::deinit();
    }

    /// The center of row `i` of `n` equal rows of `menu`'s list.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // (screen points)
    fn row_point(menu: &Rc<RefCell<MenuComponent>>, i: usize, n: usize) -> (i32, i32) {
        let list = menu.borrow().list().clone();
        let trans = menu.borrow_mut().get_transform() * list.borrow_mut().get_transform();
        let size = list.borrow_mut().get_size();
        let p = trans
            * crate::core::math::Vec3::new(size.x * 0.5, size.y * (i as f32 + 0.5) / n as f32, 0.0);
        (p.x as i32, p.y as i32)
    }

    /// Deviation from Batocera: in a menu a gun's shot that hits no element
    /// confirms the selected row, on the menu's title or outside its frame
    /// (a mouse click there closes it); a shot on a row selects and
    /// confirms it; the off-screen trigger is BACK; with no row, a shot
    /// does nothing.
    #[test]
    fn a_gun_shot_on_no_element_confirms_the_selected_row() {
        use crate::core::mouse::test_util as mouse;
        let _env = Env::new();
        mouse::init();
        let switches: Vec<_> = (0..3)
            .map(|_| gui_component::make(SwitchComponent::new(false)))
            .collect();
        let mut s = GuiSettings::new("test settings");
        for (i, sw) in switches.iter().enumerate() {
            s.add_with_label(&format!("row {i}"), sw.clone());
        }
        let gui = gui_component::make(s);
        window::push_gui(gui.clone());
        window::flush_deferred();
        let id = gui.borrow().id();
        let gui_ref: ComponentRef = gui.clone();
        let typed_menu = gui.borrow().menu().clone();
        let menu: ComponentRef = typed_menu.clone();
        let states = || -> Vec<bool> { switches.iter().map(|s| s.borrow().get_state()).collect() };
        assert_eq!(states(), [false; 3]);

        // a shot on a row selects and confirms it
        let (x, y) = row_point(&typed_menu, 1, 3);
        mouse::move_to(x, y);
        mouse::gun_click(x, y);
        window::flush_deferred();
        assert_eq!(states(), [false, true, false]);

        // on the title: the selected row is confirmed again
        let (x, y) = mouse::point_in(&gui_ref, &menu, 0.5, 0.02);
        mouse::move_to(x, y);
        mouse::gun_click(x, y);
        window::flush_deferred();
        assert_eq!(states(), [false; 3]);
        assert_eq!(window::peek_gui_id(), Some(id));

        // outside the frame: confirmed too, the menu stays open
        mouse::move_to(1, 1);
        mouse::gun_click(1, 1);
        window::flush_deferred();
        assert_eq!(states(), [false, true, false]);
        assert_eq!(window::peek_gui_id(), Some(id));

        // a mouse click outside still closes it, without confirming
        mouse::click(1, 1);
        window::flush_deferred();
        assert_ne!(window::peek_gui_id(), Some(id));
        assert_eq!(states(), [false, true, false]);
        mouse::deinit();
    }

    #[test]
    fn a_gun_shot_in_a_menu_without_rows_does_nothing_and_the_off_screen_trigger_is_back() {
        use crate::core::mouse::test_util as mouse;
        let _env = Env::new();
        mouse::init();
        let gui = gui_component::make(GuiSettings::new("empty"));
        window::push_gui(gui.clone());
        window::flush_deferred();
        let id = gui.borrow().id();
        let gui_ref: ComponentRef = gui.clone();
        let menu: ComponentRef = gui.borrow().menu().clone();
        let (x, y) = mouse::point_in(&gui_ref, &menu, 0.5, 0.02);
        for (x, y) in [(x, y), (1, 1)] {
            mouse::move_to(x, y);
            mouse::gun_click(x, y);
            window::flush_deferred();
            assert_eq!(window::peek_gui_id(), Some(id));
        }
        // the second button (off screen trigger): BACK
        mouse::gun_button(3, true, 1, 1);
        mouse::gun_button(3, false, 1, 1);
        window::flush_deferred();
        assert_ne!(window::peek_gui_id(), Some(id));
        mouse::deinit();
    }

    #[test]
    fn back_button_saves_and_closes() {
        let _env = Env::new();
        let calls = Rc::new(Cell::new(0));
        let s = settings_gui(&calls);
        let back = s.menu().borrow().buttons()[0]
            .borrow()
            .get_pressed_func()
            .unwrap();
        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        back();
        window::flush_deferred();
        assert_eq!(calls.get(), 1);
        assert_eq!(window::get_gui_stack_size(), 1);
    }

    #[test]
    fn no_save_funcs_does_not_write_the_settings() {
        let env = Env::new();
        window::push_gui(gui_component::make(GuiSettings::new("empty")));
        window::flush_deferred();
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(env.settings_file(), "");
    }

    #[test]
    fn dropping_saves() {
        let _env = Env::new();
        let calls = Rc::new(Cell::new(0));
        drop(settings_gui(&calls));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn start_closes_everything_down_to_the_view_controller() {
        let env = Env::new();
        let calls = Rc::new(Cell::new(0));
        window::push_gui(gui_component::make(settings_gui(&calls)));
        window::push_gui(gui_component::make(GuiMsgBox::new("below")));
        window::push_gui(gui_component::make(settings_gui(&calls)));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 4);

        env.press(KEY_START);
        // both settings GUIs saved while being deleted
        assert_eq!(calls.get(), 2);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(top_is::<crate::core::gui_component::BasicComponent>());
    }

    #[test]
    fn start_deletes_what_a_save_function_pushes() {
        let env = Env::new();
        let mut s = GuiSettings::new("pushes");
        s.add_save_func(|| window::push_gui(gui_component::make(GuiMsgBox::new("pushed"))));
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        // B: the box pushed by the save function stays
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 2);
        assert!(top_is::<GuiMsgBox>());
        clear_stack();
        window::push_gui(gui_component::make(
            crate::core::gui_component::BasicComponent::default(),
        ));

        // ES quirk: START deletes it in the same loop
        let mut s = GuiSettings::new("pushes");
        s.add_save_func(|| window::push_gui(gui_component::make(GuiMsgBox::new("pushed"))));
        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        env.press(KEY_START);
        assert_eq!(window::get_gui_stack_size(), 1);
    }

    #[test]
    fn switch_helper_saves_and_reports_changes() {
        let env = Env::new();
        settings::set_bool("QuickSystemSelect", true);
        let changes = Rc::new(Cell::new(0));
        let c = changes.clone();
        let mut s = GuiSettings::new("helpers");
        let switch = s.add_switch(
            "quick system select",
            "jump between systems",
            "QuickSystemSelect",
            true,
            Some(Rc::new(move || c.set(c.get() + 1))),
        );
        assert!(switch.borrow().get_state());
        // a description row: the entry, then the switch; Batocera's
        // `addWithDescription(title, description, comp)`: the description
        // wraps (multiLine)
        {
            let menu = s.menu().borrow();
            let list = menu.list().borrow();
            let row = &list.ilist().entries[0].data;
            let entry = row.elements[0].component.borrow();
            let entry = entry
                .as_any()
                .downcast_ref::<crate::core::components::multi_line_menu_entry::MultiLineMenuEntry>(
                )
                .expect("a description entry");
            assert!(entry.is_multi_line());
        }
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        env.press(KEY_A);
        env.press(KEY_B);
        assert!(!settings::get_bool("QuickSystemSelect"));
        assert_eq!(changes.get(), 1);
        assert!(
            env.settings_file()
                .contains("<bool name=\"QuickSystemSelect\" value=\"false\" />")
        );

        // unchanged: no callback
        let c = changes.clone();
        let mut s = GuiSettings::new("helpers");
        s.add_switch(
            "quick system select",
            "",
            "QuickSystemSelect",
            true,
            Some(Rc::new(move || c.set(c.get() + 1))),
        );
        assert_eq!(labels(s.menu()), ["QUICK SYSTEM SELECT"]);
        drop(s);
        assert_eq!(changes.get(), 1);
        settings::set_bool("QuickSystemSelect", true);
    }

    #[test]
    fn option_list_and_slider_helpers() {
        let _env = Env::new();
        settings::set_string("TransitionStyle", "slide");
        settings::set_int("ScreenSaverTime", 300000);
        let mut s = GuiSettings::new("helpers");
        let list = s.add_option_list(
            "transition style",
            "",
            &[("FADE", "fade"), ("SLIDE", "slide"), ("INSTANT", "instant")],
            "TransitionStyle",
            true,
            None,
        );
        assert_eq!(list.borrow().get_selected(), "slide");
        let slider = s.add_slider(
            "screensaver after",
            "",
            "ScreenSaverTime",
            SliderStore::Int,
            0.0,
            600000.0,
            60000.0,
            "",
            None,
        );
        assert_eq!(slider.borrow().get_value(), 300000.0);
        // a value matching no option: the first one
        settings::set_string("TransitionStyle", "unknown");
        let fallback = s.add_option_list(
            "transition style",
            "",
            &[("FADE", "fade"), ("SLIDE", "slide")],
            "TransitionStyle",
            true,
            None,
        );
        assert_eq!(fallback.borrow().get_selected(), "fade");
        settings::set_string("TransitionStyle", "slide");

        list.borrow_mut().add("CUSTOM", "custom".to_owned(), false);
        slider.borrow_mut().set_value(120000.0);
        drop(fallback);
        // the save functions run in order: the second list, saved last,
        // writes "fade"
        drop(s);
        assert_eq!(settings::get_string("TransitionStyle"), "fade");
        assert_eq!(settings::get_int("ScreenSaverTime"), 120000);
        settings::set_string("TransitionStyle", "fade");
        settings::set_int("ScreenSaverTime", 300000);
    }

    #[test]
    fn text_rows_mask_passwords_and_store_the_value() {
        let env = Env::new();
        settings::set_string("ScreenScraperPass", "");
        let mut s = GuiSettings::new("accounts");
        let opened = Rc::new(RefCell::new(Vec::new()));
        let o = opened.clone();
        let editor: CustomEditor = Rc::new(move |title: &str, value: &str, ok: OkCallback| {
            o.borrow_mut().push((title.to_owned(), value.to_owned()));
            ok("secret");
        });
        s.add_input_text_config_row("PASSWORD", "ScreenScraperPass", true, true, Some(editor));
        let saved = Rc::new(RefCell::new(String::new()));
        let sv = saved.clone();
        s.add_input_text_row(
            "USER",
            "me",
            false,
            None,
            Some(Rc::new(move |v: &str| *sv.borrow_mut() = v.to_owned())),
        );
        let menu = s.menu().clone();
        assert_eq!(labels(&menu), ["PASSWORD", "USER"]);
        let value_of = |i: usize| -> String {
            let menu = menu.borrow();
            let list = menu.list().borrow();
            list.ilist().entries[i].data.elements[1]
                .component
                .borrow()
                .get_value()
        };
        assert_eq!(value_of(0), "");
        assert_eq!(value_of(1), "me");
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        // A: the editor gets the stored value; the row shows the mask
        env.press(KEY_A);
        assert_eq!(*opened.borrow(), [("PASSWORD".to_owned(), String::new())]);
        assert_eq!(value_of(0), "*********");
        assert_eq!(settings::get_string("ScreenScraperPass"), "secret");

        // the plain row opens the text popup with its value
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiTextEditPopup>());
        with_top::<GuiTextEditPopup, _>(|p| {
            assert_eq!(p.text().borrow().get_value(), "me");
        });
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        assert_eq!(*saved.borrow(), "");

        // closing writes the password (the row's save function)
        env.press(KEY_B);
        assert!(
            env.settings_file()
                .contains("<string name=\"ScreenScraperPass\" value=\"secret\" />")
        );
        settings::set_string("ScreenScraperPass", "");
    }

    #[test]
    fn password_rows_open_a_password_entry() {
        let env = Env::new();
        settings::set_string("ScreenScraperPass", "old");
        let mut s = GuiSettings::new("accounts");
        s.add_input_text_config_row("PASSWORD", "ScreenScraperPass", true, true, None);
        s.add_input_text_config_row("USERNAME", "ScreenScraperUser", false, true, None);
        let menu = s.menu().clone();
        let value_of = |i: usize| -> String {
            let menu = menu.borrow();
            let list = menu.list().borrow();
            list.ilist().entries[i].data.elements[1]
                .component
                .borrow()
                .get_value()
        };
        assert_eq!(value_of(0), PASSWORD_MASK);
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        // the on-screen keyboard, in password mode, from the stored value
        env.press(KEY_A);
        let text = with_top::<GuiTextEditPopup, _>(|p| {
            assert!(p.keyboard().is_some());
            p.text().clone()
        });
        assert!(text.borrow().is_password());
        assert_eq!(text.borrow().get_value(), "old");
        assert_eq!(text.borrow().shown_text(), "\u{2022}".repeat(3));
        // A edits the field, RETURN stops, START (ESCAPE here) accepts
        env.press(KEY_A);
        window::text_input("!");
        env.press(KEY_A);
        env.press(KEY_START);
        assert!(top_is::<GuiSettings>());
        assert_eq!(settings::get_string("ScreenScraperPass"), "old!");
        assert_eq!(value_of(0), PASSWORD_MASK);

        // cleared: the row shows nothing (X accepts an empty text)
        env.press(KEY_A);
        env.press(KEY_X);
        assert_eq!(settings::get_string("ScreenScraperPass"), "");
        assert_eq!(value_of(0), "");

        // not a password: a plain entry
        env.press(KEY_DOWN);
        env.press(KEY_A);
        with_top::<GuiTextEditPopup, _>(|p| assert!(!p.text().borrow().is_password()));
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        settings::set_string("ScreenScraperPass", "");
        settings::set_string("ScreenScraperUser", "");
    }

    #[test]
    fn sub_menus_entries_groups_and_file_rows() {
        let env = Env::new();
        let pressed = Rc::new(Cell::new(0));
        let p = pressed.clone();
        let mut s = GuiSettings::new("system settings");
        s.add_group("NETWORK");
        s.add_sub_menu("WIFI", move || p.set(p.get() + 1));
        let p = pressed.clone();
        s.add_entry(
            "UPDATE",
            false,
            Some(Rc::new(move || p.set(p.get() + 10))),
            false,
            false,
        );
        settings::set_string("ScreenScraperUser", "/tmp/a/b.png");
        s.add_file_browser("logo", "ScreenScraperUser", FileTypes::IMAGES, true);
        s.remove_last_row_if_group();
        // groups are hidden without a menu theme styling them
        let menu = s.menu().clone();
        assert_eq!(labels(&menu), ["WIFI", "UPDATE", "LOGO"]);
        {
            let m = menu.borrow();
            let list = m.list().borrow();
            let row = &list.ilist().entries[0].data;
            assert!(
                row.elements[1]
                    .component
                    .borrow()
                    .as_any()
                    .is::<ImageComponent>()
            );
            let row = &list.ilist().entries[2].data;
            assert_eq!(
                row.elements[1].component.borrow().get_value(),
                "/tmp/a/b.png"
            );
        }
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        env.press(KEY_A);
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert_eq!(pressed.get(), 11);

        // the file row opens the browser in the file's folder (missing:
        // the last folder, then the home folder)
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiFileBrowser>());
        let home = env.home.path().to_str().unwrap().to_owned();
        with_top::<GuiFileBrowser, _>(|b| assert_eq!(b.current_path(), home));
        settings::set_string("ScreenScraperUser", "");
    }

    #[test]
    fn close_button_finalize_custom_button_and_no_save() {
        let env = Env::new();
        let calls = Rc::new(Cell::new(0));
        let finalized = Rc::new(Cell::new(0));

        // B: save, then finalize
        let mut s = settings_gui(&calls);
        let f = finalized.clone();
        let c = calls.clone();
        s.on_finalize(move || {
            assert_eq!(c.get(), 1);
            f.set(f.get() + 1);
        });
        s.set_variable("dirty", true);
        assert!(s.get_variable("dirty") && !s.get_variable("other"));
        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        env.press(KEY_B);
        assert_eq!((calls.get(), finalized.get()), (1, 1));

        // another close button; START is then an ordinary input
        let mut s = settings_gui(&calls);
        s.set_close_button("a");
        let prompts = s.get_help_prompts();
        assert_eq!(
            prompts.last().unwrap(),
            &("a".to_owned(), "close".to_owned())
        );
        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        env.press(KEY_START);
        assert_eq!(window::get_gui_stack_size(), 2);
        env.press(KEY_A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(calls.get(), 2);

        // setSave(false)
        let mut s = settings_gui(&calls);
        s.set_save(false);
        drop(s);
        assert_eq!(calls.get(), 2);

        // a custom button before BACK, or none at all
        let pressed = Rc::new(Cell::new(0));
        let p = pressed.clone();
        let s = GuiSettings::new_with_button("custom", "apply", Some(Rc::new(move || p.set(1))));
        let buttons: Vec<String> = s
            .menu()
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["APPLY", "BACK"]);
        let apply = s.menu().borrow().buttons()[0]
            .borrow()
            .get_pressed_func()
            .unwrap();
        apply();
        assert_eq!(pressed.get(), 1);
        let s = GuiSettings::new_with_button("none", "-----", None);
        assert!(s.menu().borrow().buttons().is_empty());
    }

    #[test]
    fn tabbed_settings() {
        let env = Env::new();
        let mut s = GuiSettings::new_tabbed("scraper");
        s.add_tab("SCRAPE", "", false);
        s.add_tab("OPTIONS", "", false);
        let changed = Rc::new(Cell::new(0));
        let c = changed.clone();
        s.set_on_tab_index_changed(move || c.set(c.get() + 1));
        s.add_with_label("row", gui_component::make(SwitchComponent::new(false)));
        let menu = s.menu().clone();
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        env.press(KEY_RIGHT);
        assert_eq!(changed.get(), 1);
        assert_eq!(menu.borrow().get_tab_index(), 1);
        with_top::<GuiSettings, _>(|s| assert_eq!(s.get_tab_index(), 1));
        env.press(KEY_LEFT);
        assert_eq!(menu.borrow().get_tab_index(), 0);
    }

    #[test]
    fn rows_bound_to_system_level_keys() {
        let env = Env::new();
        let mut s = GuiSettings::new("game settings");
        let switch = s.add_switch("smooth games", "", "global.smooth", false, None);
        assert!(!switch.borrow().get_state());
        let list = s.add_option_list(
            "ratio",
            "",
            &[("AUTO", ""), ("4/3", "4/3")],
            "global.ratio",
            false,
            None,
        );
        list.borrow_mut().add("16/9", "16/9".to_owned(), false);
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(system_conf::get("global.smooth"), "1");
        // "" (auto) is not stored
        assert_eq!(system_conf::get("global.ratio"), "");
        assert!(
            env.settings_file()
                .contains("<string name=\"global.smooth\" value=\"1\" />")
        );
        assert!(!env.settings_file().contains("global.ratio"));
        system_conf::set("global.smooth", "");
    }
}
