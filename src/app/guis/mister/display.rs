//! SYSTEM SETTINGS > DISPLAY (MiSTer): where MiSTerStation's screen goes.
//!
//! SCREEN ROTATION (Batocera's display rotation row: 0, 90, 180 or 270
//! degrees clockwise) and SCREEN OFFSET X / Y (the picture moved by that
//! many pixels): ES's `ScreenRotate` and `ScreenOffsetX/Y`, which ES takes
//! from its command line only, kept across restarts in
//! `SavedScreenRotate` and `SavedScreenOffsetX/Y`. Applied when the menu
//! closes by taking the screen again (the display is recreated at each
//! acquisition); a quarter turn gives a portrait screen, the menus then
//! close and the views are rebuilt for its size.
//!
//! Cost: nothing until opened (no I/O to open it). A rotation or offset
//! change takes the screen again once (an F9 round trip at most, the
//! display recreated).

use std::rc::Rc;
use std::sync::Arc;

use super::system_screen::Loaded;
use crate::app::guis::gui_settings::GuiSettings;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::gui_component;
use crate::core::locale::{n_, tr};
use crate::core::settings;

const TITLE: &str = n_("DISPLAY");

/// The largest SCREEN OFFSET, in pixels either way.
pub const MAX_OFFSET: i32 = 100;

/// The SCREEN ROTATION choices: label, quarter turns clockwise.
const ROTATIONS: [(&str, &str); 4] = [
    (n_("0 DEGREES"), "0"),
    (n_("90 DEGREES"), "1"),
    (n_("180 DEGREES"), "2"),
    (n_("270 DEGREES"), "3"),
];

/// What the screen needs from the system (a fake in tests).
pub trait DisplayBackend: Send + Sync {
    /// The screen's rotation and offsets applied by taking the screen
    /// again (GUI thread).
    fn apply_placement(&self, rotate: i32, offset_x: i32, offset_y: i32);
}

/// The real system.
pub struct SystemDisplay;

impl DisplayBackend for SystemDisplay {
    fn apply_placement(&self, rotate: i32, offset_x: i32, offset_y: i32) {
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
    Loaded::open_with(tr(TITLE), (), || (), move |s, (), _| build(s, &backend));
}

fn build(s: &mut GuiSettings, backend: &Arc<dyn DisplayBackend>) {
    let rotate = settings::get_int("ScreenRotate");
    let rotation = OptionListComponent::<String>::new(tr("SCREEN ROTATION"), false);
    {
        let values: Vec<(&str, &str)> = ROTATIONS.iter().map(|&(l, v)| (tr(l), v)).collect();
        rotation
            .borrow_mut()
            .add_range(&values, &rotate.clamp(0, 3).to_string());
    }
    s.add_with_label(tr("SCREEN ROTATION"), rotation.clone());
    let offset_x = offset_slider(s, tr("SCREEN OFFSET X"), "ScreenOffsetX");
    let offset_y = offset_slider(s, tr("SCREEN OFFSET Y"), "ScreenOffsetY");
    let apply = backend.clone();
    s.add_save_func(move || {
        let r = rotation.borrow().get_selected().parse().unwrap_or(0);
        let x = offset_x.borrow().get_value().round() as i32;
        let y = offset_y.borrow().get_value().round() as i32;
        let now = (
            settings::get_int("ScreenRotate"),
            settings::get_int("ScreenOffsetX"),
            settings::get_int("ScreenOffsetY"),
        );
        if now == (r, x, y) {
            return;
        }
        for (live, saved, v) in [
            ("ScreenRotate", settings::SAVED_SCREEN_ROTATE, r),
            ("ScreenOffsetX", settings::SAVED_SCREEN_OFFSET_X, x),
            ("ScreenOffsetY", settings::SAVED_SCREEN_OFFSET_Y, y),
        ] {
            settings::set_int(live, v);
            settings::set_int(saved, v);
        }
        log::info!("Screen rotation {r}, offset {x},{y} (DISPLAY)");
        apply.apply_placement(r, x, y);
    });
}

/// A SCREEN OFFSET slider showing the setting `live`.
fn offset_slider(
    s: &mut GuiSettings,
    label: &str,
    live: &str,
) -> Rc<std::cell::RefCell<SliderComponent>> {
    let slider = gui_component::make(SliderComponent::new(
        -MAX_OFFSET as f32,
        MAX_OFFSET as f32,
        1.0,
        "px",
    ));
    slider
        .borrow_mut()
        .set_value(settings::get_int(live).clamp(-MAX_OFFSET, MAX_OFFSET) as f32);
    s.add_with_label(label, slider.clone());
    slider
}

#[cfg(test)]
mod tests;
