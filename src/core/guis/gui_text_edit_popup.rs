//! Port of `es-core/src/guis/GuiTextEditPopup.{h,cpp}`, and the factory
//! that makes Batocera's on-screen keyboard the text entry popup.
//!
//! ES's popup ([`EsTextEditPopup`]) has a title, a single or multi-line
//! [`TextEditComponent`] and OK / CANCEL buttons. OK calls the callback
//! with the edited text, then closes the popup (`delete this`, here
//! [`window::remove_gui`]). With a `batocera` menu theme it has
//! Batocera's RESET button between them: the callback gets an empty text.
//!
//! Callers build a [`GuiTextEditPopup`]: a factory that builds Batocera's
//! on-screen keyboard ([`GuiTextEditPopupKeyboard`], feature P6) in its
//! place while Batocera's `UseOSK` setting is on (its default), so every
//! text entry gets it without changing its callers; test builds too.
//!
//! A password entry ([`GuiTextEditPopup::with_password`], MiSTerStation)
//! shows each character as a dot, the last typed one in clear for a
//! moment (see [`TextEditComponent::set_password`]), in both popups.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::core::components::button_component::ButtonComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{BORDER_BOTTOM, BORDER_TOP, UpdateType};
use crate::core::components::menu_component::{MenuFrameShader, make_button_grid};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::text_edit_component::TextEditComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::Transform;
use crate::core::math::{Vec2, Vec2i, Vec3};
use crate::core::renderer;
#[cfg(test)]
use crate::core::renderer::effects::MenuShaderLayer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

use super::gui_text_edit_popup_keyboard::GuiTextEditPopupKeyboard;

/// `std::function<void(const std::string&)>`: receives the edited text.
pub type OkCallback = Rc<dyn Fn(&str)>;

thread_local! {
    /// Whether [`GuiTextEditPopup`] may build the on-screen keyboard:
    /// always in the application; tests may turn it off.
    static USE_KEYBOARD: Cell<bool> = const { Cell::new(true) };
}

/// True when [`GuiTextEditPopup`] builds the on-screen keyboard:
/// Batocera's `UseOSK` setting (on by default).
pub fn uses_keyboard() -> bool {
    USE_KEYBOARD.with(Cell::get) && settings::get_bool("UseOSK")
}

/// Lets [`GuiTextEditPopup`] build the on-screen keyboard (`true`, the
/// default, when `UseOSK` is on) or always ES's popup, on this thread.
#[cfg(test)]
pub(crate) fn set_use_keyboard(keyboard: bool) {
    USE_KEYBOARD.with(|c| c.set(keyboard));
}

/// The text entry popup: Batocera's on-screen keyboard, or ES's popup
/// (`UseOSK` off).
pub struct GuiTextEditPopup {
    popup: Popup,
}

/// The popup a [`GuiTextEditPopup`] shows.
enum Popup {
    Es(EsTextEditPopup),
    Keyboard(GuiTextEditPopupKeyboard),
}

impl GuiTextEditPopup {
    /// `GuiTextEditPopup(window, title, initValue, okCallback, multiLine)`
    /// with ES's default accept button text, "OK".
    pub fn new(title: &str, init_value: &str, ok_callback: OkCallback, multi_line: bool) -> Self {
        Self::new_ex(title, init_value, ok_callback, multi_line, tr("OK"))
    }

    /// `GuiTextEditPopup(window, title, initValue, okCallback, multiLine,
    /// acceptBtnText)`. The keyboard has no accept button text (its OK key
    /// is an icon, as Batocera's).
    pub fn new_ex(
        title: &str,
        init_value: &str,
        ok_callback: OkCallback,
        multi_line: bool,
        accept_btn_text: &str,
    ) -> Self {
        let popup = if uses_keyboard() {
            Popup::Keyboard(GuiTextEditPopupKeyboard::new(
                title,
                init_value,
                ok_callback,
                multi_line,
            ))
        } else {
            Popup::Es(EsTextEditPopup::new_ex(
                title,
                init_value,
                ok_callback,
                multi_line,
                accept_btn_text,
            ))
        };
        Self { popup }
    }

    /// A password entry (MiSTerStation) when `password` is true: the text
    /// is shown as dots, the last typed character in clear for a moment;
    /// the value is unchanged.
    #[must_use]
    pub fn with_password(self, password: bool) -> Self {
        self.text().borrow_mut().set_password(password);
        self
    }

    /// `mText`.
    pub fn text(&self) -> &Rc<RefCell<TextEditComponent>> {
        match &self.popup {
            Popup::Es(p) => p.text(),
            Popup::Keyboard(p) => p.text(),
        }
    }

    /// `mMultiLine`.
    #[cfg(test)]
    pub fn is_multi_line(&self) -> bool {
        match &self.popup {
            Popup::Es(p) => p.is_multi_line(),
            Popup::Keyboard(p) => p.is_multi_line(),
        }
    }

    /// The on-screen keyboard, when it is the popup.
    #[cfg(test)]
    pub fn keyboard(&self) -> Option<&GuiTextEditPopupKeyboard> {
        match &self.popup {
            Popup::Keyboard(p) => Some(p),
            Popup::Es(_) => None,
        }
    }

    /// ES's popup, when it is the popup.
    #[cfg(test)]
    pub fn es(&self) -> Option<&EsTextEditPopup> {
        match &self.popup {
            Popup::Es(p) => Some(p),
            Popup::Keyboard(_) => None,
        }
    }

    fn inner(&self) -> &dyn GuiComponent {
        match &self.popup {
            Popup::Es(p) => p,
            Popup::Keyboard(p) => p,
        }
    }

    fn inner_mut(&mut self) -> &mut dyn GuiComponent {
        match &mut self.popup {
            Popup::Es(p) => p,
            Popup::Keyboard(p) => p,
        }
    }
}

/// The popup is the component: same id, children, size and behavior.
impl GuiComponent for GuiTextEditPopup {
    fn base(&self) -> &GuiComponentBase {
        self.inner().base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.inner_mut().base_mut()
    }

    fn text_input(&mut self, text: &str) {
        self.inner_mut().text_input(text);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.inner_mut().input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.inner_mut().update(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.inner_mut().render(parent_trans);
    }

    fn on_size_changed(&mut self) {
        self.inner_mut().on_size_changed();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.inner_mut().get_help_prompts()
    }
}

/// `class GuiTextEditPopup`: ES's popup.
pub struct EsTextEditPopup {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    text: Rc<RefCell<TextEditComponent>>,
    button_grid: Rc<RefCell<ComponentGrid>>,

    #[cfg(test)]
    multi_line: bool,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
}

impl EsTextEditPopup {
    /// `GuiTextEditPopup(window, title, initValue, okCallback, multiLine)`
    /// with ES's default accept button text, "OK".
    #[cfg(test)]
    pub fn new(title: &str, init_value: &str, ok_callback: OkCallback, multi_line: bool) -> Self {
        Self::new_ex(title, init_value, ok_callback, multi_line, tr("OK"))
    }

    /// `GuiTextEditPopup(window, title, initValue, okCallback, multiLine,
    /// acceptBtnText)`.
    ///
    /// The callback runs while the popup is still on the window stack and
    /// being dispatched to (ES calls it before `delete this`).
    pub fn new_ex(
        title: &str,
        init_value: &str,
        ok_callback: OkCallback,
        multi_line: bool,
        accept_btn_text: &str,
    ) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        // Batocera: the menu theme's frame, title font and color (ES's by
        // default)
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 3)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        let title = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(title),
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));

        let text = gui_component::make(TextEditComponent::new());
        text.borrow_mut().set_value(init_value);

        if !multi_line {
            text.borrow_mut().set_cursor(init_value.len());
        }

        let ok_text = text.clone();
        let reset_callback = ok_callback.clone();
        let mut buttons = vec![gui_component::make(ButtonComponent::new(
            accept_btn_text,
            accept_btn_text,
            Some(Rc::new(move || {
                let value = ok_text.borrow().get_value();
                ok_callback(&value);
                // delete this
                window::remove_gui(id);
            })),
        ))];
        if theme.themed || crate::core::installation::is_batocera() {
            // Batocera: RESET, an empty value
            buttons.push(gui_component::make(ButtonComponent::new(
                tr("RESET"),
                tr("RESET"),
                Some(Rc::new(move || {
                    reset_callback("");
                    // delete this
                    window::remove_gui(id);
                })),
            )));
        }
        buttons.push(gui_component::make(ButtonComponent::new(
            tr("CANCEL"),
            "discard changes",
            Some(Rc::new(move || window::remove_gui(id))),
        )));

        let button_grid = make_button_grid(&buttons);

        {
            let mut g = grid.borrow_mut();
            g.set_entry(title.clone(), Vec2i::new(0, 0), false, true);
            g.set_entry_ex(
                text.clone(),
                Vec2i::new(0, 1),
                true,
                false,
                Vec2i::new(1, 1),
                BORDER_TOP | BORDER_BOTTOM,
                UpdateType::Always,
            );
            g.set_entry(button_grid.clone(), Vec2i::new(0, 2), true, false);
        }

        let mut text_height = text.borrow().get_font().get_height(DEFAULT_LINE_SPACING);
        if multi_line {
            text_height *= 6.0;
        }
        text.borrow_mut().set_size(0.0, text_height);

        let title_height = title_font_height(&title);
        let button_grid_height = button_grid.borrow().get_size().y;
        let mut popup = Self {
            base,
            background,
            grid,
            title,
            text,
            button_grid,
            #[cfg(test)]
            multi_line,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };
        popup.set_size(
            renderer::get_screen_width() as f32 * 0.5,
            title_height + text_height + button_grid_height + 40.0,
        );
        let size = popup.get_size();
        popup.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
        popup
    }

    /// `mText`.
    pub fn text(&self) -> &Rc<RefCell<TextEditComponent>> {
        &self.text
    }

    /// `mMultiLine`.
    #[cfg(test)]
    pub fn is_multi_line(&self) -> bool {
        self.multi_line
    }

    /// The `menuShader` layer drawn under the frame (`None` without one).
    #[cfg(test)]
    pub fn menu_shader(&self) -> Option<&MenuShaderLayer> {
        self.menu_shader.layer()
    }
}

/// `mTitle->getFont()->getHeight()`.
fn title_font_height(title: &Rc<RefCell<TextComponent>>) -> f32 {
    title
        .borrow()
        .get_font()
        .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING))
}

impl GuiComponent for EsTextEditPopup {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        {
            let mut text = self.text.borrow_mut();
            let h = text.get_size().y;
            text.set_size(size.x - 40.0, h);
        }

        // update grid
        let title_height = title_font_height(&self.title);
        let button_grid_height = self.button_grid.borrow().get_size().y;
        let mut grid = self.grid.borrow_mut();
        grid.set_row_height_perc(0, title_height / size.y, true);
        grid.set_row_height_perc(2, button_grid_height / size.y, true);
        grid.set_size_v(size);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        if self.base.input_children(config, input) {
            return true;
        }

        // pressing back when not text editing closes us
        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.grid.borrow_mut().get_help_prompts();
        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "back".to_owned(),
        ));
        prompts
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` under the frame
    /// (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            self.menu_shader
                .render(&mut self.background.borrow_mut(), &trans);
        }
        self.base.render_children(&trans);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::backend::keycodes::{
        SDLK_DOWN, SDLK_ESCAPE, SDLK_RETURN, SDLK_RIGHT, SDLK_UP,
    };
    use crate::core::components::test_util;
    use crate::core::gui_component::ComponentId;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    type Log = Rc<RefCell<Vec<String>>>;

    fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        cfg.map_input("a", key(SDLK_RETURN));
        cfg.map_input("b", key(SDLK_ESCAPE));
        cfg.map_input("up", key(SDLK_UP));
        cfg.map_input("down", key(SDLK_DOWN));
        cfg.map_input("right", key(SDLK_RIGHT));
        cfg
    }

    fn press(cfg: &InputConfig, id: i32) {
        window::input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, false),
        );
        window::input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, 0, false),
        );
    }

    fn callback(log: &Log) -> OkCallback {
        let log = log.clone();
        Rc::new(move |value: &str| {
            log.borrow_mut().push(format!(
                "ok {value:?} stack={}",
                window::get_gui_stack_size()
            ));
        })
    }

    fn push(popup: GuiTextEditPopup) -> (ComponentId, Rc<RefCell<TextEditComponent>>) {
        let id = popup.id();
        let text = popup.text().clone();
        window::push_gui(gui_component::make(popup));
        window::flush_deferred();
        (id, text)
    }

    fn clear_stack() {
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
    }

    #[test]
    fn edit_then_ok_calls_back_with_the_text_and_closes() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();
        // ES's popup (Batocera's UseOSK off)
        set_use_keyboard(false);

        let (id, text) = push(GuiTextEditPopup::new("name", "abc", callback(&log), false));
        assert_eq!(window::peek_gui_id(), Some(id));
        // single line: the cursor starts at the end
        assert_eq!(text.borrow().cursor(), 3);

        // A starts editing, text goes in at the cursor, RETURN stops
        press(&cfg, SDLK_RETURN);
        assert!(text.borrow().is_editing());
        window::text_input("d");
        // B while editing (ESC on a keyboard) only stops editing
        press(&cfg, SDLK_ESCAPE);
        assert!(!text.borrow().is_editing());
        assert_eq!(window::peek_gui_id(), Some(id));
        press(&cfg, SDLK_RETURN);
        window::text_input("e");
        press(&cfg, SDLK_RETURN);
        assert!(!text.borrow().is_editing());

        // down to the buttons, OK: the callback runs before `delete this`
        press(&cfg, SDLK_DOWN);
        press(&cfg, SDLK_RETURN);
        assert_eq!(*log.borrow(), ["ok \"abcde\" stack=1"]);
        assert_eq!(window::get_gui_stack_size(), 0);
        set_use_keyboard(true);
    }

    #[test]
    fn cancel_and_back_close_without_callback() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();
        // ES's popup (Batocera's UseOSK off)
        set_use_keyboard(false);

        push(GuiTextEditPopup::new("name", "abc", callback(&log), false));
        press(&cfg, SDLK_DOWN);
        press(&cfg, SDLK_RIGHT);
        press(&cfg, SDLK_RETURN);
        assert_eq!(window::get_gui_stack_size(), 0);

        push(GuiTextEditPopup::new("name", "abc", callback(&log), false));
        // a B release does nothing
        window::input(
            &cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_ESCAPE, 0, false),
        );
        assert_eq!(window::get_gui_stack_size(), 1);
        press(&cfg, SDLK_ESCAPE);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(log.borrow().is_empty());
        set_use_keyboard(true);
    }

    #[test]
    fn batocera_theme_adds_reset_between_ok_and_cancel() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();
        set_use_keyboard(false);

        // ES's popup: OK, CANCEL
        let labels = |p: &GuiTextEditPopup| -> Vec<String> {
            let es = p.es().unwrap();
            let grid = es.button_grid.borrow();
            (0..grid.base().get_child_count())
                .filter_map(|i| {
                    let c = grid.base().get_child(i).borrow();
                    c.as_any()
                        .downcast_ref::<ButtonComponent>()
                        .map(|b| b.get_text().to_owned())
                })
                .collect()
        };
        set_menu_theme(None);
        let p = GuiTextEditPopup::new("name", "abc", callback(&log), false);
        assert_eq!(labels(&p), ["OK", "CANCEL"]);

        set_menu_theme(Some(MenuTheme {
            themed: true,
            ..MenuTheme::default()
        }));
        let p = GuiTextEditPopup::new("name", "abc", callback(&log), false);
        assert_eq!(labels(&p), ["OK", "RESET", "CANCEL"]);
        // RESET: an empty value, then the popup closes
        push(p);
        press(&cfg, SDLK_DOWN);
        press(&cfg, SDLK_RIGHT);
        press(&cfg, SDLK_RETURN);
        assert_eq!(*log.borrow(), ["ok \"\" stack=1"]);
        assert_eq!(window::get_gui_stack_size(), 0);

        set_menu_theme(None);
        // a Batocera installation: RESET with every theme
        crate::core::installation::set_batocera_for_test(true);
        let p = GuiTextEditPopup::new("name", "abc", callback(&log), false);
        assert_eq!(labels(&p), ["OK", "RESET", "CANCEL"]);
        crate::core::installation::set_batocera_for_test(false);
        set_use_keyboard(true);
    }

    #[test]
    fn password_entries_show_dots_and_return_the_text() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();
        let dots = |n| "\u{2022}".repeat(n);

        // both popups: the stored value starts masked, the value is kept
        for keyboard_popup in [true, false] {
            set_use_keyboard(keyboard_popup);
            let popup = GuiTextEditPopup::new("password", "pw", callback(&log), false);
            assert!(!popup.text().borrow().is_password());
            let popup = popup.with_password(true);
            assert_eq!(popup.keyboard().is_some(), keyboard_popup);
            let text = popup.text().clone();
            assert!(text.borrow().is_password());
            assert_eq!(text.borrow().shown_text(), dots(2));
            assert_eq!(text.borrow().get_value(), "pw");
        }

        // ES's popup: typed characters show for a moment, the callback gets
        // the text
        let (_, text) = push(
            GuiTextEditPopup::new("password", "pw", callback(&log), false).with_password(true),
        );
        press(&cfg, SDLK_RETURN);
        window::text_input("d");
        assert_eq!(text.borrow().shown_text(), format!("{}d", dots(2)));
        press(&cfg, SDLK_RETURN);
        press(&cfg, SDLK_DOWN);
        press(&cfg, SDLK_RETURN);
        assert_eq!(*log.borrow(), ["ok \"pwd\" stack=1"]);
        assert_eq!(window::get_gui_stack_size(), 0);

        // not a password: shown as typed
        let popup = GuiTextEditPopup::new("name", "pw", callback(&log), false).with_password(false);
        assert_eq!(popup.text().borrow().shown_text(), "pw");
        set_use_keyboard(true);
    }

    #[test]
    fn layout_and_help_prompts() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let log = Log::default();
        let mut popup = EsTextEditPopup::new_ex("rename", "x", callback(&log), false, "SAVE");
        assert!(!popup.is_multi_line());
        assert_eq!(popup.title.borrow().text(), "RENAME");
        let title_h = title_font_height(&popup.title);
        let text_h = popup
            .text()
            .borrow()
            .get_font()
            .get_height(DEFAULT_LINE_SPACING);
        let bg_h = popup.button_grid.borrow().get_size().y;
        let size = popup.get_size();
        assert_eq!(size.x, 640.0);
        assert!((size.y - (title_h + text_h + bg_h + 40.0)).abs() < 1e-3);
        assert_eq!(
            popup.get_position(),
            Vec3::new(320.0, (720.0 - size.y) / 2.0, 0.0)
        );
        assert_eq!(popup.text().borrow().get_size(), Vec2::new(600.0, text_h));
        assert!((popup.grid.borrow().get_row_height(0) - title_h).abs() < 1e-3);
        assert!((popup.grid.borrow().get_row_height(2) - bg_h).abs() < 1e-3);

        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            popup.get_help_prompts(),
            [p("a", "edit"), p("up/down", "choose"), p("b", "back")]
        );
        popup.grid.borrow_mut().move_cursor(Vec2i::new(0, 1));
        assert_eq!(
            popup.get_help_prompts(),
            [
                p("a", "SAVE"),
                p("up/down/left/right", "choose"),
                p("b", "back")
            ]
        );

        // multi-line: six lines high, the cursor stays at the start
        let popup = EsTextEditPopup::new("notes", "abc", callback(&log), true);
        assert!(popup.is_multi_line());
        assert_eq!(popup.text().borrow().get_size().y, text_h * 6.0);
        assert_eq!(popup.text().borrow().cursor(), 0);
    }
}
