//! The launch of a game of the RomM server that is not on the card
//! (Batocera's `GuiRommDownload`): the busy popup downloads it, the back
//! button cancels, and the game is launched once complete.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::romm::bios;
use crate::app::romm::client::Error;
use crate::app::romm::config::Config;
use crate::app::romm::library::{self, Key, Known};
use crate::app::romm::queue;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::window;

/// The most characters of the name shown: the text keeps to its two lines.
const MAX_NAME: usize = 40;

fn short_name(name: &str) -> String {
    if name.chars().count() <= MAX_NAME {
        return name.to_owned();
    }
    let mut short: String = name.chars().take(MAX_NAME - 3).collect();
    short.push_str("...");
    short
}

/// Downloads `game`, then calls `then` with it.
pub fn start(game: &FileDataRef, then: impl FnOnce(FileDataRef) + 'static) {
    let key = Key::of(game);
    let name = short_name(&game.get_source_file_data().get_name());
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let game = game.clone();
    let title = tr("DOWNLOADING FROM ROMM");
    let popup = GuiLoading::new(
        &format!("{title}\r\n{name}"),
        move |handler| {
            queue::run(&key, &flag, &mut |sizes, percent| {
                handler.set_text(&format!(
                    "{title}  {}%\r\n{name}  ({sizes})",
                    percent.max(0)
                ));
            })
        },
        Some(Box::new(move |result: Result<Known, Error>| match result {
            Ok(known) => {
                library::on_downloaded(&game, &known);
                queue::refresh_views(&game);
                then(game);
            }
            Err(Error::Cancelled) => {}
            Err(e) => window::push_gui(gui_component::make(GuiMsgBox::new(&format!(
                "{}\n{}",
                tr("DOWNLOAD FAILED"),
                e.message()
            )))),
        })),
    )
    .with_cancel(cancel);
    window::push_gui(gui_component::make(popup));
}

thread_local! {
    /// The system whose BIOS files were just asked for: the launch that
    /// follows does not ask again.
    static BIOS_ASKED: RefCell<String> = const { RefCell::new(String::new()) };
}

fn system_of(game: &FileDataRef) -> String {
    let system = game.get_source_file_data().get_system();
    system.get_name().to_owned()
}

/// Whether [`fetch_bios`] just ran for the system of `game`; asked once.
pub fn bios_asked(game: &FileDataRef) -> bool {
    BIOS_ASKED.take() == system_of(game)
}

/// Batocera: downloads what the server has of the BIOS files the system of
/// `game` misses, then calls `then` whatever the result: the check that
/// follows says what is still missing.
pub fn fetch_bios(game: &FileDataRef, then: impl FnOnce(FileDataRef) + 'static) {
    let system = system_of(game);
    let asked = system.clone();
    let config = Config::load();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let game = game.clone();
    let popup = GuiLoading::new(
        tr("CHECKING BIOS FILES..."),
        move |handler| {
            let missing = bios::missing(&system);
            let root = crate::core::paths::get().root.clone();
            bios::download(&config, &root, &missing, &flag, &|file| {
                handler.set_text(&format!("{}\r\n{file}", tr("BIOS FROM ROMM")));
            });
        },
        Some(Box::new(move |()| {
            BIOS_ASKED.replace(asked);
            then(game);
        })),
    )
    .with_cancel(cancel);
    window::push_gui(gui_component::make(popup));
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_names_are_shortened() {
        assert_eq!(super::short_name("Zelda"), "Zelda");
        let short = super::short_name(&"é".repeat(60));
        assert_eq!(short.chars().count(), 40);
        assert!(short.ends_with("..."));
    }
}
