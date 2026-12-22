//! Batocera's `GuiLoading<T>` (`es-app/src/guis/GuiLoading.h`): the "please
//! wait" popup that runs a slow call off the UI thread, then hands its
//! result to a callback on the UI thread. Re-implemented from Batocera's
//! behavior; not part of RetroPie ES.
//!
//! The popup covers the screen with the busy animation and a text the call
//! may change ([`GuiLoadingHandler::set_text`]); it fades in over 250 ms and
//! ignores input. Once the call returns, the popup closes and the callback
//! runs with the result.
//!
//! Lean difference with Batocera, which starts a thread per popup: the
//! calls run on one shared worker thread ([`run_in_background`]), started
//! when a call is queued and ended as soon as the queue is empty (no idle
//! thread). The call's end wakes the main loop through the window's
//! [`UiThread`] (no polling). A call that panics closes the popup without
//! calling the callback (Batocera would crash).
//!
//! MiSTerStation addition: a popup made [`GuiLoading::with_cancel`] can be
//! cancelled with the back button (shown in the help bar): it raises the
//! flag the call watches and says CANCELLING... until the call returns.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::core::animations::LambdaAnimation;
use crate::core::components::busy_component::BusyComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::Transform;
use crate::core::renderer;
use crate::core::window::{self, UiThread};

// The shared worker -----------------------------------------------------------

type Job = Box<dyn FnOnce() + Send>;

/// The jobs waiting for the worker, and whether the worker runs.
struct Worker {
    jobs: VecDeque<Job>,
    running: bool,
}

static WORKER: Mutex<Worker> = Mutex::new(Worker {
    jobs: VecDeque::new(),
    running: false,
});

/// Runs `job` on the shared background worker, after the jobs queued before
/// it. The worker thread is started on demand and ends when it has nothing
/// left to do. A panicking job is logged and does not stop the worker.
pub fn run_in_background(job: impl FnOnce() + Send + 'static) {
    let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
    worker.jobs.push_back(Box::new(job));
    if worker.running {
        return;
    }
    worker.running = true;
    let spawned = std::thread::Builder::new()
        .name("es-worker".to_owned())
        .spawn(worker_loop);
    if let Err(e) = spawned {
        // no thread: run the queue here rather than never
        log::error!("GuiLoading: cannot start the worker thread: {e}");
        worker.running = false;
        let jobs = std::mem::take(&mut worker.jobs);
        drop(worker);
        for job in jobs {
            run_job(job);
        }
    }
}

fn worker_loop() {
    loop {
        let job = {
            let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
            match worker.jobs.pop_front() {
                Some(job) => job,
                None => {
                    worker.running = false;
                    return;
                }
            }
        };
        run_job(job);
    }
}

fn run_job(job: Job) {
    if panic::catch_unwind(AssertUnwindSafe(job)).is_err() {
        log::error!("GuiLoading: a background call panicked");
    }
}

// GuiLoading ------------------------------------------------------------------

/// `IGuiLoadingHandler`: what the background call gets to report progress.
pub trait GuiLoadingHandler {
    /// `setText`: replaces the popup's text (any thread).
    fn set_text(&self, text: &str);
}

/// The state shared by the popup and its call.
struct Shared<T> {
    /// `mText` when changed (`mTextChanged`).
    text: Mutex<Option<String>>,
    /// `result`, once the call returned (`None` if it panicked).
    result: Mutex<Option<T>>,
    /// `!mRunning`.
    done: AtomicBool,
    ui: UiThread,
}

/// The handler given to the call.
struct Handler<T>(Arc<Shared<T>>);

impl<T> GuiLoadingHandler for Handler<T> {
    fn set_text(&self, text: &str) {
        let mut current = self.0.text.lock().unwrap_or_else(PoisonError::into_inner);
        if current.as_deref() != Some(text) {
            *current = Some(text.to_owned());
            drop(current);
            self.0.ui.wake();
        }
    }
}

/// Ends the popup whatever happens to the call (a panic included).
struct Completion<T>(Arc<Shared<T>>);

impl<T> Drop for Completion<T> {
    fn drop(&mut self) {
        self.0.done.store(true, Ordering::Release);
        self.0.ui.wake();
    }
}

/// The result callback (`mFunc2`).
pub type LoadingCallback<T> = Box<dyn FnOnce(T)>;

/// `class GuiLoading<T>`.
pub struct GuiLoading<T: Send + 'static> {
    base: GuiComponentBase,
    busy_anim: Rc<RefCell<BusyComponent>>,
    /// The busy component's label, for `setText`.
    busy_text: Option<ComponentRef>,
    shared: Arc<Shared<T>>,
    func2: Option<LoadingCallback<T>>,
    /// `mRunning`, as seen by the UI thread.
    running: bool,
    /// The flag the back button raises (see [`Self::with_cancel`]).
    cancel: Option<Arc<AtomicBool>>,
    /// What the back button also runs (see [`Self::with_cancel_action`]).
    on_cancel: Option<Box<dyn Fn()>>,
}

impl<T: Send + 'static> GuiLoading<T> {
    /// `GuiLoading(window, title, func, func2 = nullptr)`: starts `func` in
    /// the background; `func2` gets its result on the UI thread.
    pub fn new(
        title: &str,
        func: impl FnOnce(&dyn GuiLoadingHandler) -> T + Send + 'static,
        func2: Option<LoadingCallback<T>>,
    ) -> Self {
        let busy_anim = gui_component::make(BusyComponent::new());
        let busy_text = find_text(&busy_anim);

        let shared = Arc::new(Shared {
            text: Mutex::new(None),
            result: Mutex::new(None),
            done: AtomicBool::new(false),
            ui: window::ui_thread(),
        });

        let mut this = Self {
            base: GuiComponentBase::new(),
            busy_anim,
            busy_text,
            shared: shared.clone(),
            func2,
            running: true,
            cancel: None,
            on_cancel: None,
        };
        this.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        run_in_background(move || {
            let completion = Completion(shared.clone());
            let result = func(&Handler(shared.clone()));
            *shared.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            drop(completion);
        });

        this.set_busy_text(title);

        this.busy_anim.borrow_mut().set_opacity(0);
        let busy = this.busy_anim.clone();
        let fade_func = move |t: f32| {
            busy.borrow_mut()
                .set_opacity((ease_out_cubic(t) * 255.0) as u8);
        };
        let busy = this.busy_anim.clone();
        this.base.set_animation(
            Box::new(LambdaAnimation::new(fade_func, 250)),
            0,
            Some(Box::new(move || busy.borrow_mut().set_opacity(255))),
            false,
            0,
        );
        this
    }

    /// The back button raises `cancel` (the call stops when it sees it,
    /// and still returns its result).
    #[must_use]
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// The back button runs `action`, once: it ends what the call waits
    /// for (a connection).
    #[must_use]
    pub fn with_cancel_action(self, action: impl Fn() + 'static) -> Self {
        let mut this = self.with_cancel(Arc::new(AtomicBool::new(false)));
        this.on_cancel = Some(Box::new(action));
        this
    }

    /// `mBusyAnim.setText(text); mBusyAnim.setSize(mSize)`.
    fn set_busy_text(&mut self, text: &str) {
        if let Some(label) = &self.busy_text
            && let Some(label) = label
                .borrow_mut()
                .as_any_mut()
                .downcast_mut::<TextComponent>()
        {
            label.set_text(text);
        }
        let size = self.get_size();
        self.busy_anim.borrow_mut().set_size_v(size);
    }

    /// `updateText`.
    fn update_text(&mut self) {
        let text = self
            .shared
            .text
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(text) = text {
            self.set_busy_text(&text);
        }
    }

    /// The busy label's text.
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.busy_text.as_ref().map_or_else(String::new, |label| {
            label
                .borrow()
                .as_any()
                .downcast_ref::<TextComponent>()
                .map_or_else(String::new, |t| t.text().to_owned())
        })
    }
}

/// `Math::easeOutCubic`.
fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// The label of a `BusyComponent` (its only text, in its grid).
fn find_text(busy: &Rc<RefCell<BusyComponent>>) -> Option<ComponentRef> {
    fn walk(c: &ComponentRef) -> Option<ComponentRef> {
        let b = c.borrow();
        if b.as_any().is::<TextComponent>() {
            return Some(c.clone());
        }
        (0..b.base().get_child_count()).find_map(|i| walk(b.base().get_child(i)))
    }
    let busy = busy.borrow();
    (0..busy.base().get_child_count()).find_map(|i| walk(busy.base().get_child(i)))
}

impl<T: Send + 'static> GuiComponent for GuiLoading<T> {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.running || !self.is_visible() {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);

        renderer::set_matrix(&trans);
        self.busy_anim.borrow_mut().render(&trans);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let Some(cancel) = &self.cancel else {
            return false;
        };
        if input.value != 0 && config.is_mapped_to(input_config::button_back(), input) {
            if !cancel.swap(true, Ordering::AcqRel) {
                // the call's own texts stop with it
                *self
                    .shared
                    .text
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                self.set_busy_text(tr("CANCELLING..."));
                if let Some(action) = &self.on_cancel {
                    action();
                }
            }
            return true;
        }
        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        match &self.cancel {
            Some(cancel) if !cancel.load(Ordering::Acquire) => {
                vec![(input_config::button_back().to_owned(), "cancel".to_owned())]
            }
            _ => Vec::new(),
        }
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        self.update_text();

        self.busy_anim.borrow_mut().update(delta_time);

        if self.running && self.shared.done.load(Ordering::Acquire) {
            self.running = false;
            let result = self
                .shared
                .result
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();

            // delete this; func(ret);
            window::remove_gui(self.id());
            if let (Some(func2), Some(result)) = (self.func2.take(), result) {
                window::defer(move || func2(result));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::test_support::pump_until;
    use std::cell::Cell;
    use std::sync::mpsc;

    #[test]
    fn runs_off_the_ui_thread_and_calls_back_on_it() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let ui = std::thread::current().id();
        let got = Rc::new(Cell::new(None));
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let got2 = got.clone();
        let loading = gui_component::make(GuiLoading::new(
            "SCRAPING...",
            move |h| {
                h.set_text("ALMOST DONE");
                go_rx.recv().unwrap();
                assert_ne!(std::thread::current().id(), ui);
                assert_eq!(std::thread::current().name(), Some("es-worker"));
                42
            },
            Some(Box::new(move |r: i32| {
                assert_eq!(std::thread::current().id(), ui);
                got2.set(Some(r));
            })),
        ));
        assert_eq!(loading.borrow().text(), "SCRAPING...");
        window::push_gui(gui_component::as_ref(&loading));
        window::flush_deferred();
        let id = loading.borrow().id();

        // the text change arrives through the window's update
        pump_until(|| loading.borrow().text() == "ALMOST DONE");
        assert_eq!(window::peek_gui_id(), Some(id));
        // input is ignored
        let cfg = InputConfig::new(crate::core::input_config::DEVICE_KEYBOARD, "Keyboard", "-1");
        assert!(!loading.borrow_mut().input(&cfg, Input::default()));

        go_tx.send(()).unwrap();
        pump_until(|| got.get().is_some());
        assert_eq!(got.get(), Some(42));
        assert_ne!(window::peek_gui_id(), Some(id));
    }

    #[test]
    fn fades_in_over_250_ms() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let (tx, rx) = mpsc::channel::<()>();
        let mut loading = GuiLoading::new(
            "WORKING",
            move |_| {
                let _ = rx.recv();
            },
            None,
        );
        assert_eq!(loading.busy_anim.borrow().get_opacity(), 0);
        loading.base.update_self(125);
        let mid = loading.busy_anim.borrow().get_opacity();
        assert_eq!(mid, (ease_out_cubic(0.5) * 255.0) as u8);
        loading.base.update_self(200);
        assert_eq!(loading.busy_anim.borrow().get_opacity(), 255);
        tx.send(()).unwrap();
    }

    #[test]
    fn a_panicking_call_closes_the_popup_without_callback() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let called = Rc::new(Cell::new(false));
        let called2 = called.clone();
        let loading = gui_component::make(GuiLoading::new(
            "WORKING",
            |_| -> i32 { panic!("scraper failed") },
            Some(Box::new(move |_| called2.set(true))),
        ));
        window::push_gui(gui_component::as_ref(&loading));
        window::flush_deferred();
        let id = loading.borrow().id();
        pump_until(|| !loading.borrow().running);
        window::flush_deferred();
        assert!(!called.get());
        assert_ne!(window::peek_gui_id(), Some(id));
    }

    #[test]
    fn the_worker_runs_jobs_in_order_and_stops_when_idle() {
        let _lock = test_util::settings_lock();
        let (tx, rx) = mpsc::channel();
        for i in 0..5 {
            let tx = tx.clone();
            run_in_background(move || tx.send(i).unwrap());
        }
        let got: Vec<i32> = (0..5).map(|_| rx.recv().unwrap()).collect();
        assert_eq!(got, [0, 1, 2, 3, 4]);
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                !WORKER
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .running
            }),
            "the worker did not stop"
        );
    }
}
