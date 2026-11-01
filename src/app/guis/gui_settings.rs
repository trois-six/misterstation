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
//! with [`register_destructor`] and are deleted with [`delete_gui`], which
//! runs the destructor first, like ES, then removes the GUI. A GUI removed
//! any other way still runs it when dropped ([`run_destructor`] runs it at
//! most once).
//!
//! # The `ViewController` in the GUI stack
//!
//! ES's loops stop at `ViewController::get()`. `main.cpp` pushes the view
//! controller first, right after creating it, and never removes it, so it
//! is always the bottom of the stack: "the top GUI is not the view
//! controller" is "the stack holds more than one GUI" (see
//! [`delete_guis_above_view_controller`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::app::views::view_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::MenuComponent;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::settings;
use crate::core::window;

/// A save function (`std::function<void()>`).
pub type SaveFunc = Rc<dyn Fn()>;

thread_local! {
    /// The destructor of each live GUI whose ES destructor does work.
    static DESTRUCTORS: RefCell<HashMap<ComponentId, Rc<dyn Fn()>>> =
        RefCell::new(HashMap::new());
}

/// Registers what ES's destructor of the GUI `id` does (see the module
/// docs).
pub(crate) fn register_destructor(id: ComponentId, destructor: Rc<dyn Fn()>) {
    DESTRUCTORS.with(|d| d.borrow_mut().insert(id, destructor));
}

/// Runs the destructor registered for `id`, if it has not run yet.
pub(crate) fn run_destructor(id: ComponentId) {
    let destructor = DESTRUCTORS
        .try_with(|d| d.borrow_mut().remove(&id))
        .ok()
        .flatten();
    if let Some(destructor) = destructor {
        destructor();
    }
}

/// `delete gui` for a GUI on the window stack: its destructor runs now (it
/// may push GUIs), then it leaves the stack (`~GuiComponent` calls
/// `Window::removeGui`) and is dropped once the current event has been
/// handled.
pub fn delete_gui(id: ComponentId) {
    run_destructor(id);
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
/// default style.
pub(crate) fn system_help_style() -> HelpStyle {
    let mut style = HelpStyle::new();
    if !cfg!(test) {
        style.apply_theme(
            &view_controller::get().get_state().get_system().get_theme(),
            "system",
        );
    }
    style
}

/// `mSaveFuncs`, shared with the destructor and the closures calling
/// `save()` (ES's lambdas keep the `GuiSettings*`).
#[derive(Default)]
pub struct SaveFuncs {
    funcs: RefCell<Vec<SaveFunc>>,
}

impl SaveFuncs {
    /// `addSaveFunc`.
    pub fn add(&self, func: SaveFunc) {
        self.funcs.borrow_mut().push(func);
    }

    /// `save`.
    pub fn save(&self) {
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

/// `class GuiSettings`.
pub struct GuiSettings {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    save_funcs: Rc<SaveFuncs>,
}

impl GuiSettings {
    /// `GuiSettings(window, title)`.
    pub fn new(title: &str) -> Self {
        let base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new(title));
        let save_funcs = Rc::new(SaveFuncs::default());

        let mut gui = Self {
            base,
            menu,
            save_funcs,
        };
        gui.base.add_child(gui.menu.clone());

        gui.menu
            .borrow_mut()
            .add_button("BACK", "go back", move || delete_gui(id));

        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let menu_width = gui.menu.borrow().get_size().x;
        gui.menu.borrow_mut().set_position(
            (gui.base.size().x - menu_width) / 2.0,
            renderer::get_screen_height() as f32 * 0.15,
            0.0,
        );

        // ~GuiSettings: just calls save()
        let save_funcs = gui.save_funcs.clone();
        register_destructor(id, Rc::new(move || save_funcs.save()));
        gui
    }

    /// `save`.
    pub fn save(&self) {
        self.save_funcs.save();
    }

    /// The `GuiSettings*` ES's lambdas keep to call `save()`.
    pub fn save_handle(&self) -> Rc<SaveFuncs> {
        self.save_funcs.clone()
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

    /// `addSaveFunc(func)`.
    pub fn add_save_func(&mut self, func: impl Fn() + 'static) {
        self.save_funcs.add(Rc::new(func));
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

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to("b", input) && input.value != 0 {
            delete_gui(self.id());
            return true;
        }

        if config.is_mapped_to("start", input) && input.value != 0 {
            // close everything
            delete_guis_above_view_controller();
            return true;
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();

        prompts.push(("b".to_owned(), "back".to_owned()));
        prompts.push(("start".to_owned(), "close".to_owned()));

        prompts
    }
}

/// Helpers shared by the tests of the app menus.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::MutexGuard;

    use crate::core::backend::keycodes::{
        SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_UP,
    };
    use crate::core::components::component_list::ComponentList;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::menu_component::MenuComponent;
    use crate::core::components::option_list_component::OptionListComponent;
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::components::test_util;
    use crate::core::components::text_component::TextComponent;
    use crate::core::gui_component::{self, BasicComponent, ComponentRef};
    use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
    use crate::core::utils::file_system_util;
    use crate::core::window;

    pub use crate::core::backend::keycodes::SDLK_RETURN as KEY_A;
    pub const KEY_B: i32 = SDLK_BACKSPACE;
    pub const KEY_START: i32 = SDLK_ESCAPE;
    pub use crate::core::backend::keycodes::{
        SDLK_DOWN as KEY_DOWN, SDLK_LEFT as KEY_LEFT, SDLK_RIGHT as KEY_RIGHT,
    };

    /// A test environment: the settings lock, a 1280x720 screen, a
    /// temporary home folder and a window stack holding only a stand-in
    /// for the view controller.
    pub struct Env {
        pub home: tempfile::TempDir,
        pub config: InputConfig,
        _lock: MutexGuard<'static, ()>,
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

    fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        cfg.map_input("up", key(SDLK_UP));
        cfg.map_input("down", key(SDLK_DOWN));
        cfg.map_input("left", key(SDLK_LEFT));
        cfg.map_input("right", key(SDLK_RIGHT));
        cfg.map_input("a", key(SDLK_RETURN));
        cfg.map_input("b", key(SDLK_BACKSPACE));
        cfg.map_input("start", key(SDLK_ESCAPE));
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
}
