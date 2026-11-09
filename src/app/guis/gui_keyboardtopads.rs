//! The keyboard-to-pads editor of a Batocera installation (Batocera's
//! `GuiKeyboardtopads`, `es-app/src/guis/GuiKeyboardtopads.cpp`),
//! re-implemented from its behavior; not part of RetroPie ES.
//!
//! An arcade encoder seen as a keyboard (JammaSD, I-PAC...) is turned by
//! Batocera's `keyboardToPads` into up to four pads and a hotkeys device.
//! The editor shows one tab per pad (PLAYER 1 to 4: its name, then each
//! pad input with the keyboard key giving it) and a HOTKEYS tab (each
//! hotkey action with its key). A on a row waits 4 s for a key on the
//! encoder (`batocera-hotkeys --detect ... --device <path>`, behind the
//! busy popup): the key pressed is assigned (and taken from any other row
//! using it), no key clears the row. Closing saves the configuration
//! (`keyboardToPads --set`) when something changed; the encoder must then
//! be plugged again.
//!
//! Cost: nothing until opened; one `--get-config` when it opens, one
//! `--values` per HOTKEYS tab shown, one detection per key asked, the
//! `--set` commands on close.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, Keyboardtopad, KeyboardtopadDevice, KeyboardtopadKey, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::guis::gui_wifi::IntoLoading;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::menu_theme::{full_screen_menus, menu_theme};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, BasicComponent, GuiComponent};
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::locale::{n_, tr, tr_ctx};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, FONT_PATH_REGULAR, Font, font_size_medium};
use crate::core::window;

/// A pad input: its evdev code, label and help image
/// (`KeyboardtopadsInputStructure`).
struct InputDef {
    code: &'static str,
    disp_name: &'static str,
    icon: &'static str,
}

/// `GUI_INPUT_CONFIG_LIST`: the pad inputs, in Batocera's order (labels
/// in the `joystick` context).
const GUI_INPUT_CONFIG_LIST: &[InputDef] = &[
    InputDef {
        code: "btn:south",
        disp_name: n_("SOUTH"),
        icon: ":/help/buttons_south.svg",
    },
    InputDef {
        code: "btn:east",
        disp_name: n_("EAST"),
        icon: ":/help/buttons_east.svg",
    },
    InputDef {
        code: "btn:north",
        disp_name: n_("NORTH"),
        icon: ":/help/buttons_north.svg",
    },
    InputDef {
        code: "btn:west",
        disp_name: n_("WEST"),
        icon: ":/help/buttons_west.svg",
    },
    InputDef {
        code: "btn:start",
        disp_name: n_("START"),
        icon: ":/help/button_start.svg",
    },
    InputDef {
        code: "btn:select",
        disp_name: n_("SELECT"),
        icon: ":/help/button_select.svg",
    },
    InputDef {
        code: "abs:hat0y:-1",
        disp_name: n_("D-PAD UP"),
        icon: ":/help/dpad_up.svg",
    },
    InputDef {
        code: "abs:hat0y:1",
        disp_name: n_("D-PAD DOWN"),
        icon: ":/help/dpad_down.svg",
    },
    InputDef {
        code: "abs:hat0x:-1",
        disp_name: n_("D-PAD LEFT"),
        icon: ":/help/dpad_left.svg",
    },
    InputDef {
        code: "abs:hat0x:1",
        disp_name: n_("D-PAD RIGHT"),
        icon: ":/help/dpad_right.svg",
    },
    InputDef {
        code: "btn:tl",
        disp_name: n_("LEFT SHOULDER"),
        icon: ":/help/button_l.svg",
    },
    InputDef {
        code: "btn:tr",
        disp_name: n_("RIGHT SHOULDER"),
        icon: ":/help/button_r.svg",
    },
    InputDef {
        code: "btn:tl2",
        disp_name: n_("LEFT TRIGGER"),
        icon: ":/help/button_lt.svg",
    },
    InputDef {
        code: "btn:tr2",
        disp_name: n_("RIGHT TRIGGER"),
        icon: ":/help/button_rt.svg",
    },
    InputDef {
        code: "btn:thumbl",
        disp_name: n_("LEFT STICK PRESS"),
        icon: ":/help/analog_thumb.svg",
    },
    InputDef {
        code: "btn:thumbr",
        disp_name: n_("RIGHT STICK PRESS"),
        icon: ":/help/analog_thumb.svg",
    },
    InputDef {
        code: "btn:mode",
        disp_name: n_("HOTKEY"),
        icon: ":/help/button_hotkey.svg",
    },
];

/// The editor's state, shared with its rows.
struct Editor {
    /// `m_ktp`.
    ktp: Keyboardtopad,
    /// `m_devices`.
    devices: RefCell<Vec<KeyboardtopadDevice>>,
    /// `m_need_save`.
    need_save: Cell<bool>,
    menu: Weak<RefCell<MenuComponent>>,
}

/// `GuiKeyboardtopads(window, ktp)`: the editor of `ktp`'s configuration.
pub fn open(ktp: Keyboardtopad) {
    let mut devices = api_system::get_keyboardtopad_devices(&ktp.config);

    // force 4 devices minimum and 1 hotkey
    let n_joystick = devices.iter().filter(|d| d.type_ == "joystick").count();
    for _ in n_joystick..4 {
        devices.push(KeyboardtopadDevice {
            type_: "joystick".to_owned(),
            ..KeyboardtopadDevice::default()
        });
    }
    if !devices.iter().any(|d| d.type_ == "hotkeys") {
        devices.push(KeyboardtopadDevice {
            type_: "hotkeys".to_owned(),
            ..KeyboardtopadDevice::default()
        });
    }

    let mut s = GuiSettings::new_tabbed(tr("KEYBOARDTOPADS"));
    s.add_tab(tr("PLAYER 1"), "0", false);
    s.add_tab(tr("PLAYER 2"), "1", false);
    s.add_tab(tr("PLAYER 3"), "2", false);
    s.add_tab(tr("PLAYER 4"), "3", false);
    s.add_tab(tr("HOTKEYS"), "4", false);

    let editor = Rc::new(Editor {
        ktp,
        devices: RefCell::new(devices),
        need_save: Cell::new(false),
        menu: Rc::downgrade(s.menu()),
    });

    // the menu owns the editor through its tab callback
    let tabs = editor.clone();
    s.set_on_tab_index_changed(move || load_active_page(&tabs));
    load_active_page(&editor);

    {
        let mut m = s.menu().borrow_mut();
        let size = m.get_size();
        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if full_screen_menus() {
            m.set_position((sw - size.x) / 2.0, (sh - size.y) / 2.0, 0.0);
        } else {
            m.set_position((sw - size.x) / 2.0, sh * 0.15, 0.0);
        }
    }

    let weak = Rc::downgrade(&editor);
    s.on_finalize(move || {
        if let Some(editor) = weak.upgrade() {
            finalize(&editor);
        }
    });
    window::push_gui(gui_component::make(s));
}

/// `onFinalize`: when something changed, the warnings, the save and its
/// notice.
fn finalize(editor: &Editor) {
    if !editor.need_save.get() {
        return;
    }
    for d in editor.devices.borrow().iter() {
        if d.type_ == "joystick" && d.name.is_empty() && !d.keys.is_empty() {
            window::display_notification_message(
                &format!("\u{f013}  {}", tr("KEYS DEFINED BUT JOYSTICK NOT NAMED")),
                -1,
            );
        }
        if d.type_ == "joystick" && !d.name.is_empty() && d.keys.is_empty() {
            window::display_notification_message(
                &format!("\u{f013}  {}", tr("JOYSTICK NAMED BUT NO KEYS DEFINED")),
                -1,
            );
        }
    }
    api_system::save_keyboardtopads(&editor.ktp, &editor.devices.borrow());
    window::display_notification_message(tr("UNPLUG AND REPLUG THE DEVICE TO APPLY"), -1);
}

/// `loadActivePage`: the rows of the tab shown.
fn load_active_page(editor: &Rc<Editor>) {
    let Some(menu) = editor.menu.upgrade() else {
        return;
    };
    menu.borrow_mut().clear();
    let tab = menu.borrow().get_tab_index();
    match tab {
        0..=3 => load_player_page(editor, &menu, tab as usize),
        4 => load_hotkeys_page(editor, &menu),
        _ => {}
    }
    menu.borrow_mut().update_size();
}

/// The index in `devices` of the `n`-th device of `type_`
/// (`getJoystickDevice` / `getHotkeyDevice`).
fn device_index(devices: &[KeyboardtopadDevice], type_: &str, n: usize) -> Option<usize> {
    devices
        .iter()
        .enumerate()
        .filter(|(_, d)| d.type_ == type_)
        .nth(n)
        .map(|(i, _)| i)
}

/// `getNameForInput(device, value)`: the key giving `value`, empty when
/// none.
fn name_for_input(device: &KeyboardtopadDevice, value: &str) -> String {
    device
        .keys
        .iter()
        .find(|k| k.value == value)
        .map_or_else(String::new, |k| k.name.clone())
}

/// A row's value text.
fn value_text(text: &str) -> Rc<RefCell<TextComponent>> {
    let theme = menu_theme();
    gui_component::make(TextComponent::with_text(
        text,
        theme.text_font(),
        theme.text_color,
        Alignment::start(),
    ))
}

/// `loadPlayerPage(n)`: JOYSTICK NAME, the pad inputs, then the keys of
/// inputs not in the list.
fn load_player_page(editor: &Rc<Editor>, menu: &Rc<RefCell<MenuComponent>>, n: usize) {
    let theme = menu_theme();
    let Some(index) = device_index(&editor.devices.borrow(), "joystick", n) else {
        return;
    };
    let device = editor.devices.borrow()[index].clone();

    add_name_row(editor, menu, index, &device.name);

    let letter_height = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR).get_letter_height();
    for def in GUI_INPUT_CONFIG_LIST {
        let mut row = ComponentListRow::new();

        // icon
        let icon = gui_component::make(ImageComponent::new_ex(true, false));
        {
            let mut i = icon.borrow_mut();
            i.set_is_linear(true);
            i.set_image(def.icon, false);
            i.set_color_shift(theme.text_color);
            i.set_resize(0.0, letter_height * 1.25);
        }
        row.add_element(icon, false, true);

        // spacer between icon and text
        let spacer = gui_component::make(BasicComponent::default());
        spacer.borrow_mut().set_size(16.0, 0.0);
        row.add_element(spacer, false, true);

        row.add_element(value_text(tr_ctx("joystick", def.disp_name)), true, true);

        let mapping = value_text(&name_for_input(&device, def.code));
        row.add_element(mapping.clone(), true, true);

        let weak = Rc::downgrade(editor);
        let code = def.code;
        row.make_accept_input_handler(move || {
            if let Some(editor) = weak.upgrade() {
                declare_ev_key(&editor, index, code, mapping.clone());
            }
        });
        menu.borrow_mut().add_row_ex(&row, false, false, "");
    }

    // adding keys that are not in the defined list
    for key in &device.keys {
        if GUI_INPUT_CONFIG_LIST.iter().any(|d| d.code == key.value) {
            continue;
        }
        let text = value_text(&key.name);
        let weak = Rc::downgrade(editor);
        let code = key.value.clone();
        let t = text.clone();
        menu.borrow_mut().add_with_label_func(
            &key.value,
            Some(text),
            Some(Rc::new(move || {
                if let Some(editor) = weak.upgrade() {
                    declare_ev_key_owned(&editor, index, code.clone(), t.clone());
                }
            })),
            false,
        );
    }
}

/// `addInputTextRow(_("JOYSTICK NAME"), device->name, ...)`: the name and
/// an arrow; A opens the text popup.
fn add_name_row(editor: &Rc<Editor>, menu: &Rc<RefCell<MenuComponent>>, index: usize, name: &str) {
    let theme = menu_theme();
    let title = tr("JOYSTICK NAME");
    let mut row = ComponentListRow::new();
    row.add_element(value_text(title), true, true);
    let ed = gui_component::make(TextComponent::with_text(
        name,
        theme.text_font(),
        theme.text_color,
        Alignment::Right,
    ));
    row.add_element(ed.clone(), false, true);
    let spacer = gui_component::make(BasicComponent::default());
    spacer
        .borrow_mut()
        .set_size(renderer::get_screen_width() as f32 * 0.005, 0.0);
    row.add_element(spacer, false, true);
    row.add_element(make_arrow(), false, true);

    let weak = Rc::downgrade(editor);
    let menu_weak = Rc::downgrade(menu);
    row.make_accept_input_handler(move || {
        let Some(editor) = weak.upgrade() else {
            return;
        };
        let current = editor.devices.borrow()[index].name.clone();
        let w = weak.clone();
        let (ed, menu_weak) = (ed.clone(), menu_weak.clone());
        let ok: OkCallback = Rc::new(move |value: &str| {
            if let Some(editor) = w.upgrade() {
                editor.need_save.set(true);
                editor.devices.borrow_mut()[index].name = value.to_owned();
            }
            ed.borrow_mut().set_value(value);
            if let Some(m) = menu_weak.upgrade()
                && let Ok(mut m) = m.try_borrow_mut()
            {
                m.update_size();
            }
        });
        window::push_gui(gui_component::make(GuiTextEditPopup::new(
            title, &current, ok, false,
        )));
    });
    menu.borrow_mut().add_row_ex(&row, false, false, "");
}

/// `declareEvKey` for a static input code.
fn declare_ev_key(
    editor: &Rc<Editor>,
    index: usize,
    code: &'static str,
    text: Rc<RefCell<TextComponent>>,
) {
    declare_ev_key_owned(editor, index, code.to_owned(), text);
}

/// `declareEvKey(window, devicePath, func)`: waits for a key on the
/// device behind the busy popup; the key (empty: none) goes to the row
/// and the device.
fn declare_ev_key_owned(
    editor: &Rc<Editor>,
    index: usize,
    code: String,
    text: Rc<RefCell<TextComponent>>,
) {
    editor.need_save.set(true);
    let device_path = editor.ktp.device_path.clone();
    let weak = Rc::downgrade(editor);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PRESS A KEY OR WAIT 4 SECONDS TO CLEAR"),
        runner::carry(move || api_system::detect_ev_key(&device_path)).into_loading(),
        Some(Box::new(move |key: String| {
            text.borrow_mut().set_value(&key);
            if let Some(editor) = weak.upgrade() {
                set_device_value(&editor, index, &key, &code);
            }
        })),
    )));
}

/// `loadHotkeysPage`: each hotkey action and its key.
fn load_hotkeys_page(editor: &Rc<Editor>, menu: &Rc<RefCell<MenuComponent>>) {
    let Some(index) = device_index(&editor.devices.borrow(), "hotkeys", 0) else {
        return;
    };
    let device = editor.devices.borrow()[index].clone();

    for key in api_system::get_keyboardtopad_key_values() {
        let xlabel = target_label(&key.name).map_or_else(|| key.value.clone(), str::to_owned);
        let text = value_text(&name_for_input(&device, &key.value));
        let weak = Rc::downgrade(editor);
        let t = text.clone();
        let code = key.value.clone();
        menu.borrow_mut().add_with_label_func(
            &xlabel,
            Some(text),
            Some(Rc::new(move || {
                if let Some(editor) = weak.upgrade() {
                    declare_ev_key_owned(&editor, index, code.clone(), t.clone());
                }
            })),
            false,
        );
    }
}

/// The label of a hotkey action (`targets_labels`), `None` for an
/// unknown one.
pub fn target_label(code: &str) -> Option<&'static str> {
    TARGETS_LABELS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, name)| tr(name))
}

/// `targets_labels`: the hotkey actions Batocera names.
pub const TARGETS_LABELS: &[(&str, &str)] = &[
    ("bezels", n_("OVERLAYS")),
    ("brightness-cycle", n_("BRIGHTNESS CYCLE")),
    ("controlcenter", n_("CONTROL CENTER")),
    ("exit", n_("EXIT")),
    ("pause", n_("PAUSE")),
    ("menu", n_("MENU")),
    ("files", n_("FILES")),
    ("coin", n_("COIN")),
    ("fastforward", n_("FAST FORWARD")),
    ("next_disk", n_("NEXT DISK")),
    ("next_slot", n_("NEXT SLOT")),
    ("previous_slot", n_("PREVIOUS SLOT")),
    ("reset", n_("RESET")),
    ("save_state", n_("SAVE STATE")),
    ("restore_state", n_("RESTORE STATE")),
    ("rewind", n_("REWIND")),
    ("screen_layout", n_("SCREEN LAYOUT")),
    ("screenshot", n_("SCREENSHOT")),
    ("swap_screen", n_("SWAP SCREEN")),
    ("translation", n_("TRANSLATION")),
    ("volumedown", n_("VOLUME DOWN")),
    ("volumeup", n_("VOLUME UP")),
    ("volumemute", n_("VOLUME MUTE")),
    ("recording-start", n_("START RECORDING")),
    ("recording-stop", n_("STOP RECORDING")),
    ("onscreen-keyboard", n_("KEYBOARD TOGGLE")),
];

/// `setDeviceValue(ktp, key, value)`: `key` (a keyboard key, empty to
/// clear) gives `value` on the device at `index`. The key is taken from
/// every other device using it (KEY ASSIGNED TWICE); on the same device a
/// key moved from another input reloads the tab.
fn set_device_value(editor: &Rc<Editor>, index: usize, key: &str, value: &str) {
    let mut need_to_reload = false;
    let mut already_warn = false;

    {
        let mut devices = editor.devices.borrow_mut();

        // clear the key if already set somewhere
        if !key.is_empty() {
            // warn and clear if already used somewhere else
            for (d, device) in devices.iter_mut().enumerate() {
                let same_device = d == index;
                let mut to_erase = Vec::new();
                let mut replaced = Vec::new();
                for (k, dk) in device.keys.iter().enumerate() {
                    // if not the same device but the same key, or same
                    // device and same values
                    if dk.name == key || (dk.value == value && same_device) {
                        if same_device {
                            if dk.value != value {
                                // on the device, the key will be erased by
                                // the new value
                                need_to_reload = true;
                            } else if dk.name != key {
                                // Batocera bug fixed: the input's former
                                // key was kept, so both keys gave the
                                // input once saved while the row showed
                                // the new one
                                replaced.push(k);
                            }
                        } else {
                            // on an other device, remove the key
                            to_erase.push(k);
                        }
                    }
                }
                for &k in replaced.iter().rev() {
                    device.keys.remove(k);
                }
                // remove the duplicated keys
                for &k in to_erase.iter().rev() {
                    device.keys.remove(k);
                    if !already_warn {
                        already_warn = true;
                        window::display_notification_message(
                            &format!("\u{f013}  {}", tr("KEY ASSIGNED TWICE")),
                            1000,
                        );
                    }
                }
            }
        }

        let ktp = &mut devices[index];
        if key.is_empty() {
            // remove the key
            if let Some(n) = ktp.keys.iter().rposition(|k| k.value == value) {
                ktp.keys.remove(n);
            }
        } else {
            // set it
            let mut found = false;
            for k in ktp.keys.iter_mut().filter(|k| k.name == key) {
                k.value = value.to_owned();
                found = true;
            }

            // not found, create a new one
            if !found {
                ktp.keys.push(KeyboardtopadKey {
                    name: key.to_owned(),
                    value: value.to_owned(),
                });
            }
        }
    }

    // reload the tab
    if !key.is_empty() && need_to_reload {
        load_active_page(editor);
    } else if let Some(menu) = editor.menu.upgrade()
        && let Ok(mut m) = menu.try_borrow_mut()
    {
        // `updateSize` (the hotkeys page)
        m.update_size();
    }
}

/// The label a joystick hotkeys or global hotkeys list shows for an
/// action: Batocera's name, or the action itself.
pub fn action_label(code: &str) -> String {
    target_label(code).map_or_else(|| code.to_owned(), str::to_owned)
}

#[cfg(test)]
mod tests;
