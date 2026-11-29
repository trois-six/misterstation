//! START UPDATE of a Batocera installation: Batocera's `GuiUpdate` and
//! `ThreadedUpdater`, re-implemented from their behavior. The network is
//! checked and `batocera-config canupdate` asked behind the busy
//! animation; with an update, a question names the versions (or warns of
//! unofficial system changes), then `batocera-upgrade` runs on a thread of
//! its own, its output moving a card ("UPDATING BATOCERA", the step and a
//! bar from its `<text> >>> <percent>` lines). Once it succeeded the card
//! says UPDATE IS READY / REBOOT TO APPLY until the restart, and the menu's
//! entry becomes APPLY UPDATE (restarting); a failure is a toast.
//!
//! START LOCAL MEDIA UPDATE (shown when `batocera-upgrade
//! --check-media-upgrade` finds a `boot.tar.xz` on a drive): REALLY UPDATE
//! FROM LOCAL MEDIA?, then the same updater thread and card running
//! `batocera-upgrade --media-upgrade --media`, no network check.
//!
//! Update progress without polling: the updater thread blocks on the
//! script's pipe and wakes the UI only when a line changes the card. Once
//! the update is ready the thread ends (Batocera's sleeps 12 hours to keep
//! the card); the card's handle is kept instead, so nothing runs while the
//! card waits for the restart.
//!
//! Batocera bug fixed: with an update whose version `canupdate` did not
//! print on one line, Batocera showed nothing and its busy screen stayed
//! over the menus, eating every input; the question is then "REALLY
//! UPDATE?" (the message Batocera starts from).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use super::super::super::gui_loading::GuiLoading;
use crate::app::api_system;
use crate::app::content_installer;
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::window::{self, UiThread};

/// `GuiUpdateState::State`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum UpdateState {
    NoUpdate = 0,
    UpdaterRunning = 1,
    UpdateReady = 2,
}

/// `GuiUpdate::state`.
static STATE: AtomicU8 = AtomicU8::new(UpdateState::NoUpdate as u8);

/// The card of an update ready, kept until the restart.
static READY_CARD: Mutex<Option<AsyncNotificationHandle>> = Mutex::new(None);

/// `GuiUpdate::state`.
pub(in super::super) fn state() -> UpdateState {
    match STATE.load(Ordering::Acquire) {
        1 => UpdateState::UpdaterRunning,
        2 => UpdateState::UpdateReady,
        _ => UpdateState::NoUpdate,
    }
}

fn set_state(state: UpdateState) {
    STATE.store(state as u8, Ordering::Release);
}

/// Tests: back to no update, the card closed.
#[cfg(test)]
pub(super) fn reset_for_test() {
    set_state(UpdateState::NoUpdate);
    if let Some(card) = READY_CARD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        card.close();
    }
}

/// Tests: an updater runs.
#[cfg(test)]
pub(super) fn set_running_for_test() {
    set_state(UpdateState::UpdaterRunning);
}

/// What the check found (`mState` 1, 3 or 6, and `mUpdateVersion`).
enum Check {
    /// 1: an update, and its version when `canupdate` printed one line.
    Available(Option<String>),
    /// 3: no network.
    PingError,
    /// 6.
    NoUpdate,
}

/// `GuiUpdate(window)`: the check behind the busy animation, then its
/// question or message.
pub(in super::super) fn open() {
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("WORKING..."),
        |_| {
            // threadPing
            if !api_system::ping() {
                log::error!("GuiUpdate : Ping failed");
                return Check::PingError;
            }
            let (can, lines) = api_system::can_update();
            if can {
                log::info!("GuiUpdate : Update available");
                Check::Available((lines.len() == 1).then(|| lines[0].clone()))
            } else {
                log::info!("GuiUpdate : No update available");
                Check::NoUpdate
            }
        },
        Some(Box::new(|check: Check| match check {
            Check::Available(version) => ask(version),
            Check::PingError => message(tr("NETWORK CONNECTION NEEDED")),
            Check::NoUpdate => message(tr("NO UPDATE AVAILABLE")),
        })),
    )));
}

fn message(text: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        text,
        tr("OK"),
        None,
        "",
        None,
        "",
        None,
    )));
}

/// The question of `mState == 1`.
fn ask(version: Option<String>) {
    let text = match &version {
        // see the module documentation
        None => tr("REALLY UPDATE?").to_owned(),
        Some(version) => {
            if api_system::get_version(true) == "none" {
                locale::fmt(
                    tr("YOU ARE CURRENTLY USING VERSION {}\nDO YOU WANT TO UPDATE TO VERSION {}?"),
                    &[&api_system::get_version(false), version],
                )
            } else {
                locale::fmt(
                    tr(
                        "UNOFFICIAL SYSTEM MODIFICATIONS DETECTED.\nUPGRADING COULD BREAK YOUR SYSTEM.\nDO YOU WANT TO UPDATE TO VERSION {}?",
                    ),
                    &[version],
                )
            }
        }
    };
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(&text, start_updater)));
}

/// START LOCAL MEDIA UPDATE: Batocera's question, then
/// `new ThreadedUpdater(window, "LOCAL")`.
///
/// Batocera bug fixed: Batocera started a second `batocera-upgrade` while
/// one was running (two writers of `/boot`); it says UPDATER IS ALREADY
/// RUNNING then, as START UPDATE does.
pub(in super::super) fn open_local() {
    if state() == UpdateState::UpdaterRunning {
        message(tr("UPDATER IS ALREADY RUNNING"));
        return;
    }
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(
        tr("REALLY UPDATE FROM LOCAL MEDIA?"),
        || start_updater_from(true),
    )));
}

/// `new ThreadedUpdater(window)`.
fn start_updater() {
    start_updater_from(false);
}

/// `new ThreadedUpdater(window, local ? "LOCAL" : "WWW")`.
fn start_updater_from(local: bool) {
    set_state(UpdateState::UpdaterRunning);
    let ui = window::ui_thread();
    let card = ui.create_async_notification(true);
    let label = locale::fmt(tr("UPDATING {}"), &[&api_system::get_application_name()]);
    card.update_title(&format!("\u{F019} {label}"));

    let spawned = std::thread::Builder::new()
        .name("updater".to_owned())
        .spawn({
            let card = card.clone();
            let ui = ui.clone();
            move || thread_update(&card, &ui, local)
        });
    if let Err(e) = spawned {
        log::error!("GuiUpdate: cannot start the updater thread: {e}");
        set_state(UpdateState::NoUpdate);
        card.close();
    }
}

/// `ThreadedUpdater::threadUpdate` (`local`: from a `boot.tar.xz` on a
/// drive).
fn thread_update(card: &AsyncNotificationHandle, ui: &UiThread, local: bool) {
    let progress = |info: &str| content_installer::update_notification_content(card, info);
    let (last, code) = if local {
        api_system::update_system_from_media(&progress)
    } else {
        api_system::update_system(&progress)
    };

    if code == 0 {
        set_state(UpdateState::UpdateReady);
        card.update_title(&format!("\u{F019} {}", tr("UPDATE IS READY")));
        card.update_text(tr("REBOOT TO APPLY"), "");
        // kept until the restart (see the module documentation)
        *READY_CARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(card.clone());
    } else {
        set_state(UpdateState::NoUpdate);
        let error = format!("{}: {last}", tr("AN ERROR OCCURRED"));
        ui.display_notification_message(&error, -1);
        card.close();
    }
}
