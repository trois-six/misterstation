//! The DMD, MULTISCREENS and LED HARDWARE settings of SYSTEM SETTINGS on
//! a Batocera installation (Batocera's `openDmdSettings`,
//! `openMultiScreensSettings` and the LED rows of `openSystemSettings`,
//! `BATOCERA` build).
//!
//! * DMD: the DMD server (`batocera-services` `dmd_real` /
//!   `dmd_simulator`, the old one disabled and stopped, the new one
//!   enabled and started), the matrix format (`dmd.format`) and the ZeDMD
//!   brightness (`dmd.zedmd.brightness`, restarting the server).
//! * MULTISCREENS: the backglass screen's theme (`backglass.theme`,
//!   `batocera-backglass restart`), output, mode and rotation
//!   (`global.videooutput2`, `es.resolution2`, `display.rotate2`) and the
//!   DMD screen's (`global.videooutput3`, `es.resolution3`,
//!   `display.rotate3`); a change needs a restart (quitting with
//!   `--exit-on-reboot-required`, without the toast, as Batocera).
//! * LED HARDWARE (when `/sys/class/leds` has a colour LED): ENABLE LED,
//!   RED, GREEN, BLUE (applied while the sliders move, `led.colour`) and
//!   LED BRIGHTNESS (`led.brightness`).
//!
//! Cost: the DMD menu asks `batocera-services list`, MULTISCREENS
//! `batocera-config lsoutputs` twice and `batocera-resolution` per screen
//! when they open; SYSTEM SETTINGS lists `/sys/class/leds` once (the LED
//! type is then kept).

use std::cell::Cell;
use std::rc::Rc;

use super::super::super::gui_settings::GuiSettings;
use super::super::*;
use super::{LiveSlider, create_video_resolution_mode_option_list, option_list};
use crate::app::api_system::{self, ScriptId};

/// `openDmdSettings`.
pub(super) fn open_dmd_settings() {
    let mut s = GuiSettings::new(tr("DMD"));

    // server
    let mut current_server = String::new();
    for service in api_system::get_services() {
        if service.enabled {
            if service.name == "dmd_real" {
                current_server = "dmd_real".to_owned();
            }
            if service.name == "dmd_simulator" {
                current_server = "dmd_simulator".to_owned();
            }
        }
    }
    let server = option_list(
        tr("SERVER"),
        &[
            (tr("DISABLED"), ""),
            (tr("DMDSERVER (for real dmd)"), "dmd_real"),
            (tr("SIMULATOR (for web dmd)"), "dmd_simulator"),
        ],
        &current_server,
    );
    s.add_with_description(
        tr("SERVER"),
        tr("dmd server"),
        Some(server.clone()),
        None,
        false,
        false,
    );

    // format
    let current_format = system_conf::get("dmd.format");
    let format = option_list(
        tr("FORMAT"),
        &[(tr("AUTO"), ""), ("SD", "sd"), ("HD", "hd")],
        &current_format,
    );
    s.add_with_description(
        tr("FORMAT"),
        tr("dmd matrix size"),
        Some(format.clone()),
        None,
        false,
        false,
    );

    s.add_group("ZEDMD");

    // zedmd.brightness
    let current_brightness = system_conf::get("dmd.zedmd.brightness");
    let levels: Vec<String> = (0..=15).map(|i| i.to_string()).collect();
    let mut values: Vec<(&str, &str)> = vec![(tr("AUTO"), "")];
    values.extend(levels.iter().map(|l| (l.as_str(), l.as_str())));
    let brightness = option_list(tr("BRIGHTNESS"), &values, &current_brightness);
    s.add_with_label(tr("BRIGHTNESS"), brightness.clone());

    s.add_save_func(move || {
        let mut need_restart = false;
        let mut need_save = false;

        let selected_format = format.borrow().get_selected();
        if current_format != selected_format {
            system_conf::set("dmd.format", &selected_format);
            need_save = true;
        }
        let selected_brightness = brightness.borrow().get_selected();
        if current_brightness != selected_brightness {
            system_conf::set("dmd.zedmd.brightness", &selected_brightness);
            need_restart = true;
            need_save = true;
        }
        let selected_server = server.borrow().get_selected();
        if selected_server != current_server {
            need_restart = true;
        }

        if need_save {
            system_conf::save();
        }

        if need_restart {
            // stop the existing server
            let stopped = !current_server.is_empty();
            if stopped {
                api_system::enable_service(&current_server, false);
            }
            // start the new server
            let started = !selected_server.is_empty();
            if started {
                api_system::enable_service(&selected_server, true);
            }

            let message = match (stopped, started) {
                (true, false) => Some(tr("DMDSERVER stopped")),
                (true, true) => Some(tr("DMDSERVER restarted")),
                (false, true) => Some(tr("DMDSERVER started")),
                (false, false) => None,
            };
            if let Some(message) = message {
                window::display_notification_message(&format!("\u{F011}  {message}"), -1);
            }
        }
    });

    window::push_gui(gui_component::make(s));
}

/// `openMultiScreensSettings`.
pub(super) fn open_multiscreens_settings() {
    let mut s = GuiSettings::new(tr("MULTISCREENS"));
    let exit_reboot = Rc::new(Cell::new(false));

    s.add_group(tr("BACKGLASS / INFORMATION SCREEN"));

    // video device2
    let available2 = api_system::get_available_video_output_devices();
    if !available2.is_empty() {
        if api_system::is_scripting_supported(ScriptId::Backglass) {
            // theme
            let mut themes = api_system::backglass_themes();
            themes.sort_by_key(|t| t.to_lowercase());
            let selected_theme = system_conf::get("backglass.theme");
            let theme = OptionListComponent::<String>::new(tr("THEME"), false);
            {
                let mut t = theme.borrow_mut();
                t.add(
                    tr("AUTO"),
                    "auto".to_owned(),
                    selected_theme.is_empty() || selected_theme == "auto",
                );
                for name in &themes {
                    t.add(name, name.clone(), *name == selected_theme);
                }
            }
            s.add_with_label(tr("THEME"), theme.clone());
            s.add_save_func(move || {
                let old_theme = system_conf::get("backglass.theme");
                let selected = theme.borrow().get_selected();
                if old_theme != selected {
                    system_conf::set("backglass.theme", &selected);
                    system_conf::save();
                    api_system::restart_backglass();
                }
            });
        }

        add_screen_rows(&mut s, &available2, "2", true, &exit_reboot);
    }

    s.add_group(tr("DMD SCREEN"));

    // video device3
    let available3 = api_system::get_available_video_output_devices();
    if !available3.is_empty() {
        add_screen_rows(&mut s, &available3, "3", false, &exit_reboot);
    }

    // onFinalize: only quitting with --exit-on-reboot-required
    s.add_save_func(move || {
        if exit_reboot.take() && settings::get_bool("ExitOnRebootRequired") {
            quit_es(QuitMode::Quit);
        }
    });

    window::push_gui(gui_component::make(s));
}

/// VIDEO OUTPUT, VIDEO MODE and SCREEN ROTATION of screen `n` (2 or 3):
/// the outputs but the first screen's, the current one kept when not
/// listed (but `none` for the second screen, which offers NONE).
fn add_screen_rows(
    s: &mut GuiSettings,
    available: &[String],
    n: &'static str,
    with_none: bool,
    exit_reboot: &Rc<Cell<bool>>,
) {
    let output_key = format!("global.videooutput{n}");
    let mut current_device = system_conf::get(&output_key);
    let first_device = system_conf::get("global.videooutput");
    if current_device.is_empty() {
        current_device = "auto".to_owned();
    }

    let options = OptionListComponent::<String>::new(tr("VIDEO OUTPUT"), false);
    {
        let mut o = options.borrow_mut();
        let mut found = false;
        for it in available {
            if first_device == *it {
                continue; // ignore the device of the first screen
            }
            o.add(it, it.clone(), current_device == *it);
            if current_device == *it {
                found = true;
            }
        }
        if !found && (!with_none || current_device != "none") {
            o.add(&current_device, current_device.clone(), true);
        }
        if with_none {
            // add the none value
            o.add(tr("NONE"), "none".to_owned(), current_device == "none");
        }
    }
    s.add_with_label(tr("VIDEO OUTPUT"), options.clone());
    let initial_device = options.borrow().get_selected();
    let er = exit_reboot.clone();
    let opts = options.clone();
    s.add_save_func(move || {
        let selected = opts.borrow().get_selected();
        if selected != initial_device {
            system_conf::set(&output_key, &selected);
            system_conf::save();
            er.set(true);
        }
    });

    // video resolution
    if api_system::is_scripting_supported(ScriptId::Resolution) {
        let selected_output = options.borrow().get_selected();
        let output = if selected_output == "auto" {
            "none".to_owned()
        } else {
            selected_output
        };
        let option = format!("resolution{n}");
        let video_mode = create_video_resolution_mode_option_list("es", &option, &output);
        s.add_with_description(
            tr("VIDEO MODE"),
            tr("Sets the display's resolution."),
            Some(video_mode.clone()),
            None,
            false,
            false,
        );
        let initial = video_mode.borrow().get_selected();
        let er = exit_reboot.clone();
        s.add_save_func(move || {
            let selected = video_mode.borrow().get_selected();
            if selected != initial {
                system_conf::set(&format!("es.{option}"), &selected);
                system_conf::save();
                er.set(true);
            }
        });
    }

    // video rotation
    let rotate_key = format!("display.rotate{n}");
    let mut selected_rotation = system_conf::get(&rotate_key);
    if selected_rotation.is_empty() {
        selected_rotation = "auto".to_owned();
    }
    let rotation = option_list(
        tr("ROTATION"),
        &[
            (tr("AUTO"), "auto"),
            (tr("0 DEGREES"), "0"),
            (tr("90 DEGREES"), "1"),
            (tr("180 DEGREES"), "2"),
            (tr("270 DEGREES"), "3"),
        ],
        &selected_rotation,
    );
    s.add_with_label(tr("SCREEN ROTATION"), rotation.clone());
    let initial = rotation.borrow().get_selected();
    let er = exit_reboot.clone();
    s.add_save_func(move || {
        let selected = rotation.borrow().get_selected();
        if selected != initial {
            system_conf::set(&rotate_key, &selected);
            system_conf::save();
            er.set(true);
        }
    });
}

/// LED HARDWARE (a colour LED) and LED BRIGHTNESS.
pub(super) fn add_led_rows(s: &mut GuiSettings) {
    if let Some((mut red, mut green, mut blue)) = api_system::get_led() {
        s.add_group(tr("LED HARDWARE"));

        let enabled = gui_component::make(SwitchComponent::new(false));
        enabled.borrow_mut().set_state(api_system::is_led_enabled());
        s.add_with_label(tr("ENABLE LED"), enabled.clone());

        let mut colour = system_conf::get("led.colour");
        if colour.is_empty() {
            colour = "255 0 165".to_owned();
        }
        // ss >> red >> green >> blue: the values read until one fails
        let mut words = colour.split_whitespace().map(|w| w.parse::<i32>());
        for value in [&mut red, &mut green, &mut blue] {
            match words.next() {
                Some(Ok(v)) => *value = v,
                _ => break,
            }
        }

        let sliders: Rc<[Rc<RefCell<SliderComponent>>; 3]> = Rc::new(std::array::from_fn(|_| {
            gui_component::make(SliderComponent::new(0.0, 255.0, 1.0, ""))
        }));
        for (i, (label, value)) in [(tr("RED"), red), (tr("GREEN"), green), (tr("BLUE"), blue)]
            .into_iter()
            .enumerate()
        {
            sliders[i].borrow_mut().set_value(value as f32);
            let all = sliders.clone();
            let live = LiveSlider::new(sliders[i].clone(), move |_| {
                let [r, g, b] = [0, 1, 2].map(|j| all[j].borrow().get_value() as i32);
                api_system::set_led_colours(r, g, b);
                system_conf::set("led.colour", &format!("{r} {g} {b}"));
            });
            s.add_with_label(label, gui_component::make(live));
        }

        s.add_save_func(move || {
            let state = enabled.borrow().get_state();
            if state != (system_conf::get("led.enabled") != "0") {
                api_system::set_led_enabled(state);
            }
        });
    }

    // LED brightness
    if let Some(led_brightness) = api_system::get_led_brightness() {
        let slider = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
        slider.borrow_mut().set_value(led_brightness as f32);
        let live = LiveSlider::new(slider, |value| {
            let value = math::round(value) as i32;
            api_system::set_led_brightness(value);
            system_conf::set("led.brightness", &value.to_string());
        });
        s.add_with_label(tr("LED BRIGHTNESS"), gui_component::make(live));
    }
}
