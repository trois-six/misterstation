//! SYSTEM SETTINGS of a Batocera installation (Batocera's
//! `openSystemSettings`, `BATOCERA` build) and its submenus: SERVICES,
//! SECURITY and FRONTEND DEVELOPER OPTIONS (`openDeveloperSettings`).
//! The hardware rows go through Batocera's scripts (`batocera-keyboard`,
//! `batocera-timezone`, `batocera-config`, `batocera-resolution`,
//! `batocera-audio`, `batocera-overclock`, `batocera-services`), the
//! values to `batocera.conf`.

use std::cell::Cell;
use std::rc::Rc;

use super::super::super::gui_settings::{self, GuiSettings};
use super::super::super::menu_stubs::{self, MenuFlagsRef};
use super::super::*;
use super::{create_video_resolution_mode_option_list, open_system_informations};
use crate::app::api_system::{self, ScriptId};
use crate::core::components::menu_theme::menu_text;

/// `openSystemSettings`.
pub(in super::super) fn open_system_settings() {
    open_system_settings_at(false);
}

/// [`open_system_settings`], the cursor on LED MODE when `led_mode`.
pub(super) fn open_system_settings_at(led_mode: bool) {
    let mut s = GuiSettings::new(tr("SYSTEM SETTINGS"));
    let flags = MenuFlagsRef::default();
    let reload_menu = Rc::new(Cell::new(false));
    let is_full_ui = ui_mode_controller::is_ui_mode_full();

    s.add_group(tr("SYSTEM"));

    // System informations
    s.add_entry(
        tr("INFORMATION"),
        true,
        Some(Rc::new(open_system_informations)),
        false,
        false,
    );

    // LANGUAGE (REGION): the new language applies at once (the catalog,
    // and the main menu rebuilt by `reload_menu`) where Batocera asks for
    // a restart
    let (f, menu) = (flags.clone(), reload_menu.clone());
    add_language_row(&mut s, move || {
        f.reload_all.set(true);
        menu.set(true);
    });
    add_keyboard_rows(&mut s, &flags);

    // Timezone
    if api_system::is_scripting_supported(ScriptId::Timezones) {
        let available = api_system::get_timezones();
        if !available.is_empty() {
            let mut current = api_system::get_current_timezone();
            if current.is_empty() || !available.contains(&current) {
                current = "Europe/Paris".to_owned();
            }
            let tz_choices = OptionListComponent::<String>::new(tr("SELECT YOUR TIME ZONE"), false);
            for tz in &available {
                tz_choices.borrow_mut().add(
                    tr(&string_util::to_upper(tz)),
                    tz.clone(),
                    current == *tz,
                );
            }
            s.add_with_label(tr("TIME ZONE"), tz_choices.clone());
            s.add_save_func(move || {
                let selected = tz_choices.borrow().get_selected();
                if system_conf::set("system.timezone", &selected) {
                    api_system::set_timezone(&selected);
                }
            });
        }
    }

    // Clock time format (14:42 or 2:42 pm)
    s.add_switch(
        tr("SHOW CLOCK IN 12-HOUR FORMAT"),
        "",
        "ClockMode12",
        true,
        Some(Rc::new(crate::core::components::window_overlays::refresh)),
    );

    // power saver
    let power_saver_list = super::option_list(
        tr("POWER SAVING MODE"),
        &[
            (tr("DISABLED"), "disabled"),
            (tr("DEFAULT"), "default"),
            (tr("ENHANCED"), "enhanced"),
            (tr("INSTANT"), "instant"),
        ],
        &settings::get_string("PowerSaverMode"),
    );
    s.add_with_description(
        tr("POWER SAVING MODE"),
        tr("Reduces power consumption when idle (useful for handhelds)."),
        Some(power_saver_list.clone()),
        None,
        false,
        true,
    );
    s.add_save_func(move || {
        let selected = power_saver_list.borrow().get_selected();
        if settings::get_string("PowerSaverMode") != "instant" && selected == "instant" {
            settings::set_bool("EnableSounds", false);
        }
        settings::set_string("PowerSaverMode", &selected);
        power_saver::init();
    });

    // tts (Batocera hides it without its speech library; espeak is looked
    // for when the reader is turned on)
    menu_stubs::accessibility_rows(&mut s, &flags);

    crate::app::guis::gui_romm_settings::add_enable_switch(&mut s, super::super::reopen_main_menu);

    add_ui_mode_row(&mut s);

    s.add_group(tr("HARDWARE"));

    add_brightness_rows(&mut s);
    add_battery_charge_row(&mut s);
    add_video_rows(&mut s, &flags);
    add_audio_rows(&mut s);
    add_screen_rows(&mut s, &flags);
    add_overclock_row(&mut s, &flags);

    s.add_entry(
        tr("DMD"),
        true,
        Some(Rc::new(super::hardware::open_dmd_settings)),
        false,
        false,
    );
    s.add_entry(
        tr("MULTISCREENS"),
        true,
        Some(Rc::new(super::hardware::open_multiscreens_settings)),
        false,
        false,
    );
    super::led::add_led_rows(&mut s, led_mode);

    s.add_group(tr("STORAGE"));
    add_storage_rows(&mut s, &flags);

    s.add_group(tr("ADVANCED"));

    if is_full_ui && api_system::is_scripting_supported(ScriptId::Services) {
        // Services
        s.add_entry(
            tr("SERVICES"),
            true,
            Some(Rc::new(open_services_settings)),
            false,
            false,
        );
    }

    // Security
    let f = flags.clone();
    s.add_entry(
        tr("SECURITY"),
        true,
        Some(Rc::new(move || open_security_settings(f.clone()))),
        false,
        false,
    );

    // Developer options
    if is_full_ui {
        s.add_entry(
            tr("FRONTEND DEVELOPER OPTIONS"),
            true,
            Some(Rc::new(open_developer_settings)),
            false,
            false,
        );
    }

    // onFinalize: quitting or the REBOOT REQUIRED toast, then the main
    // menu rebuilt in the new language
    add_finalizer(&mut s, flags);
    s.add_save_func(move || {
        if reload_menu.take() {
            window::defer(reopen_main_menu);
        }
    });

    window::push_gui(gui_component::make(s));
}

/// KEYBOARD LAYOUT and KEYBOARD VARIANT (`batocera-keyboard`).
fn add_keyboard_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    let mut cur_layout = system_conf::get("system.kblayout");
    if cur_layout.is_empty() {
        cur_layout = "us".to_owned();
    }
    let mut cur_variant = system_conf::get("system.kbvariant");
    if cur_variant.is_empty() {
        cur_variant = "none".to_owned();
    }

    let keyboard_layout = OptionListComponent::<String>::new(tr("KEYBOARD LAYOUT"), false);
    let keyboard_variant = OptionListComponent::<String>::new(tr("KEYBOARD VARIANT"), false);

    // Populate Layouts
    let layouts = api_system::get_script_output("/usr/bin/batocera-keyboard list-layouts");
    {
        let mut list = keyboard_layout.borrow_mut();
        let mut layout_found = false;
        for (code, name) in &layouts {
            let selected = *code == cur_layout;
            layout_found |= selected;
            list.add(name, code.clone(), selected);
        }
        if !layout_found {
            list.add(&cur_layout, cur_layout.clone(), true);
        }
    }

    // Populate Variants
    {
        let mut list = keyboard_variant.borrow_mut();
        let none_selected = cur_variant == "none";
        list.add(tr("NONE"), "none".to_owned(), none_selected);
        let variants = api_system::get_script_output(&format!(
            "/usr/bin/batocera-keyboard list-variants {}",
            api_system::shell_quote(&cur_layout)
        ));
        let mut variant_found = false;
        for (code, name) in &variants {
            let selected = *code == cur_variant;
            variant_found |= selected;
            list.add(name, code.clone(), selected);
        }
        if !variant_found && !none_selected {
            list.select_first_item();
        }
    }

    // Callback for layout change: the new layout's variants
    let variant = Rc::downgrade(&keyboard_variant);
    keyboard_layout
        .borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |new_layout: &String| {
            let Some(variant) = variant.upgrade() else {
                return;
            };
            let variants = api_system::get_script_output(&format!(
                "/usr/bin/batocera-keyboard list-variants {}",
                api_system::shell_quote(new_layout)
            ));
            let mut list = variant.borrow_mut();
            list.clear();
            list.add(tr("NONE"), "none".to_owned(), true);
            for (code, name) in &variants {
                list.add(name, code.clone(), false);
            }
            list.select_first_item();
        })));

    let help = tr(
        "Select the physical keyboard layout. A reboot may be required for changes to take full effect.",
    );
    s.add_with_description(
        tr("KEYBOARD LAYOUT"),
        help,
        Some(keyboard_layout.clone()),
        None,
        false,
        true,
    );
    s.add_with_description(
        tr("KEYBOARD VARIANT"),
        help,
        Some(keyboard_variant.clone()),
        None,
        false,
        true,
    );

    let f = flags.clone();
    s.add_save_func(move || {
        let layout = keyboard_layout.borrow().get_selected();
        let variant = keyboard_variant.borrow().get_selected();
        if (layout != cur_layout || variant != cur_variant)
            && api_system::set_keyboard(&layout, &variant)
        {
            system_conf::set("system.kblayout", &layout);
            system_conf::set("system.kbvariant", &variant);
            // Trigger the standard "Reboot Required" notification on menu exit
            f.reboot.set(true);
        }
    });
}

/// USER INTERFACE MODE, with Batocera's warning before a restricted mode.
fn add_ui_mode_row(s: &mut GuiSettings) {
    let ui_mode_selection = OptionListComponent::<String>::new(tr("USER INTERFACE MODE"), false);
    let current = settings::get_string("UIMode");
    for it in ui_mode_controller::get_ui_modes() {
        ui_mode_selection
            .borrow_mut()
            .add(tr(&it), it.clone(), current == it);
    }
    s.add_with_description(
        tr("USER INTERFACE MODE"),
        tr("Lock down certain config menus for use with guest users/kids."),
        Some(ui_mode_selection.clone()),
        None,
        false,
        true,
    );
    s.add_save_func(move || {
        let selected_mode = ui_mode_selection.borrow().get_selected();
        if selected_mode == current {
            return;
        }
        if selected_mode == "Basic" || selected_mode == "Full" {
            settings::set_string("UIMode", &selected_mode);
            return;
        }
        let mut msg = tr(
            "You are changing the user interface to a restricted mode:\nThis will hide most menu options to prevent changes to the system.\nTo unlock and return to the full user interface, enter this code:",
        )
        .to_owned();
        msg.push('\n');
        confirm_restricted_ui_mode(msg, selected_mode, "user interface mode");
    });
}

/// BRIGHTNESS (one slider per backlight, `display.brightness[<n>]`): the
/// backlight follows the slider; then SHOW OVERLAY WHEN BRIGHTNESS CHANGES
/// (`BrightnessPopup`, upstream 7f5010e5). Also plain ES mode's SYSTEM
/// SETTINGS.
pub(crate) fn add_brightness_rows(s: &mut GuiSettings) {
    let devices = api_system::get_brightness();
    let any = !devices.is_empty();
    for (i, device) in devices.into_iter().enumerate() {
        let n = i + 1;
        let slider = gui_component::make(SliderComponent::new(1.0, 100.0, 1.0, "%"));
        slider.borrow_mut().set_value(device.value as f32);
        let live = LiveSlider::new(slider, move |value| {
            let mut new = device.clone();
            new.value = math::round(value) as i32;
            api_system::set_brightness(&new);
            let key = if n > 1 {
                format!("display.brightness{n}")
            } else {
                "display.brightness".to_owned()
            };
            system_conf::set(&key, &new.value.to_string());
        });
        let label = if n > 1 {
            format!("{} {n}", tr("BRIGHTNESS"))
        } else {
            tr("BRIGHTNESS").to_owned()
        };
        s.add_with_label(&label, gui_component::make(live));
    }
    if any {
        s.add_switch(
            tr("SHOW OVERLAY WHEN BRIGHTNESS CHANGES"),
            "",
            "BrightnessPopup",
            true,
            Some(Rc::new(crate::core::components::window_overlays::refresh)),
        );
    }
}

/// BATTERY CHARGING (upstream c3743ce9): AUTO then the modes
/// `batocera-battery-charge` offers, stored in `system.battery.chargemode`
/// (AUTO: empty) and applied by the script when changed. No row without
/// a mode (no script, no battery with charge modes).
fn add_battery_charge_row(s: &mut GuiSettings) {
    let modes = api_system::get_battery_charge_modes();
    if modes.is_empty() {
        return;
    }
    let selected = match system_conf::get("system.battery.chargemode") {
        mode if mode.is_empty() => "auto".to_owned(),
        mode => mode,
    };
    let options = OptionListComponent::<String>::new(tr("BATTERY CHARGING"), false);
    {
        let mut list = options.borrow_mut();
        list.add(tr("AUTO"), "auto".to_owned(), selected == "auto");
        for mode in &modes {
            let label = match mode.as_str() {
                "fast" => tr("FAST"),
                "standard" => tr("STANDARD"),
                "longlife" => tr("LONG LIFE"),
                _ => continue,
            };
            list.add(label, mode.clone(), selected == *mode);
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }
    s.add_with_description(
        tr("BATTERY CHARGING"),
        tr("Long life charges to about 80% to slow battery wear."),
        Some(options.clone()),
        None,
        false,
        true,
    );
    let initial = options.borrow().get_selected();
    s.add_save_func(move || {
        let mode = options.borrow().get_selected();
        if mode != initial {
            system_conf::set(
                "system.battery.chargemode",
                if mode == "auto" { "" } else { &mode },
            );
            api_system::set_battery_charge_mode(&mode);
        }
    });
}

/// GRAPHICS CARD (upstream 93fd6a49), with more than one card: AUTO then
/// each card of `batocera-resolution listGpus` (`<id> <name>`), stored
/// in `display.gpu` (AUTO: empty); a change needs a restart.
fn add_gpu_row(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    let gpus = api_system::get_gpus();
    if gpus.len() <= 1 {
        return;
    }
    let selected = system_conf::get("display.gpu");
    let options = OptionListComponent::<String>::new(tr("GRAPHICS CARD"), false);
    {
        let mut list = options.borrow_mut();
        list.add(tr("AUTO"), String::new(), selected.is_empty());
        for gpu in &gpus {
            if let Some((id, name)) = gpu.split_once(' ') {
                list.add(name, id.to_owned(), selected == id);
            }
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }
    s.add_with_description(
        tr("GRAPHICS CARD"),
        tr("The card that MiSTerStation and games render on. The screen stays on the card it is plugged into."),
        Some(options.clone()),
        None,
        false,
        true,
    );
    let initial = options.borrow().get_selected();
    let f = flags.clone();
    s.add_save_func(move || {
        let gpu = options.borrow().get_selected();
        if gpu != initial {
            system_conf::set("display.gpu", &gpu);
            f.reboot.set(true);
        }
    });
}

/// VIDEO OUTPUT (`batocera-config lsoutputs`, `global.videooutput`) and
/// VIDEO MODE (`batocera-resolution`, `es.resolution`).
fn add_video_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    // video device
    let available = api_system::get_available_video_output_devices();
    if !available.is_empty() {
        let mut current = system_conf::get("global.videooutput");
        if current.is_empty() {
            current = "auto".to_owned();
        }
        let options = OptionListComponent::<String>::new(tr("VIDEO OUTPUT"), false);
        {
            let mut list = options.borrow_mut();
            for it in &available {
                list.add(it, it.clone(), current == *it);
            }
            if !available.contains(&current) {
                list.add(&current, current.clone(), true);
            }
        }
        s.add_with_label(tr("VIDEO OUTPUT"), options.clone());
        let f = flags.clone();
        super::save_conf_on_change(s, options, "global.videooutput".to_owned(), move || {
            f.exit_reboot.set(true)
        });
    }

    // es resolution
    if api_system::is_scripting_supported(ScriptId::Resolution) {
        let video_mode = create_video_resolution_mode_option_list("es", "resolution", "");
        s.add_with_description(
            tr("VIDEO MODE"),
            tr("Sets the display's resolution for emulationstation."),
            Some(video_mode.clone()),
            None,
            false,
            true,
        );
        s.add_save_func(move || {
            system_conf::set("es.resolution", &video_mode.borrow().get_selected());
        });
    }
}

/// An audio output or profile line (`<id>\t<name...>`): its id and the
/// name shown. `skip_bluez`: a profile whose first name word holds
/// `bluez_card` shows the words after it.
pub(super) fn audio_entry(line: &str, profile: bool) -> (String, String) {
    let tokens: Vec<&str> = line.split('\t').filter(|t| !t.is_empty()).collect();
    let Some(first) = tokens.first() else {
        return (line.to_owned(), line.to_owned());
    };
    if tokens.len() < 2 {
        return ((*first).to_owned(), line.to_owned());
    }
    let words = if profile && tokens[1].contains("bluez_card") {
        &tokens[2..]
    } else {
        &tokens[1..]
    };
    // Batocera quirk kept: the output's words after the second are joined
    // without separator after the first
    let name = if profile {
        words.join(" ")
    } else {
        let mut name = String::new();
        for (i, w) in words.iter().enumerate() {
            if i > 1 {
                name.push(' ');
            }
            name.push_str(w);
        }
        name
    };
    ((*first).to_owned(), name)
}

/// AUDIO OUTPUT and AUDIO PROFILE (`batocera-audio`).
fn add_audio_rows(s: &mut GuiSettings) {
    if !api_system::is_scripting_supported(ScriptId::AudioDevice) {
        return;
    }

    let available = api_system::get_available_audio_output_devices();
    if !available.is_empty() {
        // audio device
        let mut selected = api_system::get_current_audio_output_device();
        if selected.is_empty() {
            selected = "auto".to_owned();
        }
        let options = OptionListComponent::<String>::new(tr("AUDIO OUTPUT"), false);
        {
            let mut list = options.borrow_mut();
            let mut found = false;
            for line in &available {
                let (id, name) = audio_entry(line, false);
                found |= id == selected;
                list.add(&name, id.clone(), id == selected);
            }
            if !found {
                list.add(&selected, selected.clone(), true);
            }
        }
        s.add_with_label(tr("AUDIO OUTPUT"), options.clone());
        s.add_save_func(move || {
            let chosen = options.borrow().get_selected();
            if chosen != selected {
                system_conf::set("audio.device", &chosen);
                api_system::set_audio_output_device(&chosen);
            }
            system_conf::save();
        });
    }

    // audio profile
    let profiles = api_system::get_available_audio_output_profiles();
    if !profiles.is_empty() {
        let mut selected = api_system::get_current_audio_output_profile();
        if selected.is_empty() {
            selected = "auto".to_owned();
        }
        let options = OptionListComponent::<String>::new(tr("AUDIO PROFILE"), false);
        {
            let mut list = options.borrow_mut();
            let mut found = false;
            for line in &profiles {
                let (id, name) = audio_entry(line, true);
                found |= id == selected;
                list.add(&name, id.clone(), id == selected);
            }
            if !found {
                list.add(&selected, selected.clone(), true);
            }
        }
        s.add_with_description(
            tr("AUDIO PROFILE"),
            tr("Available options can change depending on current audio output."),
            Some(options.clone()),
            None,
            false,
            true,
        );
        s.add_save_func(move || {
            let chosen = options.borrow().get_selected();
            if chosen != selected {
                system_conf::set("audio.profile", &chosen);
                api_system::set_audio_output_profile(&chosen);
            }
            system_conf::save();
        });
    }
}

/// SCREEN ROTATION (`display.rotate`) and SPLASH SETTING
/// (`splash.screen.enabled`, `splash.screen.sound`).
fn add_screen_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    // video rotation. Port bug fixed: a `display.rotate` that is not one
    // of the choices (shown as AUTO) was saved as `auto`, with REBOOT
    // REQUIRED, at every close; the choice shown is the reference, as on
    // the other screens
    let f = flags.clone();
    super::add_rotation_row(
        s,
        tr("SCREEN ROTATION"),
        "display.rotate".to_owned(),
        move || f.exit_reboot.set(true),
    );

    // splash
    let enabled = system_conf::get("splash.screen.enabled");
    let sound = system_conf::get("splash.screen.sound");
    let splash = match enabled.as_str() {
        "1" if sound == "0" => "silentsplash",
        "1" => "splash",
        "0" => "nosplash",
        _ => "auto",
    };
    let splash_list = super::option_list(
        tr("BOOT SPLASH"),
        &[
            (tr("AUTO"), "auto"),
            (tr("DEFAULT VIDEO/USER SET SPLASH"), "splash"),
            (tr("SILENT VIDEO/USER SET SPLASH"), "silentsplash"),
            (tr("BATOCERA SPLASH IMAGE"), "nosplash"),
        ],
        splash,
    );
    s.add_with_label(tr("SPLASH SETTING"), splash_list.clone());
    s.add_save_func(move || {
        let selected = splash_list.borrow().get_selected();
        if selected == splash {
            return;
        }
        match selected.as_str() {
            "auto" => {
                system_conf::set("splash.screen.enabled", "");
            }
            "nosplash" => {
                system_conf::set("splash.screen.enabled", "0");
            }
            _ => {
                system_conf::set("splash.screen.enabled", "1");
                system_conf::set(
                    "splash.screen.sound",
                    if selected == "silentsplash" { "0" } else { "1" },
                );
            }
        }
        system_conf::save();
    });
}

/// OVERCLOCK (`batocera-overclock`; the `Overclock` setting).
fn add_overclock_row(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    if !api_system::is_scripting_supported(ScriptId::Overclock) {
        return;
    }
    let mut current = settings::get_string("Overclock");
    if current.is_empty() {
        current = "none".to_owned();
    }
    let choice = OptionListComponent::<String>::new(tr("OVERCLOCK"), false);
    {
        let mut list = choice.borrow_mut();
        let mut is_one_set = false;
        for line in api_system::get_available_overclocking() {
            let tokens: Vec<&str> = line.split(' ').filter(|t| !t.is_empty()).collect();
            if tokens.len() < 2 {
                continue;
            }
            let mut name = tokens[1..].join(" ");
            let is_set = current == tokens[0];
            is_one_set |= is_set;
            if name == "NONE" || name == "none" {
                name = tr("NONE").to_owned();
            }
            list.add(&name, tokens[0].to_owned(), is_set);
        }
        if !is_one_set {
            if current == "none" {
                list.add(tr("NONE"), current.clone(), true);
            } else {
                list.add(&current, current.clone(), true);
            }
        }
    }
    s.add_with_label(tr("OVERCLOCK"), choice.clone());
    let f = flags.clone();
    s.add_save_func(move || {
        let selected = choice.borrow().get_selected();
        if selected != current && settings::get_string("Overclock") != selected {
            settings::set_string("Overclock", &selected);
            api_system::set_overclock(&selected);
            f.reboot.set(true);
        }
    });
}

/// A `batocera-config storage list` line as a choice: `DEV <id> <name...>`
/// shows the name and keeps the line; `<id> <name...>` shows the
/// (translated) name and keeps the id; a single word is both.
pub(super) fn storage_entry(line: &str) -> Option<(String, String, String)> {
    let tokens: Vec<&str> = line.split(' ').filter(|t| !t.is_empty()).collect();
    if line.starts_with("DEV") {
        if tokens.len() < 3 {
            return None;
        }
        // name, value, the id `getCurrentStorage` answers
        return Some((
            tokens[2..].join(" "),
            line.to_owned(),
            format!("DEV {}", tokens[1]),
        ));
    }
    if tokens.len() == 1 {
        return Some((line.to_owned(), line.to_owned(), line.to_owned()));
    }
    let name = tokens[1..].join(" ");
    Some((
        tr(&name).to_owned(),
        tokens[0].to_owned(),
        tokens[0].to_owned(),
    ))
}

/// STORAGE DEVICE (`batocera-config storage`), BACKUP USER DATA, INSTALL
/// ON A NEW DISK, EJECT AN EXTRA DISK and EXTRA DRIVE FILESYSTEM TYPE
/// (`system.external_disk_format`).
fn add_storage_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    // Storage device
    let available = api_system::get_available_storage_devices();
    if !available.is_empty() {
        let selected = api_system::get_current_storage();
        let options = OptionListComponent::<String>::new(tr("STORAGE DEVICE"), false);
        for line in &available {
            if let Some((name, value, id)) = storage_entry(line) {
                options.borrow_mut().add(&name, value, selected == id);
            }
        }
        // Batocera bug fixed: with the current storage missing from the
        // list, Batocera's `changed()` was always true and every close of
        // the menu set the storage again and asked for a reboot; the
        // choice shown when the menu opened is the reference
        let shown = options.borrow().names().next().is_some();
        if shown {
            let initial = options.borrow().get_selected();
            s.add_with_label(tr("STORAGE DEVICE"), options.clone());
            let f = flags.clone();
            s.add_save_func(move || {
                let chosen = options.borrow().get_selected();
                if chosen != initial {
                    api_system::set_storage(&chosen);
                    f.reboot.set(true);
                }
            });
        }
    }

    // backup
    if api_system::is_scripting_supported(ScriptId::Backup) {
        s.add_entry(
            tr("BACKUP USER DATA"),
            true,
            Some(Rc::new(super::disks::open_backup_start)),
            false,
            false,
        );
    }

    if api_system::is_scripting_supported(ScriptId::Install) {
        s.add_entry(
            tr("INSTALL ON A NEW DISK"),
            true,
            Some(Rc::new(super::disks::open_install_start)),
            false,
            false,
        );
    }

    s.add_entry(
        tr("EJECT AN EXTRA DISK"),
        true,
        Some(Rc::new(super::disks::open_unmount_drive_settings)),
        false,
        false,
    );

    // Load saved preference (default to btrfs)
    let mut selected_format = system_conf::get("system.external_disk_format");
    if selected_format.is_empty() {
        selected_format = "btrfs".to_owned();
    }
    let mut fs_types = api_system::get_format_file_systems();
    if fs_types.is_empty() {
        fs_types = ["ext4", "btrfs", "exfat"].map(str::to_owned).to_vec();
    }
    let values: Vec<(String, &str)> = fs_types
        .iter()
        .map(|f| (string_util::to_upper(f), f.as_str()))
        .collect();
    let values: Vec<(&str, &str)> = values.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    let disk_format =
        super::option_list(tr("EXTRA DRIVE FILESYSTEM TYPE"), &values, &selected_format);
    s.add_with_label(tr("EXTRA DRIVE FILESYSTEM TYPE"), disk_format.clone());
    super::save_conf_on_change(
        s,
        disk_format,
        "system.external_disk_format".to_owned(),
        || {},
    );
}

/// `openServicesSettings`: a switch per `batocera-services` service,
/// enabled and started (or disabled and stopped) as soon as it changes.
fn open_services_settings() {
    let mut s = GuiSettings::new(tr("SERVICES"));
    for service in api_system::get_services() {
        let switch = gui_component::make(SwitchComponent::new(false));
        switch.borrow_mut().set_state(service.enabled);
        s.add_with_label(&service.name, switch.clone());
        let weak = Rc::downgrade(&switch);
        switch
            .borrow_mut()
            .set_on_changed_callback(Some(Rc::new(move || {
                let (weak, name) = (weak.clone(), service.name.clone());
                window::defer(move || {
                    if let Some(switch) = weak.upgrade() {
                        let state = switch.borrow().get_state();
                        api_system::enable_service(&name, state);
                    }
                });
            })));
    }
    window::push_gui(gui_component::make(s));
}

/// SECURITY: ENFORCE SECURITY (`system.security.enabled`, reboot) and
/// the root password (`batocera-config getRootPassword`).
fn open_security_settings(parent_flags: MenuFlagsRef) {
    let mut s = GuiSettings::new(tr("SECURITY"));
    let enabled = system_conf::get("system.security.enabled") == "1";
    let security = gui_component::make(SwitchComponent::new(false));
    security.borrow_mut().set_state(enabled);
    s.add_with_description(
        tr("ENFORCE SECURITY"),
        tr("Require a password for accessing the network share."),
        Some(security.clone()),
        None,
        false,
        true,
    );
    s.add_with_label(
        tr("ROOT PASSWORD"),
        menu_text(&api_system::get_root_password(), Alignment::start()),
    );
    s.add_save_func(move || {
        let state = security.borrow().get_state();
        if state != enabled {
            system_conf::set("system.security.enabled", if state { "1" } else { "0" });
            system_conf::save();
            // SYSTEM SETTINGS shows REBOOT REQUIRED when it closes
            parent_flags.reboot.set(true);
        }
    });
    window::push_gui(gui_component::make(s));
}

/// The `MENU FONT SCALE` / `THEME FONT SCALE` choices.
const FONT_SCALES: [(&str, &str); 10] = [
    (n_("AUTO"), ""),
    ("100%", "1.0"),
    ("110%", "1.1"),
    ("125%", "1.25"),
    ("133%", "1.31"),
    ("150%", "1.5"),
    ("175%", "1.75"),
    ("200%", "2"),
    ("75%", "0.75"),
    ("50%", "0.5"),
];

/// An option list of string settings needing a restart.
fn add_reboot_setting_list(
    s: &mut GuiSettings,
    title: &str,
    values: &[(&str, &str)],
    key: &'static str,
    flags: &MenuFlagsRef,
) {
    let values: Vec<(&str, &str)> = values.iter().map(|(n, v)| (tr(n), *v)).collect();
    let current = settings::get_string(key);
    let list = super::option_list(title, &values, &current);
    s.add_with_label(title, list.clone());
    let f = flags.clone();
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if settings::get_string(key) != selected {
            settings::set_string(key, &selected);
            f.reboot.set(true);
        }
    });
}

/// `openDeveloperSettings`: FRONTEND DEVELOPER OPTIONS.
pub(super) fn open_developer_settings() {
    let mut s = GuiSettings::new(tr("FRONTEND DEVELOPER OPTIONS"));
    let flags = MenuFlagsRef::default();

    s.add_group(tr("VIDEO OPTIONS"));

    // maximum vram
    s.add_slider(
        tr("VRAM LIMIT"),
        "",
        "MaxVRAM",
        gui_settings::SliderStore::Int,
        40.0,
        1000.0,
        10.0,
        "Mb",
        None,
    );
    s.add_switch(
        tr("SHOW FRAMERATE"),
        tr("Also turns on the emulator's native FPS counter, if available."),
        "DrawFramerate",
        true,
        None,
    );
    // VSync: applied at the next start (see OTHER SETTINGS)
    let f = flags.clone();
    s.add_switch(
        tr("VSYNC"),
        "",
        "VSync",
        true,
        Some(Rc::new(move || {
            settings::set_bool(settings::SAVED_VSYNC, settings::get_bool("VSync"));
            f.reboot.set(true);
        })),
    );

    // overscan
    s.add_switch(
        tr("OVERSCAN"),
        "",
        "Overscan",
        true,
        Some(Rc::new(|| {
            api_system::set_overscan(settings::get_bool("Overscan"));
        })),
    );
    add_gpu_row(&mut s, &flags);

    s.add_group(tr("TOOLS"));

    // GAME AT STARTUP
    let boot_game = system_conf::get(file_data::STARTUP_GAME_PATH_KEY);
    if !boot_game.is_empty() {
        let label = format!(
            "{} [{}]",
            file_system_util::get_stem(&boot_game),
            file_system_util::get_stem(&file_system_util::get_parent(&boot_game))
        );
        let id = s.id();
        s.add_with_description(
            tr("STOP LAUNCHING THIS GAME AT STARTUP"),
            &label,
            None,
            Some(Rc::new(move || {
                file_data::clear_startup_game();
                settings::save_file();
                gui_settings::delete_gui(id);
            })),
            false,
            false,
        );
        crate::app::guis::gui_menu::add_startup_game_prompt_row(&mut s);
    }

    // WEB ACCESS
    menu_stubs::web_api_rows(&mut s, &flags);

    // log level
    s.add_option_list(
        tr("LOG LEVEL"),
        "",
        &[
            (tr("default"), ""),
            (tr("disabled"), "disabled"),
            (tr("warning"), "warning"),
            (tr("error"), "error"),
            (tr("debug"), "debug"),
        ],
        "LogLevel",
        true,
        Some(Rc::new(apply_log_level)),
    );

    if api_system::is_scripting_supported(ScriptId::SupportFile) {
        // support
        s.add_entry(
            tr("CREATE A SUPPORT FILE"),
            true,
            Some(Rc::new(|| {
                confirm(
                    tr("CREATE A SUPPORT FILE? THIS INCLUDES ALL DATA IN YOUR SYSTEM FOLDER."),
                    create_support_file,
                );
            })),
            false,
            false,
        );
    }

    if api_system::is_scripting_supported(ScriptId::DiskFormat) {
        s.add_entry(
            tr("FORMAT A DISK"),
            true,
            Some(Rc::new(super::disks::open_format_drive_settings)),
            false,
            false,
        );
    }

    s.add_with_description(
        tr("CLEAN GAMELISTS & REMOVE UNUSED MEDIA"),
        tr("Remove unused entries, and clean references to missing medias."),
        None,
        Some(Rc::new(|| confirm(tr("ARE YOU SURE?"), clean_gamelists))),
        false,
        false,
    );
    s.add_with_description(
        tr("RESET GAMELISTS USAGE DATA"),
        tr("Reset values of GameTime, PlayCount and LastPlayed metadata."),
        None,
        Some(Rc::new(|| {
            confirm(tr("ARE YOU SURE?"), reset_gamelists_usage_data);
        })),
        false,
        false,
    );
    s.add_with_description(
        tr("RESET FILE EXTENSIONS"),
        tr("Reset customized file extensions filters to default."),
        None,
        Some(Rc::new(reset_file_extensions)),
        false,
        false,
    );
    s.add_entry(
        tr("REDETECT ALL GAMES' LANG/REGION"),
        false,
        Some(Rc::new(redetect_all_languages_and_regions)),
        false,
        false,
    );
    if let Some(func) = menu_stubs::find_achievement_games() {
        s.add_entry(
            tr("FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS"),
            false,
            action(func),
            false,
            false,
        );
    }
    s.add_entry(
        tr("CLEAR CACHES"),
        true,
        Some(Rc::new(clear_caches)),
        false,
        false,
    );

    s.add_group(tr("DISPLAY SETTINGS"));

    add_reboot_setting_list(
        &mut s,
        tr("MENU FONT SCALE"),
        &FONT_SCALES,
        "MenuFontScale",
        &flags,
    );
    add_reboot_setting_list(
        &mut s,
        tr("THEME FONT SCALE"),
        &FONT_SCALES,
        "FontScale",
        &flags,
    );
    let auto_yes_no = [(n_("AUTO"), ""), ("YES", "true"), ("NO", "false")];
    add_reboot_setting_list(
        &mut s,
        tr("FULL SCREEN MENUS"),
        &auto_yes_no,
        "FullScreenMenu",
        &flags,
    );
    add_reboot_setting_list(
        &mut s,
        tr("FORCE SMALL SCREEN THEMING"),
        &auto_yes_no,
        "ForceSmallScreen",
        &flags,
    );

    s.add_group(tr("DATA MANAGEMENT"));

    s.add_switch(
        tr("IGNORE MULTI-FILE DISK CONTENT (CUE/GDI/CCD/M3U)"),
        "",
        "RemoveMultiDiskContent",
        true,
        None,
    );

    // enable filters (ForceDisableFilters). Port bug fixed: a change now
    // reloads the views as in ES's UI SETTINGS (the lists kept the UI
    // mode's filters, or lacked them, until the next start)
    add_enable_filters_row(
        &mut s,
        tr("ENABLE GAME FILTERING"),
        tr("Whether to show or hide game filtering related settings in the view options."),
    );

    // gamelist saving: Batocera's switch on ES's mode (saved on exit, or
    // never)
    let save_gamelists = gui_component::make(SwitchComponent::new(false));
    let saving = settings::get_string("SaveGamelistsMode") != "never";
    save_gamelists.borrow_mut().set_state(saving);
    s.add_with_label(tr("SAVE METADATA ON EXIT"), save_gamelists.clone());
    s.add_save_func(move || {
        let state = save_gamelists.borrow().get_state();
        if state != saving {
            settings::set_string("SaveGamelistsMode", if state { "on exit" } else { "never" });
        }
    });

    s.add_switch(
        tr("PARSE GAMELISTS ONLY"),
        tr("Debug tool: Don't check if the ROMs actually exist. Can cause problems!"),
        "ParseGamelistOnly",
        true,
        None,
    );
    s.add_switch(
        tr("SEARCH FOR LOCAL ART"),
        tr("If no image is specified in the gamelist, try to find media with the same filename to use."),
        "LocalArt",
        true,
        None,
    );

    s.add_group(tr("USER INTERFACE"));

    s.add_switch(tr("CAROUSEL TRANSITIONS"), "", "MoveCarousel", true, None);
    s.add_switch(
        tr("QUICK SYSTEM SELECT"),
        "",
        "QuickSystemSelect",
        true,
        None,
    );
    s.add_switch(tr("QUICK JUMP LETTER"), "", "QuickJumpLetter", true, None);
    s.add_switch(tr("ON-SCREEN KEYBOARD"), "", "UseOSK", true, None);

    // RETROARCH MENU DRIVER
    add_conf_option_list(
        &mut s,
        tr("RETROARCH MENU DRIVER"),
        "",
        &[
            (tr("AUTO"), ""),
            ("rgui", "rgui"),
            ("xmb", "xmb"),
            ("ozone", "ozone"),
            ("glui", "glui"),
        ],
        "global.retroarch.menu_driver",
    );

    let f = flags.clone();
    s.add_switch(
        tr("SWITCH CONFIRM & CANCEL BUTTONS IN EMULATIONSTATION"),
        tr("Switches the South and East buttons' functionality"),
        "InvertButtons",
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    // Degauss: X and Y swapped, next to A and B
    let f = flags.clone();
    s.add_switch(
        tr("SWITCH X & Y BUTTONS IN EMULATIONSTATION"),
        tr("Switches the North and West buttons' functionality"),
        crate::core::input_config::INVERT_XY_BUTTONS,
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    crate::app::guis::gui_controllers_settings::add_debounce_row(&mut s);
    let f = flags.clone();
    s.add_switch(
        tr("ACCESS GAME OPTIONS WITH NORTH BUTTON"),
        tr("Switches to short-press North for Savestates & long-press South button for Game Options"),
        "GameOptionsAtNorth",
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    s.add_switch(
        tr("CONTROL EMULATIONSTATION WITH FIRST JOYSTICK ONLY"),
        "",
        "FirstJoystickOnly",
        true,
        None,
    );
    s.add_slider(
        tr("GUN MOVE TOLERENCE"),
        "",
        "GunMoveTolerence",
        gui_settings::SliderStore::Float,
        0.0,
        10.0,
        0.1,
        "%",
        None,
    );

    // PS3 controller enable
    let ps3 = gui_component::make(SwitchComponent::new(false));
    ps3.borrow_mut()
        .set_state(system_conf::get_bool("controllers.ps3.enabled", false));
    s.add_with_description(
        tr("ENABLE PS3 CONTROLLER SUPPORT"),
        tr("Might have negative impact on security."),
        Some(ps3.clone()),
        None,
        false,
        false,
    );
    s.add_save_func(move || {
        let enabled = ps3.borrow().get_state();
        if enabled != system_conf::get_bool("controllers.ps3.enabled", false) {
            system_conf::set_bool("controllers.ps3.enabled", enabled);
            system_conf::save();
            if system_conf::get_bool("controllers.bluetooth.enabled", false) {
                api_system::enable_bluetooth();
            }
        }
    });

    s.add_group(tr("OPTIMIZATIONS"));

    crate::app::guis::gui_menu::add_prefetch_row(&mut s);
    s.add_switch(
        tr("PRELOAD UI ELEMENTS ON BOOT"),
        tr("Reduces lag when entering gamelists from the system menu, increases boot time"),
        "PreloadUI",
        true,
        None,
    );
    s.add_switch(
        tr("PRELOAD METADATA MEDIA ON BOOT"),
        tr("Reduces lag when scrolling through a fully scraped gamelist, increases boot time"),
        "PreloadMedias",
        true,
        None,
    );
    // Port bug fixed: OPTIMIZE IMAGES VRAM USE is hidden under a GPU
    // renderer here too, as in OTHER SETTINGS (it only acts on the
    // software renderer)
    add_loading_rows(&mut s);

    add_finalizer(&mut s, flags);
    window::push_gui(gui_component::make(s));
}

/// CREATE A SUPPORT FILE (after its question): `batocera-support`.
fn create_support_file() {
    let message = if api_system::generate_support_file() {
        tr("SUPPORT FILE CREATED IN SAVES FOLDER")
    } else {
        tr("SUPPORT FILE CREATION FAILED")
    };
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        message,
        tr("OK"),
        None,
        "",
        None,
        "",
        None,
    )));
}

/// `add_conf_option_list` of the parent module.
use super::add_conf_option_list;
