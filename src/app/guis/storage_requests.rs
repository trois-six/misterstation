//! Batocera's storage requests (`Window::processStorageRequest`, not in
//! RetroPie ES): the GAME DRIVE DETECTED and NEW DRIVE DETECTED boxes,
//! their queue and the game lists reloaded once it is empty. Shared by
//! the two ways drives are found:
//!
//! * on a Batocera installation, `batocera-storage-manager` posts each
//!   drive to the web API's `POST /storage/event` ([`on_event`], parsed by
//!   [`parse_event`]); the answers run the script ([`BatoceraBackend`]:
//!   `batocera-storage-manager merge|format|ignore`, as Batocera's
//!   `ApiSystem::mergeDrive`, `prepareDrive` and
//!   `ignoreDevicePermanently`);
//! * on MiSTer, the mount table and the block devices' arrivals are
//!   watched (`guis::mister::game_drives`, feature `mister-system`), which
//!   queues the drives it finds ([`push`]) and merges or formats them
//!   natively behind the same [`Backend`] interface.
//!
//! The queue is Batocera's: one box at a time; a request arriving while
//! one is shown waits; when the queue is empty and a drive was merged (or
//! formatted on Batocera, or the storages changed on MiSTer) the game
//! lists are reloaded (`mReloadGamelistsCallback`,
//! `ViewController::reloadAllGames`) with the "Reloaded the games list..."
//! notification. The texts, buttons and notifications are Batocera's (its
//! catalogs translate them).
//!
//! Batocera bug fixed: B on the three-button boxes and on NEW DRIVE
//! DETECTED pressed the last button (YES, MERGE DRIVE or YES, FORMAT &
//! MERGE: Batocera's message box falls back to its last button when none
//! is OK or NO); B answers NO, IGNORE THIS TIME (NO, IGNORE) here, as B
//! cancels everywhere else.
//!
//! Free when unused: nothing exists until the first request (no thread,
//! no state); the actions run on short-lived threads, as Batocera's.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use crate::app::api_system;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::guis::gui_msg_box::{GuiMsgBox, MsgBoxFunc};
use crate::core::locale::tr;
use crate::core::{system_conf, window};

/// Batocera's `REQUEST_MERGE`: a mounted drive with games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRequest {
    /// The partition: `/dev/sda1` on MiSTer, `sda1` as Batocera's script
    /// names it.
    pub device: String,
    pub model: String,
    /// Its size, as `lsblk` shows it (`29.8G`).
    pub size: String,
    /// Where it is mounted (`/media/usb0`, `/media/GAMES`).
    pub mount: String,
    /// The drive's id; `None`: the YES / NO box (on MiSTer, merged for
    /// this session only).
    pub id: Option<String>,
}

/// Batocera's `REQUEST_FORMAT`: a disk without a usable file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRequest {
    /// The disk: `/dev/sdb` on MiSTer, `sdb` as Batocera's script names
    /// it.
    pub device: String,
    /// Empty when unknown (shown as N/A).
    pub model: String,
    /// Empty when unknown (shown as N/A).
    pub size: String,
    /// The drive's id; `None`: the two-button box.
    pub id: Option<String>,
    /// The disk's name (`sdb`).
    pub disk: String,
    /// Its size in bytes when it was found (MiSTer's check before the
    /// format; 0 from Batocera's script).
    pub bytes: u64,
}

/// A storage request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Merge(MergeRequest),
    Format(FormatRequest),
}

impl Request {
    /// What tells the same drive from another while it stays plugged in.
    pub fn key(&self) -> String {
        match self {
            Request::Merge(m) => format!("merge\t{}\t{}", m.mount, m.device),
            Request::Format(f) => format!("format\t{}\t{}", f.device, f.bytes),
        }
    }
}

/// What the answers do (Batocera's script, MiSTer's native code, a fake
/// in tests).
pub trait Backend: Send + Sync {
    /// YES, MERGE DRIVE (`ApiSystem::mergeDrive`, on a worker thread):
    /// whether it worked.
    fn merge(&self, request: &MergeRequest) -> bool;
    /// NO, IGNORE FOREVER (`ignoreDevicePermanently`, on a worker thread).
    fn ignore(&self, id: &str);
    /// YES, FORMAT & MERGE then YES (`prepareDrive`, on a worker thread),
    /// `fs_type` read on the UI thread before: whether it worked.
    fn format(&self, request: &FormatRequest, fs_type: &str) -> bool;
    /// The file system FORMAT & MERGE makes (UI thread).
    fn format_type(&self) -> String;
    /// Whether the lists are reloaded after a format (Batocera: yes; on
    /// MiSTer the new partition's mount reloads them).
    fn reload_after_format(&self) -> bool;
    /// `mReloadGamelistsCallback` (UI thread).
    fn reload(&self);
}

/// The requests' state (UI thread).
struct State {
    backend: Arc<dyn Backend>,
    /// Batocera's `storageQueue`.
    queue: VecDeque<Request>,
    /// Batocera's `isProcessing`.
    processing: bool,
    /// Batocera's `needReload`.
    need_reload: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Takes the requests with `backend` (an empty queue).
pub fn start(backend: Arc<dyn Backend>) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            backend,
            queue: VecDeque::new(),
            processing: false,
            need_reload: false,
        });
    });
}

/// Forgets the requests (quitting).
pub fn stop() {
    drop(STATE.with_borrow_mut(Option::take));
}

/// Queues `request` (shown once the boxes before it are answered).
pub fn push(request: Request) {
    with_state(|s| s.queue.push_back(request));
}

/// The game lists are to be reloaded once the queue is empty.
pub fn request_reload() {
    with_state(|s| s.need_reload = true);
}

/// Whether a box (or its action) is in progress (Batocera's `isProcessing`
/// is private to `processStorageRequest`: its web API has no route
/// reporting it, `/isIdle` does not look at it; the tests only).
#[cfg(test)]
pub fn is_processing() -> bool {
    with_state(|s| s.processing).unwrap_or(false)
}

/// Shows the next request unless one is in progress (Batocera:
/// `if (isProcessing) return;`); with an empty queue, the reload when one
/// is due.
pub fn process_if_idle() {
    if with_state(|s| !s.processing).unwrap_or(false) {
        process_next();
    }
}

// Batocera's `/storage/event` -----------------------------------------------

/// Batocera's event line (`batocera-storage-manager`'s
/// `send_notification`), split on `:` as Batocera does (empty fields
/// kept):
///
/// * `REQUEST_MERGE:<partition>:<model>:<size>:<mount point>[:<id>]`,
///   five fields at least;
/// * `REQUEST_FORMAT:<disk>[:<model>[:<size>[:<id>]]]`, two at least.
///
/// An empty id gives the boxes without IGNORE FOREVER. Batocera quirk
/// kept: an id holding a `:` is cut there (the script's ignore list
/// matches the id without its last `:` part). A trailing line break is
/// ignored (as `/launch`'s). Anything else is no request.
pub fn parse_event(line: &str) -> Option<Request> {
    let line = line.trim_end_matches(['\r', '\n']);
    let parts: Vec<&str> = line.split(':').collect();
    let field = |i: usize| parts.get(i).copied().unwrap_or("").to_owned();
    let id = |i: usize| Some(field(i)).filter(|s| !s.is_empty());
    match parts[0] {
        "REQUEST_MERGE" if parts.len() >= 5 => Some(Request::Merge(MergeRequest {
            device: field(1),
            model: field(2),
            size: field(3),
            mount: field(4),
            id: id(5),
        })),
        "REQUEST_FORMAT" if parts.len() >= 2 => Some(Request::Format(FormatRequest {
            device: field(1),
            model: field(2),
            size: field(3),
            id: id(4),
            disk: field(1),
            bytes: 0,
        })),
        _ => None,
    }
}

/// `POST /storage/event` on a Batocera installation, on the UI thread
/// (`Window::processStorageRequest(line)`): the request is queued, and
/// shown unless a box is in progress. The first one starts the requests
/// with [`BatoceraBackend`].
pub fn on_event(line: &str) {
    log::info!("Storage Request Received via API: {line}");
    let Some(request) = parse_event(line) else {
        return;
    };
    if STATE.with_borrow(Option::is_none) {
        start(Arc::new(BatoceraBackend));
    }
    push(request);
    process_if_idle();
}

/// Batocera's answers: `batocera-storage-manager` through
/// [`api_system`] (`system()`, the arguments quoted for the shell where
/// Batocera put them between double quotes).
pub struct BatoceraBackend;

impl Backend for BatoceraBackend {
    fn merge(&self, request: &MergeRequest) -> bool {
        api_system::merge_drive(&request.mount)
    }

    fn ignore(&self, id: &str) {
        api_system::ignore_device_permanently(id);
    }

    fn format(&self, request: &FormatRequest, fs_type: &str) -> bool {
        api_system::prepare_drive(&request.device, fs_type)
    }

    /// `system.external_disk_format` (EXTRA DRIVE FILESYSTEM TYPE), btrfs
    /// by default.
    fn format_type(&self) -> String {
        let fs_type = system_conf::get("system.external_disk_format");
        if fs_type.is_empty() {
            "btrfs".to_owned()
        } else {
            fs_type
        }
    }

    fn reload_after_format(&self) -> bool {
        true
    }

    /// `ViewController::reloadAllGames(window, true, true)`.
    fn reload(&self) {
        ext::reload_all_games();
    }
}

#[cfg(not(test))]
mod ext {
    pub fn reload_all_games() {
        crate::app::views::view_controller::reload_all_games_with_triggers(false);
    }
}

#[cfg(test)]
use tests::ext;

// The boxes -------------------------------------------------------------------

/// Batocera's `processNext`: the next request, or the reload once the
/// queue is empty.
fn process_next() {
    enum Next {
        Show(Request),
        Done(Option<Arc<dyn Backend>>),
    }
    let Some(next) = with_state(|s| match s.queue.pop_front() {
        Some(request) => {
            s.processing = true;
            Next::Show(request)
        }
        None => {
            s.processing = false;
            let reload = std::mem::take(&mut s.need_reload);
            Next::Done(reload.then(|| s.backend.clone()))
        }
    }) else {
        return;
    };
    match next {
        Next::Show(Request::Merge(m)) => show_merge(m),
        Next::Show(Request::Format(f)) => show_format(f),
        Next::Done(Some(backend)) => {
            backend.reload();
            window::display_notification_message(tr("Reloaded the games list..."), -1);
        }
        Next::Done(None) => {}
    }
}

fn backend() -> Option<Arc<dyn Backend>> {
    with_state(|s| s.backend.clone())
}

/// Runs `work` on a worker thread, then `done` with its result on the UI
/// thread (Batocera's `std::thread` + `postToUiThread`).
fn in_background<T: Send + 'static>(
    work: impl FnOnce(&dyn Backend) -> T + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) {
    let Some(backend) = backend() else {
        return;
    };
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("storage-request".into())
        .spawn(move || {
            let result = work(backend.as_ref());
            ui.post(move || done(result));
        });
    if let Err(e) = spawned {
        log::error!("Storage: cannot start the drive job: {e}");
        process_next();
    }
}

/// Shows a box of the queue.
///
/// Batocera bug fixed: a full reload of the game lists
/// (`reloadAllGames`, from the web API or a menu) deletes every window,
/// this box included, without a button: `isProcessing` stayed set and
/// every later request waited for the rest of the session. A box closed
/// without an answer goes on with the queue.
fn push_box(text: &str, buttons: [(&str, Option<MsgBoxFunc>); 3], back: Option<usize>) {
    let answered = Rc::new(Cell::new(false));
    let answer = |f: Option<MsgBoxFunc>| -> Option<MsgBoxFunc> {
        let answered = answered.clone();
        f.map(|f| -> MsgBoxFunc {
            Rc::new(move || {
                answered.set(true);
                f();
            })
        })
    };
    let [(n1, f1), (n2, f2), (n3, f3)] = buttons;
    let mut msg = GuiMsgBox::new_ex(text, n1, answer(f1), n2, answer(f2), n3, answer(f3));
    if let Some(index) = back {
        msg.set_back_button(index);
    }
    // a button closes the box before it calls its function: the check
    // waits for the end of the event
    window::set_close_hook(
        msg.id(),
        Rc::new(move || {
            let answered = answered.clone();
            window::defer(move || {
                if !answered.get() {
                    process_next();
                }
            });
        }),
    );
    window::push_gui(gui_component::make(msg));
}

fn func(f: impl Fn() + 'static) -> Option<MsgBoxFunc> {
    Some(Rc::new(f))
}

/// The failure box (OK goes on with the queue).
fn failed(title: &str) {
    let text = format!("{title}\n{}", tr("Please check the logs."));
    push_box(
        &text,
        [(tr("OK"), func(process_next)), ("", None), ("", None)],
        None,
    );
}

/// NO, IGNORE FOREVER.
fn ignore_forever(id: String) -> impl Fn() + 'static {
    move || {
        window::display_notification_message(tr("Adding drive to ignore list..."), -1);
        let id = id.clone();
        in_background(move |b| b.ignore(&id), |()| process_next());
    }
}

/// GAME DRIVE DETECTED.
fn show_merge(m: MergeRequest) {
    let message = format!(
        "{}\n\n{}: {}\n{}: {}\n{}: {}\n{}: {}\n\n{}\n{}",
        tr("GAME DRIVE DETECTED"),
        tr("DEVICE"),
        m.device,
        tr("MODEL"),
        m.model,
        tr("SIZE"),
        m.size,
        tr("MOUNT"),
        m.mount,
        tr("Merge games from this drive partition now?"),
        tr("(This will also apply on future boots)"),
    );
    let id = m.id.clone();
    let merge = move || {
        window::display_notification_message(tr("Merge requested... Please wait."), -1);
        request_reload();
        let m = m.clone();
        in_background(
            move |b| b.merge(&m),
            |merged| {
                if merged {
                    process_next();
                } else {
                    failed(tr("MERGE FAILED"));
                }
            },
        );
    };
    match id {
        Some(id) => push_box(
            &message,
            [
                (tr("NO, IGNORE THIS TIME"), func(process_next)),
                (tr("NO, IGNORE FOREVER"), func(ignore_forever(id))),
                (tr("YES, MERGE DRIVE"), func(merge)),
            ],
            // Batocera bug fixed: B pressed the last button (YES)
            Some(0),
        ),
        None => push_box(
            &message,
            [
                (tr("YES"), func(merge)),
                (tr("NO"), func(process_next)),
                ("", None),
            ],
            None,
        ),
    }
}

/// NEW DRIVE DETECTED.
fn show_format(f: FormatRequest) {
    let or_na = |s: &str| {
        if s.is_empty() {
            tr("N/A").to_owned()
        } else {
            s.to_owned()
        }
    };
    let message = format!(
        "{}\n\n{}: {}\n{}: {}\n{}: {}\n\n{}\n{}",
        tr("NEW DRIVE DETECTED"),
        tr("DEVICE"),
        f.device,
        tr("MODEL"),
        or_na(&f.model),
        tr("SIZE"),
        or_na(&f.size),
        tr("Format and prepare this drive for game storage?"),
        tr("(ALL EXISTING DATA WILL BE ERASED)"),
    );
    let id = f.id.clone();
    let do_format = move || {
        window::display_notification_message(tr("Starting format process..."), -1);
        let Some(backend) = backend() else {
            return;
        };
        if backend.reload_after_format() {
            request_reload();
        }
        let fs_type = backend.format_type();
        let f = f.clone();
        in_background(
            move |b| b.format(&f, &fs_type),
            |formatted| {
                if formatted {
                    process_next();
                } else {
                    failed(tr("FORMAT FAILED"));
                }
            },
        );
    };
    let do_format = Rc::new(do_format);
    let confirm = move || {
        let do_format = do_format.clone();
        push_box(
            tr("ARE YOU SURE?"),
            [
                (tr("NO"), func(process_next)),
                (tr("YES"), func(move || do_format())),
                ("", None),
            ],
            None,
        );
    };
    match id {
        Some(id) => push_box(
            &message,
            [
                (tr("NO, IGNORE THIS TIME"), func(process_next)),
                (tr("NO, IGNORE FOREVER"), func(ignore_forever(id))),
                (tr("YES, FORMAT & MERGE"), func(confirm)),
            ],
            // Batocera bug fixed: B pressed the last button
            Some(0),
        ),
        None => push_box(
            &message,
            [
                (tr("NO, IGNORE"), func(process_next)),
                (tr("YES, FORMAT & MERGE"), func(confirm)),
                ("", None),
            ],
            Some(0),
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests;
