//! PAIR WITH ROMM (Batocera's `GuiRommPairing`): a QR code and the address
//! of the server's page where the user accepts this device; the server is
//! asked at its own pace until the user answers, the code expires or the
//! screen is closed.
//!
//! Its thread lives as long as the screen: closing it raises the flag the
//! thread watches, and nothing waits for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::app::guis::gui_qr_code::QrPanel;
use crate::app::romm::auth::{self, Poll};
use crate::app::romm::client::Error;
use crate::app::romm::config::Config;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::Transform;
use crate::core::window::{self, UiThread};

/// Failures in a row before giving up: Wi-Fi has hiccups.
const MAX_FAILURES: u32 = 3;

/// What the thread tells the screen.
enum Event {
    /// The address of the page, with the code in it.
    Waiting(String),
    Failed(String),
    Paired,
}

/// `class GuiRommPairing`.
pub struct GuiRommPairing {
    base: GuiComponentBase,
    panel: QrPanel,
    cancel: Arc<AtomicBool>,
    on_paired: Option<Box<dyn FnOnce()>>,
}

impl GuiRommPairing {
    /// Pairs with the server of `config`; `on_paired` runs once it is done
    /// and the screen closed.
    pub fn new(config: Config, on_paired: impl FnOnce() + 'static) -> Self {
        let mut base = GuiComponentBase::new();
        let panel = QrPanel::new(
            &mut base,
            tr("PAIR WITH ROMM"),
            tr("CONTACTING THE SERVER..."),
        );
        let mut gui = Self {
            base,
            panel,
            cancel: Arc::new(AtomicBool::new(false)),
            on_paired: Some(Box::new(on_paired)),
        };
        QrPanel::place(&mut gui);

        let id = gui.base.id();
        let (cancel, ui) = (gui.cancel.clone(), window::ui_thread());
        let spawned = std::thread::Builder::new()
            .name("romm-pairing".to_owned())
            .spawn(move || pair(config, &cancel, &|event| tell(&ui, id, event)));
        if let Err(e) = spawned {
            gui.show(Event::Failed(e.to_string()));
        }
        gui
    }

    fn show(&mut self, event: Event) {
        match event {
            Event::Waiting(url) => {
                self.panel.set_code(Some(&url));
                self.panel.set_message(&format!(
                    "{}\n{url}\n{}",
                    tr("SCAN THE CODE WITH YOUR PHONE, OR OPEN"),
                    tr("WAITING FOR APPROVAL...")
                ));
            }
            Event::Failed(error) => {
                self.panel.set_code(None);
                self.panel
                    .set_message(&format!("{}\n{error}", tr("PAIRING FAILED")));
            }
            Event::Paired => {
                let id = self.base.id();
                window::remove_gui(id);
                window::display_notification_message(tr("PAIRED WITH ROMM"), -1);
                if let Some(f) = self.on_paired.take() {
                    window::defer(f);
                }
            }
        }
    }
}

fn tell(ui: &UiThread, id: gui_component::ComponentId, event: Event) {
    ui.post_for(id, move || {
        let gui = window::gui_stack()
            .into_iter()
            .find(|g| g.borrow().id() == id);
        if let Some(gui) = gui
            && let Some(gui) = gui
                .borrow_mut()
                .as_any_mut()
                .downcast_mut::<GuiRommPairing>()
        {
            gui.show(event);
        }
    });
}

/// The thread: asks for a code, then for the user's answer.
fn pair(mut config: Config, cancel: &AtomicBool, tell: &dyn Fn(Event)) {
    let request = match auth::start(&mut config, cancel) {
        Ok(request) => request,
        Err(Error::Cancelled) => return,
        Err(e) => return tell(Event::Failed(e.message())),
    };
    tell(Event::Waiting(request.page_with_code.clone()));
    // (a monotonic clock: the time of day may be anything)
    let start = Instant::now();
    let mut interval = request.interval;
    let mut failures = 0;
    while start.elapsed() < request.expires_in {
        let next = Instant::now() + interval;
        while Instant::now() < next {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100).min(interval));
        }
        match auth::poll(&mut config, &request, cancel) {
            Ok(Poll::Pending) => failures = 0,
            Ok(Poll::SlowDown) => interval += Duration::from_secs(5),
            Ok(Poll::Approved) => return tell(Event::Paired),
            Ok(Poll::Denied) => {
                let text = tr("THE PAIRING REQUEST WAS DENIED").to_owned();
                return tell(Event::Failed(text));
            }
            Ok(Poll::Expired) => break,
            Err(Error::Cancelled) => return,
            Err(e) => {
                failures += 1;
                if failures >= MAX_FAILURES {
                    return tell(Event::Failed(e.message()));
                }
            }
        }
    }
    tell(Event::Failed(tr("THE PAIRING CODE EXPIRED").to_owned()));
}

impl Drop for GuiRommPairing {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl GuiComponent for GuiRommPairing {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.panel.layout(self.base.size());
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 && config.is_mapped_to(input_config::button_back(), input) {
            window::remove_gui(self.base.id());
        }
        true
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);
        self.panel.render_code(self.base.size(), &trans);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            input_config::button_back().to_owned(),
            tr("CANCEL").to_owned(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Mutex;

    use super::*;
    use crate::app::romm::testing::{Answer, FakeServer, Home};

    fn events(answers: &'static [&'static str]) -> Vec<String> {
        let _home = Home::new();
        let step = Mutex::new(0usize);
        let server = FakeServer::start(move |r| {
            if r.path == "/api/auth/device/init" {
                return Answer::json(
                    r#"{"device_code":"secret","user_code":"AB","interval":1,"expires_in":60,
                    "verification_path":"/pair","verification_path_complete":"/pair?code=AB"}"#,
                );
            }
            let mut step = step.lock().unwrap();
            let answer = answers[(*step).min(answers.len() - 1)];
            *step += 1;
            if answer.is_empty() {
                Answer::status(503, "")
            } else if answer.contains("error") || answer.contains("detail") {
                Answer::status(400, answer)
            } else {
                Answer::json(answer)
            }
        });
        let config = Config {
            url: server.url.clone(),
            ..Config::default()
        };
        let told = RefCell::new(Vec::new());
        pair(config, &AtomicBool::new(false), &|e| {
            told.borrow_mut().push(match e {
                Event::Waiting(url) => url.replace(&server.url, "S"),
                Event::Failed(e) => format!("failed: {e}"),
                Event::Paired => "paired".to_owned(),
            });
        });
        told.into_inner()
    }

    #[test]
    fn the_user_refuses() {
        assert_eq!(
            events(&[
                r#"{"detail":{"error":"authorization_pending"}}"#,
                r#"{"detail":{"error":"access_denied"}}"#
            ]),
            ["S/pair?code=AB", "failed: THE PAIRING REQUEST WAS DENIED"]
        );
    }

    #[test]
    fn a_server_that_goes_away() {
        let told = events(&[""]);
        assert_eq!(told.len(), 2);
        assert!(told[1].starts_with("failed: "));
    }
}
