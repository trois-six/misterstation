//! The rows Batocera's `popSpecificConfigurationGui` (ADVANCED SYSTEM
//! OPTIONS and ADVANCED GAME OPTIONS) builds from the legacy `features`
//! flags of the options catalog (`EmulatorFeatures::Features`): GAME
//! ASPECT RATIO, VIDEO MODE, SMOOTH GAMES, REWIND, AUTO SAVE/LOAD, SHADER
//! SET, VIDEO FILTER, INTEGER SCALING, DECORATIONS, LATENCY REDUCTION,
//! COLORIZATION, FULL BOOT, EMULATED WIIMOTES, CHANGE SCREEN LAYOUT and
//! INTERNAL RESOLUTION, in Batocera's order, before the catalog's own
//! features (`gui_system_options`).
//!
//! A flag is set by an emulator's, core's or system's `features="..."`
//! attribute, unless a shared feature of the same name stands for it
//! (`custom_features::Flags::parse`). Batocera 43.1's catalog gives these
//! options as shared features (`ratio`, `shaderset`, `bezel`...), so its
//! menus show them through the catalog; the flags are for other catalogs
//! (older Batocera versions, user `es_features.cfg` files).
//!
//! Batocera shows every row when no catalog is loaded (its
//! `isFeatureSupported` answers yes then); here there are no options
//! without a catalog (decision E4, see `gui_system_options`), so neither
//! these rows.
//!
//! Cost: one flag lookup per row when the menu opens; SHADER SET, VIDEO
//! FILTER and DECORATIONS list their folders, VIDEO MODE runs
//! `batocera-resolution listModes`, only when their flag is set.

use std::rc::Rc;

use super::super::super::gui_settings::GuiSettings;
use super::rendering::{add_auto_list, add_decoration_set_list, add_installed_list};
use super::*;
use crate::app::api_system::DecorationSetInfo;
use crate::app::custom_features::{CustomFeatures, Flags};

/// Gambatte's colorization palettes (Batocera's list, in its order).
const COLORIZATIONS: [&str; 126] = [
    "GB - DMG",
    "GB - Light",
    "GB - Pocket",
    "GBC - Blue",
    "GBC - Brown",
    "GBC - Dark Blue",
    "GBC - Dark Brown",
    "GBC - Dark Green",
    "GBC - Grayscale",
    "GBC - Green",
    "GBC - Inverted",
    "GBC - Orange",
    "GBC - Pastel Mix",
    "GBC - Red",
    "GBC - Yellow",
    "SGB - 1A",
    "SGB - 1B",
    "SGB - 1C",
    "SGB - 1D",
    "SGB - 1E",
    "SGB - 1F",
    "SGB - 1G",
    "SGB - 1H",
    "SGB - 2A",
    "SGB - 2B",
    "SGB - 2C",
    "SGB - 2D",
    "SGB - 2E",
    "SGB - 2F",
    "SGB - 2G",
    "SGB - 2H",
    "SGB - 3A",
    "SGB - 3B",
    "SGB - 3C",
    "SGB - 3D",
    "SGB - 3E",
    "SGB - 3F",
    "SGB - 3G",
    "SGB - 3H",
    "SGB - 4A",
    "SGB - 4B",
    "SGB - 4C",
    "SGB - 4D",
    "SGB - 4E",
    "SGB - 4F",
    "SGB - 4G",
    "SGB - 4H",
    "Special 1",
    "Special 2",
    "Special 3",
    "TWB01 - 756 Production",
    "TWB02 - AKB48 Pink",
    "TWB03 - Angry Volcano",
    "TWB04 - Anime Expo",
    "TWB05 - Aqours Blue",
    "TWB06 - Aquatic Iro",
    "TWB07 - Bandai Namco",
    "TWB08 - Blossom Pink",
    "TWB09 - Bubbles Blue",
    "TWB10 - Builder Yellow",
    "TWB11 - Buttercup Green",
    "TWB12 - Camouflage",
    "TWB13 - Cardcaptor Pink",
    "TWB14 - Christmas",
    "TWB15 - Crunchyroll Orange",
    "TWB16 - Digivice",
    "TWB17 - Do The Dew",
    "TWB18 - Eevee Brown",
    "TWB19 - Fruity Orange",
    "TWB20 - Game.com",
    "TWB21 - Game Grump Orange",
    "TWB22 - GameKing",
    "TWB23 - Game Master",
    "TWB24 - Ghostly Aoi",
    "TWB25 - Golden Wild",
    "TWB26 - Green Banana",
    "TWB27 - Greenscale",
    "TWB28 - Halloween",
    "TWB29 - Hero Yellow",
    "TWB30 - Hokage Orange",
    "TWB31 - Labo Fawn",
    "TWB32 - Legendary Super Saiyan",
    "TWB33 - Lemon Lime Green",
    "TWB34 - Lime Midori",
    "TWB35 - Mania Plus Green",
    "TWB36 - Microvision",
    "TWB37 - Million Live Gold",
    "TWB38 - Miraitowa Blue",
    "TWB39 - NASCAR",
    "TWB40 - Neo Geo Pocket",
    "TWB41 - Neon Blue",
    "TWB42 - Neon Green",
    "TWB43 - Neon Pink",
    "TWB44 - Neon Red",
    "TWB45 - Neon Yellow",
    "TWB46 - Nick Orange",
    "TWB47 - Nijigasaki Orange",
    "TWB48 - Odyssey Gold",
    "TWB49 - Patrick Star Pink",
    "TWB50 - Pikachu Yellow",
    "TWB51 - Pocket Tales",
    "TWB52 - Pokemon mini",
    "TWB53 - Pretty Guardian Gold",
    "TWB54 - S.E.E.S. Blue",
    "TWB55 - Saint Snow Red",
    "TWB56 - Scooby-Doo Mystery",
    "TWB57 - Shiny Sky Blue",
    "TWB58 - Sidem Green",
    "TWB59 - Slime Blue",
    "TWB60 - Spongebob Yellow",
    "TWB61 - Stone Orange",
    "TWB62 - Straw Hat Red",
    "TWB63 - Superball Ivory",
    "TWB64 - Super Saiyan Blue",
    "TWB65 - Super Saiyan Rose",
    "TWB66 - Supervision",
    "TWB67 - Survey Corps Brown",
    "TWB68 - Tea Midori",
    "TWB69 - TI-83",
    "TWB70 - Tokyo Midtown",
    "TWB71 - Travel Wood",
    "TWB72 - Virtual Boy",
    "TWB73 - VMU",
    "TWB74 - Wisteria Murasaki",
    "TWB75 - WonderSwan",
    "TWB76 - Yellow Banana",
];

/// The rows of the legacy flags `catalog` gives `system`'s `emulator` and
/// `core`, for the options stored under `config_name` (`<system>` or
/// `<system>["<file>"]`).
pub fn add_legacy_feature_rows(
    s: &mut GuiSettings,
    catalog: &CustomFeatures,
    config_name: &str,
    system: &str,
    emulator: &str,
    core: &str,
) {
    let supported = |flag| catalog.is_feature_supported(system, emulator, core, flag);
    let key = |option: &str| format!("{config_name}.{option}");

    // Screen ratio choice
    if supported(Flags::RATIO) {
        let ratio = create_ratio_option_list(config_name);
        s.add_with_description(
            tr("GAME ASPECT RATIO"),
            tr("Force the game to render in this aspect ratio."),
            Some(ratio.clone()),
            None,
            false,
            true,
        );
        let k = key("ratio");
        s.add_save_func(move || {
            system_conf::set(&k, &ratio.borrow().get_selected());
        });
    }

    // video resolution mode
    if supported(Flags::VIDEOMODE) {
        let video_mode = create_video_resolution_mode_option_list(config_name, "videomode", "");
        s.add_with_description(
            tr("VIDEO MODE"),
            tr("Sets the display's resolution. Does not affect the rendering resolution."),
            Some(video_mode.clone()),
            None,
            false,
            true,
        );
        let k = key("videomode");
        s.add_save_func(move || {
            system_conf::set(&k, &video_mode.borrow().get_selected());
        });
    }

    // smoothing
    if supported(Flags::SMOOTH) {
        let title = tr("SMOOTH GAMES (BILINEAR FILTERING)");
        add_conf_option_list(s, title, "", &auto_on_off(), &key("smooth"));
    }

    // Rewind
    if supported(Flags::REWIND) {
        add_conf_option_list(s, tr("REWIND"), "", &auto_on_off(), &key("rewind"));
    }

    // AUTO SAVE/LOAD
    if supported(Flags::AUTOSAVE)
        && !catalog
            .features_for(system, emulator, core)
            .iter()
            .any(|f| f.value == "autosave")
    {
        add_conf_option_list(
            s,
            tr("AUTO SAVE/LOAD ON GAME LAUNCH"),
            tr("Load latest save state on game launch and save state when exiting game."),
            &auto_on_off(),
            &key("autosave"),
        );
    }

    // Shaders preset
    if supported(Flags::SHADERS) {
        let installed = api_system::get_shader_list();
        if !installed.is_empty() {
            add_installed_list(s, tr("SHADER SET"), &installed, key("shaderset"));
        }
    }

    // Video Filters preset (Batocera quirk kept: `videofilter` here,
    // `global.videofilters` in GAME SETTINGS)
    if supported(Flags::VIDEOFILTERS) {
        let installed = api_system::get_video_filter_list();
        if !installed.is_empty() {
            add_installed_list(s, tr("VIDEO FILTER"), &installed, key("videofilter"));
        }
    }

    // Integer scale
    if supported(Flags::PIXEL_PERFECT) {
        let title = tr("INTEGER SCALING (PIXEL PERFECT)");
        add_conf_option_list(s, title, "", &auto_on_off(), &key("integerscale"));
    }

    // decorations
    if supported(Flags::DECORATION) {
        let sets = api_system::get_decorations_sets(Some(system));
        if !sets.is_empty() {
            let sets = Rc::new(sets);
            let config_name = config_name.to_owned();
            s.add_entry(
                tr("DECORATIONS"),
                true,
                Some(Rc::new(move || {
                    open_decorations(sets.clone(), &config_name);
                })),
                false,
                false,
            );
        }
    }

    if supported(Flags::LATENCY_REDUCTION) {
        let config_name = config_name.to_owned();
        s.add_entry(
            tr("LATENCY REDUCTION"),
            true,
            Some(Rc::new(move || {
                open_latency_reduction_configuration(&config_name);
            })),
            false,
            false,
        );
    }

    if supported(Flags::COLORIZATION) {
        // gameboy colorize
        let k = format!("{config_name}-renderer.colorization");
        let mut current = system_conf::get(&k);
        if current.is_empty() {
            current = "auto".to_owned();
        }
        let list = OptionListComponent::<String>::new(tr("COLORIZATION"), false);
        {
            let mut l = list.borrow_mut();
            l.add(tr("AUTO"), "auto".to_owned(), current == "auto");
            l.add(tr("NONE"), "none".to_owned(), current == "none");
            for name in COLORIZATIONS {
                l.add(name, name.to_owned(), current == name);
            }
            // (Batocera leaves an unknown value unselected, its list then
            // saves "": AUTO)
            if !l.has_selection() {
                l.select_first_item();
            }
        }
        s.add_with_label(tr("COLORIZATION"), list.clone());
        s.add_save_func(move || {
            system_conf::set(&k, &list.borrow().get_selected());
        });
    }

    // ps2 full boot
    if supported(Flags::FULLBOOT) {
        add_conf_option_list(s, tr("FULL BOOT"), "", &auto_on_off(), &key("fullboot"));
    }

    // wii emulated wiimotes
    if supported(Flags::EMULATED_WIIMOTES) {
        let title = tr("EMULATED WIIMOTES");
        add_conf_option_list(s, title, "", &auto_on_off(), &key("emulatedwiimotes"));
    }

    // citra change screen layout
    if supported(Flags::SCREEN_LAYOUT) {
        add_conf_option_list(
            s,
            tr("CHANGE SCREEN LAYOUT"),
            "",
            &[
                (tr("AUTO"), "auto"),
                (tr("LARGE SCREEN"), "2"),
                (tr("SIDE BY SIDE"), "3"),
            ],
            &key("layout_option"),
        );
    }

    // psp internal resolution
    if supported(Flags::INTERNAL_RESOLUTION) {
        let k = key("internalresolution");
        let current = system_conf::get(&k);
        let list = OptionListComponent::<String>::new(tr("INTERNAL RESOLUTION"), false);
        {
            let mut l = list.borrow_mut();
            l.add(
                tr("AUTO"),
                "auto".to_owned(),
                current.is_empty() || current == "auto",
            );
            for (name, value) in [
                ("1:1", "0"),
                ("x1", "1"),
                ("x2", "2"),
                ("x3", "3"),
                ("x4", "4"),
                ("x5", "5"),
                ("x8", "8"),
                ("x10", "10"),
            ] {
                l.add(name, value.to_owned(), current == value);
            }
            if !l.has_selection() {
                l.select_first_item();
            }
        }
        s.add_with_label(tr("INTERNAL RESOLUTION"), list.clone());
        s.add_save_func(move || {
            system_conf::set(&k, &list.borrow().get_selected());
        });
    }
}

/// DECORATIONS of a system or game (Batocera's `BATOCERA` build): the
/// set, stretching, the controller overlays, their corner and the custom
/// image; each saved (and `batocera.conf` written) when changed, the set
/// when the menu closes. Batocera's labels differ from GAME SETTINGS'
/// (SHOW CONTROLLER OVERLAYS, OVERLAY CORNER, no RESIZE TATTOO).
pub(super) fn open_decorations(sets: Rc<Vec<DecorationSetInfo>>, config_name: &str) {
    let mut s = GuiSettings::new(tr("DECORATIONS"));

    add_decoration_set_list(&mut s, sets, config_name);

    // stretch bezels
    add_auto_list(
        &mut s,
        tr("STRETCH BEZELS (4K & ULTRAWIDE)"),
        "",
        &[(tr("AUTO"), "auto"), (tr("ON"), "1"), (tr("OFF"), "0")],
        format!("{config_name}.bezel_stretch"),
    );

    // tattoo and controller overlays
    add_auto_list(
        &mut s,
        tr("SHOW CONTROLLER OVERLAYS"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("NO"), "0"),
            (tr("SYSTEM CONTROLLERS"), "system"),
            (tr("CUSTOM .PNG IMAGE"), "custom"),
        ],
        format!("{config_name}.bezel.tattoo"),
    );
    add_auto_list(
        &mut s,
        tr("OVERLAY CORNER"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("NORTH WEST"), "NW"),
            (tr("NORTH EAST"), "NE"),
            (tr("SOUTH EAST"), "SE"),
            (tr("SOUTH WEST"), "SW"),
        ],
        format!("{config_name}.bezel.tattoo_corner"),
    );
    s.add_input_text_config_row(
        tr("CUSTOM .PNG IMAGE PATH"),
        &format!("{config_name}.bezel.tattoo_file"),
        false,
        false,
        None,
    );

    window::push_gui(gui_component::make(s));
}
