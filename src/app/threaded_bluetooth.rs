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
use crate::core::components::async_notification_component::AsyncNotificationHandle;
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

    // a thread that cannot start drops its job unrun: the card closes and
    // the scan ends, as when the script cannot run (see `Running`)
    if let Err(e) = runner::spawn("bt-pairing", runner::carry(pairing(notification))) {
        log::error!("Cannot start the bt-pairing thread: {e}");
    }
}

/// `~ThreadedBluetooth`: the card closed, the scan no longer running.
/// Also when the thread could not start (the job is then dropped without
/// running; Batocera's `std::thread` throws and the program ends), which
/// left the scan "running" and its card shown until a restart.
struct Running(AsyncNotificationHandle);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.close();
        RUNNING.store(false, Ordering::Release);
    }
}

/// The thread's job: the script, its lines on the card.
fn pairing(notification: AsyncNotificationHandle) -> impl FnOnce() + Send + 'static {
    let running = Running(notification);
    move || {
        api_system::scan_new_bluetooth(&|info: &str| {
            // updateNotificationComponentContent
            if info.is_empty() {
                return;
            }
            running.0.update_percent(-1);
            running.0.update_text(info, "");
        });
        drop(running);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::api_system::runner::{reset, set_output, set_spawn_failure, take_commands};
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

    /// A thread that cannot start drops its job: the scan ends with it.
    #[test]
    fn a_job_dropped_unrun_ends_the_scan() {
        let _env = Env::new();
        reset();
        RUNNING.store(true, Ordering::Release);
        let card = window::create_async_notification_component(true);
        let job = pairing(card);
        assert!(is_running());
        drop(job);
        assert!(!is_running());
        assert!(take_commands().is_empty());
    }

    /// The pairing thread cannot start: the scan ends, nothing runs.
    #[test]
    fn a_pairing_thread_that_cannot_start_ends_the_scan() {
        let _env = Env::new();
        reset();
        set_spawn_failure(true);
        start();
        assert!(!is_running());
        assert!(take_commands().is_empty());
        assert!(!top_is::<GuiMsgBox>());
        // a new scan can start
        set_spawn_failure(false);
        start();
        assert_eq!(take_commands(), ["batocera-bluetooth trust input"]);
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
