//! Test helpers of the mouse dispatch for the components' and GUIs'
//! tests: an input manager without devices (the mouse's fixed
//! configuration exists: button 1 is OK, 3 is BACK) and pointer events
//! sent through the input manager and the window, as the main loop does.

use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
use crate::core::input_manager;

/// An event source with no device.
pub(crate) struct NoDevices;

impl EventSource for NoDevices {
    fn poll_event(&mut self) -> Option<Event> {
        None
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        None
    }
    fn num_joysticks(&mut self) -> i32 {
        0
    }
    fn open_joystick(&mut self, _device_index: i32) -> Option<JoystickInfo> {
        None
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

/// A fresh mouse state and an input manager with the mouse's
/// configuration (the caller holds the test lock).
pub(crate) fn init() {
    super::reset_for_test();
    input_manager::init(Box::new(NoDevices));
}

/// Closes the input manager [`init`] opened.
pub(crate) fn deinit() {
    drop(input_manager::deinit());
}

/// Button 1 pressed at `(x, y)`.
pub(crate) fn press(x: i32, y: i32) {
    button(1, true, x, y);
}

/// Button 1 released at `(x, y)`.
pub(crate) fn release(x: i32, y: i32) {
    button(1, false, x, y);
}

/// A button event (`SDL_MOUSEBUTTONDOWN` / `UP`).
pub(crate) fn button(button: u8, down: bool, x: i32, y: i32) {
    input_manager::parse_event(&Event::MouseButton { button, down, x, y });
}

/// A click of button 1 at `(x, y)`: pressed and released there.
pub(crate) fn click(x: i32, y: i32) {
    press(x, y);
    release(x, y);
}

/// A light gun's shot at `(x, y)`: a press and a release of button 1 as
/// the gun manager sends them.
pub(crate) fn gun_click(x: i32, y: i32) {
    gun_button(1, true, x, y);
    gun_button(1, false, x, y);
}

/// A light gun's button event (the gun manager's mouse buttons).
pub(crate) fn gun_button(button: i32, down: bool, x: i32, y: i32) {
    input_manager::parse_gun_button(button, down, x, y);
}

/// The pointer moved to `(x, y)` (dispatched at once, not at the next
/// frame).
pub(crate) fn move_to(x: i32, y: i32) {
    super::process_mouse_move(x, y, false);
}

/// A drag of button 1 from `from` to `to`, through `steps` moves.
pub(crate) fn drag(from: (i32, i32), to: (i32, i32), steps: i32) {
    move_to(from.0, from.1);
    press(from.0, from.1);
    for i in 1..=steps {
        move_to(
            from.0 + (to.0 - from.0) * i / steps,
            from.1 + (to.1 - from.1) * i / steps,
        );
    }
    release(to.0, to.1);
}

/// The screen point at `(fx, fy)` (fractions of its size) of `child`, a
/// child of the GUI `parent` drawn at the root.
pub(crate) fn point_in(
    parent: &crate::core::gui_component::ComponentRef,
    child: &crate::core::gui_component::ComponentRef,
    fx: f32,
    fy: f32,
) -> (i32, i32) {
    let parent_trans = parent.borrow_mut().get_transform();
    let mut child = child.borrow_mut();
    let trans = parent_trans * child.get_transform();
    let size = child.get_size();
    let p = trans * crate::core::math::Vec3::new(size.x * fx, size.y * fy, 0.0);
    (p.x as i32, p.y as i32)
}

/// A GUI logging the inputs it gets (`"<value>=<names>"`), to see the OK
/// a click sends (`sendMouseClick`).
pub(crate) struct InputLog {
    base: crate::core::gui_component::GuiComponentBase,
    log: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl crate::core::gui_component::GuiComponent for InputLog {
    fn base(&self) -> &crate::core::gui_component::GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut crate::core::gui_component::GuiComponentBase {
        &mut self.base
    }
    fn input(
        &mut self,
        config: &crate::core::input_config::InputConfig,
        input: crate::core::input_config::Input,
    ) -> bool {
        self.log.borrow_mut().push(format!(
            "{}={}",
            input.value,
            config.get_mapped_to(input).join(",")
        ));
        true
    }
}

/// Pushes an [`InputLog`] on the window: the inputs it gets.
pub(crate) fn push_input_log() -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let log = std::rc::Rc::default();
    crate::core::window::push_gui(crate::core::gui_component::make(InputLog {
        base: crate::core::gui_component::GuiComponentBase::new(),
        log: std::rc::Rc::clone(&log),
    }));
    log
}

/// The wheel turned by `delta` notches at the pointer.
pub(crate) fn wheel(delta: i32) {
    input_manager::parse_event(&Event::MouseWheel { y: delta });
}
