//! PAIR BLUETOOTH PADS AUTOMATICALLY on a Batocera installation
//! (Batocera's `ThreadedBluetooth`, `es-app/src/ThreadedBluetooth.cpp`),
//! re-implemented from its behavior; not part of RetroPie ES.
//!
//! `batocera-bluetooth trust input` runs on a thread of its own: for 60 s
//! the Bluetooth agent pairs and trusts the pads it finds, and the
//! script's status lines show on a progress card (SCANNING BLUETOOTH) at
//! the top right, while the user keeps using the menus. One at a time.
//!
//! Cost: nothing until started; the thread and the card live as long as
//! the script (about a minute).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::api_system::{self, runner};
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::window;

/// `ICONINDEX`: FontAwesome's cogs.
const ICON_INDEX: &str = "\u{f085} ";

/// `mInstance != nullptr`.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// `ThreadedBluetooth::isRunning()`.
pub fn is_running() -> bool {
    RUNNING.load(Ordering::Acquire)
}

/// `ThreadedBluetooth::start(window)`: the automatic pairing, or BLUETOOTH
/// SCAN IS ALREADY RUNNING.
pub fn start() {
    if RUNNING.swap(true, Ordering::AcqRel) {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr(
            "BLUETOOTH SCAN IS ALREADY RUNNING.",
        ))));
        return;
    }

    let notification = window::create_async_notification_component(true);
    notification.update_title(&format!("{ICON_INDEX}{}", tr("SCANNING BLUETOOTH")));
    notification.update_text(tr("Searching for devices..."), "");

    runner::spawn(
        "bt-pairing",
        runner::carry(move || {
            api_system::scan_new_bluetooth(&|info: &str| {
                // updateNotificationComponentContent
                if info.is_empty() {
                    return;
                }
                notification.update_percent(-1);
                notification.update_text(info, "");
            });
            // ~ThreadedBluetooth
            notification.close();
            RUNNING.store(false, Ordering::Release);
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::api_system::runner::{reset, set_output, take_commands};
    use crate::app::guis::gui_settings::test_util::{Env, top_is};

    #[test]
    fn pairing_runs_the_script_and_ends() {
        let _env = Env::new();
        reset();
        set_output(
            "batocera-bluetooth trust input",
            &["Searching...", "Pairing 00:11:22:33:44:55"],
            0,
        );
        assert!(!is_running());
        start();
        // the fake runs the thread at once
        assert!(!is_running());
        assert_eq!(take_commands(), ["batocera-bluetooth trust input"]);
        assert!(!top_is::<GuiMsgBox>());
    }

    #[test]
    fn a_second_pairing_is_refused() {
        let _env = Env::new();
        reset();
        RUNNING.store(true, Ordering::Release);
        start();
        assert!(top_is::<GuiMsgBox>());
        assert!(take_commands().is_empty());
        RUNNING.store(false, Ordering::Release);
    }
}
