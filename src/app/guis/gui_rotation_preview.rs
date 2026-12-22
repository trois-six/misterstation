//! The screen rotation preview: not an ES file, re-implemented from the
//! behaviour of Degauss's Folder Options and Display rotation (its
//! README; Degauss's code is not used).
//!
//! A new rotation (a folder's FOLDER SCREEN ROTATION, MiSTer's SCREEN
//! ROTATION) is applied at once, not saved: once the display is opened
//! again turned and the views rebuilt for it, a question asks whether to
//! keep it. KEEP (A on its button) saves it; REVERT, the back button, or
//! 15 seconds without an answer (a countdown in the question) bring the
//! previous rotation back, unsaved. A screen turned for the wrong monitor
//! can be unreadable: doing nothing reverts. MiSTer's INI profile (VIDEO &
//! AUDIO > PROFILE IN USE), which can change the video mode, is asked the
//! same way ([`ask`], [`Subject::IniProfile`]).
//!
//! * [`arm`] records what keeping and reverting do, before the display is
//!   asked to turn; [`on_turned`] (the display opened again) makes the
//!   question ready, or keeps at once when the screen did not turn (no
//!   change to judge); [`show_ready`] (the main loop, after a size
//!   change's rebuild) pushes it.
//! * The countdown runs on the question's own frame updates; between two
//!   seconds the main loop's wait ends at the next second
//!   (`power_saver::wake_in`): no timer, no thread.
//!
//! Cost: one cell read per main loop step while no preview is pending;
//! nothing else until a rotation changes.

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::{frame_elision, power_saver, window};

/// Degauss's wait before the previous rotation comes back.
pub const TIMEOUT_MS: i32 = 15_000;

/// What keeping or reverting the new rotation does.
pub type Action = Box<dyn FnOnce()>;

/// What is previewed: the question's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// A screen rotation.
    Rotation,
    /// MiSTer's INI profile (VIDEO & AUDIO > PROFILE IN USE).
    IniProfile,
}

/// A preview between [`arm`] and the question's answer.
enum Pending {
    /// The display is asked to turn.
    Armed(Action, Action),
    /// The display turned: the question is to be shown.
    Ready(Subject, Action, Action),
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// Records a preview: `keep` saves the new rotation, `revert` brings the
/// previous one back. Call before asking the display to turn. A preview
/// still pending is kept first (its rotation is the one now shown).
pub fn arm(keep: impl FnOnce() + 'static, revert: impl FnOnce() + 'static) {
    replace(Pending::Armed(Box::new(keep), Box::new(revert)));
}

/// Records a preview already shown on the screen (`subject`, the display
/// taken again): its question comes at the main loop's next step, after
/// the views' rebuild when the screen's size changed too.
#[cfg_attr(not(any(feature = "mister-system", test)), allow(dead_code))]
pub fn ask(subject: Subject, keep: impl FnOnce() + 'static, revert: impl FnOnce() + 'static) {
    replace(Pending::Ready(subject, Box::new(keep), Box::new(revert)));
}

fn replace(preview: Pending) {
    let earlier = PENDING.with(|p| p.replace(Some(preview)));
    if let Some(Pending::Armed(keep, _) | Pending::Ready(_, keep, _)) = earlier {
        keep();
    }
}

/// The display was opened again (`turned`: at another rotation than the
/// one shown before): an armed preview's question becomes ready, or, when
/// the screen did not turn, the new choice is kept at once.
pub fn on_turned(turned: bool) {
    let armed = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        match p.take() {
            Some(Pending::Armed(keep, revert)) if turned => {
                *p = Some(Pending::Ready(Subject::Rotation, keep, revert));
                None
            }
            Some(Pending::Armed(keep, _)) => Some(keep),
            other => {
                *p = other;
                None
            }
        }
    });
    if let Some(keep) = armed {
        keep();
    }
}

/// Pushes the question of a preview whose display turned (the main loop,
/// once the views are rebuilt for the new size).
pub fn show_ready() {
    let ready = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        match p.take() {
            Some(Pending::Ready(subject, keep, revert)) => Some((subject, keep, revert)),
            other => {
                *p = other;
                None
            }
        }
    });
    if let Some((subject, keep, revert)) = ready {
        window::push_gui(gui_component::make(GuiRotationPreview::new(
            subject, keep, revert,
        )));
    }
}

/// Whether a preview waits for its display to turn or its question.
#[cfg(test)]
#[must_use]
pub fn is_pending() -> bool {
    PENDING.with(|p| p.borrow().is_some())
}

/// The question's text with `left_ms` milliseconds left.
fn message(subject: Subject, left_ms: i32) -> String {
    let seconds = seconds_left(left_ms);
    let count = u64::from(seconds.unsigned_abs());
    let (question, countdown) = match subject {
        Subject::Rotation => (
            tr("KEEP THIS SCREEN ROTATION?"),
            locale::ngettext(
                "THE PREVIOUS ROTATION COMES BACK IN {} SECOND.",
                "THE PREVIOUS ROTATION COMES BACK IN {} SECONDS.",
                count,
            ),
        ),
        Subject::IniProfile => (
            tr("KEEP THIS INI PROFILE?"),
            locale::ngettext(
                "THE PREVIOUS PROFILE COMES BACK IN {} SECOND.",
                "THE PREVIOUS PROFILE COMES BACK IN {} SECONDS.",
                count,
            ),
        ),
    };
    format!("{question}\n{}", locale::fmt(countdown, &[&seconds]))
}

/// The whole seconds shown with `left_ms` left (rounded up: 15 at once,
/// 1 in the last second).
pub(crate) fn seconds_left(left_ms: i32) -> i32 {
    (left_ms.max(0) + 999) / 1000
}

/// The milliseconds before the seconds shown with `left_ms` left change.
pub(crate) fn until_next_second(left_ms: i32) -> i32 {
    (left_ms.max(1) - 1) % 1000 + 1
}

/// The question: KEEP or REVERT, with the countdown.
pub struct GuiRotationPreview {
    base: GuiComponentBase,
    subject: Subject,
    msg_box: Rc<RefCell<GuiMsgBox>>,
    /// Taken by the first answer (a button, back or the time out).
    actions: Rc<RefCell<Option<(Action, Action)>>>,
    left_ms: i32,
    shown_seconds: i32,
}

impl GuiRotationPreview {
    fn new(subject: Subject, keep: Action, revert: Action) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let actions = Rc::new(RefCell::new(Some((keep, revert))));
        let button = |keep: bool| {
            let actions = actions.clone();
            Rc::new(move || {
                window::remove_gui(id);
                answer(subject, &actions, keep);
            }) as Rc<dyn Fn()>
        };
        let msg_box = gui_component::make(GuiMsgBox::new_ex(
            &message(subject, TIMEOUT_MS),
            tr("KEEP"),
            Some(button(true)),
            tr("REVERT"),
            Some(button(false)),
            "",
            None,
        ));
        base.add_child(msg_box.clone());
        power_saver::wake_in(until_next_second(TIMEOUT_MS));
        Self {
            base,
            subject,
            msg_box,
            actions,
            left_ms: TIMEOUT_MS,
            shown_seconds: seconds_left(TIMEOUT_MS),
        }
    }

    /// The milliseconds left before the previous rotation comes back.
    #[cfg(test)]
    #[must_use]
    pub fn left_ms(&self) -> i32 {
        self.left_ms
    }

    /// The question box.
    #[cfg(test)]
    #[must_use]
    pub fn msg_box(&self) -> &Rc<RefCell<GuiMsgBox>> {
        &self.msg_box
    }
}

/// Answers the question on top of the window stack (tests of the screens
/// that preview): false when it is not there.
#[cfg(test)]
#[must_use]
pub fn answer_shown(keep: bool) -> bool {
    let Some(top) = window::peek_gui() else {
        return false;
    };
    let (subject, actions) = {
        let top = top.borrow();
        let Some(preview) = top.as_any().downcast_ref::<GuiRotationPreview>() else {
            return false;
        };
        window::remove_gui(preview.id());
        (preview.subject, preview.actions.clone())
    };
    answer(subject, &actions, keep);
    window::flush_deferred();
    true
}

/// Runs the answer (`keep`, else revert) once.
fn answer(subject: Subject, actions: &Rc<RefCell<Option<(Action, Action)>>>, keep: bool) {
    let taken = actions.borrow_mut().take();
    if let Some((on_keep, on_revert)) = taken {
        let what = match subject {
            Subject::Rotation => "Screen rotation",
            Subject::IniProfile => "INI profile",
        };
        if keep {
            log::info!("{what} kept");
            on_keep();
        } else {
            log::info!("{what} reverted");
            on_revert();
        }
    }
}

impl GuiComponent for GuiRotationPreview {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.msg_box.borrow_mut().input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.actions.borrow().is_none() {
            return;
        }
        self.left_ms -= delta_time.max(0);
        if self.left_ms <= 0 {
            window::remove_gui(self.id());
            answer(self.subject, &self.actions, false);
            return;
        }
        let seconds = seconds_left(self.left_ms);
        if seconds != self.shown_seconds {
            self.shown_seconds = seconds;
            self.msg_box
                .borrow()
                .set_message(&message(self.subject, self.left_ms));
            frame_elision::request();
        }
        // the main loop's wait ends at the next second
        power_saver::wake_in(until_next_second(self.left_ms));
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.msg_box.borrow_mut().get_help_prompts()
    }
}

#[cfg(test)]
mod tests;
