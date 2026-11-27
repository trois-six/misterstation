//! Port of `es-core/src/guis/GuiDetectDevice.{h,cpp}`.
//!
//! The "hold a button on your device" screen: holding any button or key
//! of a device for a second opens [`GuiInputConfig`] for it. On first run,
//! a device that is already configured skips the configuration instead.

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::backend::keycodes::SDLK_ESCAPE;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{BORDER_BOTTOM, UpdateType};
use crate::core::components::menu_component::MenuFrameShader;
use crate::core::components::menu_theme::full_screen_menus;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_input_config::GuiInputConfig;
use crate::core::input_config::{
    DEVICE_GUN, DEVICE_KEYBOARD, DEVICE_MOUSE, Input, InputConfig, InputType, button_back,
    is_configurable_device,
};
use crate::core::input_manager;
use crate::core::locale::{self, tr};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::utils::file_system_util;
use crate::core::utils::string_util;
use crate::core::window;

const HOLD_TIME: i32 = 1000;

/// The `doneCallback` (`std::function<void()>`, `nullptr` is `None`).
pub type DoneCallback = Rc<dyn Fn()>;

/// `class GuiDetectDevice`.
pub struct GuiDetectDevice {
    base: GuiComponentBase,

    first_run: bool,
    /// `mHoldingConfig`: the input manager's config of the held device
    /// (ES keeps the `InputConfig*` `Window::input` received).
    holding_config: Option<Rc<InputConfig>>,
    hold_time: i32,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    msg1: Rc<RefCell<TextComponent>>,
    msg2: Rc<RefCell<TextComponent>>,
    #[cfg(test)]
    device_info: Rc<RefCell<TextComponent>>,
    device_held: Rc<RefCell<TextComponent>>,

    done_callback: Option<DoneCallback>,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
}

impl GuiDetectDevice {
    /// `GuiDetectDevice(window, firstRun, doneCallback)`.
    pub fn new(first_run: bool, done_callback: Option<DoneCallback>) -> Self {
        let mut base = GuiComponentBase::new();
        // Batocera: the menu theme's frame, fonts and colors (ES's by
        // default)
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 5)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        // title
        let title = gui_component::make(TextComponent::with_text(
            if first_run {
                tr("WELCOME")
            } else {
                tr("CONFIGURE INPUT")
            },
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));
        grid.borrow_mut().set_entry_ex(
            title.clone(),
            Vec2i::new(0, 0),
            false,
            true,
            Vec2i::new(1, 1),
            BORDER_BOTTOM,
            UpdateType::Always,
        );

        // device info
        let num_devices = input_manager::get_num_joysticks();

        let device_info_text = if num_devices > 0 {
            locale::fmt(
                locale::ngettext(
                    "{} GAMEPAD DETECTED",
                    "{} GAMEPADS DETECTED",
                    num_devices as u64,
                ),
                &[&num_devices],
            )
        } else {
            tr("NO GAMEPADS DETECTED").to_owned()
        };
        let device_info = gui_component::make(TextComponent::with_text(
            &device_info_text,
            theme.text_small_font(),
            if theme.themed {
                theme.text_small_color
            } else {
                0x999999FF
            },
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(device_info.clone(), Vec2i::new(0, 1), false, true);

        // message
        let msg1 = gui_component::make(TextComponent::with_text(
            tr("HOLD A BUTTON ON YOUR DEVICE TO CONFIGURE IT."),
            theme.text_small_font(),
            theme.text_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(msg1.clone(), Vec2i::new(0, 2), false, true);

        let msg2str = if first_run {
            tr("PRESS F4 TO QUIT AT ANY TIME.")
        } else {
            // Batocera (I10): a hotkey cancels too
            tr("PRESS ESC OR A HOTKEY TO CANCEL.")
        };
        let msg2 = gui_component::make(TextComponent::with_text(
            msg2str,
            theme.text_small_font(),
            theme.text_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(msg2.clone(), Vec2i::new(0, 3), false, true);

        // currently held device
        let device_held = gui_component::make(TextComponent::with_text(
            "",
            theme.text_font(),
            theme.text_selected_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(device_held.clone(), Vec2i::new(0, 4), false, true);

        let mut gui = Self {
            base,
            first_run,
            holding_config: None,
            hold_time: 0,
            background,
            grid,
            title,
            msg1,
            msg2,
            #[cfg(test)]
            device_info,
            device_held,
            done_callback,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };
        if full_screen_menus() {
            // Batocera: full-screen menus (a `batocera` menu theme)
            gui.set_size(
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
            );
        } else {
            gui.set_size(
                renderer::get_screen_width() as f32 * 0.6,
                renderer::get_screen_height() as f32 * 0.5,
            );
        }
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mDeviceInfo`.
    #[cfg(test)]
    pub fn device_info(&self) -> &Rc<RefCell<TextComponent>> {
        &self.device_info
    }

    /// `mDeviceHeld`.
    #[cfg(test)]
    pub fn device_held(&self) -> &Rc<RefCell<TextComponent>> {
        &self.device_held
    }
}

/// `getFont()->getHeight()` of a text component.
fn font_height(text: &Rc<RefCell<TextComponent>>) -> f32 {
    text.borrow()
        .get_font()
        .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING))
}

impl GuiComponent for GuiDetectDevice {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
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

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        // grid
        let title_height = font_height(&self.title);
        let msg1_height = font_height(&self.msg1);
        let msg2_height = font_height(&self.msg2);
        let mut grid = self.grid.borrow_mut();
        grid.set_size_v(size);
        grid.set_row_height_perc(0, title_height / size.y, true);
        //mGrid.setRowHeightPerc(1, mDeviceInfo->getFont()->getHeight() / mSize.y());
        grid.set_row_height_perc(2, msg1_height / size.y, true);
        grid.set_row_height_perc(3, msg2_height / size.y, true);
        //mGrid.setRowHeightPerc(4, mDeviceHeld->getFont()->getHeight() / mSize.y());
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        power_saver::pause();

        // Batocera bug not kept: the light guns' pseudo-device configures
        // nothing either. Batocera let a gun's d-pad, Start or Select held
        // for a second open "CONFIGURING GAMEPAD -3" for the fixed gun
        // configuration, with no way out for a user holding only a gun.
        if input.device == DEVICE_GUN {
            return true;
        }

        // Batocera: the mouse (and a gun's trigger) configures nothing
        if input.device == DEVICE_MOUSE {
            // MiSTerStation: but its cancel button (the right button, a
            // gun's second button, off screen trigger or pump) leaves, the
            // only way out of here for a user holding only a gun; on the
            // first run, which has nothing to go back to, it skips the
            // configuration only while no gamepad is plugged
            if input.r#type == InputType::Button
                && input.value != 0
                && config.is_mapped_to(button_back(), input)
            {
                if !self.first_run {
                    power_saver::resume();
                    window::remove_gui(self.id());
                } else if input_manager::get_num_joysticks() == 0 {
                    if let Some(done_callback) = &self.done_callback {
                        done_callback();
                    }
                    power_saver::resume();
                    window::remove_gui(self.id());
                }
            }
            return true;
        }

        // Batocera (I10): outside the first run, a joystick's hotkey cancels
        // too (Batocera's operator precedence also let it cancel the first
        // run, which has nothing to go back to: not kept)
        let escape = input.device == DEVICE_KEYBOARD
            && input.r#type == InputType::Key
            && input.value != 0
            && input.id == SDLK_ESCAPE;
        let hotkey = input.device != DEVICE_KEYBOARD
            && input.value != 0
            && config.is_mapped_to("hotkeyenable", input);
        if !self.first_run && (escape || hotkey) {
            // cancel configuring
            power_saver::resume();
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        if input.r#type == InputType::Button
            || input.r#type == InputType::Key
            || input.r#type == InputType::CecButton
        {
            let holding_this = self
                .holding_config
                .as_ref()
                .is_some_and(|c| std::ptr::eq(Rc::as_ptr(c), config));
            if input.value != 0
                && self.holding_config.is_none()
                && is_configurable_device(config.get_device_id())
            {
                // started holding
                // (configs reaching Window::input are the input manager's)
                self.holding_config =
                    input_manager::get_input_config_by_device(config.get_device_id());
                self.hold_time = HOLD_TIME;
                self.device_held
                    .borrow_mut()
                    .set_text(&string_util::to_upper(config.get_device_name()));
            } else if input.value == 0 && holding_this {
                // cancel
                self.holding_config = None;
                self.device_held.borrow_mut().set_text("");
            }
        }

        true
    }

    /// ES quirk: does not call `GuiComponent::update` (the children are
    /// never updated).
    fn update(&mut self, delta_time: i32) {
        let Some(holding_config) = self.holding_config.clone() else {
            return;
        };

        // If ES starts and if a known device is connected after startup skip controller configuration
        if self.first_run
            && file_system_util::exists(&input_manager::get_config_path())
            && input_manager::get_num_configured_devices() > 0
        {
            if let Some(done_callback) = &self.done_callback {
                done_callback();
            }
            power_saver::resume();
            // delete this; // delete GUI element
            window::remove_gui(self.id());
        } else {
            self.hold_time -= delta_time;
            let t = self.hold_time as f32 / HOLD_TIME as f32;
            // (unsigned char)(t * 255): out of range once the time is up,
            // wrapped like on ES's targets
            let c = u32::from((t * 255.0) as i32 as u8);
            self.device_held
                .borrow_mut()
                .set_color((c << 24) | (c << 16) | (c << 8) | 0xFF);
            if self.hold_time <= 0 {
                // picked one!
                let gui = GuiInputConfig::new(holding_config, true, self.done_callback.clone());
                power_saver::resume();
                // pushGui then delete this, once this GUI (the top one) is
                // no longer being updated
                let id = self.id();
                window::defer(move || {
                    window::push_gui(gui_component::make(gui));
                    window::remove_gui(id);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
    use crate::core::components::test_util;
    use crate::core::gui_component::ComponentId;
    use crate::core::utils::file_system_util::set_home_path;

    /// SDL's joystick API with a fixed set of pads.
    struct FakeSource(Vec<JoystickInfo>);

    impl EventSource for FakeSource {
        fn poll_event(&mut self) -> Option<Event> {
            None
        }
        fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
            None
        }
        fn num_joysticks(&mut self) -> i32 {
            self.0.len() as i32
        }
        fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
            self.0.get(device_index as usize).cloned()
        }
        fn close_joystick(&mut self, _id: JoystickId) {}
        fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
            0
        }
        fn mod_state(&mut self) -> u16 {
            0
        }
        fn set_text_input(&mut self, _enabled: bool) {}
    }

    fn pad(instance_id: JoystickId) -> JoystickInfo {
        JoystickInfo {
            instance_id,
            name: "Xbox 360 Controller".to_owned(),
            guid: "030003f05e0400008e02000014010000".to_owned(),
            num_axes: 6,
            num_buttons: 11,
            num_hats: 1,
            vendor: 0x045e,
            product: 0x028e,
        }
    }

    const CONFIGURED_PAD: &str = "<?xml version=\"1.0\"?>
<inputList>
\t<inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" deviceGUID=\"030003f05e0400008e02000014010000\">
\t\t<input name=\"a\" type=\"button\" id=\"0\" value=\"1\" />
\t</inputConfig>
</inputList>
";

    /// A home folder with `es_input.cfg` = `cfg` (if any), the input
    /// manager started with `pads`, and an empty window stack.
    fn setup(cfg: Option<&str>, pads: Vec<JoystickInfo>) -> tempfile::TempDir {
        test_util::screen();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
        if let Some(cfg) = cfg {
            std::fs::write(dir.path().join(".emulationstation/es_input.cfg"), cfg).unwrap();
        }
        set_home_path(dir.path().to_str().unwrap());
        input_manager::init(Box::new(FakeSource(pads)));
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        dir
    }

    type Log = Rc<RefCell<Vec<String>>>;

    fn push(first_run: bool, log: &Log) -> (ComponentId, Rc<RefCell<GuiDetectDevice>>) {
        let l = log.clone();
        let gui = gui_component::make(GuiDetectDevice::new(
            first_run,
            Some(Rc::new(move || {
                l.borrow_mut()
                    .push(format!("done stack={}", window::get_gui_stack_size()));
            })),
        ));
        let id = gui.borrow().id();
        window::push_gui(gui.clone());
        window::flush_deferred();
        (id, gui)
    }

    fn button(device: i32, id: i32, value: i32) -> Input {
        Input::new(device, InputType::Button, id, value, false)
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false)
    }

    fn held_text(gui: &Rc<RefCell<GuiDetectDevice>>) -> String {
        gui.borrow().device_held().borrow().text().to_owned()
    }

    /// The color of the held device's text.
    fn held_color(gui: &Rc<RefCell<GuiDetectDevice>>) -> u32 {
        let gui = gui.borrow();
        let text = gui.device_held().borrow();
        let cache = text.text_cache().expect("text cache");
        cache.vertex_lists().next().expect("glyphs")[0].col
    }

    fn top_is_input_config() -> bool {
        window::peek_gui().is_some_and(|g| g.borrow().as_any().is::<GuiInputConfig>())
    }

    #[test]
    fn device_info_and_texts() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![]);
        let gui = GuiDetectDevice::new(true, None);
        assert_eq!(gui.device_info().borrow().text(), "NO GAMEPADS DETECTED");
        assert_eq!(gui.title.borrow().text(), "WELCOME");
        assert_eq!(gui.msg2.borrow().text(), "PRESS F4 TO QUIT AT ANY TIME.");
        assert_eq!(gui.get_size(), Vec2::new(768.0, 360.0));
        assert_eq!(gui.get_position(), Vec3::new(256.0, 180.0, 0.0));
        let grid = gui.grid.borrow();
        assert!((grid.get_row_height(0) - font_height(&gui.title)).abs() < 1e-3);
        assert!((grid.get_row_height(3) - font_height(&gui.msg2)).abs() < 1e-3);
        drop(grid);
        drop(input_manager::deinit());

        let _dir = setup(None, vec![pad(0)]);
        let gui = GuiDetectDevice::new(false, None);
        assert_eq!(gui.device_info().borrow().text(), "1 GAMEPAD DETECTED");
        assert_eq!(gui.title.borrow().text(), "CONFIGURE INPUT");
        assert_eq!(gui.msg2.borrow().text(), "PRESS ESC OR A HOTKEY TO CANCEL.");
        drop(input_manager::deinit());

        let _dir = setup(None, vec![pad(0), pad(1)]);
        let gui = GuiDetectDevice::new(false, None);
        assert_eq!(gui.device_info().borrow().text(), "2 GAMEPADS DETECTED");
        drop(input_manager::deinit());
    }

    #[test]
    fn a_hotkey_cancels_outside_the_first_run_and_the_mouse_is_ignored() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![pad(0)]);
        let pad0 = input_manager::get_input_config_by_device(0).unwrap();
        pad0.map_input("hotkeyenable", Input::new(0, InputType::Button, 8, 1, true));
        let log = Log::default();

        // first run: the hotkey is held like any button
        let (id, gui) = push(true, &log);
        window::input(&pad0, button(0, 8, 1));
        assert_eq!(window::peek_gui_id(), Some(id));
        assert_eq!(held_text(&gui), "XBOX 360 CONTROLLER");
        window::remove_gui(id);
        window::flush_deferred();

        let (id, gui) = push(false, &log);
        // a mouse button configures nothing
        let mouse = Input::new(DEVICE_MOUSE, InputType::Button, 1, 1, false);
        window::input(&pad0, mouse);
        assert_eq!(held_text(&gui), "");
        // the hotkey's release does not cancel, its press does
        window::input(&pad0, button(0, 8, 0));
        assert_eq!(window::peek_gui_id(), Some(id));
        window::input(&pad0, button(0, 8, 1));
        window::flush_deferred();
        assert_eq!(window::peek_gui_id(), None);
        assert!(log.borrow().is_empty());
        drop(input_manager::deinit());
    }

    /// Batocera bug not kept: a gun's d-pad, Start and Select (the fixed
    /// configuration of `DEVICE_GUN`) held for a second opened "CONFIGURING
    /// GAMEPAD -3" for it. A gun configures nothing, while a pad still
    /// does.
    #[test]
    fn a_light_gun_is_never_detected_but_a_pad_still_is() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![pad(0)]);
        let log = Log::default();
        let (id, gui) = push(false, &log);
        let gun = input_manager::get_input_config_by_device(DEVICE_GUN).unwrap();
        let gun_button = |code, value| Input::new(DEVICE_GUN, InputType::Button, code, value, true);

        // Start (BTN_MIDDLE), Select (BTN_1) and the d-pad (BTN_5..BTN_8)
        for code in [0x112, 0x101, 0x105, 0x106, 0x107, 0x108] {
            window::input(&gun, gun_button(code, 1));
            assert_eq!(held_text(&gui), "", "gun button {code:#x} held");
            window::update(2000);
            assert_eq!(window::peek_gui_id(), Some(id));
            assert!(!top_is_input_config());
            window::input(&gun, gun_button(code, 0));
        }
        assert_eq!(window::get_gui_stack_size(), 1);

        // the pad is held and detected as before, a gun button pressed
        // meanwhile neither takes over nor cancels the hold
        let pad0 = input_manager::get_input_config_by_device(0).unwrap();
        window::input(&pad0, button(0, 3, 1));
        assert_eq!(held_text(&gui), "XBOX 360 CONTROLLER");
        window::input(&gun, gun_button(0x112, 1));
        window::input(&gun, gun_button(0x112, 0));
        assert_eq!(held_text(&gui), "XBOX 360 CONTROLLER");
        window::update(1000);
        assert!(top_is_input_config());
        assert_eq!(window::get_gui_stack_size(), 1);

        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        drop(input_manager::deinit());
    }

    /// A user holding only a gun leaves the screen with the gun's second
    /// button (the mouse's cancel button); on the first run, that skips
    /// the configuration when no gamepad is plugged.
    #[test]
    fn the_mouse_cancel_button_leaves_for_a_user_with_only_a_gun() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![]);
        let log = Log::default();
        let mouse = input_manager::get_input_config_by_device(DEVICE_MOUSE).unwrap();
        let mouse_button =
            |id, value| Input::new(DEVICE_MOUSE, InputType::Button, id, value, false);

        let (_id, gui) = push(false, &log);
        // the trigger (left button) configures nothing and does not leave
        window::input(&mouse, mouse_button(1, 1));
        window::input(&mouse, mouse_button(1, 0));
        assert_eq!(held_text(&gui), "");
        assert_eq!(window::get_gui_stack_size(), 1);
        // the release of the cancel button does not leave, its press does
        window::input(&mouse, mouse_button(3, 0));
        assert_eq!(window::get_gui_stack_size(), 1);
        window::input(&mouse, mouse_button(3, 1));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(log.borrow().is_empty());

        // first run, no gamepad: the gun skips the configuration
        let (_id, _gui) = push(true, &log);
        window::input(&mouse, mouse_button(3, 1));
        window::flush_deferred();
        assert_eq!(*log.borrow(), ["done stack=1"]);
        assert_eq!(window::get_gui_stack_size(), 0);
        drop(input_manager::deinit());

        // first run with a gamepad plugged: it has to be configured
        let _dir = setup(None, vec![pad(0)]);
        let log = Log::default();
        let mouse = input_manager::get_input_config_by_device(DEVICE_MOUSE).unwrap();
        let (_id, _gui) = push(true, &log);
        window::input(&mouse, mouse_button(3, 1));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(log.borrow().is_empty());
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        drop(input_manager::deinit());
    }

    #[test]
    fn holding_a_button_for_a_second_opens_the_input_config() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![pad(0), pad(1)]);
        let log = Log::default();
        let (id, gui) = push(true, &log);
        let pad0 = input_manager::get_input_config_by_device(0).unwrap();
        let pad1 = input_manager::get_input_config_by_device(1).unwrap();
        pad0.map_input("a", Input::new(0, InputType::Button, 0, 1, true));

        // nothing held: time doesn't count
        window::update(5000);
        assert_eq!(window::peek_gui_id(), Some(id));

        window::input(&pad0, button(0, 3, 1));
        assert_eq!(held_text(&gui), "XBOX 360 CONTROLLER");
        // another device can't take over, nor cancel by releasing
        window::input(&pad1, button(1, 3, 1));
        window::input(&pad1, button(1, 3, 0));
        assert_eq!(held_text(&gui), "XBOX 360 CONTROLLER");
        // releasing cancels
        window::update(500);
        window::input(&pad0, button(0, 3, 0));
        assert_eq!(held_text(&gui), "");
        window::update(1000);
        assert_eq!(window::peek_gui_id(), Some(id));

        // the held text fades from white to black (the color of the
        // cancelled hold stays until the next update)
        window::input(&pad1, button(1, 3, 1));
        window::update(250);
        // (unsigned char)(0.75f * 255) = 191
        assert_eq!(held_color(&gui), 0xBFBFBFFF);
        window::update(250);
        // (unsigned char)(0.5f * 255) = 127
        assert_eq!(held_color(&gui), 0x7F7F7FFF);
        assert_eq!(window::peek_gui_id(), Some(id));
        window::update(499);
        assert_eq!(window::peek_gui_id(), Some(id));
        assert!(log.borrow().is_empty());
        window::update(1);

        // picked: the input configuration of the held pad replaces this
        // screen, reconfiguring everything
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(top_is_input_config());
        assert!(!pad1.is_configured());
        // the done callback is handed to the configuration screen (its OK
        // button runs it), not called here
        assert!(log.borrow().is_empty());

        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        drop(input_manager::deinit());
    }

    #[test]
    fn first_run_skips_when_a_device_is_configured() {
        let _lock = test_util::settings_lock();
        let _dir = setup(Some(CONFIGURED_PAD), vec![pad(0)]);
        let log = Log::default();
        let (_id, _gui) = push(true, &log);
        let pad0 = input_manager::get_input_config_by_device(0).unwrap();
        assert!(pad0.is_configured());

        // ESC doesn't cancel on first run
        let keyboard = input_manager::get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
        window::input(&keyboard, key(SDLK_ESCAPE, 1));
        assert_eq!(window::get_gui_stack_size(), 1);
        window::input(&keyboard, key(SDLK_ESCAPE, 0));

        // the first update while holding: done callback, then `delete this`
        window::input(&pad0, button(0, 1, 1));
        window::update(16);
        assert_eq!(*log.borrow(), ["done stack=1"]);
        assert_eq!(window::get_gui_stack_size(), 0);
        drop(input_manager::deinit());

        // not first run: the configuration screen opens as usual
        let _dir = setup(Some(CONFIGURED_PAD), vec![pad(0)]);
        let (_id, _gui) = push(false, &log);
        let pad0 = input_manager::get_input_config_by_device(0).unwrap();
        window::input(&pad0, button(0, 1, 1));
        window::update(1000);
        assert!(top_is_input_config());
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        drop(input_manager::deinit());
    }

    #[test]
    fn escape_cancels_unless_first_run() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![]);
        let log = Log::default();
        let keyboard = input_manager::get_input_config_by_device(DEVICE_KEYBOARD).unwrap();

        let (_id, gui) = push(false, &log);
        // keyboard keys count as buttons
        window::input(&keyboard, key(SDLK_ESCAPE + 1, 1));
        assert_eq!(held_text(&gui), "KEYBOARD");
        // a release is not a cancel
        window::input(&keyboard, key(SDLK_ESCAPE, 0));
        assert_eq!(window::get_gui_stack_size(), 1);
        window::input(&keyboard, key(SDLK_ESCAPE, 1));
        assert_eq!(window::get_gui_stack_size(), 0);
        // no callback on cancel
        assert!(log.borrow().is_empty());
        drop(input_manager::deinit());
    }

    /// Batocera's full-screen menus (a `batocera` menu theme on a small
    /// screen, or `FullScreenMenu`): the window fills the screen. ES's
    /// size otherwise.
    #[test]
    fn full_screen_menus_fill_the_screen() {
        let _lock = test_util::settings_lock();
        let _dir = setup(None, vec![]);
        test_util::use_blur_menu_theme(true);
        crate::core::settings::set_string("FullScreenMenu", "true");
        let gui = GuiDetectDevice::new(true, None);
        assert_eq!(gui.get_size(), Vec2::new(1280.0, 720.0));
        assert_eq!(gui.get_position(), Vec3::ZERO);
        crate::core::settings::set_string("FullScreenMenu", "");
        let gui = GuiDetectDevice::new(true, None);
        assert_eq!(gui.get_size(), Vec2::new(1280.0 * 0.6, 720.0 * 0.5));
        test_util::use_blur_menu_theme(false);
    }
}
