//! Batocera's background scraper (`ThreadedScraper`, feature S26 of the
//! Batocera inventory), re-implemented from its behavior: SCRAPE NOW
//! scrapes the chosen games in the background while the user goes on
//! using the frontend. Each game gets the configured scraper's first
//! result, its media downloaded, merged into its metadata
//! ([`MetaDataList::import_scraped_metadata`]) and saved to the gamelist
//! recovery journal; a progress card shows the game being scraped, a
//! toast says when it is over. Errors that stop every request (bad login,
//! quota, banned, server closed, disk full) stop the run with a message;
//! the others skip the game.
//!
//! # Threads and cost
//!
//! Nothing exists until a run starts. A run owns its worker threads, as
//! many as the user's ScreenScraper account may use (`<maxthreads>`,
//! asked by the first worker; one for an anonymous user or another
//! engine), at most [`MAX_WORKERS`]. A worker blocks on its requests
//! (Batocera's coordinator thread polls them in a busy loop, a core at
//! 100 %) and posts each result to the UI thread
//! ([`window::UiThread::post`], which wakes the main loop): the games'
//! metadata is only touched there. The workers end with the queue; the
//! run is gone once the UI thread applied the last result.
//!
//! Per worker: its stack, the current search's answer and media (a
//! resized picture is decoded in memory, at most 64 MiB; videos and
//! manuals stream to their file); the UI thread keeps a copy of the
//! search data of each queued game (a few hundred bytes each).
//!
//! [`MetaDataList::import_scraped_metadata`]: crate::app::meta_data::MetaDataList::import_scraped_metadata

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::app::file_data::FileDataRef;
use crate::app::gamelist;
use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::power_saver;
use crate::core::utils::time_util;
use crate::core::window::{self, UiThread};

use super::scraper::{
    self, MDResolveHandle, Scraper, ScraperQuery, ScraperSearchHandle, ScraperSearchParams,
    ScraperSearchResult,
};

/// Batocera's `GUIICON`: the picture icon of the card and the toast.
const GUIICON: &str = "\u{F03E} ";

/// The most workers a run starts (Batocera has no limit): each holds a
/// search and a decoded picture at once, which must fit next to
/// Main_MiSTer on a DE10-Nano.
pub const MAX_WORKERS: usize = 8;

/// The error of a game left when its run was stopped (only logged).
const STOPPED: &str = "stopped";

/// How often a run of the UI thread looks at its request in progress
/// while nothing else wakes the main loop: a safety net, since the
/// scrapers' requests and preparations wake the main loop when they end
/// (`scraper::wakes_ui`); only a 429 retry deadline relies on it (the
/// retry starts up to this much later).
pub const UI_POLL_MS: i32 = 2000;

/// The status of an error that is not an HTTP status: the disk is full
/// or cannot be written (Batocera's `REQ_FILESTREAM_ERROR`).
pub const DISK_ERROR: u16 = 507;

/// The errors that stop a run (Batocera's `processError`): forbidden, bad
/// login, locked, banned or server in maintenance, too many scrapes or
/// failures today, and a disk that cannot be written.
pub fn is_fatal_error(code: Option<u16>) -> bool {
    matches!(code, Some(401 | 403 | 423 | 426 | 430 | 431 | DISK_ERROR))
}

/// A game to scrape (Batocera's `ScraperSearchParams` with
/// `overWriteMedias`).
pub struct ScrapeSearch {
    pub params: ScraperSearchParams,
    /// False keeps the media files that exist (the "games missing any
    /// media" filter).
    pub overwrite_medias: bool,
}

/// One game, as the workers see it.
struct Job {
    index: usize,
    query: ScraperQuery,
    overwrite_medias: bool,
    /// `"[system] name"` (`formatGameName`).
    label: String,
}

/// What a game's scrape gave: the result (none found: `None`) and the
/// ROM's MD5 computed by the search, or an error with its status.
type Outcome = Result<(Option<ScraperSearchResult>, Option<String>), (Option<u16>, String)>;

/// What a run's workers share.
struct Shared {
    scraper: &'static Scraper,
    queue: Mutex<VecDeque<Job>>,
    total: usize,
    /// Games taken by a worker.
    started: AtomicUsize,
    /// Workers alive (the first one counts from the start).
    workers: AtomicUsize,
    /// `mExitCode != ASYNC_IN_PROGRESS`: stopped by the user or an error.
    /// Also ends the workers' blocking waits ([`scraper::set_wait_cancel`]).
    ///
    /// [`scraper::set_wait_cancel`]: super::scraper::set_wait_cancel
    exit: Arc<AtomicBool>,
    /// Stopped by a fatal error: no "finished" toast.
    failed: AtomicBool,
    card: AsyncNotificationHandle,
    ui: UiThread,
    generation: u64,
    /// The test servers the UI thread's engines use, given to the workers.
    #[cfg(test)]
    test_urls: test_urls::TestUrls,
}

/// The test servers of the engines (thread-local in the engines), copied
/// from the test's thread to the workers.
#[cfg(test)]
mod test_urls {
    use crate::app::scrapers::{games_db_json_scraper_resources, screen_scraper};

    pub type TestUrls = (Option<String>, Option<String>);

    pub fn get() -> TestUrls {
        (
            screen_scraper::test_api_url::get(),
            games_db_json_scraper_resources::test_api_url::get(),
        )
    }

    pub fn set(urls: &TestUrls) {
        screen_scraper::test_api_url::set(urls.0.clone());
        games_db_json_scraper_resources::test_api_url::set(urls.1.clone());
    }
}

/// `ThreadedScraper::mInstance`: the running run, if any.
static INSTANCE: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

fn instance() -> std::sync::MutexGuard<'static, Option<Arc<Shared>>> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The UI-thread side of a run: its games, until the last result is
/// applied.
struct UiRun {
    generation: u64,
    searches: Vec<ScraperSearchParams>,
}

thread_local! {
    static UI_RUNS: RefCell<Vec<UiRun>> = const { RefCell::new(Vec::new()) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// `ThreadedScraper::isRunning()`.
pub fn is_running() -> bool {
    instance().is_some()
}

/// The games taken so far and those of the running run, if any.
#[must_use]
pub fn progress() -> Option<(usize, usize)> {
    instance()
        .as_ref()
        .map(|s| (s.started.load(Ordering::Acquire).min(s.total), s.total))
}

/// `ThreadedScraper::stop()`: the workers end after their current game,
/// which a wait for a busy server (`Retry-After`) no longer holds.
pub fn stop() {
    if let Some(shared) = instance().as_ref() {
        shared.exit.store(true, Ordering::Release);
    }
}

/// `ThreadedScraper::formatGameName(game)`.
pub fn format_game_name(game: &FileDataRef) -> String {
    format!("[{}] {}", game.get_system_name(), game.get_name())
}

/// `ThreadedScraper::start(window, searches)`: scrapes `searches` in the
/// background with the configured scraper. Nothing happens while a run is
/// going. To be called on the UI thread.
pub fn start(searches: Vec<ScrapeSearch>) {
    if is_running() || searches.is_empty() {
        return;
    }

    let Some(scraper) = Scraper::get("") else {
        log::warn!("ThreadedScraper: the configured scraper is unavailable");
        return;
    };

    let mut queue = VecDeque::with_capacity(searches.len());
    let mut params = Vec::with_capacity(searches.len());
    for (index, search) in searches.into_iter().enumerate() {
        queue.push_back(Job {
            index,
            query: ScraperQuery {
                unattended: true,
                ..ScraperQuery::new(&search.params)
            },
            overwrite_medias: search.overwrite_medias,
            label: format_game_name(&search.params.game),
        });
        params.push(search.params);
    }

    let generation = GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    UI_RUNS.with(|r| {
        r.borrow_mut().push(UiRun {
            generation,
            searches: params,
        });
    });

    let ui = window::ui_thread();
    let card = ui.create_async_notification(false);
    card.update_title(&format!("{GUIICON}SCRAPING"));

    let shared = Arc::new(Shared {
        scraper,
        total: queue.len(),
        queue: Mutex::new(queue),
        started: AtomicUsize::new(0),
        workers: AtomicUsize::new(1),
        exit: Arc::new(AtomicBool::new(false)),
        failed: AtomicBool::new(false),
        card,
        ui,
        generation,
        #[cfg(test)]
        test_urls: test_urls::get(),
    });
    *instance() = Some(shared.clone());

    // the engines making their requests from the game itself run here
    if !scraper.runs_on_any_thread() {
        ui_step(shared);
        return;
    }

    let first = shared.clone();
    let spawned = std::thread::Builder::new()
        .name("scraper".to_owned())
        .spawn(move || first_worker(&first));
    if let Err(e) = spawned {
        log::error!("ThreadedScraper: {e}");
        error_box(&shared, &format!("AN ERROR OCCURRED :\r\n{e}"));
        finish_worker(&shared);
    }
}

/// Shows a message box from a worker.
fn error_box(shared: &Shared, message: &str) {
    let message = message.to_owned();
    shared.ui.post(move || {
        window::push_gui(gui_component::make(GuiMsgBox::new(&message)));
    });
}

/// The first worker: asks how many games may be scraped at once
/// (`getThreadCount`, blocking), starts the other workers, then scrapes.
fn first_worker(shared: &Arc<Shared>) {
    #[cfg(test)]
    test_urls::set(&shared.test_urls);
    match shared.scraper.get_thread_count() {
        Err(error) => {
            shared.failed.store(true, Ordering::Release);
            error_box(shared, &format!("AN ERROR OCCURRED :\r\n{error}"));
        }
        Ok(count) => {
            let count = count.clamp(1, MAX_WORKERS).min(shared.total);
            log::info!("ThreadedScraper: {count} thread(s)");
            for _ in 1..count {
                shared.workers.fetch_add(1, Ordering::AcqRel);
                let worker = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("scraper".to_owned())
                    .spawn(move || run_worker(&worker));
                if let Err(e) = spawned {
                    log::error!("ThreadedScraper: {e}");
                    shared.workers.fetch_sub(1, Ordering::AcqRel);
                    break;
                }
            }
            run_worker(shared);
            return;
        }
    }
    finish_worker(shared);
}

/// `ThreadedScraper::run()`: a worker.
fn run_worker(shared: &Arc<Shared>) {
    #[cfg(test)]
    test_urls::set(&shared.test_urls);
    // a stop ends the current game's waits (a long `Retry-After`)
    scraper::set_wait_cancel(Some(shared.exit.clone()));
    loop {
        if shared.exit.load(Ordering::Acquire) {
            break;
        }
        let Some(job) = shared
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
        else {
            break;
        };

        update_card(shared, &job);

        log::info!("ProcessNextGame : {}", job.label);
        let outcome = scrape(shared, &job);

        match outcome {
            Ok((result, md5)) => {
                let generation = shared.generation;
                let index = job.index;
                let scraper = shared.scraper.name;
                shared
                    .ui
                    .post(move || apply_result(generation, index, scraper, result, md5));
            }
            Err((code, error)) => on_error(shared, code, error),
        }
    }

    finish_worker(shared);
}

/// `ScraperThread`: the search, then the first result's media (blocking).
fn scrape(shared: &Shared, job: &Job) -> Outcome {
    let mut handle = shared.scraper.search(&job.query);
    let status = handle.wait();
    if status == AsyncHandleStatus::InProgress {
        return Err((None, STOPPED.to_owned()));
    }
    let md5 = handle.take_rom_md5();
    log::info!(
        "ThreadedScraper::SearchResponse : {:?} {}",
        handle.error_code(),
        handle.get_status_string()
    );
    if status == AsyncHandleStatus::Error {
        return Err((handle.error_code(), handle.get_status_string()));
    }

    let Some(result) = handle.get_results().first().cloned() else {
        return Ok((None, md5));
    };
    drop(handle);

    if !result.has_media() || shared.exit.load(Ordering::Acquire) {
        return Ok((Some(result), md5));
    }

    let mut resolve = MDResolveHandle::from_query(&result, &job.query, job.overwrite_medias);
    match resolve.wait() {
        AsyncHandleStatus::Error => {
            let code = resolve.error_code().or_else(|| {
                // the local write errors ("Disk full?")
                resolve
                    .get_status_string()
                    .contains("Disk full")
                    .then_some(DISK_ERROR)
            });
            Err((code, resolve.get_status_string()))
        }
        // the run was stopped during the downloads
        AsyncHandleStatus::InProgress => Err((None, STOPPED.to_owned())),
        AsyncHandleStatus::Done => Ok((Some(resolve.get_result().clone()), md5)),
    }
}

/// A game being scraped on the UI thread.
enum UiSlot {
    /// Its search.
    Search(Job, Box<ScraperSearchHandle>),
    /// The first result's media.
    Resolve(Job, Box<MDResolveHandle>),
}

thread_local! {
    /// The game of the UI-thread run being scraped.
    static UI_SLOT: RefCell<Option<UiSlot>> = const { RefCell::new(None) };
}

/// One step of a run with an engine that makes its requests from the game
/// itself (`ScraperGenerate::Params`: HfsDB, IGDB, ArcadeDB; Batocera's
/// `ScraperThread`, one game at a time as their `max_threads` say): its
/// search and media are polled on the UI thread, at each main loop
/// iteration while the run goes (the step posts itself again). A step
/// that found its request still in progress posts itself without waking
/// the main loop, which may then wait for events again: it runs at the
/// next frame, which the request's end starts (its thread wakes the main
/// loop), at the latest [`UI_POLL_MS`] later.
fn ui_step(shared: Arc<Shared>) {
    let slot = UI_SLOT.with(|s| s.borrow_mut().take());
    let mut waiting = false;
    let next = match slot {
        None => {
            let job = if shared.exit.load(Ordering::Acquire) {
                None
            } else {
                shared
                    .queue
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop_front()
            };
            let Some(job) = job else {
                finish_worker(&shared);
                return;
            };
            let params = UI_RUNS.with(|r| {
                let r = r.borrow();
                let run = r.iter().find(|run| run.generation == shared.generation)?;
                run.searches.get(job.index).cloned()
            });
            let Some(params) = params else {
                finish_worker(&shared);
                return;
            };
            update_card(&shared, &job);
            log::info!("ProcessNextGame : {}", job.label);
            let handle = shared.scraper.search_params(&params);
            Some(UiSlot::Search(job, handle))
        }
        Some(UiSlot::Search(job, mut handle)) => match handle.status() {
            AsyncHandleStatus::InProgress => {
                waiting = true;
                Some(UiSlot::Search(job, handle))
            }
            AsyncHandleStatus::Error => {
                on_error(&shared, handle.error_code(), handle.get_status_string());
                None
            }
            AsyncHandleStatus::Done => {
                let md5 = handle.take_rom_md5();
                let first = handle.get_results().first().cloned();
                match first {
                    Some(result) if result.has_media() => {
                        let resolve =
                            MDResolveHandle::from_query(&result, &job.query, job.overwrite_medias);
                        Some(UiSlot::Resolve(job, Box::new(resolve)))
                    }
                    result => {
                        apply_result(
                            shared.generation,
                            job.index,
                            shared.scraper.name,
                            result,
                            md5,
                        );
                        None
                    }
                }
            }
        },
        Some(UiSlot::Resolve(job, mut handle)) => match handle.status() {
            AsyncHandleStatus::InProgress => {
                waiting = true;
                Some(UiSlot::Resolve(job, handle))
            }
            AsyncHandleStatus::Error => {
                on_error(&shared, handle.error_code(), handle.get_status_string());
                None
            }
            AsyncHandleStatus::Done => {
                let result = handle.get_result().clone();
                apply_result(
                    shared.generation,
                    job.index,
                    shared.scraper.name,
                    Some(result),
                    None,
                );
                None
            }
        },
    };
    UI_SLOT.with(|s| *s.borrow_mut() = next);
    let again = shared.clone();
    if waiting {
        // Batocera bug fixed (its thread polls in a busy loop): the run
        // does not keep the main loop from waiting for events
        power_saver::wake_in(UI_POLL_MS);
        shared.ui.post_quiet(move || ui_step(again));
    } else {
        shared.ui.post(move || ui_step(again));
    }
}

/// updateUI: the card shows the game taken.
fn update_card(shared: &Shared, job: &Job) {
    let started = shared.started.fetch_add(1, Ordering::AcqRel) + 1;
    shared
        .card
        .update_title(&format!("{GUIICON}SCRAPING {started}/{}", shared.total));
    shared.card.update_text(&job.label, "");
    shared
        .card
        .update_percent(i32::try_from(started * 100 / (shared.total + 1)).unwrap_or(100));
}

/// `processError`: a fatal error stops the run with a message, the others
/// skip the game.
fn on_error(shared: &Shared, code: Option<u16>, error: String) {
    log::info!("ThreadedScraper error ({code:?}) : {error}");
    if is_fatal_error(code) {
        shared.exit.store(true, Ordering::Release);
        shared.failed.store(true, Ordering::Release);
        error_box(shared, &format!("SCRAPE FAILED : {error}"));
    }
}

/// The end of a worker; the last one ends the run (`~ThreadedScraper`).
fn finish_worker(shared: &Arc<Shared>) {
    if shared.workers.fetch_sub(1, Ordering::AcqRel) != 1 {
        return;
    }
    {
        let mut instance = instance();
        if instance.as_ref().is_some_and(|i| Arc::ptr_eq(i, shared)) {
            *instance = None;
        }
    }
    shared.card.close();
    let generation = shared.generation;
    let failed = shared.failed.load(Ordering::Acquire);
    shared.ui.post(move || end_run(generation, failed));
}

/// `ThreadedScraper::acceptResult` on the UI thread: the game gets the
/// result (or, with none, the date it was scraped).
fn apply_result(
    generation: u64,
    index: usize,
    scraper: &str,
    result: Option<ScraperSearchResult>,
    md5: Option<String>,
) {
    let game = UI_RUNS.with(|r| {
        let r = r.borrow();
        let run = r.iter().find(|run| run.generation == generation)?;
        run.searches.get(index).map(|p| p.game.clone())
    });
    let Some(game) = game else {
        return;
    };
    apply_scraped_result(&game, scraper, result.as_ref(), md5);
}

/// What the background scraper does with a game's result (Batocera's
/// `acceptResult` and its UI-thread part): the ROM's MD5, the merged
/// metadata, the language and region found again, the scrape date, the
/// game's entry in the recovery journal. Without result (or a result
/// without name), only the scrape date is set (so that "ignore recently
/// scraped games" skips it).
pub fn apply_scraped_result(
    game: &FileDataRef,
    scraper: &str,
    result: Option<&ScraperSearchResult>,
    md5: Option<String>,
) {
    if let Some(md5) = md5 {
        game.metadata.borrow_mut().set("md5", md5);
    }

    match result.filter(|r| !r.mdl.get("name").is_empty()) {
        None => {
            game.metadata
                .borrow_mut()
                .set_scrape_date(scraper, time_util::now());
        }
        Some(result) => {
            let system = game.get_system();
            system.get_index().borrow_mut().remove_from_index(game);
            crate::app::keyboard_mapping::game_import_p2k(game, &result.p2k);
            game.metadata
                .borrow_mut()
                .import_scraped_metadata(&result.mdl);
            game.detect_language_and_region(true);
            let name = if result.scraper.is_empty() {
                scraper
            } else {
                result.scraper.as_str()
            };
            game.metadata
                .borrow_mut()
                .set_scrape_date(name, time_util::now());
            system.get_index().borrow_mut().add_to_index(game);
        }
    }

    gamelist::save_to_gamelist_recovery(game);
}

/// MiSTerStation (Degauss parity): the gamelists of the run's systems,
/// written once now, checked and backed up (`gamelist::save_scraped_gamelist`;
/// a system without change is not written).
fn save_gamelists(searches: &[ScraperSearchParams]) {
    let mut saved: Vec<crate::app::system_data::SystemDataRef> = Vec::new();
    for search in searches {
        let system = search.game.get_source_file_data().get_system();
        if saved.iter().any(|s| std::rc::Rc::ptr_eq(s, &system)) {
            continue;
        }
        gamelist::save_scraped_gamelist(&system);
        saved.push(system);
    }
}

/// The end of a run (UI thread): the gamelists written, the local
/// databases released, the "finished" toast, unless an error stopped it.
fn end_run(generation: u64, failed: bool) {
    let run = UI_RUNS.with(|r| {
        let mut runs = r.borrow_mut();
        let at = runs.iter().position(|run| run.generation == generation)?;
        Some(runs.remove(at))
    });
    if let Some(run) = run {
        save_gamelists(&run.searches);
    }
    scraper::release_local_databases();
    if !failed {
        window::display_notification_message(
            &format!("{GUIICON}SCRAPING FINISHED. UPDATE GAMELISTS TO APPLY CHANGES."),
            -1,
        );
    }
}

#[cfg(test)]
mod tests;
