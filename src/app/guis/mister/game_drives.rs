//! Batocera's storage requests on MiSTer: `Window::processStorageRequest`
//! (GAME DRIVE DETECTED, NEW DRIVE DETECTED), fed by the mount table and
//! the block devices' arrivals instead of `POST /storage/event`.
//!
//! Started in MiSTer mode once the systems are loaded ([`start`]):
//!
//! * `/proc/self/mounts` is watched by the main loop's wait for `POLLPRI`
//!   (a mount added or removed) and the kernel's uevents for a USB disk
//!   arriving (`SUBSYSTEM=block`, `DEVTYPE=disk`, `ACTION=add`): one
//!   descriptor each, no thread and no timer while nothing happens;
//! * each change runs [`game_drive::detect`] on a short-lived thread (it
//!   reads the drives), whose result comes back to the UI thread: the
//!   drives to ask about are queued (once each while they stay plugged
//!   in), and a change of the merged storages (a merged drive or a share
//!   mounted or gone, an eject from STORAGE included) asks for a reload;
//! * the queue is Batocera's: one box at a time; when it is empty and a
//!   drive was merged (or the storages changed) the game lists are
//!   reloaded (`ViewController::reloadAllGames`) with the "Reloaded the
//!   games list..." notification.
//!
//! The texts, buttons and notifications are Batocera's (its catalogs
//! translate them). Differences, see the porting notes: B answers "NO,
//! IGNORE THIS TIME" (Batocera's box pressed its last button, YES); after
//! FORMAT & MERGE the lists reload when `usbmount` mounts the new
//! partition (Batocera's script mounts it before returning).

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::rc::Rc;
use std::sync::Arc;

use crate::app::mister::framebuffer;
use crate::app::mister::game_drives::{self, Choices};
use crate::app::mister::system::Roots;
use crate::app::mister::system::game_drive::{
    self, Detection, FormatRequest, MergeRequest, Request,
};
use crate::app::views::view_controller;
use crate::core::components::system_status::events;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::{GuiMsgBox, MsgBoxFunc};
use crate::core::locale::tr;
use crate::core::wait_fds::{self, Seen, Watch};
use crate::core::window;

/// What the requests need from the system (a fake in tests).
pub trait Backend: Send + Sync {
    /// [`game_drive::detect`] (on a worker thread).
    fn detect(&self, disks: bool) -> Detection;
    /// Batocera's `mergeDrive` (on a worker thread).
    fn merge(&self, request: &MergeRequest) -> Result<(), String>;
    /// Batocera's `ignoreDevicePermanently` (on a worker thread).
    fn ignore(&self, id: &str) -> Result<(), String>;
    /// Batocera's `prepareDrive` (on a worker thread).
    fn format(&self, request: &FormatRequest, folders: &[String]) -> Result<String, String>;
    /// Batocera's `mReloadGamelistsCallback` (UI thread).
    fn reload(&self);
}

/// The real system.
struct SystemBackend {
    roots: Roots,
}

/// Every games folder name of the loaded systems (any of them marks a
/// drive of MiSTer's layout).
fn all_folders() -> Vec<String> {
    game_drives::loaded()
        .map(|l| l.folders.into_iter().flatten().collect())
        .unwrap_or_default()
}

/// Each system's first games folder name: the folders FORMAT & MERGE
/// makes.
fn format_folders() -> Vec<String> {
    game_drives::loaded()
        .map(|l| {
            l.folders
                .into_iter()
                .filter_map(|f| f.into_iter().next())
                .collect()
        })
        .unwrap_or_default()
}

impl Backend for SystemBackend {
    fn detect(&self, disks: bool) -> Detection {
        game_drive::detect(&self.roots, &Choices::load(), &all_folders(), disks)
    }

    fn merge(&self, request: &MergeRequest) -> Result<(), String> {
        game_drive::merge(&self.roots, request)
    }

    fn ignore(&self, id: &str) -> Result<(), String> {
        game_drive::ignore(id)
    }

    fn format(&self, request: &FormatRequest, folders: &[String]) -> Result<String, String> {
        game_drive::prepare(&self.roots, request, folders)
    }

    fn reload(&self) {
        view_controller::reload_all_games(false);
    }
}

/// The requests' state (UI thread).
struct State {
    backend: Arc<dyn Backend>,
    /// The mount table and the uevents (dropping them stops watching).
    _watches: Vec<Watch>,
    /// Batocera's `storageQueue`.
    queue: VecDeque<Request>,
    /// Batocera's `isProcessing`.
    processing: bool,
    /// Batocera's `needReload`.
    need_reload: bool,
    /// The drives asked about (or queued), until unplugged.
    asked: HashSet<String>,
    /// A detection runs.
    scanning: bool,
    /// Another detection is due after it (with the disks when true).
    rescan: Option<bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Starts watching the drives (MiSTer mode only), and asks about the
/// drives already there.
pub fn start() {
    if !framebuffer::is_mister() {
        return;
    }
    let mut watches = Vec::new();
    match File::open("/proc/self/mounts") {
        Ok(f) => watches.push(wait_fds::watch_priority(
            OwnedFd::from(f),
            mounts_filter,
            on_mounts_changed,
        )),
        Err(e) => log::error!("MiSTer: cannot watch the mount table: {e}"),
    }
    match events::uevent_socket() {
        Ok(fd) => watches.push(wait_fds::watch(fd, uevent_filter, on_disk_added)),
        Err(e) => log::warn!("MiSTer: no block device events ({e}): new disks not offered"),
    }
    start_with(
        Arc::new(SystemBackend {
            roots: Roots::system(),
        }),
        watches,
    );
}

/// [`start`] with `backend` and the watches given.
fn start_with(backend: Arc<dyn Backend>, watches: Vec<Watch>) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            backend,
            _watches: watches,
            queue: VecDeque::new(),
            processing: false,
            need_reload: false,
            asked: HashSet::new(),
            scanning: false,
            rescan: None,
        });
    });
    scan(true);
}

/// Stops watching (quitting).
pub fn stop() {
    drop(STATE.with_borrow_mut(Option::take));
}

/// `/proc/self/mounts` changed: the poll itself took the change, nothing
/// to read.
fn mounts_filter(_fd: BorrowedFd<'_>) -> Seen {
    Seen::Changed
}

fn on_mounts_changed(failed: bool) {
    if failed {
        log::error!("MiSTer: the mount table watch failed");
        return;
    }
    scan(false);
}

/// Whether a uevent datagram is a disk arriving.
pub fn is_disk_added(datagram: &[u8]) -> bool {
    let mut add = false;
    let mut block = false;
    let mut disk = false;
    for field in datagram.split(|&b| b == 0) {
        match field {
            b"ACTION=add" => add = true,
            b"SUBSYSTEM=block" => block = true,
            b"DEVTYPE=disk" => disk = true,
            _ => {}
        }
    }
    add && block && disk
}

fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
    events::drain(fd, is_disk_added)
}

fn on_disk_added(failed: bool) {
    if failed {
        log::error!("MiSTer: the block device events failed");
        return;
    }
    scan(true);
}

/// Runs a detection on a worker thread (one at a time: a change meanwhile
/// runs another after it).
fn scan(disks: bool) {
    let backend = with_state(|s| {
        if s.scanning {
            s.rescan = Some(s.rescan.unwrap_or(false) || disks);
            None
        } else {
            s.scanning = true;
            Some(s.backend.clone())
        }
    })
    .flatten();
    let Some(backend) = backend else {
        return;
    };
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("game-drives".into())
        .stack_size(64 << 10)
        .spawn(move || {
            let detection = backend.detect(disks);
            ui.post(move || on_detection(detection));
        });
    if let Err(e) = spawned {
        log::error!("MiSTer: cannot look at the drives: {e}");
        with_state(|s| s.scanning = false);
    }
}

/// A detection's result, on the UI thread.
fn on_detection(d: Detection) {
    let mounted: Vec<&str> = d.mounted.iter().map(String::as_str).collect();
    game_drives::forget_unmounted(&mounted);
    let Some((idle, rescan)) = with_state(|s| {
        s.scanning = false;
        s.asked.retain(|k| d.present.contains(k));
        if let Some(loaded) = game_drives::loaded()
            && loaded.keys != d.storages
        {
            log::info!("MiSTer: the merged storages changed");
            s.need_reload = true;
            game_drives::set_loaded_keys(d.storages.clone());
        }
        for request in d.requests {
            if s.asked.insert(request.key()) {
                log::info!("Storage Request: {}", request.key().replace('\t', " "));
                s.queue.push_back(request);
            }
        }
        (!s.processing, s.rescan.take())
    }) else {
        return;
    };
    if idle {
        process_next();
    }
    if let Some(disks) = rescan {
        scan(disks);
    }
}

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
        .name("game-drives".into())
        .spawn(move || {
            let result = work(backend.as_ref());
            ui.post(move || done(result));
        });
    if let Err(e) = spawned {
        log::error!("MiSTer: cannot start the drive job: {e}");
        process_next();
    }
}

fn push_box(text: &str, buttons: [(&str, Option<MsgBoxFunc>); 3], back: Option<usize>) {
    let [(n1, f1), (n2, f2), (n3, f3)] = buttons;
    let mut msg = GuiMsgBox::new_ex(text, n1, f1, n2, f2, n3, f3);
    if let Some(index) = back {
        msg.set_back_button(index);
    }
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
        in_background(
            move |b| {
                if let Err(e) = b.ignore(&id) {
                    log::error!("MiSTer: cannot ignore the drive {id}: {e}");
                }
            },
            |()| process_next(),
        );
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
        with_state(|s| s.need_reload = true);
        let m = m.clone();
        in_background(
            move |b| b.merge(&m),
            |result| match result {
                Ok(()) => process_next(),
                Err(e) => {
                    log::error!("MiSTer: merge failed: {e}");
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
        let f = f.clone();
        in_background(
            move |b| b.format(&f, &format_folders()),
            |result| match result {
                Ok(uuid) => {
                    log::info!("MiSTer: drive formatted ({uuid})");
                    process_next();
                }
                Err(e) => {
                    log::error!("MiSTer: format failed: {e}");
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
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::test_support::pump_until;

    #[derive(Default)]
    struct Fake {
        detections: Mutex<VecDeque<Detection>>,
        calls: Mutex<Vec<String>>,
        fail: Mutex<bool>,
    }

    impl Fake {
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
        fn call(&self, c: String) {
            self.calls.lock().unwrap().push(c);
        }
    }

    impl Backend for Fake {
        fn detect(&self, disks: bool) -> Detection {
            self.call(format!("detect {disks}"));
            self.detections
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_default()
        }
        fn merge(&self, request: &MergeRequest) -> Result<(), String> {
            self.call(format!("merge {}", request.device));
            if *self.fail.lock().unwrap() {
                Err("no".into())
            } else {
                Ok(())
            }
        }
        fn ignore(&self, id: &str) -> Result<(), String> {
            self.call(format!("ignore {id}"));
            Ok(())
        }
        fn format(&self, request: &FormatRequest, folders: &[String]) -> Result<String, String> {
            self.call(format!("format {} {}", request.device, folders.join(",")));
            Ok("1234-5678".into())
        }
        fn reload(&self) {
            self.call("reload".into());
        }
    }

    fn merge_request(device: &str, id: Option<&str>) -> Request {
        Request::Merge(MergeRequest {
            device: device.into(),
            model: "SanDisk Ultra".into(),
            size: "29.8G".into(),
            mount: "/media/usb0".into(),
            id: id.map(str::to_owned),
        })
    }

    fn format_request(id: Option<&str>) -> Request {
        Request::Format(FormatRequest {
            device: "/dev/sdb".into(),
            model: String::new(),
            size: "64G".into(),
            id: id.map(str::to_owned),
            disk: "sdb".into(),
            bytes: 64 << 30,
        })
    }

    fn detection(requests: Vec<Request>, storages: &[&str]) -> Detection {
        Detection {
            present: requests.iter().map(Request::key).collect(),
            requests,
            storages: storages.iter().map(|s| s.to_string()).collect(),
            mounted: Vec::new(),
        }
    }

    fn start_fake(detections: Vec<Detection>) -> Arc<Fake> {
        game_drives::set_loaded(game_drives::Loaded {
            keys: Vec::new(),
            folders: vec![vec!["NES".into(), "FDS".into()], vec!["SNES".into()]],
        });
        let fake = Arc::new(Fake::default());
        *fake.detections.lock().unwrap() = detections.into();
        start_with(fake.clone(), Vec::new());
        fake
    }

    fn top_buttons() -> Vec<String> {
        let top = window::peek_gui().unwrap();
        let b = top.borrow();
        let m = b.as_any().downcast_ref::<GuiMsgBox>().unwrap();
        m.buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect()
    }

    fn idle() -> bool {
        with_state(|s| !s.processing && !s.scanning).unwrap_or(true)
    }

    #[test]
    fn game_drive_detected_then_merged_and_reloaded() {
        let _env = Env::new();
        let fake = start_fake(vec![detection(
            vec![merge_request("/dev/sda1", Some("CAFE-F00D"))],
            &[],
        )]);
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            "GAME DRIVE DETECTED\n\nDEVICE: /dev/sda1\nMODEL: SanDisk Ultra\nSIZE: 29.8G\n\
             MOUNT: /media/usb0\n\nMerge games from this drive partition now?\n\
             (This will also apply on future boots)"
        );
        assert_eq!(
            top_buttons(),
            [
                "NO, IGNORE THIS TIME",
                "NO, IGNORE FOREVER",
                "YES, MERGE DRIVE"
            ]
        );
        press_button("YES, MERGE DRIVE");
        pump_until(|| fake.calls().len() == 3);
        assert_eq!(fake.calls(), ["detect true", "merge /dev/sda1", "reload"]);
        assert!(idle());
        stop();
    }

    #[test]
    fn ignore_forever_and_this_time() {
        let env = Env::new();
        let fake = start_fake(vec![detection(
            vec![
                merge_request("/dev/sda1", Some("A")),
                merge_request("/dev/sdc1", Some("C")),
            ],
            &[],
        )]);
        pump_until(|| top_message().is_some());
        press_button("NO, IGNORE FOREVER");
        // the next request once the first is done
        pump_until(|| top_message().is_some_and(|m| m.contains("/dev/sdc1")));
        assert_eq!(fake.calls(), ["detect true", "ignore A"]);
        // B: this time only (Batocera pressed YES)
        back(&env);
        pump_until(idle);
        assert_eq!(fake.calls(), ["detect true", "ignore A"]);
        assert!(top_message().is_none());

        // the same drives seen again: not asked again until unplugged
        *fake.detections.lock().unwrap() = vec![
            detection(vec![merge_request("/dev/sda1", Some("A"))], &[]),
            detection(Vec::new(), &[]),
            detection(vec![merge_request("/dev/sda1", Some("A"))], &[]),
        ]
        .into();
        for _ in 0..2 {
            on_mounts_changed(false);
            pump_until(|| idle() && fake.calls().len() >= 3);
            assert!(top_message().is_none());
        }
        on_mounts_changed(false);
        pump_until(|| top_message().is_some());
        press_button("NO, IGNORE THIS TIME");
        stop();
    }

    #[test]
    fn a_drive_without_id_and_a_failed_merge() {
        let _env = Env::new();
        let fake = start_fake(vec![detection(vec![merge_request("/dev/sda1", None)], &[])]);
        *fake.fail.lock().unwrap() = true;
        pump_until(|| top_message().is_some());
        assert_eq!(top_buttons(), ["YES", "NO"]);
        press_button("YES");
        pump_until(|| top_message().is_some_and(|m| m.starts_with("MERGE FAILED")));
        assert_eq!(
            top_message().unwrap(),
            "MERGE FAILED\nPlease check the logs."
        );
        press_button("OK");
        // Batocera: the reload happens anyway (needReload was set)
        pump_until(|| fake.calls().last().is_some_and(|c| c == "reload"));
        stop();
    }

    #[test]
    fn new_drive_formatted_after_are_you_sure() {
        let _env = Env::new();
        let fake = start_fake(vec![detection(vec![format_request(Some("usb-1"))], &[])]);
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            "NEW DRIVE DETECTED\n\nDEVICE: /dev/sdb\nMODEL: N/A\nSIZE: 64G\n\n\
             Format and prepare this drive for game storage?\n(ALL EXISTING DATA WILL BE ERASED)"
        );
        assert_eq!(
            top_buttons(),
            [
                "NO, IGNORE THIS TIME",
                "NO, IGNORE FOREVER",
                "YES, FORMAT & MERGE"
            ]
        );
        press_button("YES, FORMAT & MERGE");
        assert_eq!(top_message().unwrap(), "ARE YOU SURE?");
        assert_eq!(top_buttons(), ["NO", "YES"]);
        press_button("YES");
        pump_until(|| fake.calls().len() == 2);
        pump_until(idle);
        // the lists reload when the new partition is mounted
        assert_eq!(fake.calls(), ["detect true", "format /dev/sdb NES,SNES"]);
        stop();
    }

    #[test]
    fn new_drive_without_id_and_no() {
        let _env = Env::new();
        let fake = start_fake(vec![detection(vec![format_request(None)], &[])]);
        pump_until(|| top_message().is_some());
        assert_eq!(top_buttons(), ["NO, IGNORE", "YES, FORMAT & MERGE"]);
        press_button("YES, FORMAT & MERGE");
        press_button("NO");
        pump_until(idle);
        assert_eq!(fake.calls(), ["detect true"]);
        assert!(top_message().is_none());
        stop();
    }

    #[test]
    fn storages_changing_reload_the_lists() {
        let _env = Env::new();
        let fake = start_fake(vec![
            detection(Vec::new(), &[]),
            // a merged drive mounted (or a share)
            detection(Vec::new(), &["/media/usb0\t/dev/sda1"]),
            // nothing changed
            detection(Vec::new(), &["/media/usb0\t/dev/sda1"]),
        ]);
        pump_until(|| fake.calls().len() == 1 && idle());
        on_mounts_changed(false);
        pump_until(|| fake.calls().len() == 3);
        assert_eq!(fake.calls(), ["detect true", "detect false", "reload"]);
        on_mounts_changed(false);
        pump_until(|| fake.calls().len() == 4 && idle());
        assert_eq!(fake.calls().len(), 4);
        stop();
    }

    #[test]
    fn disk_arrivals() {
        assert!(is_disk_added(
            b"add@/devices/x/block/sdb\0ACTION=add\0DEVPATH=/devices/x/block/sdb\0SUBSYSTEM=block\0DEVNAME=sdb\0DEVTYPE=disk\0"
        ));
        assert!(!is_disk_added(
            b"add@/x/sdb1\0ACTION=add\0SUBSYSTEM=block\0DEVTYPE=partition\0"
        ));
        assert!(!is_disk_added(
            b"remove@/x/sdb\0ACTION=remove\0SUBSYSTEM=block\0DEVTYPE=disk\0"
        ));
        assert!(!is_disk_added(b"add@/x\0ACTION=add\0SUBSYSTEM=input\0"));
    }
}
