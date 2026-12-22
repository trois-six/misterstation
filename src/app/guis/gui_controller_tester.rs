//! TEST CONTROLLERS (CONTROLLER SETTINGS): not an ES file, re-implemented
//! from the behaviour of Degauss's controller tester (its README;
//! Degauss's code is not used).
//!
//! Every connected controller is shown with what it sends as it sends it:
//! the buttons held (number and mapped name), the D-pad and each axis, raw,
//! in percent of its range; above them, the last action MiSTerStation
//! understood, from any controller. Nothing pressed here navigates.
//!
//! To leave: hold B or START for two seconds, on any controller; on one
//! that is not configured, any button (it has no B yet); or Escape on a
//! keyboard. The hold must start on this screen, so a button stuck since
//! before does not close it. A keyboard's arrows scroll the list, which
//! also follows the controller last used.
//!
//! While it is open, IGNORE OTHER CONTROLLERS (`FirstJoystickOnly`) is
//! suspended, so that every controller can be tested. A text changes only
//! when the state it shows does; nothing runs once it is closed.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use crate::core::backend::keycodes::SDLK_ESCAPE;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::menu_theme::menu_small_text;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType, button_back};
use crate::core::locale::{self, tr};
use crate::core::resources::font::Alignment;
use crate::core::{frame_elision, input_manager, power_saver, window};

/// Degauss's hold to leave.
const HOLD_MS: i32 = 2_000;

/// The axes shown on one line.
const AXES_PER_LINE: usize = 4;

type Line = Rc<RefCell<TextComponent>>;

/// One connected controller.
struct Pad {
    device: i32,
    /// The buttons held, in the order they were pressed.
    held: Vec<i32>,
    hats: Vec<i32>,
    /// The axes' raw values, in percent.
    axes: Vec<i32>,
    /// Its first row in the list.
    row: i32,
    buttons_line: Line,
    hats_line: Option<Line>,
    axes_lines: Vec<Line>,
}

/// A control held to leave.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Hold {
    device: i32,
    r#type: InputType,
    id: i32,
}

/// The screen.
pub struct GuiControllerTester {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    pads: Vec<Pad>,
    last_action: Line,
    hold: Option<(Hold, i32)>,
    /// The axes being read (kept: no allocation per update).
    scratch: Vec<i32>,
}

/// Opens it.
pub fn open() {
    window::push_gui(gui_component::make(GuiControllerTester::new()));
}

impl GuiControllerTester {
    fn new() -> Self {
        input_manager::set_testing(true);
        let menu = gui_component::make(MenuComponent::new(tr("TEST CONTROLLERS")));
        let mut base = GuiComponentBase::new();
        base.add_child(menu.clone());
        let mut gui = Self {
            base,
            menu,
            pads: Vec::new(),
            last_action: menu_small_text("", Alignment::Left),
            hold: None,
            scratch: Vec::new(),
        };
        gui.menu.borrow_mut().set_subtitle(&locale::fmt(
            tr("HOLD {} OR START FOR 2 SECONDS TO LEAVE"),
            &[&button_back().to_uppercase()],
        ));
        gui.build();
        gui
    }

    /// The rows of the connected controllers.
    fn build(&mut self) {
        self.pads.clear();
        self.hold = None;
        let mut menu = self.menu.borrow_mut();
        menu.clear();
        let add = |menu: &mut MenuComponent, text: &str| {
            let line = menu_small_text(text, Alignment::Left);
            let mut row = ComponentListRow::new();
            row.add_element(line.clone(), true, false);
            menu.add_row(&row, false);
            line
        };
        self.last_action = add(&mut menu, &locale::fmt(tr("LAST ACTION: {}"), &[&"-"]));
        let joysticks = input_manager::joysticks();
        if joysticks.is_empty() {
            add(&mut menu, tr("NO CONTROLLER CONNECTED"));
        }
        for (i, joystick) in joysticks.into_iter().enumerate() {
            let device = joystick.device_id;
            let row = menu.size();
            let mut title = format!("{}. {}", i + 1, joystick.name.trim());
            if !joystick.configured {
                let _ = write!(
                    title,
                    " - {}",
                    tr("NOT CONFIGURED: HOLD ANY BUTTON TO LEAVE")
                );
            }
            add(&mut menu, &title);
            let buttons_line = add(&mut menu, "");
            let count = |n: i32| usize::try_from(n).unwrap_or(0);
            let hats = vec![0; count(input_manager::get_hat_count_by_device(device))];
            let hats_line = (!hats.is_empty()).then(|| add(&mut menu, ""));
            let mut axes = Vec::new();
            input_manager::read_axes(device, &mut axes);
            for axis in &mut axes {
                *axis = percent(*axis);
            }
            let axes_lines = (0..axes.len().div_ceil(AXES_PER_LINE))
                .map(|_| add(&mut menu, ""))
                .collect();
            let pad = Pad {
                device,
                held: Vec::new(),
                hats,
                axes,
                row,
                buttons_line,
                hats_line,
                axes_lines,
            };
            pad.show_buttons();
            pad.show_hats();
            for line in 0..pad.axes_lines.len() {
                pad.show_axes(line);
            }
            self.pads.push(pad);
        }
        menu.update_size();
        let size = menu.get_size();
        let pos = menu_position(size);
        menu.set_position(pos.x, pos.y, pos.z);
        frame_elision::request();
    }

    /// Whether the list no longer shows the connected controllers.
    fn is_stale(&mut self) -> bool {
        let connected = usize::try_from(input_manager::get_num_joysticks()).unwrap_or(0);
        connected != self.pads.len()
            || self
                .pads
                .iter()
                .any(|pad| !input_manager::read_axes(pad.device, &mut self.scratch))
    }

    /// The axes as they are now.
    fn read_axes(&mut self) {
        for pad in &mut self.pads {
            if !input_manager::read_axes(pad.device, &mut self.scratch) {
                continue;
            }
            for line in 0..pad.axes_lines.len() {
                let mut changed = false;
                let first = line * AXES_PER_LINE;
                for (shown, &value) in pad
                    .axes
                    .iter_mut()
                    .zip(&self.scratch)
                    .skip(first)
                    .take(AXES_PER_LINE)
                {
                    let value = percent(value);
                    changed |= std::mem::replace(shown, value) != value;
                }
                if changed {
                    pad.show_axes(line);
                }
            }
        }
    }

    /// Whether `input` is a control whose hold leaves the screen.
    fn leaves(config: &InputConfig, input: Input) -> bool {
        if config.is_configured() {
            config.is_mapped_to(button_back(), input) || config.is_mapped_to("start", input)
        } else {
            input.r#type == InputType::Button
        }
    }
}

impl Pad {
    fn show_buttons(&self) {
        let config = input_manager::get_input_config_by_device(self.device);
        let mut held = String::new();
        for &id in &self.held {
            let _ = write!(held, "  {id}");
            let names = config
                .as_ref()
                .map(|c| c.get_mapped_to(Input::new(self.device, InputType::Button, id, 1, false)));
            if let Some(names) = names.filter(|n| !n.is_empty()) {
                let _ = write!(held, " ({})", names.join(" ").to_uppercase());
            }
        }
        self.buttons_line
            .borrow_mut()
            .set_text(&format!("{}{held}", tr("BUTTONS:")));
        frame_elision::request();
    }

    fn show_hats(&self) {
        let Some(line) = &self.hats_line else { return };
        let mut text = tr("D-PAD:").to_owned();
        for &hat in &self.hats {
            // (SDL's hat bits)
            for (bit, name) in [
                (1, tr("UP")),
                (2, tr("RIGHT")),
                (4, tr("DOWN")),
                (8, tr("LEFT")),
            ] {
                if hat & bit != 0 {
                    let _ = write!(text, "  {name}");
                }
            }
        }
        line.borrow_mut().set_text(&text);
        frame_elision::request();
    }

    /// The `line`th line of axes.
    fn show_axes(&self, line: usize) {
        let mut text = tr("AXES:").to_owned();
        let first = line * AXES_PER_LINE;
        for (i, value) in self.axes.iter().enumerate().skip(first).take(AXES_PER_LINE) {
            let _ = write!(text, "  {i}: {value:+}%");
        }
        self.axes_lines[line].borrow_mut().set_text(&text);
        frame_elision::request();
    }
}

/// An axis value (-32768 to 32767) in percent.
fn percent(value: i32) -> i32 {
    (value * 100 / 32767).clamp(-100, 100)
}

impl GuiComponent for GuiControllerTester {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let device = config.get_device_id();
        if device == DEVICE_KEYBOARD {
            if input.id == SDLK_ESCAPE && input.value != 0 {
                window::remove_gui(self.id());
                return true;
            }
            if config.is_mapped_like("up", input) || config.is_mapped_like("down", input) {
                self.menu.borrow_mut().input(config, input);
            }
        }

        let control = Hold {
            device,
            r#type: input.r#type,
            id: input.id,
        };
        if input.value == 0 {
            if self.hold.is_some_and(|(held, _)| held == control) {
                self.hold = None;
            }
        } else {
            let names = config.get_mapped_to(input);
            if !names.is_empty() {
                let action = format!(
                    "{} ({})",
                    names.join(" ").to_uppercase(),
                    config.get_device_name().trim()
                );
                self.last_action
                    .borrow_mut()
                    .set_text(&locale::fmt(tr("LAST ACTION: {}"), &[&action]));
            }
            if self.hold.is_none() && Self::leaves(config, input) {
                self.hold = Some((control, 0));
                power_saver::wake_in(HOLD_MS);
            }
        }

        if let Some(pad) = self.pads.iter_mut().find(|p| p.device == device) {
            match input.r#type {
                InputType::Button => {
                    pad.held.retain(|&id| id != input.id);
                    if input.value != 0 {
                        pad.held.push(input.id);
                    }
                    pad.show_buttons();
                }
                InputType::Hat => {
                    let hat = usize::try_from(input.id).ok();
                    if let Some(shown) = hat.and_then(|i| pad.hats.get_mut(i)) {
                        *shown = input.value;
                        pad.show_hats();
                    }
                }
                _ => {}
            }
            // the list follows the controller used, its last line in view
            if input.value != 0 {
                let row = pad.row;
                let axes = i32::try_from(pad.axes_lines.len()).unwrap_or(0);
                let end = row + 1 + i32::from(pad.hats_line.is_some()) + axes;
                let menu = self.menu.borrow();
                let mut list = menu.list().borrow_mut();
                if !(row..=end).contains(&list.get_cursor_id()) {
                    list.set_cursor_to_row(row, false);
                }
            }
        }
        true
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.is_stale() {
            self.build();
        }
        self.read_axes();
        if let Some((_, held)) = &mut self.hold {
            *held += delta_time.max(0);
            if *held >= HOLD_MS {
                window::remove_gui(self.id());
            } else {
                power_saver::wake_in(HOLD_MS - *held);
            }
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            (button_back().to_owned(), tr("LEAVE (HOLD)").to_owned()),
            ("start".to_owned(), tr("LEAVE (HOLD)").to_owned()),
        ]
    }
}

impl Drop for GuiControllerTester {
    fn drop(&mut self) {
        input_manager::set_testing(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
    use crate::core::components::test_util;
    use crate::core::settings;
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
            i32::try_from(self.0.len()).unwrap()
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

    fn pad(instance_id: JoystickId, name: &str, guid: &str) -> JoystickInfo {
        JoystickInfo {
            instance_id,
            name: name.to_owned(),
            guid: guid.to_owned(),
            num_axes: 6,
            num_buttons: 11,
            num_hats: 1,
            vendor: 0x045e,
            product: 0x028e,
        }
    }

    const KNOWN: &str = "030003f05e0400008e02000014010000";
    const OTHER: &str = "030000004c050000c405000011010000";
    const CFG: &str = "<?xml version=\"1.0\"?>
<inputList>
\t<inputConfig type=\"joystick\" deviceName=\"Known\" deviceGUID=\"030003f05e0400008e02000014010000\">
\t\t<input name=\"a\" type=\"button\" id=\"0\" value=\"1\" />
\t\t<input name=\"b\" type=\"button\" id=\"1\" value=\"1\" />
\t\t<input name=\"start\" type=\"button\" id=\"7\" value=\"1\" />
\t</inputConfig>
</inputList>
";

    fn setup() -> tempfile::TempDir {
        test_util::screen();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
        std::fs::write(dir.path().join(".emulationstation/es_input.cfg"), CFG).unwrap();
        set_home_path(dir.path().to_str().unwrap());
        input_manager::init(Box::new(FakeSource(vec![
            pad(3, "Known", KNOWN),
            pad(4, "Other", OTHER),
        ])));
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
        dir
    }

    fn show() -> Rc<RefCell<GuiControllerTester>> {
        let gui = gui_component::make(GuiControllerTester::new());
        window::push_gui(gui.clone());
        window::flush_deferred();
        gui
    }

    fn button(which: JoystickId, button: u8, down: bool) {
        input_manager::parse_event(&if down {
            Event::JoyButtonDown { which, button }
        } else {
            Event::JoyButtonUp { which, button }
        });
    }

    fn update(gui: &Rc<RefCell<GuiControllerTester>>, ms: i32) {
        gui.borrow_mut().update(ms);
        window::flush_deferred();
    }

    #[test]
    fn it_shows_every_controllers_state() {
        let _lock = test_util::settings_lock();
        let _dir = setup();
        // the other controllers too, whatever the setting
        settings::set_bool("FirstJoystickOnly", true);
        let gui = show();
        let text = |line: &Line| line.borrow().text().to_owned();
        {
            let g = gui.borrow();
            assert_eq!(g.pads.len(), 2);
            assert_eq!(text(&g.pads[0].buttons_line), "BUTTONS:");
            assert_eq!(g.pads[0].axes_lines.len(), 2);
        }
        button(3, 0, true);
        button(3, 5, true);
        input_manager::parse_event(&Event::JoyHatMotion {
            which: 4,
            hat: 0,
            value: 3,
        });
        // under the dead zone: no input, but shown
        input_manager::parse_event(&Event::JoyAxisMotion {
            which: 4,
            axis: 5,
            value: -3277,
        });
        update(&gui, 16);
        {
            let g = gui.borrow();
            assert_eq!(text(&g.pads[0].buttons_line), "BUTTONS:  0 (A)  5");
            assert_eq!(
                text(g.pads[1].hats_line.as_ref().unwrap()),
                "D-PAD:  UP  RIGHT"
            );
            assert_eq!(text(&g.pads[1].axes_lines[1]), "AXES:  4: +0%  5: -10%");
            assert_eq!(text(&g.last_action), "LAST ACTION: A (Known)");
        }
        button(3, 0, false);
        assert_eq!(text(&gui.borrow().pads[0].buttons_line), "BUTTONS:  5");
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
        drop(gui);
        settings::set_bool("FirstJoystickOnly", false);
        drop(input_manager::deinit());
    }

    #[test]
    fn a_two_second_hold_leaves() {
        let _lock = test_util::settings_lock();
        let _dir = setup();
        let stack = window::get_gui_stack_size();
        // A does not leave, B released early neither
        let gui = show();
        button(3, 0, true);
        update(&gui, 2500);
        button(3, 0, false);
        button(3, 1, true);
        update(&gui, 1999);
        button(3, 1, false);
        update(&gui, 500);
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        // B, START, and any button of a controller not configured
        for (which, id) in [(3, 1), (3, 7), (4, 9)] {
            let gui = if window::get_gui_stack_size() == stack {
                show()
            } else {
                gui.clone()
            };
            button(which, id, true);
            update(&gui, 1000);
            assert_eq!(window::get_gui_stack_size(), stack + 1);
            update(&gui, 1000);
            assert_eq!(window::get_gui_stack_size(), stack);
            button(which, id, false);
        }
        // Escape at once
        let gui = show();
        input_manager::parse_event(&Event::KeyDown {
            keycode: SDLK_ESCAPE,
            repeat: false,
        });
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        drop(gui);
        drop(input_manager::deinit());
    }
}
