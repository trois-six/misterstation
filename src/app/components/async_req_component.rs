//! Port of `es-app/src/components/AsyncReqComponent.{h,cpp}`.
//!
//! Used to asynchronously run an HTTP request.
//! Displays a simple animation on the UI to show the application hasn't
//! frozen. Can be canceled by the user pressing B.
//!
//! Usage example:
//! ```text
//! let req = Rc::new(RefCell::new(HttpReq::new("cdn.garcya.us/wp-content/uploads/2010/04/TD250.jpg")));
//! let gui = AsyncReqComponent::new(req, Rc::new(|r| {
//!     log::info!("Request completed");
//!     log::info!("   error, if any: {}", r.borrow().get_error_msg());
//! }), Some(Rc::new(|| log::info!("Request canceled"))));
//!
//! window::push_gui(gui_component::make(gui));
//! // we can forget about req, since it will always delete itself
//! ```
//!
//! ES deletes itself (`delete this`); here that is
//! [`window::remove_gui`]. Like ES, nothing in ES creates one.

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::http_req::{HttpReq, Status};
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec3};
use crate::core::renderer;
use crate::core::window;

/// `std::function<void(std::shared_ptr<HttpReq>)>`.
pub type SuccessFunc = Rc<dyn Fn(Rc<RefCell<HttpReq>>)>;

/// `std::function<void()>`.
pub type CancelFunc = Rc<dyn Fn()>;

/// `class AsyncReqComponent`.
pub struct AsyncReqComponent {
    base: GuiComponentBase,

    success_func: SuccessFunc,
    cancel_func: Option<CancelFunc>,

    time: u32,
    request: Rc<RefCell<HttpReq>>,
}

impl AsyncReqComponent {
    /// `AsyncReqComponent(window, req, onSuccess, onCancel = nullptr)`.
    pub fn new(
        req: Rc<RefCell<HttpReq>>,
        on_success: SuccessFunc,
        on_cancel: Option<CancelFunc>,
    ) -> Self {
        Self {
            base: GuiComponentBase::new(),
            success_func: on_success,
            cancel_func: on_cancel,
            time: 0,
            request: req,
        }
    }

    /// `mTime`.
    pub fn time(&self) -> u32 {
        self.time
    }
}

impl GuiComponent for AsyncReqComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 && config.is_mapped_to(crate::core::input_config::button_back(), input)
        {
            if let Some(cancel) = &self.cancel_func {
                cancel();
            }

            // delete this
            window::remove_gui(self.id());
        }

        true
    }

    fn update(&mut self, delta_time: i32) {
        if self.request.borrow_mut().status() != Status::InProgress {
            (self.success_func)(self.request.clone());
            // delete this
            window::remove_gui(self.id());
            return;
        }

        self.time = self.time.wrapping_add_signed(delta_time);
    }

    /// ES quirk: ignores the parent transform, visibility and children.
    fn render(&mut self, _parent_trans: &Transform) {
        let mut trans = Transform::IDENTITY;
        trans.translate(Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        ));
        renderer::set_matrix(&trans);

        let t = self.time as f32 * 0.01;
        let point = Vec3::new(t.cos() * 12.0, t.sin() * 12.0, 0.0);
        renderer::draw_rect(point.x, point.y, 8.0, 8.0, 0x0000FFFF, 0x0000FFFF);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_back().to_owned(),
            "cancel".to_owned(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::guis::test_util::{self, B, Fixture};
    use crate::app::scrapers::scraper::test_util::TestServer;
    use crate::core::gui_component;

    type Log = Rc<RefCell<Vec<String>>>;

    fn push(server: &TestServer, path: &str, log: &Log) -> Rc<RefCell<AsyncReqComponent>> {
        let req = Rc::new(RefCell::new(HttpReq::new(&format!(
            "{}{path}",
            server.base
        ))));
        let ok = log.clone();
        let cancel = log.clone();
        let gui = gui_component::make(AsyncReqComponent::new(
            req,
            Rc::new(move |r: Rc<RefCell<HttpReq>>| {
                let mut r = r.borrow_mut();
                let status = r.status();
                let text = if status == Status::Success {
                    r.get_content_string().into_owned()
                } else {
                    r.get_error_msg()
                };
                ok.borrow_mut().push(format!("done {status:?} {text}"));
            }),
            Some(Rc::new(move || {
                cancel.borrow_mut().push("cancel".to_owned())
            })),
        ));
        window::push_gui(gui.clone());
        gui
    }

    #[test]
    fn calls_back_once_the_request_is_done_and_closes() {
        let _fx = Fixture::new();
        let server = TestServer::start(vec![("/ok".to_owned(), b"hello".to_vec())]);
        let log = Log::default();
        let gui = push(&server, "/ok", &log);

        let start = Instant::now();
        while window::get_gui_stack_size() == 1 {
            window::update(16);
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(*log.borrow(), ["done Success hello"]);
        // the time advanced while the request was in progress
        assert_eq!(gui.borrow().time() % 16, 0);
        assert_eq!(
            gui.borrow_mut().get_help_prompts(),
            [("b".to_owned(), "cancel".to_owned())]
        );
    }

    #[test]
    fn b_cancels_and_every_input_is_consumed() {
        let _fx = Fixture::new();
        let server = TestServer::start(vec![]);
        let log = Log::default();
        let gui = push(&server, "/missing", &log);
        let cfg = test_util::keyboard();

        // anything else is swallowed
        assert!(gui.borrow_mut().input(
            &cfg,
            Input::new(
                crate::core::input_config::DEVICE_KEYBOARD,
                crate::core::input_config::InputType::Key,
                test_util::A,
                1,
                false
            )
        ));
        assert_eq!(window::get_gui_stack_size(), 1);

        test_util::press(&cfg, B);
        assert_eq!(*log.borrow(), ["cancel"]);
        assert_eq!(window::get_gui_stack_size(), 0);
    }
}
