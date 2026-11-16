//! The rendering rows of GAME SETTINGS on a Batocera installation:
//! SHADER SET, VIDEO FILTER and DECORATIONS (Batocera's
//! `openGamesSettings`, `BATOCERA` build), each shown when the options
//! catalog does not declare the global option (`shaderset`,
//! `videofilters`, `bezel`) and something is installed. Batocera 43.1's
//! catalog declares `shaderset` and `bezel`: their rows are then the
//! catalog's (GAME RENDERING & SHADERS, DECORATIONS), filled with the same
//! lists by `gui_system_options`.
//!
//! Cost: one listing of the shader folders (recursive), of the video
//! filter folders and of the decoration folders when GAME SETTINGS opens.

use std::rc::Rc;

use super::super::super::gui_settings::GuiSettings;
use super::super::super::gui_system_options::{current_system_name, decoration_row_template};
use super::super::*;
use super::has_global_feature;
use crate::app::api_system::{self, DecorationSetInfo};

/// SHADER SET, VIDEO FILTER and DECORATIONS.
pub(super) fn add_rendering_rows(s: &mut GuiSettings) {
    // Shaders preset
    if !has_global_feature("shaderset") {
        let installed = api_system::get_shader_list();
        if !installed.is_empty() {
            add_installed_list(
                s,
                tr("SHADER SET"),
                &installed,
                "global.shaderset".to_owned(),
            );
        }
    }

    // Video Filters
    if !has_global_feature("videofilters") {
        let installed = api_system::get_video_filter_list();
        if !installed.is_empty() {
            add_installed_list(
                s,
                tr("VIDEO FILTER"),
                &installed,
                "global.videofilters".to_owned(),
            );
        }
    }

    // decorations
    if !has_global_feature("bezel") {
        let sets = api_system::get_decorations_sets(current_system_name().as_deref());
        if !sets.is_empty() {
            let sets = Rc::new(sets);
            s.add_entry(
                tr("DECORATIONS"),
                true,
                Some(Rc::new(move || open_decorations(sets.clone()))),
                false,
                false,
            );
        }
    }
}

/// AUTO, NONE, then each installed name in capitals; saved to `key`.
pub(super) fn add_installed_list(
    s: &mut GuiSettings,
    title: &str,
    installed: &[String],
    key: String,
) {
    let current = system_conf::get(&key);
    let choices = OptionListComponent::<String>::new(title, false);
    {
        let mut c = choices.borrow_mut();
        c.add(
            tr("AUTO"),
            "auto".to_owned(),
            current.is_empty() || current == "auto",
        );
        c.add(tr("NONE"), "none".to_owned(), current == "none");
        for name in installed {
            c.add(
                tr(&string_util::to_upper(name)),
                name.clone(),
                current == *name,
            );
        }
        if !c.has_selection() {
            c.select_first_item();
        }
    }
    s.add_with_label(title, choices.clone());
    s.add_save_func(move || {
        system_conf::set(&key, &choices.borrow().get_selected());
    });
}

/// `addDecorationSetOptionListComponent(window, parent, sets, "global")`:
/// DECORATION SET, its popup rows showing each set's preview. Batocera
/// quirk kept: the choices' values are their labels (`AUTO` and `NONE`
/// translated), saved as `""`, `none` or the set's name.
pub(super) fn add_decoration_set_list(
    s: &mut GuiSettings,
    sets: Rc<Vec<DecorationSetInfo>>,
    config: &str,
) {
    let key = format!("{config}.bezel");
    let decorations = OptionListComponent::<String>::new(tr("DECORATION SET"), false);
    let auto = tr("AUTO");
    let none = tr("NONE");
    {
        let mut d = decorations.borrow_mut();
        d.set_row_template(Some(decoration_row_template(sets.clone())));
        let bezel = system_conf::get(&key);
        let items = [auto, none]
            .into_iter()
            .map(str::to_owned)
            .chain(sets.iter().map(|set| set.name.clone()));
        for item in items {
            let selected = bezel == item
                || (bezel == "none" && item == none)
                || (bezel.is_empty() && item == auto);
            d.add(&item, item.clone(), selected);
        }
        if !d.has_selection() {
            d.select_first_item();
        }
    }
    s.add_with_label(tr("DECORATION SET"), decorations.clone());
    s.add_save_func(move || {
        let selected = decorations.borrow().get_selected();
        let value = if selected == none {
            "none"
        } else if selected == auto {
            ""
        } else {
            &selected
        };
        system_conf::set(&key, value);
    });
}

/// An option list of `batocera.conf`'s `key`: `values` (name, value),
/// the first one (AUTO) chosen unless the key holds one of the others;
/// saved (and `batocera.conf` written) when changed.
pub(super) fn add_auto_list(
    s: &mut GuiSettings,
    title: &str,
    description: &str,
    values: &[(&str, &str)],
    key: String,
) {
    let current = system_conf::get(&key);
    let list = OptionListComponent::<String>::new(title, false);
    {
        let mut l = list.borrow_mut();
        let known = values[1..].iter().any(|(_, v)| *v == current);
        for (i, (name, value)) in values.iter().enumerate() {
            let selected = if i == 0 { !known } else { *value == current };
            l.add(name, (*value).to_owned(), selected);
        }
    }
    let initial = list.borrow().get_selected();
    if description.is_empty() {
        s.add_with_label(title, list.clone());
    } else {
        s.add_with_description(title, description, Some(list.clone()), None, false, true);
    }
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if selected != initial {
            system_conf::set(&key, &selected);
            system_conf::save();
        }
    });
}

/// DECORATIONS of GAME SETTINGS: the set, stretching, the tattoo and its
/// corner, the custom image and its resizing.
pub(super) fn open_decorations(sets: Rc<Vec<DecorationSetInfo>>) {
    let mut s = GuiSettings::new(tr("DECORATIONS"));

    add_decoration_set_list(&mut s, sets, "global");

    // stretch bezels
    add_auto_list(
        &mut s,
        tr("STRETCH BEZELS (4K & ULTRAWIDE)"),
        "",
        &[(tr("AUTO"), "auto"), (tr("ON"), "1"), (tr("OFF"), "0")],
        "global.bezel_stretch".to_owned(),
    );

    // tattoo and controller overlays
    add_auto_list(
        &mut s,
        tr("SHOW TATTOO OVER BEZEL"),
        tr("Show an image overlaid on top of the bezel."),
        &[
            (tr("AUTO"), "auto"),
            (tr("NO"), "0"),
            (tr("SYSTEM CONTROLLERS"), "system"),
            (tr("CUSTOM IMAGE"), "custom"),
        ],
        "global.bezel.tattoo".to_owned(),
    );
    add_auto_list(
        &mut s,
        tr("TATTOO CORNER"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("NORTH WEST"), "NW"),
            (tr("NORTH EAST"), "NE"),
            (tr("SOUTH EAST"), "SE"),
            (tr("SOUTH WEST"), "SW"),
        ],
        "global.bezel.tattoo_corner".to_owned(),
    );
    s.add_input_text_config_row(
        tr("CUSTOM .PNG IMAGE PATH"),
        "global.bezel.tattoo_file",
        false,
        false,
        None,
    );

    let resize_tattoo = gui_component::make(SwitchComponent::new(false));
    resize_tattoo
        .borrow_mut()
        .set_state(system_conf::get_bool("global.bezel.resize_tattoo", false));
    s.add_with_description(
        tr("RESIZE TATTOO"),
        tr("Shrink/expand tattoo to fit within the bezel's border."),
        Some(resize_tattoo.clone()),
        None,
        false,
        true,
    );
    s.add_save_func(move || {
        let state = resize_tattoo.borrow().get_state();
        if system_conf::get_bool("global.bezel.resize_tattoo", false) != state {
            system_conf::set_bool("global.bezel.resize_tattoo", state);
        }
    });

    window::push_gui(gui_component::make(s));
}
