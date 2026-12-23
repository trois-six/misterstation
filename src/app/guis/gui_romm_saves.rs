//! The synchronization of a game's saves with RomM around its launch
//! (Batocera's `GuiRommSaves`), on a Batocera installation: a popup before
//! the game (four seconds at most when the server is away), nothing on
//! screen after it. A conflict asks the user.

use std::collections::HashSet;
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_loading::{GuiLoading, run_in_background};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::romm::client::Error;
use crate::app::romm::mapping;
use crate::app::romm::saves::{self, Check, Choice, Conflict, Job};
use crate::app::save_states;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::{GuiMsgBox, GuiMsgBoxIcon};
use crate::core::locale::{self, tr};
use crate::core::window;

/// What goes on once the saves are settled.
type Next = Rc<dyn Fn()>;

thread_local! {
    /// The games whose softcore save the user accepted in hardcore mode,
    /// until their launch.
    static CONFIRMED: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::default();
}

/// Synchronizes the saves of `game`, then calls `next`; `false` when there
/// is nothing to do (not a game of the server, just synchronized): the
/// caller goes on.
pub fn sync_then(game: &FileDataRef, next: impl Fn() + 'static) -> bool {
    let Some(job) = saves::job(game).filter(|j| !saves::is_checked(j)) else {
        return false;
    };
    sync_job(job, Rc::new(next));
    true
}

fn sync_job(job: Job, next: Next) {
    let asked = job.clone();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("SYNCING SAVES WITH ROMM..."),
        move |_| saves::before_launch(&asked),
        Some(Box::new(move |check| {
            match check {
                Check::Conflict(conflict, date) => {
                    ask(&job, &conflict, &date, &next);
                    return;
                }
                Check::Offline => window::display_notification_message(
                    tr("ROMM NOT REACHED: LOCAL SAVE USED"),
                    -1,
                ),
                Check::Failed(e) => {
                    log::warn!("RomM: save of {}: {e}", job.name);
                    window::display_notification_message(tr("SAVES NOT SYNCED WITH ROMM"), -1);
                }
                Check::Ready => {}
            }
            ready(&job, &next);
        })),
    )));
}

fn ready(job: &Job, next: &Next) {
    saves::refresh_states();
    saves::mark_checked(job);
    next();
}

/// Before a launch: [`sync_then`], then the question about a save made
/// outside hardcore mode; `false` when the launch goes on.
pub fn before_launch(game: &FileDataRef, next: impl Fn() + Clone + 'static) -> bool {
    let Some(job) = saves::job(game) else {
        return false;
    };
    // a state was chosen after a synchronization: it must stay
    if !save_states::is_state_chosen(game) && sync_then(game, next.clone()) {
        return true;
    }
    let path = game.get_source_file_data().get_path().to_owned();
    if CONFIRMED.with_borrow_mut(|c| c.remove(&path)) {
        return false;
    }
    let Some(device) = saves::softcore_save(&job) else {
        return false;
    };
    ask_softcore(job, &device, path, next);
    true
}

/// The question about a save made outside hardcore mode on `device`.
fn ask_softcore(job: Job, device: &str, path: String, next: impl Fn() + 'static) {
    let question = if device.is_empty() {
        tr("This in-game save was made outside hardcore mode on this device. Play it in hardcore mode anyway?")
            .to_owned()
    } else {
        locale::fmt(
            tr(
                "This in-game save was made outside hardcore mode on {}. Play it in hardcore mode anyway?",
            ),
            &[&device],
        )
    };
    ask_box(
        GuiMsgBoxIcon::Question,
        &format!("{}\n{question}", job.name),
        (tr("PLAY"), move || {
            CONFIRMED.with_borrow_mut(|c| c.insert(path.clone()));
            saves::mark_checked(&job);
            next();
        }),
        (tr("CANCEL"), || {}),
    );
}

fn ask_box(
    icon: GuiMsgBoxIcon,
    text: &str,
    first: (&str, impl Fn() + 'static),
    second: (&str, impl Fn() + 'static),
) {
    window::push_gui(gui_component::make(GuiMsgBox::new_with_icon(
        text,
        first.0,
        Some(Rc::new(first.1)),
        second.0,
        Some(Rc::new(second.1)),
        "",
        None,
        icon,
    )));
}

/// A game being played, whose saves are sent once it is over.
pub struct Playing {
    job: Job,
    from_auto: bool,
}

impl Playing {
    /// `None` when its saves are not synchronized.
    pub fn new(game: &FileDataRef) -> Option<Self> {
        let job = saves::job(game)?;
        let args = save_states::launch_args(&game.get_source_file_data());
        Some(Self {
            job,
            from_auto: args.autosave == Some(true),
        })
    }

    /// The game is over: its saves are sent in the background; asks first
    /// when it replaced the automatic state of another device without
    /// having started from it.
    pub fn over(self) {
        let job = self.job;
        let other = if self.from_auto {
            None
        } else {
            saves::replaced_auto(&job)
        };
        let Some(other) = other else {
            run_in_background(move || saves::after_game(&job));
            return;
        };
        let text = locale::fmt(
            tr(
                "This session replaced the autosave from {} without starting from it. Which autosave do you keep?",
            ),
            &[&device_name(&other)],
        );
        let again = job.clone();
        ask_box(
            GuiMsgBoxIcon::Question,
            &format!("{}\n{text}", job.name),
            (tr("THIS SESSION'S"), move || {
                let job = job.clone();
                run_in_background(move || saves::after_game(&job));
            }),
            (tr("THE OTHER ONE"), move || {
                let job = again.clone();
                let ui = window::ui_thread();
                run_in_background(move || {
                    saves::restore_auto_then_send(&job);
                    ui.post(saves::refresh_states);
                });
            }),
        );
    }
}

fn device_name(device: &str) -> String {
    if device.is_empty() {
        tr("another device").to_owned()
    } else {
        device.to_owned()
    }
}

/// A date of the server, in the local time.
fn local_date(date: &str) -> String {
    mapping::epoch(date)
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// SAVE CONFLICT.
fn ask(job: &Job, conflict: &Conflict, here: &str, next: &Next) {
    let mut cloud = device_name(&conflict.device);
    let when = local_date(&conflict.date);
    if !when.is_empty() {
        cloud = format!("{cloud}, {when}");
    }
    let mut s = GuiSettings::new(if conflict.hardcore {
        tr("REPLACE A HARDCORE SAVE?")
    } else {
        tr("SAVE CONFLICT")
    });
    s.set_subtitle(&job.name);
    let close = s.close_handle();
    let mut row = |label: &str, description: &str, choice: Choice| {
        let (close, job, next) = (close.clone(), job.clone(), next.clone());
        s.add_with_description(
            label,
            description,
            None,
            Some(Rc::new(move || {
                close();
                run_choice(&job, choice, &next);
            })),
            false,
            false,
        );
    };
    let server = (
        tr("USE THE CLOUD SAVE"),
        locale::fmt(tr("From {}. Yours is kept as a backup."), &[&cloud]),
    );
    if conflict.hardcore {
        row(
            tr("REPLACE THE HARDCORE SAVE"),
            tr("The hardcore save stays in RomM's history."),
            Choice::ReplaceHardcore,
        );
        row(server.0, &server.1, Choice::Server);
    } else {
        row(server.0, &server.1, Choice::Server);
        let mut label = tr("KEEP THIS DEVICE'S SAVE").to_owned();
        if !here.is_empty() {
            label = format!("{label} ({here})");
        }
        row(
            &label,
            tr("It becomes the latest; the other one stays in history."),
            Choice::Local,
        );
        row(
            tr("KEEP BOTH"),
            tr("This device's save goes on in a channel of its own."),
            Choice::Both,
        );
    }
    // asked again at the next launch
    let (job, next) = (job.clone(), next.clone());
    s.menu()
        .borrow_mut()
        .add_button(tr("PLAY WITHOUT SYNCING"), tr("PLAY"), move || {
            close();
            ready(&job, &next);
        });
    window::push_gui(gui_component::make(s));
}

fn run_choice(job: &Job, choice: Choice, next: &Next) {
    let (asked, job, next) = (job.clone(), job.clone(), next.clone());
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("SYNCING SAVES WITH ROMM..."),
        move |_| saves::resolve(&asked, choice),
        Some(Box::new(move |result: Result<(), Error>| match result {
            Ok(()) => ready(&job, &next),
            Err(e) => {
                saves::refresh_states();
                ask_box(
                    GuiMsgBoxIcon::Warning,
                    &format!(
                        "{}\n{}",
                        tr("THE SAVE COULD NOT BE SYNCED WITH ROMM."),
                        e.message()
                    ),
                    (tr("PLAY ANYWAY"), move || ready(&job, &next)),
                    (tr("CANCEL"), || {}),
                );
            }
        })),
    )));
}

#[cfg(test)]
mod tests;
