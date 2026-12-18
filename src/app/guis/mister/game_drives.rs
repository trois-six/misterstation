//! Batocera's storage requests on MiSTer: GAME DRIVE DETECTED and NEW
//! DRIVE DETECTED (the boxes and their queue are
//! [`storage_requests`]'s, shared with a Batocera installation), fed by
//! the mount table and the block devices' arrivals instead of
//! `POST /storage/event`, answered natively ([`game_drive`]).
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
//! * the queue is Batocera's ([`storage_requests`]): one box at a time;
//!   when it is empty and a drive was merged (or the storages changed)
//!   the game lists are reloaded (`ViewController::reloadAllGames`) with
//!   the "Reloaded the games list..." notification.
//!
//! The uevents also carry the optical drives' disc changes, which
//! [`physical_discs`] looks at while PHYSICAL DISCS is on.
//!
//! Differences, see the porting notes: B answers "NO, IGNORE THIS TIME"
//! (Batocera's box pressed its last button, YES); after FORMAT & MERGE
//! the lists reload when `usbmount` mounts the new partition (Batocera's
//! script mounts it before returning).

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs::File;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::physical_discs;
use crate::app::guis::storage_requests;
use crate::app::mister::framebuffer;
use crate::app::mister::game_drives::{self, Choices};
use crate::app::mister::system::Roots;
use crate::app::mister::system::game_drive::{self, Detection, FormatRequest, MergeRequest};
use crate::app::views::view_controller;
use crate::core::components::system_status::events;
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

/// The answers of the shared boxes, done by a MiSTer [`Backend`].
struct Answers(Arc<dyn Backend>);

impl storage_requests::Backend for Answers {
    fn merge(&self, request: &MergeRequest) -> bool {
        match self.0.merge(request) {
            Ok(()) => true,
            Err(e) => {
                log::error!("MiSTer: merge failed: {e}");
                false
            }
        }
    }

    fn ignore(&self, id: &str) {
        if let Err(e) = self.0.ignore(id) {
            log::error!("MiSTer: cannot ignore the drive {id}: {e}");
        }
    }

    fn format(&self, request: &FormatRequest, _fs_type: &str) -> bool {
        match self.0.format(request, &format_folders()) {
            Ok(uuid) => {
                log::info!("MiSTer: drive formatted ({uuid})");
                true
            }
            Err(e) => {
                log::error!("MiSTer: format failed: {e}");
                false
            }
        }
    }

    /// exFAT, written natively.
    fn format_type(&self) -> String {
        "exfat".to_owned()
    }

    /// The new partition's mount reloads the lists (a merged drive
    /// appeared).
    fn reload_after_format(&self) -> bool {
        false
    }

    fn reload(&self) {
        self.0.reload();
    }
}

/// The watch's state (UI thread).
struct State {
    backend: Arc<dyn Backend>,
    /// The mount table and the uevents (dropping them stops watching).
    _watches: Vec<Watch>,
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
    storage_requests::start(Arc::new(Answers(backend.clone())));
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            backend,
            _watches: watches,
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
    storage_requests::stop();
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

/// A disk arrived since [`on_disk_added`] last ran (the same uevents
/// also carry the disc changes of [`physical_discs`]).
static DISK_ADDED: AtomicBool = AtomicBool::new(false);

/// Whether a uevent datagram matters: a disk arriving, or a disc change
/// PHYSICAL DISCS looks at.
fn uevent_matters(datagram: &[u8]) -> bool {
    let disk = is_disk_added(datagram);
    if disk {
        DISK_ADDED.store(true, Ordering::Release);
    }
    physical_discs::is_disc_change(datagram) || disk
}

fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
    events::drain(fd, uevent_matters)
}

fn on_disk_added(failed: bool) {
    if failed {
        log::error!("MiSTer: the block device events failed");
        return;
    }
    let disk_added = DISK_ADDED.swap(false, Ordering::AcqRel);
    let disc_changed = physical_discs::take_event();
    // neither: datagrams were lost, and may have been either
    if disk_added || !disc_changed {
        scan(true);
    }
    if disc_changed || !disk_added {
        physical_discs::on_uevent();
    }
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
    let Some(rescan) = with_state(|s| {
        s.scanning = false;
        s.asked.retain(|k| d.present.contains(k));
        if let Some(loaded) = game_drives::loaded()
            && loaded.keys != d.storages
        {
            log::info!("MiSTer: the merged storages changed");
            storage_requests::request_reload();
            game_drives::set_loaded_keys(d.storages.clone());
        }
        for request in d.requests {
            if s.asked.insert(request.key()) {
                log::info!("Storage Request: {}", request.key().replace('\t', " "));
                storage_requests::push(request);
            }
        }
        s.rescan.take()
    }) else {
        return;
    };
    storage_requests::process_if_idle();
    if let Some(disks) = rescan {
        scan(disks);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::game_drive::Request;
    use crate::core::guis::gui_msg_box::GuiMsgBox;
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
        !storage_requests::is_processing() && with_state(|s| !s.scanning).unwrap_or(true)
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
