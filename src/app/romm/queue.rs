//! Games and media of the server through the download queue
//! (`content_installer`): one at a time, a progress card, the UI free.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::client::{Client, Error};
use super::download::{self, Download, format_size};
use super::library::{self, Key, Known};
use crate::app::content_installer::{self, ContentType, Task};
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::system_data;
use crate::app::views::view_controller;
use crate::core::locale::tr;
use crate::core::window;

/// Raised by [`cancel_all`]: the flag of the downloads queued before it.
static CANCEL: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn cancel_flag() -> Arc<AtomicBool> {
    CANCEL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .clone()
}

/// Stops the queued downloads (the server changes or is given up).
pub fn cancel_all() {
    if let Some(flag) = CANCEL.lock().unwrap_or_else(PoisonError::into_inner).take() {
        flag.store(true, Ordering::Relaxed);
    }
}

/// The game at `key`, if the lists still hold it.
pub fn find_game(key: &Key) -> Option<FileDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| s.is_game_system() && !s.is_collection() && s.get_name() == key.system())
        .find_map(|s| {
            s.get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false)
                .into_iter()
                .find(|g| g.get_path() == key.path())
        })
}

/// The lists showing `game` after its state changed.
pub fn refresh_views(game: &FileDataRef) {
    view_controller::get().on_file_changed(game, FileChangeType::FileMetadataChanged);
}

/// `12% (3.0 MB / 25.0 MB)` as the game is received.
pub fn progress_text(received: u64, total: u64) -> (String, i32) {
    let percent = (received.saturating_mul(100))
        .checked_div(total)
        .map_or(-1, |p| i32::try_from(p.min(100)).unwrap_or(100));
    let text = if total > 0 {
        format!("{} / {}", format_size(received), format_size(total))
    } else {
        format_size(received)
    };
    (text, percent)
}

/// Downloads the game at `key`, telling `progress` the bytes at most once
/// for each percent.
pub fn run(
    key: &Key,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&str, i32),
) -> Result<Known, Error> {
    let known = key.find().ok_or_else(|| {
        Error::Storage(tr("THIS GAME IS NOT AVAILABLE ON THE ROMM SERVER").to_owned())
    })?;
    let mut last = (-1, 0);
    Download {
        config: &known.config,
        folder: &known.folder,
        record: &known.record,
        cancel,
    }
    .run(&mut |received, total| {
        let (text, percent) = progress_text(received, total);
        let step = (percent, received / (8 * 1024 * 1024));
        if step != last {
            last = step;
            progress(&text, percent);
        }
    })?;
    Ok(known)
}

/// Queues the download of `game`; `false` when it is queued already.
pub fn download(game: &FileDataRef) -> bool {
    let key = Key::of(game);
    let label = game.get_source_file_data().get_name();
    let (cancel, ui) = (cancel_flag(), window::ui_thread());
    let (id, text) = (key.path().to_owned(), label.clone());
    let task: Task = Box::new(move |progress| {
        let known = run(&key, &cancel, &mut |sizes, percent| {
            progress(&format!("{text}\n{sizes}"), percent);
        })
        .map_err(|e| e.message())?;
        ui.post(move || {
            if let Some(game) = find_game(&key) {
                library::on_downloaded(&game, &known);
                refresh_views(&game);
            }
        });
        Ok(())
    });
    content_installer::enqueue_task(ContentType::RommGame, &id, &label, task)
}

/// Queues DOWNLOAD MEDIA AGAIN for the games of `keys` that are on the
/// card.
pub fn download_media(keys: Vec<Key>) -> bool {
    let (cancel, ui) = (cancel_flag(), window::ui_thread());
    let task: Task = Box::new(move |progress| {
        let total = keys.len();
        for (i, key) in keys.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled.message());
            }
            progress(
                &format!("{} / {total}", i + 1),
                i32::try_from(i * 100 / total.max(1)).unwrap_or(0),
            );
            let Some(known) = key.find() else { continue };
            let client = Client::of(&known.config);
            if download::fetch_media(&client, &known.config, &known.record, &cancel, true) == 0 {
                continue;
            }
            ui.post(move || {
                if let Some(game) = find_game(&key) {
                    library::place_media(&game, &known);
                    refresh_views(&game);
                }
            });
        }
        Ok(())
    });
    content_installer::enqueue_task(ContentType::RommMedia, "media", tr("ROMM"), task)
}
