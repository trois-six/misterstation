//! SYSTEM SETTINGS > DISPLAY (MiSTer): where MiSTerStation's screen goes.
//!
//! * SCREEN ROTATION (Batocera's display rotation row: AUTO, the default,
//!   then 0, 90, 180 or 270 degrees clockwise) and SCREEN OFFSET X / Y
//!   (the picture moved by that many pixels): ES's `ScreenRotate` and
//!   `ScreenOffsetX/Y`, which ES takes from its command line only, kept
//!   across restarts in `SavedScreenRotate` and `SavedScreenOffsetX/Y`.
//!   AUTO follows Main_MiSTer's `osd_rotate` (`es_main::auto_screen_rotate`).
//!   Applied when the menu closes by taking the screen again (the display
//!   is recreated at each acquisition); a quarter turn gives a portrait
//!   screen, the menus then close and the views are rebuilt for its size.
//!   A rotation that turns the screen is previewed, as Degauss's folder
//!   rotation (`gui_rotation_preview`): saved only when kept, the previous
//!   one back with REVERT, back or after 15 seconds.
//! * CRT OUTPUT (OFF, 15 KHZ, 31 KHZ): MiSTerStation on the analog output
//!   through stock Main and the official menu core
//!   (`mister::system::crt` writes `MiSTer.ini`'s `[Menu]`, then Main
//!   reloads its menu core and the screen is taken again; see
//!   `docs/porting/mister-crt.md`). Asks first: the menu core restarts,
//!   the HDMI picture is squashed while both outputs are connected, and
//!   MiSTerStation's own menu core (its FPGA layers) is not used.
//!
//! Cost: nothing until opened; opening reads and parses `MiSTer.ini`
//! (about 20 KB) on the background worker. A rotation or offset change
//! takes the screen again once (an F9 round trip at most, the display
//! recreated); a CRT OUTPUT change writes the INI and restarts Main's
//! menu core, as a game's end does.

use std::rc::Rc;
use std::sync::Arc;

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::crt::{self, CrtOutput};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::gui_component;
use crate::core::locale::{self, n_, tr};
use crate::core::{settings, window};

const TITLE: &str = n_("DISPLAY");

/// The largest SCREEN OFFSET, in pixels either way.
pub const MAX_OFFSET: i16 = 100;

/// The SCREEN ROTATION choices: label, quarter turns clockwise (`auto`:
/// AUTO, Main's `osd_rotate`).
const ROTATIONS: [(&str, &str); 5] = [
    (n_("AUTO"), AUTO),
    (n_("0 DEGREES"), "0"),
    (n_("90 DEGREES"), "1"),
    (n_("180 DEGREES"), "2"),
    (n_("270 DEGREES"), "3"),
];

/// SCREEN ROTATION's AUTO value.
const AUTO: &str = "auto";

/// What the screen needs from the system (a fake in tests).
pub trait DisplayBackend: Send + Sync {
    /// The CRT output `MiSTer.ini` gives the menu core.
    ///
    /// # Errors
    ///
    /// The INI Main reads cannot be found.
    fn crt_status(&self) -> Result<CrtOutput, String>;
    /// Writes it (`Ok(true)`: the INI changed).
    ///
    /// # Errors
    ///
    /// The INI cannot be read, written or read back as asked.
    fn set_crt(&self, output: CrtOutput) -> Result<bool, String>;
    /// Main reloads its menu core, the UI released as for a core and the
    /// screen taken again after it (GUI thread).
    ///
    /// # Errors
    ///
    /// Main did not restart with its menu core.
    fn restart_menu(&self) -> Result<(), String>;
    /// The screen's rotation (`None`: AUTO) and offsets applied by taking
    /// the screen again (GUI thread).
    fn apply_placement(&self, rotate: Option<i32>, offset_x: i32, offset_y: i32);
}

/// The real system.
pub struct SystemDisplay;

impl DisplayBackend for SystemDisplay {
    fn crt_status(&self) -> Result<CrtOutput, String> {
        crt::status(&Roots::system())
    }

    fn set_crt(&self, output: CrtOutput) -> Result<bool, String> {
        crt::set(&Roots::system(), output)
    }

    fn restart_menu(&self) -> Result<(), String> {
        use crate::app::mister::{command::CommandWriter, menu_core, paths};
        crate::app::file_data::run_core_session(|| {
            menu_core::reload_official_menu(
                std::path::Path::new(paths::CORENAME),
                &CommandWriter::default(),
                menu_core::RESTART_TIMEOUT,
            )
        })
    }

    fn apply_placement(&self, rotate: Option<i32>, offset_x: i32, offset_y: i32) {
        crate::app::es_main::request_screen_placement(rotate, offset_x, offset_y);
        crate::app::mister::framebuffer::request_reclaim();
    }
}

/// Opens DISPLAY (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemDisplay));
}

/// Opens DISPLAY on `backend`.
pub fn open_with(backend: Arc<dyn DisplayBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr(TITLE),
        move || load.crt_status(),
        move |s, status, screen| build(s, &backend, status, screen),
    );
}

/// The label of a CRT OUTPUT choice.
#[must_use]
pub fn output_label(output: CrtOutput) -> &'static str {
    match output {
        CrtOutput::Off => tr("OFF"),
        CrtOutput::Khz15 => tr("15 KHZ"),
        CrtOutput::Khz31 => tr("31 KHZ"),
    }
}

fn output_value(output: CrtOutput) -> &'static str {
    match output {
        CrtOutput::Off => "off",
        CrtOutput::Khz15 => "15",
        CrtOutput::Khz31 => "31",
    }
}

fn output_of_value(value: &str) -> CrtOutput {
    match value {
        "15" => CrtOutput::Khz15,
        "31" => CrtOutput::Khz31,
        _ => CrtOutput::Off,
    }
}

type Screen = Loaded<Result<CrtOutput, String>>;

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn DisplayBackend>,
    status: Result<CrtOutput, String>,
    screen: &Screen,
) {
    let rotation = OptionListComponent::<String>::new(tr("SCREEN ROTATION"), false);
    {
        let values: Vec<(&str, &str)> = ROTATIONS.iter().map(|&(l, v)| (tr(l), v)).collect();
        rotation
            .borrow_mut()
            .add_range(&values, &rotation_value(current_rotation()));
    }
    s.add_with_label(tr("SCREEN ROTATION"), rotation.clone());
    let offset_x = offset_slider(s, tr("SCREEN OFFSET X"), "ScreenOffsetX");
    let offset_y = offset_slider(s, tr("SCREEN OFFSET Y"), "ScreenOffsetY");
    let apply = backend.clone();
    s.add_save_func(move || {
        let r = rotation_of_value(&rotation.borrow().get_selected());
        let x = slider_offset(offset_x.borrow().get_value());
        let y = slider_offset(offset_y.borrow().get_value());
        let before = current_rotation();
        let offsets = (
            settings::get_int("ScreenOffsetX"),
            settings::get_int("ScreenOffsetY"),
        );
        if (before, offsets) == (r, (x, y)) {
            return;
        }
        for (live, saved, v) in [
            ("ScreenOffsetX", settings::SAVED_SCREEN_OFFSET_X, x),
            ("ScreenOffsetY", settings::SAVED_SCREEN_OFFSET_Y, y),
        ] {
            settings::set_int(live, v);
            settings::set_int(saved, v);
        }
        if r != before {
            preview_rotation(&apply, before, r, (x, y));
        }
        log::info!(
            "Screen rotation {}, offset {x},{y} (DISPLAY)",
            rotation_value(r)
        );
        apply.apply_placement(r, x, y);
    });

    match status {
        Ok(output) => add_crt_row(s, backend, output, screen),
        Err(e) => system_screen::add_info(s, tr("CRT OUTPUT"), &e, ""),
    }
}

/// The rotation in effect: `None` for AUTO, else `ScreenRotate`.
fn current_rotation() -> Option<i32> {
    (!crate::app::es_main::screen_rotate_auto())
        .then(|| settings::get_int("ScreenRotate").clamp(0, 3))
}

/// SCREEN ROTATION's value for a rotation (`None`: AUTO).
fn rotation_value(rotate: Option<i32>) -> String {
    rotate.map_or_else(|| AUTO.to_owned(), |r| r.to_string())
}

/// The rotation of a SCREEN ROTATION value.
fn rotation_of_value(value: &str) -> Option<i32> {
    value.parse().ok()
}

/// A new SCREEN ROTATION previewed (Degauss's 15 seconds): the live
/// rotation set at once, the saved one only when kept; reverted, the
/// previous rotation (`before`) is asked for again with the offsets kept.
fn preview_rotation(
    backend: &Arc<dyn DisplayBackend>,
    before: Option<i32>,
    after: Option<i32>,
    (x, y): (i32, i32),
) {
    if let Some(r) = after {
        settings::set_int("ScreenRotate", r);
    }
    let revert = backend.clone();
    crate::app::guis::gui_rotation_preview::arm(
        move || {
            settings::set_int(
                settings::SAVED_SCREEN_ROTATE,
                after.unwrap_or(settings::SCREEN_ROTATE_AUTO),
            );
            settings::save_file();
        },
        move || {
            if let Some(r) = before {
                settings::set_int("ScreenRotate", r);
            }
            log::info!("Screen rotation {} again (DISPLAY)", rotation_value(before));
            revert.apply_placement(before, x, y);
        },
    );
}

/// A SCREEN OFFSET slider showing the setting `live`.
fn offset_slider(
    s: &mut GuiSettings,
    label: &str,
    live: &str,
) -> Rc<std::cell::RefCell<SliderComponent>> {
    let slider = gui_component::make(SliderComponent::new(
        f32::from(-MAX_OFFSET),
        f32::from(MAX_OFFSET),
        1.0,
        "px",
    ));
    let max = i32::from(MAX_OFFSET);
    let value = i16::try_from(settings::get_int(live).clamp(-max, max)).unwrap_or(0);
    slider.borrow_mut().set_value(f32::from(value));
    s.add_with_label(label, slider.clone());
    slider
}

/// A SCREEN OFFSET slider's value in whole pixels.
#[allow(clippy::cast_possible_truncation)] // (within the slider's ±MAX_OFFSET)
fn slider_offset(value: f32) -> i32 {
    value.round() as i32
}

fn add_crt_row(
    s: &mut GuiSettings,
    backend: &Arc<dyn DisplayBackend>,
    current: CrtOutput,
    screen: &Screen,
) {
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::add_action(
        s,
        tr("CRT OUTPUT"),
        tr("THE ANALOG OUTPUT, WITH MISTER'S OFFICIAL MENU CORE"),
        output_label(current),
        move || {
            let backend = backend.clone();
            let screen = screen.clone();
            let choices = [CrtOutput::Off, CrtOutput::Khz15, CrtOutput::Khz31]
                .map(|o| (output_label(o).to_owned(), output_value(o).to_owned()))
                .to_vec();
            system_screen::pick(
                tr("CRT OUTPUT"),
                choices,
                output_value(current),
                move |value| {
                    let output = output_of_value(&value);
                    if output != current {
                        confirm(&backend, &screen, output);
                    }
                },
            );
        },
    );
}

/// Asks before changing the CRT output, then changes it.
fn confirm(backend: &Arc<dyn DisplayBackend>, screen: &Screen, output: CrtOutput) {
    let text = if output == CrtOutput::Off {
        tr("MISTER.INI'S [MENU] SECTION IS PUT BACK AS IT WAS AND THE MENU CORE RESTARTS.\nCONTINUE?")
            .to_owned()
    } else {
        locale::fmt(
            tr(
                "MISTERSTATION WILL BE SHOWN ON THE ANALOG OUTPUT AT {} WITH MISTER'S OFFICIAL MENU \
                 CORE: MISTER.INI'S [MENU] SECTION IS CHANGED AND THE MENU CORE RESTARTS. \
                 WITH HDMI CONNECTED TOO, ITS PICTURE IS SQUASHED, AND MISTERSTATION'S OWN MENU \
                 CORE IS NOT USED.\nCONTINUE?",
            ),
            &[&output_label(output)],
        )
    };
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::confirm(&text, tr("YES"), tr("NO"), move || {
        let set = backend.clone();
        let restart = backend.clone();
        screen.act(
            tr("CHANGING THE CRT OUTPUT..."),
            move || set.set_crt(output),
            move |result| match result {
                Ok(true) => {
                    // after this event: releasing the UI closes the window
                    let restart = restart.clone();
                    window::defer(move || {
                        if let Err(e) = restart.restart_menu() {
                            system_screen::message_fmt(
                                tr("THE MENU CORE DID NOT RESTART:\n{}"),
                                &e,
                            );
                        }
                    });
                }
                Ok(false) => {}
                Err(e) => {
                    system_screen::message_fmt(tr("COULD NOT CHANGE THE CRT OUTPUT:\n{}"), &e);
                }
            },
        );
    });
}

#[cfg(test)]
mod tests;
