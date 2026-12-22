//! Batocera's control center drawn by the frontend (a Batocera
//! installation only; not built for the MiSTer): a card of controls
//! described by the system's `controlcenter.xml`.
//!
//! * [`toggle_in_process`]: in front of the games lists, on the
//!   frontend's own window;
//! * `process`: over a running game or on another screen, the second
//!   program `batocera-controlcenter` starts (`--controlcenter`).
//!
//! See `docs/porting/batocera-control-center.md`.

mod card;
mod catalog;
mod history;
mod model;
#[cfg(feature = "sdl")]
mod process;
mod shell;
mod spectrum;
mod text_viewer;

use std::cell::Cell;
use std::net::SocketAddr;

use self::card::{GuiControlCenter, Host, Setup};
use crate::app::services;
use crate::core::components::video_component::get_ticks;
use crate::core::gui_component::{self, ComponentId};
use crate::core::installation;
use crate::core::renderer;
use crate::core::window;

/// Starts the second program hidden.
pub const HIDDEN_OPTION: &str = "--controlcenter-hidden";

/// The second program's options on the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// `--controlcenter`: this program is the second one.
    pub enabled: bool,
    pub hidden: bool,
    /// `--controlcenter-xml`: the file describing the card.
    pub xml: String,
    /// `--controlcenter-screen`: `primary`, `secondary`, an index or an
    /// output.
    pub screen: String,
}

/// Runs the second program; its exit code.
#[must_use]
pub fn run(argv: &[String], options: &Options) -> i32 {
    #[cfg(feature = "sdl")]
    {
        process::run(argv, options)
    }
    #[cfg(not(feature = "sdl"))]
    {
        let _ = (argv, options);
        log::error!("ControlCenter: this build has no SDL window");
        1
    }
}

/// The user's own card, then the system's.
const XML_PATHS: [&str; 2] = [
    "/userdata/system/configs/controlcenter/controlcenter.xml",
    "/usr/share/batocera/controlcenter/controlcenter.xml",
];

/// One press may arrive twice, from the frontend and from Batocera's
/// hotkeys.
const TOGGLE_MS: u32 = 1000;

thread_local! {
    /// The card shown on the frontend's window.
    static CARD: Cell<Option<ComponentId>> = const { Cell::new(None) };
    static TOGGLED_AT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The file describing the card; `None`: this system has none.
fn default_xml() -> Option<&'static str> {
    XML_PATHS
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
}

/// The frontend's web API.
fn api() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], services::PORT))
}

/// Whether the card can show on the frontend's window: with several
/// screens it shows on another one, over a game the frontend is hidden.
/// (Batocera bug fixed: without a `controlcenter.xml` its web API answered
/// that the card shows.)
#[must_use]
pub fn is_in_front() -> bool {
    installation::is_batocera()
        && !services::game_running()
        && crate::core::backend::screen_count() <= 1
        && default_xml().is_some()
}

/// Shows or hides the card on the frontend's window; false when it is for
/// `batocera-controlcenter` to show it.
#[must_use]
pub fn toggle_in_process() -> bool {
    if !is_in_front() {
        return false;
    }
    toggle(default_xml())
}

fn toggle(xml: Option<&str>) -> bool {
    let now = get_ticks();
    if TOGGLED_AT
        .get()
        .is_some_and(|at| now.wrapping_sub(at) < TOGGLE_MS)
    {
        return true;
    }
    TOGGLED_AT.set(Some(now));

    let shown = CARD
        .get()
        .is_some_and(|id| card::with_card(id, GuiControlCenter::close));
    if shown {
        return true;
    }
    let Some(xml) = xml else {
        return false;
    };
    #[allow(clippy::cast_precision_loss)]
    let mut card = GuiControlCenter::new(&Setup {
        host: Host::Frontend,
        xml,
        fit_content: true,
        output_height: renderer::get_screen_height() as f32,
        api: api(),
        history: Some(history::File::system()),
    });
    card.open();
    CARD.set(Some(gui_component::GuiComponent::id(&card)));
    window::push_gui(gui_component::make(card));
    true
}

#[cfg(test)]
mod tests;
