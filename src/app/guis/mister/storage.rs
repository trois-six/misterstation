//! SYSTEM SETTINGS > STORAGE: Batocera's "Storage" menu on MiSTer.
//!
//! * MiSTer's storage (Main's SD/USB switch, `config/device.bin`), with
//!   the warning Main gives no room for: the USB drive must be there at
//!   startup, else Main waits 30 s and falls back to the SD card.
//! * The drives (SD card, USB drives, network shares) with their free
//!   space, updated when a drive is mounted or unmounted (the storage
//!   backend's `DriveMonitor`, a worker sleeping in `poll` on
//!   `/proc/self/mounts`, running only while this screen is open), and
//!   EJECT for USB drives and shares.
//! * BACKUP USER DATA ([`backup`](super::backup)).
//! * PHYSICAL DISCS (OPTICAL DRIVE): what a game disc in a USB optical
//!   drive does ([`physical_discs`]).
//! * NETWORK SHARES: `cifs_mount.ini` edited in place (the keys
//!   `cifs_mount.sh` reads), mount and unmount as the scripts do, UNMOUNT
//!   ALL (`cifs_umount.sh --all`: every CIFS mount, configured or not),
//!   and the current mounts. A mount can block for a long time on an unreachable
//!   server (`mount(2)` cannot be interrupted): it runs on a job of its own
//!   with a progress card, so the menus stay usable and can be closed.
//!
//! The storage switch writes `device.bin` and then offers to restart the
//! system (Main's own menu reloads its menu core instead; see the porting
//! notes for why MiSTerStation restarts).
//!
//! Cost: nothing until opened. While the screen is open: one worker
//! thread (64 KiB stack) and one descriptor on `/proc/self/mounts`, a
//! re-read (1 to 2 KB, RAM) and one `statvfs` per drive per mount change.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::physical_discs;
use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::command::CommandWriter;
use crate::app::mister::system::cifs::{self, CifsConfig, CifsStatus, MountReport};
use crate::app::mister::system::disc::Mode;
use crate::app::mister::system::info::{StorageKind, available_space_text};
use crate::app::mister::system::services::{Host, Job};
use crate::app::mister::system::storage::{self, Drive, DriveMonitor, MainStorage, StorageDevice};
use crate::app::mister::system::worker::Waker;
use crate::app::mister::system::{Roots, update};
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component;
use crate::core::locale::{self, n_, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::window;

/// A drive list source while the screen is open.
pub trait DriveWatch {
    /// The latest list since the last call.
    fn take(&self) -> Option<Vec<Drive>>;
}

impl DriveWatch for DriveMonitor {
    fn take(&self) -> Option<Vec<Drive>> {
        DriveMonitor::take(self)
    }
}

/// What the network shares screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharesState {
    pub status: CifsStatus,
    /// Every configured share is mounted.
    pub mounted: bool,
}

/// What the screens need from the system (a fake in tests).
pub trait StorageBackend: Send + Sync {
    fn drives(&self) -> Vec<Drive>;
    fn main_storage(&self) -> MainStorage;
    /// Starts watching the mount table; `waker` runs after each new list.
    fn watch(&self, waker: Waker) -> Option<Box<dyn DriveWatch>>;
    fn eject(&self, mount_point: &str) -> Result<(), String>;
    /// Writes Main's storage setting (`device.bin`).
    fn set_main_storage(&self, target: StorageDevice) -> Result<(), String>;
    /// Restarts the system through init.
    fn restart(&self) -> Result<(), String>;
    fn shares(&self) -> SharesState;
    fn save_shares(&self, config: &CifsConfig) -> Result<(), String>;
    fn mount_shares(&self, config: &CifsConfig) -> Result<MountReport, String>;
    fn unmount_shares(&self, config: &CifsConfig) -> MountReport;
    /// Unmounts every CIFS mount (`cifs_umount.sh --all`).
    fn unmount_all_shares(&self) -> MountReport;
}

/// The real system.
pub struct SystemStorage;

impl StorageBackend for SystemStorage {
    fn drives(&self) -> Vec<Drive> {
        storage::drives(&Roots::system())
    }

    fn main_storage(&self) -> MainStorage {
        storage::main_storage(&Roots::system())
    }

    fn watch(&self, waker: Waker) -> Option<Box<dyn DriveWatch>> {
        match DriveMonitor::start(Roots::system(), Some(waker)) {
            Ok(m) => Some(Box::new(m)),
            Err(e) => {
                log::error!("MiSTer: cannot watch the drives: {e}");
                None
            }
        }
    }

    fn eject(&self, mount_point: &str) -> Result<(), String> {
        storage::eject(&Roots::system(), mount_point).map_err(|e| e.to_string())
    }

    fn set_main_storage(&self, target: StorageDevice) -> Result<(), String> {
        let roots = Roots::system();
        if target == StorageDevice::Usb && storage::main_storage(&roots).usb.is_none() {
            return Err(storage::StorageError::NoUsbDrive.to_string());
        }
        // Main must be running: it is what reads the setting
        if !CommandWriter::default().exists() {
            return Err("MiSTer's command FIFO is missing".to_owned());
        }
        storage::write_device_bin(&roots, target).map_err(|e| e.to_string())
    }

    fn restart(&self) -> Result<(), String> {
        update::reboot_via_init().map_err(|e| e.to_string())
    }

    fn shares(&self) -> SharesState {
        let roots = Roots::system();
        let status = cifs::status(&roots);
        let mounted = status.mounted(&roots);
        SharesState { status, mounted }
    }

    fn save_shares(&self, config: &CifsConfig) -> Result<(), String> {
        config.save(&Roots::system()).map_err(|e| e.to_string())
    }

    fn mount_shares(&self, config: &CifsConfig) -> Result<MountReport, String> {
        cifs::mount_shares(&Host::system(), config, false).map_err(|e| e.to_string())
    }

    fn unmount_shares(&self, config: &CifsConfig) -> MountReport {
        cifs::unmount_shares(&Host::system(), config)
    }

    fn unmount_all_shares(&self) -> MountReport {
        cifs::unmount_all(&Host::system())
    }
}

// ---------------------------------------------------------------------
// STORAGE
// ---------------------------------------------------------------------

/// What the storage screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageState {
    pub drives: Vec<Drive>,
    pub main: MainStorage,
}

type StorageScreen = Loaded<StorageState>;

/// The open storage screen's drive watch.
struct Live {
    watch: Box<dyn DriveWatch>,
    screen: StorageScreen,
    /// Main's storage of the last load (`None` before the first one): a
    /// new drive list only changes which USB drive Main would use.
    main: Option<MainStorage>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// Opens STORAGE (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemStorage));
}

/// Opens STORAGE on `backend`.
pub fn open_with(backend: Arc<dyn StorageBackend>) {
    let load = backend.clone();
    let b = backend.clone();
    let screen = Loaded::open(
        tr("STORAGE"),
        move || StorageState {
            drives: load.drives(),
            main: load.main_storage(),
        },
        move |s, state, screen| build_storage(s, &b, state, screen),
    );
    // the drive list follows the mounts while the screen is open
    if let Some(watch) = backend.watch(system_screen::post_waker(on_drives_changed)) {
        LIVE.with(|l| {
            *l.borrow_mut() = Some(Live {
                watch,
                screen,
                main: None,
            })
        });
    }
}

/// A new drive list from the watch (posted to the GUI thread): rebuilds
/// the screen, or stops the watch once the screen is closed.
fn on_drives_changed() {
    let next = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        if !live.screen.is_open() {
            *l = None;
            return None;
        }
        let drives = live.watch.take()?;
        // before the first load, the load shows the drives itself
        let mut main = live.main.clone()?;
        main.usb = usb_root_of(&drives);
        Some((live.screen.clone(), StorageState { drives, main }))
    });
    if let Some((screen, state)) = next {
        screen.show(state);
    }
}

/// Stops the drive watch (the screen closed).
fn stop_watch() {
    let live = LIVE.with(|l| l.borrow_mut().take());
    drop(live);
}

/// Whether the drive watch runs.
#[cfg(test)]
pub fn watching() -> bool {
    LIVE.with(|l| l.borrow().is_some())
}

/// The USB drive Main would use as its root, from a drive list: the
/// first of `/media/usb0..3` that is not ext2/3/4 (`isUSBMounted`).
pub fn usb_root_of(drives: &[Drive]) -> Option<PathBuf> {
    (0..4)
        .map(|n| format!("/media/usb{n}"))
        .find(|mp| {
            drives.iter().any(|d| {
                d.kind == StorageKind::Usb
                    && &d.mount_point == mp
                    && !matches!(d.fs_type.as_str(), "ext2" | "ext3" | "ext4")
            })
        })
        .map(PathBuf::from)
}

/// The label of a drive's row.
pub fn drive_label(drive: &Drive) -> String {
    match drive.kind {
        StorageKind::Sd => tr("SD CARD").to_owned(),
        StorageKind::Usb => format!("USB {}", drive.mount_point.trim_start_matches("/media/usb")),
        StorageKind::Network => locale::fmt(
            tr("NETWORK SHARE {}"),
            &[&to_upper(
                drive.mount_point.rsplit('/').next().unwrap_or(""),
            )],
        ),
    }
}

/// The line under a drive's label: file system, free space, Main's root.
pub fn drive_text(drive: &Drive) -> String {
    let mut s = to_upper(&drive.fs_type);
    match drive.space {
        Some((total, free)) => {
            s.push_str(", ");
            s.push_str(&locale::fmt(
                tr("{} FREE OF {}"),
                &[
                    &to_upper(&available_space_text(free)),
                    &to_upper(&available_space_text(total)),
                ],
            ));
        }
        None => {
            s.push_str(", ");
            s.push_str(tr("NOT RESPONDING"));
        }
    }
    if drive.main_root {
        s.push_str(", ");
        s.push_str(tr("MISTER STORAGE"));
    }
    s
}

/// The STORAGE row: Main's storage state (its label `Storage: USB`,
/// `Storage: SD card`, `No USB found, using SD card`) as Batocera lays out
/// its storage row: the device as a short value (`USB`, `SD CARD`), the
/// line under the label for what it means, or for Main's fallback to the
/// SD card. Main's label as the value ("STORAGE: SD CARD", repeating the
/// row's label) ran into the line under the label at 640x360. Returns
/// (description, value).
pub fn main_storage_row(main: &MainStorage) -> (&'static str, &'static str) {
    let value = match main.active {
        StorageDevice::Usb => "USB",
        StorageDevice::Sd => tr("SD CARD"),
    };
    let description = match main.label() {
        "No USB found, using SD card" => tr("NO USB FOUND, USING SD CARD"),
        _ => tr("WHERE MISTER KEEPS ITS CORES, SETTINGS AND SAVES"),
    };
    (description, value)
}

fn build_storage(
    s: &mut GuiSettings,
    backend: &Arc<dyn StorageBackend>,
    state: StorageState,
    screen: &StorageScreen,
) {
    // what the next drive lists of the watch start from
    LIVE.with(|l| {
        if let Some(live) = l.borrow_mut().as_mut() {
            live.main = Some(state.main.clone());
        }
    });
    s.add_save_func(stop_watch);

    s.add_group(tr("MISTER STORAGE"));
    let (description, value) = main_storage_row(&state.main);
    system_screen::add_info(s, tr("STORAGE"), description, value);
    match state.main.switch_target() {
        Some(target) => {
            let label = match target {
                StorageDevice::Usb => tr("SWITCH TO USB"),
                StorageDevice::Sd => tr("SWITCH TO SD CARD"),
            };
            let backend = backend.clone();
            let screen = screen.clone();
            system_screen::add_action(s, label, tr("MISTER RESTARTS TO USE IT"), "", move || {
                switch_storage(&backend, &screen, target);
            });
        }
        None => system_screen::add_info(s, tr("SWITCH TO USB"), tr("NO USB DRIVE FOUND"), ""),
    }

    s.add_group(tr("DRIVES"));
    for drive in &state.drives {
        let label = drive_label(drive);
        let text = drive_text(drive);
        if drive.ejectable() {
            let backend = backend.clone();
            let screen = screen.clone();
            let mount_point = drive.mount_point.clone();
            let name = label.clone();
            system_screen::add_action(s, &label, &text, tr("EJECT"), move || {
                eject(&backend, &screen, &mount_point, &name);
            });
        } else {
            system_screen::add_info(s, &label, &text, "");
        }
    }

    s.add_sub_menu(tr("BACKUP USER DATA"), super::backup::open);

    s.add_group(tr("OPTICAL DRIVE"));
    add_physical_discs_row(s);

    s.add_group(tr("NETWORK"));
    let backend = backend.clone();
    s.add_sub_menu(tr("NETWORK SHARES"), move || {
        open_shares_with(backend.clone())
    });
}

/// PHYSICAL DISCS: what a game disc in a USB optical drive does (OFF,
/// ASK, AUTO-LAUNCH); applied and saved at once, so that the screen's
/// rebuilds (a drive mounted) show it.
fn add_physical_discs_row(s: &mut GuiSettings) {
    let list = OptionListComponent::<String>::new(tr("PHYSICAL DISCS"), false);
    {
        let mut l = list.borrow_mut();
        l.add_range(
            &[
                (tr("OFF"), Mode::Off.as_setting()),
                (tr("ASK"), Mode::Ask.as_setting()),
                (tr("AUTO-LAUNCH"), Mode::Auto.as_setting()),
            ],
            physical_discs::mode().as_setting(),
        );
        l.set_selected_changed_callback(Some(Rc::new(|value: &String| {
            physical_discs::set_mode(Mode::from_setting(value));
        })));
    }
    s.add_labelled(
        tr("PHYSICAL DISCS"),
        tr("A GAME DISC IN A USB OPTICAL DRIVE: PLAYED OR COPIED TO THE LIBRARY"),
        list,
    );
}

fn eject(backend: &Arc<dyn StorageBackend>, screen: &StorageScreen, mount_point: &str, name: &str) {
    let backend = backend.clone();
    let screen = screen.clone();
    let mount_point = mount_point.to_owned();
    let name = name.to_owned();
    let question = locale::fmt(tr("EJECT {}?"), &[&name]);
    system_screen::confirm(&question, tr("YES"), tr("NO"), move || {
        let backend = backend.clone();
        let mount_point = mount_point.clone();
        let name = name.clone();
        screen.act(
            &locale::fmt(tr("EJECTING {}..."), &[&name]),
            move || backend.eject(&mount_point),
            move |r| match r {
                Ok(()) => system_screen::toast(&locale::fmt(tr("{} CAN BE REMOVED"), &[&name])),
                Err(e) => system_screen::message(&locale::fmt(
                    tr("COULD NOT EJECT {}:\n{}"),
                    &[&name, &e],
                )),
            },
        );
    });
}

/// Main's storage switch: the warning, `device.bin`, then the restart.
fn switch_storage(
    backend: &Arc<dyn StorageBackend>,
    screen: &StorageScreen,
    target: StorageDevice,
) {
    let warning = match target {
        StorageDevice::Usb => tr(
            "MISTER WILL USE THE USB DRIVE FOR ITS CORES, MISTER.INI, SETTINGS AND SAVES \
             INSTEAD OF THE SD CARD. THE DRIVE MUST BE CONNECTED AT STARTUP: WITHOUT IT, \
             MISTER WAITS 30 SECONDS, THEN USES THE SD CARD AGAIN.\nSWITCH TO USB?",
        ),
        StorageDevice::Sd => tr(
            "MISTER WILL USE THE SD CARD FOR ITS CORES, MISTER.INI, SETTINGS AND SAVES \
             AGAIN.\nSWITCH TO THE SD CARD?",
        ),
    };
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::confirm(warning, tr("YES"), tr("NO"), move || {
        let backend = backend.clone();
        let b = backend.clone();
        screen.act(
            tr("CHANGING THE STORAGE..."),
            move || b.set_main_storage(target),
            move |r| match r {
                Ok(()) => offer_restart(&backend),
                Err(e) => {
                    system_screen::message_fmt(tr("COULD NOT CHANGE THE STORAGE:\n{}"), &e);
                }
            },
        );
    });
}

fn offer_restart(backend: &Arc<dyn StorageBackend>) {
    let backend = backend.clone();
    system_screen::confirm(
        tr("THE NEW STORAGE IS USED ONCE MISTER RESTARTS.\nRESTART NOW?"),
        tr("RESTART"),
        tr("LATER"),
        move || {
            let backend = backend.clone();
            system_screen::busy(
                tr("RESTARTING..."),
                move || backend.restart(),
                |r| {
                    if let Err(e) = r {
                        system_screen::message_fmt(tr("COULD NOT RESTART:\n{}"), &e);
                    }
                },
            );
        },
    );
}

// ---------------------------------------------------------------------
// NETWORK SHARES
// ---------------------------------------------------------------------

/// The text settings of `cifs_mount.ini`: label, key.
pub const TEXT_KEYS: [(&str, &str); 9] = [
    (n_("SERVER"), "SERVER"),
    (n_("SHARE"), "SHARE"),
    (n_("FOLDER IN THE SHARE"), "SHARE_DIRECTORY"),
    (n_("USER NAME"), "USERNAME"),
    (n_("PASSWORD"), "PASSWORD"),
    (n_("DOMAIN"), "DOMAIN"),
    (n_("LOCAL FOLDERS"), "LOCAL_DIR"),
    (n_("BASE FOLDER"), "BASE_PATH"),
    (n_("MOUNT OPTIONS"), "ADDITIONAL_MOUNT_OPTIONS"),
];

/// The on/off settings: label, key.
pub const FLAG_KEYS: [(&str, &str); 3] = [
    (n_("MOUNT AT BOOT"), "MOUNT_AT_BOOT"),
    (n_("WAIT FOR THE SERVER"), "WAIT_FOR_SERVER"),
    (n_("SINGLE CONNECTION"), "SINGLE_CIFS_CONNECTION"),
];

type SharesScreen = Loaded<SharesState>;

/// The edits of the open shares screen.
#[derive(Default)]
struct Pending {
    /// What the file holds (`None` until loaded).
    loaded: Option<CifsConfig>,
    config: Option<CifsConfig>,
    last: Option<SharesState>,
}

/// What a share job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareJob {
    /// The configured shares (`cifs_mount.sh`).
    Mount,
    /// The configured shares (`cifs_umount.sh`).
    Unmount,
    /// Every CIFS mount (`cifs_umount.sh --all`).
    UnmountAll,
}

/// A mount or unmount running on its job.
struct Running {
    job: Job<Result<MountReport, String>>,
    kind: ShareJob,
    card: AsyncNotificationHandle,
    screen: Option<SharesScreen>,
}

thread_local! {
    static RUNNING: RefCell<Option<Running>> = const { RefCell::new(None) };
}

/// Opens NETWORK SHARES on the real system.
pub fn open_shares() {
    open_shares_with(Arc::new(SystemStorage));
}

/// Opens NETWORK SHARES on `backend`.
pub fn open_shares_with(backend: Arc<dyn StorageBackend>) {
    let load = backend.clone();
    let pending = Rc::new(RefCell::new(Pending::default()));
    Loaded::open(
        tr("NETWORK SHARES"),
        move || load.shares(),
        move |s, state, screen| build_shares(s, &backend, &pending, state, screen),
    );
}

/// Whether a mount or unmount runs.
pub fn share_job_running() -> bool {
    RUNNING.with(|r| r.borrow().is_some())
}

fn build_shares(
    s: &mut GuiSettings,
    backend: &Arc<dyn StorageBackend>,
    pending: &Rc<RefCell<Pending>>,
    state: SharesState,
    screen: &SharesScreen,
) {
    {
        let mut p = pending.borrow_mut();
        // a reload keeps the edits not saved yet
        if p.loaded.as_ref() != Some(&state.status.config) {
            if p.config.is_none() || p.config == p.loaded {
                p.config = Some(state.status.config.clone());
            }
            p.loaded = Some(state.status.config.clone());
        }
        p.last = Some(state.clone());
    }
    let config = pending.borrow().config.clone().unwrap_or_default();
    let running = RUNNING.with(|r| r.borrow().as_ref().map(|r| r.kind));

    s.add_group(tr("STATUS"));
    let status = match running {
        Some(ShareJob::Mount) => tr("MOUNTING..."),
        Some(_) => tr("UNMOUNTING..."),
        None if !config.is_configured() => tr("NO SERVER SET"),
        None if state.mounted => tr("MOUNTED"),
        None => tr("NOT MOUNTED"),
    };
    system_screen::add_info(s, tr("STATUS"), "", status);
    if !state.status.kernel_support {
        system_screen::add_info(s, tr("CIFS"), tr("NOT SUPPORTED BY THE KERNEL"), "");
    }
    for m in &state.status.mounts {
        system_screen::add_info(s, &m.target, &m.source, "");
    }

    let mounted_any = !state.status.mounts.is_empty();
    if running.is_none() && (config.is_configured() || mounted_any) {
        s.add_group(tr("ACTIONS"));
        let mut action = |label: &str, description: &str, kind: ShareJob| {
            let backend = backend.clone();
            let pending = pending.clone();
            let screen = screen.clone();
            system_screen::add_action(s, label, description, "", move || {
                start_job(&backend, &pending, &screen, kind);
            });
        };
        if config.is_configured() {
            action(tr("MOUNT NOW"), "", ShareJob::Mount);
            if mounted_any {
                action(tr("UNMOUNT"), "", ShareJob::Unmount);
            }
        }
        if mounted_any {
            action(
                tr("UNMOUNT ALL"),
                tr("EVERY NETWORK SHARE, SET HERE OR NOT"),
                ShareJob::UnmountAll,
            );
        }
    }

    s.add_group(tr("SETTINGS"));
    let file = if state.status.ini_found {
        "SCRIPTS/CIFS_MOUNT.INI"
    } else {
        tr("SCRIPTS/CIFS_MOUNT.INI, CREATED ON SAVE")
    };
    system_screen::add_info(s, tr("SETTINGS FILE"), file, "");
    for (label, key) in TEXT_KEYS {
        let label = tr(label);
        let value = config.get(key);
        let shown = if key == "PASSWORD" && !value.is_empty() {
            "*********".to_owned()
        } else {
            value.to_owned()
        };
        let pending = pending.clone();
        let screen = screen.clone();
        system_screen::add_action(s, label, "", &shown, move || {
            let initial = if key == "PASSWORD" {
                String::new()
            } else {
                pending
                    .borrow()
                    .config
                    .as_ref()
                    .map(|c| c.get(key).to_owned())
                    .unwrap_or_default()
            };
            let pending = pending.clone();
            let screen = screen.clone();
            system_screen::edit_text_password(label, &initial, key == "PASSWORD", move |v| {
                edit_value(&pending, &screen, key, v);
            });
        });
    }
    for (label, key) in FLAG_KEYS {
        let label = tr(label);
        let on = config.flag(key);
        let switch = gui_component::make(SwitchComponent::new(false));
        switch.borrow_mut().set_state(on);
        let description = if key == "MOUNT_AT_BOOT" && state.status.script_boot_mount {
            tr("CIFS_MOUNT.SH MOUNTS THEM AT BOOT ITSELF")
        } else {
            ""
        };
        let pending = pending.clone();
        let screen = screen.clone();
        s.add_with_description(
            label,
            description,
            Some(switch),
            Some(Rc::new(move || {
                edit_value(&pending, &screen, key, if on { "false" } else { "true" });
            })),
            false,
            false,
        );
    }

    // closing the screen writes the changed settings
    let backend = backend.clone();
    let pending = pending.clone();
    s.add_save_func(move || {
        if let Some(config) = changed(&pending) {
            let backend = backend.clone();
            let p = pending.clone();
            system_screen::busy(
                tr("SAVING..."),
                move || backend.save_shares(&config).map(|()| config),
                move |r| match r {
                    Ok(config) => p.borrow_mut().loaded = Some(config),
                    Err(e) => system_screen::message_fmt(
                        tr("COULD NOT SAVE THE NETWORK SHARE SETTINGS:\n{}"),
                        &e,
                    ),
                },
            );
        }
    });
}

/// The edited configuration when it differs from the file's.
fn changed(pending: &Rc<RefCell<Pending>>) -> Option<CifsConfig> {
    let p = pending.borrow();
    let config = p.config.as_ref()?;
    (p.loaded.as_ref() != Some(config)).then(|| config.clone())
}

fn edit_value(pending: &Rc<RefCell<Pending>>, screen: &SharesScreen, key: &str, value: &str) {
    let result = {
        let mut p = pending.borrow_mut();
        match p.config.as_mut() {
            Some(c) => c.set(key, value),
            None => return,
        }
    };
    if let Err(e) = result {
        system_screen::message(&to_upper(&e.to_string()));
        return;
    }
    let last = pending.borrow().last.clone();
    if let Some(last) = last {
        screen.show(last);
    }
}

/// Starts a mount or an unmount on a job of its own, with a progress
/// card; the settings are saved first when they changed.
fn start_job(
    backend: &Arc<dyn StorageBackend>,
    pending: &Rc<RefCell<Pending>>,
    screen: &SharesScreen,
    kind: ShareJob,
) {
    if share_job_running() {
        return;
    }
    let Some(config) = pending.borrow().config.clone() else {
        return;
    };
    let mount = kind == ShareJob::Mount;
    let save = changed(pending);
    if save.is_some() {
        pending.borrow_mut().loaded = Some(config.clone());
    }
    let card = window::create_async_notification_component(false);
    card.update_title(tr("NETWORK SHARES"));
    card.update_text(
        if mount {
            tr("MOUNTING...")
        } else {
            tr("UNMOUNTING...")
        },
        "",
    );
    let b = backend.clone();
    let job = Job::spawn(
        "cifs",
        Some(system_screen::post_waker(on_job_done)),
        move || {
            if let Some(config) = &save {
                b.save_shares(config)?;
            }
            match kind {
                ShareJob::Mount => b.mount_shares(&config),
                ShareJob::Unmount => Ok(b.unmount_shares(&config)),
                ShareJob::UnmountAll => Ok(b.unmount_all_shares()),
            }
        },
    );
    match job {
        Ok(job) => {
            RUNNING.with(|r| {
                *r.borrow_mut() = Some(Running {
                    job,
                    kind,
                    card,
                    screen: Some(screen.clone()),
                })
            });
            let last = pending.borrow().last.clone();
            if let Some(last) = last {
                screen.show(last);
            }
        }
        Err(e) => {
            card.close();
            system_screen::message_fmt(tr("COULD NOT START:\n{}"), &e);
        }
    }
}

/// The job ended (posted to the GUI thread): reports and reloads.
fn on_job_done() {
    let done = RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        let result = r.as_ref()?.job.take()?;
        let running = r.take()?;
        Some((running, result))
    });
    let Some((running, result)) = done else {
        return;
    };
    running.card.close();
    match (result, running.kind == ShareJob::Mount) {
        (Ok(report), true) if report.ok => {
            system_screen::toast(tr("NETWORK SHARES MOUNTED"));
        }
        (Ok(report), false) if report.failed.is_empty() => {
            system_screen::toast(tr("NETWORK SHARES UNMOUNTED"));
        }
        (Ok(report), mount) => {
            let failed: Vec<String> = report
                .failed
                .iter()
                .map(|(what, why)| format!("{what}: {why}"))
                .collect();
            let text = match (failed.is_empty(), mount) {
                (true, true) => tr("NOTHING TO MOUNT").to_owned(),
                (true, false) => tr("NOTHING TO UNMOUNT").to_owned(),
                (false, true) => locale::fmt(tr("COULD NOT MOUNT:\n{}"), &[&failed.join("\n")]),
                (false, false) => locale::fmt(tr("COULD NOT UNMOUNT:\n{}"), &[&failed.join("\n")]),
            };
            system_screen::message(&text);
        }
        (Err(e), mount) => system_screen::message_fmt(
            if mount {
                tr("COULD NOT MOUNT THE NETWORK SHARES:\n{}")
            } else {
                tr("COULD NOT UNMOUNT THE NETWORK SHARES:\n{}")
            },
            &e,
        ),
    }
    if let Some(screen) = running.screen
        && screen.gui().is_some()
    {
        screen.refresh();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::cifs::MountEntry;

    fn drive(kind: StorageKind, mount_point: &str, fs: &str, main_root: bool) -> Drive {
        Drive {
            kind,
            mount_point: mount_point.into(),
            source: "/dev/x".into(),
            fs_type: fs.into(),
            space: Some((64 << 30, 20 << 30)),
            main_root,
        }
    }

    fn main_storage(usb: bool) -> MainStorage {
        MainStorage {
            configured: StorageDevice::Sd,
            root: PathBuf::from("/media/fat"),
            active: StorageDevice::Sd,
            usb: usb.then(|| PathBuf::from("/media/usb0")),
        }
    }

    struct FakeWatch(Arc<Mutex<Option<Vec<Drive>>>>);

    impl DriveWatch for FakeWatch {
        fn take(&self) -> Option<Vec<Drive>> {
            self.0.lock().unwrap().take()
        }
    }

    #[derive(Default)]
    struct FakeStorage {
        drives: Mutex<Vec<Drive>>,
        usb: Mutex<bool>,
        posted: Arc<Mutex<Option<Vec<Drive>>>>,
        waker: Mutex<Option<Waker>>,
        calls: Mutex<Vec<String>>,
        shares: Mutex<Option<SharesState>>,
        saved: Mutex<Vec<CifsConfig>>,
    }

    impl FakeStorage {
        fn new() -> Arc<Self> {
            let f = Self::default();
            *f.drives.lock().unwrap() = vec![
                drive(StorageKind::Sd, "/media/fat", "exfat", true),
                drive(StorageKind::Usb, "/media/usb0", "exfat", false),
            ];
            *f.usb.lock().unwrap() = true;
            let mut config = CifsConfig::default();
            config.set("SERVER", "nas").unwrap();
            *f.shares.lock().unwrap() = Some(SharesState {
                status: CifsStatus {
                    config,
                    ini_found: true,
                    kernel_support: true,
                    mounts: Vec::new(),
                    script_boot_mount: false,
                },
                mounted: false,
            });
            Arc::new(f)
        }

        /// The kernel mounted or unmounted something.
        fn mount_event(&self, drives: Vec<Drive>) {
            *self.drives.lock().unwrap() = drives.clone();
            *self.posted.lock().unwrap() = Some(drives);
            let waker = self.waker.lock().unwrap().clone().unwrap();
            waker();
        }
    }

    impl StorageBackend for FakeStorage {
        fn drives(&self) -> Vec<Drive> {
            self.drives.lock().unwrap().clone()
        }
        fn main_storage(&self) -> MainStorage {
            main_storage(*self.usb.lock().unwrap())
        }
        fn watch(&self, waker: Waker) -> Option<Box<dyn DriveWatch>> {
            *self.waker.lock().unwrap() = Some(waker);
            Some(Box::new(FakeWatch(self.posted.clone())))
        }
        fn eject(&self, mount_point: &str) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("eject {mount_point}"));
            Ok(())
        }
        fn set_main_storage(&self, target: StorageDevice) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("storage {target:?}"));
            Ok(())
        }
        fn restart(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("restart".into());
            Ok(())
        }
        fn shares(&self) -> SharesState {
            self.shares.lock().unwrap().clone().unwrap()
        }
        fn save_shares(&self, config: &CifsConfig) -> Result<(), String> {
            self.saved.lock().unwrap().push(config.clone());
            self.shares.lock().unwrap().as_mut().unwrap().status.config = config.clone();
            Ok(())
        }
        fn mount_shares(&self, config: &CifsConfig) -> Result<MountReport, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("mount {}", config.server()));
            let mut shares = self.shares.lock().unwrap();
            let s = shares.as_mut().unwrap();
            s.mounted = true;
            s.status.mounts = vec![MountEntry {
                source: "//nas/MiSTer".into(),
                target: "/media/fat/cifs".into(),
                fstype: "cifs".into(),
            }];
            Ok(MountReport {
                mounted: vec!["cifs".into()],
                ok: true,
                ..MountReport::default()
            })
        }
        fn unmount_all_shares(&self) -> MountReport {
            self.calls.lock().unwrap().push("unmount all".into());
            let mut shares = self.shares.lock().unwrap();
            let s = shares.as_mut().unwrap();
            s.mounted = false;
            let mounted = s.status.mounts.drain(..).map(|m| m.target).collect();
            MountReport {
                mounted,
                ok: true,
                ..MountReport::default()
            }
        }
        fn unmount_shares(&self, _config: &CifsConfig) -> MountReport {
            self.calls.lock().unwrap().push("unmount".into());
            let mut shares = self.shares.lock().unwrap();
            let s = shares.as_mut().unwrap();
            s.mounted = false;
            s.status.mounts.clear();
            MountReport {
                mounted: vec!["cifs".into()],
                ok: true,
                ..MountReport::default()
            }
        }
    }

    /// Main's storage state as Batocera's storage row: the device as a
    /// short value, the fallback to the SD card under the label.
    #[test]
    fn the_storage_row_is_a_short_value() {
        let main = |configured, active| MainStorage {
            configured,
            root: "/media/fat".into(),
            active,
            usb: None,
        };
        let generic = "WHERE MISTER KEEPS ITS CORES, SETTINGS AND SAVES";
        assert_eq!(
            main_storage_row(&main(StorageDevice::Sd, StorageDevice::Sd)),
            (generic, "SD CARD")
        );
        assert_eq!(
            main_storage_row(&main(StorageDevice::Usb, StorageDevice::Usb)),
            (generic, "USB")
        );
        assert_eq!(
            main_storage_row(&main(StorageDevice::Usb, StorageDevice::Sd)),
            ("NO USB FOUND, USING SD CARD", "SD CARD")
        );
    }

    /// At 640x360 (the MiSTer surface) the line under STORAGE ends well
    /// before the value: they do not run into each other.
    #[test]
    fn the_storage_row_leaves_room_at_640x360() {
        use crate::core::components::i_list::IListComponent;
        let _env = Env::new();
        crate::core::renderer::set_screen_size(640, 360);
        crate::core::components::menu_theme::set_menu_theme(None);
        let f = FakeStorage::new();
        open_with(f.clone());
        let gui = wait_for_menu("STORAGE");
        let menu = {
            let b = gui.borrow();
            b.as_any()
                .downcast_ref::<GuiSettings>()
                .unwrap()
                .menu()
                .clone()
        };
        let m = menu.borrow();
        let list = m.list().borrow();
        let elements = &list.ilist().entries[0].data.elements;
        let entry = elements[0].component.borrow();
        let value = elements[1].component.borrow();
        assert_eq!(value.get_value(), "SD CARD");
        let theme = crate::core::components::menu_theme::menu_theme();
        let small = theme.text_small_font();
        let text = small
            .size_text(
                "WHERE MISTER KEEPS ITS CORES, SETTINGS AND SAVES",
                crate::core::resources::font::DEFAULT_LINE_SPACING,
            )
            .x;
        let gap = value.get_position().x - (entry.get_position().x + text);
        assert!(
            gap >= small.get_height(1.0),
            "{gap} px between the description and the value"
        );
        drop((entry, value));
        drop(list);
        drop(m);
        crate::core::components::test_util::screen();
        crate::core::components::menu_theme::set_menu_theme(None);
    }

    #[test]
    fn drives_follow_mount_events_while_open() {
        let env = Env::new();
        let f = FakeStorage::new();
        open_with(f.clone());
        let gui = wait_for_menu("STORAGE");
        assert_eq!(
            row(&gui, "STORAGE")[1..],
            [
                "WHERE MISTER KEEPS ITS CORES, SETTINGS AND SAVES",
                "SD CARD"
            ]
        );
        assert_eq!(
            labels(&gui),
            [
                "STORAGE",
                "SWITCH TO USB",
                "SD CARD",
                "USB 0",
                "BACKUP USER DATA",
                "PHYSICAL DISCS",
                "NETWORK SHARES"
            ]
        );
        assert_eq!(
            row(&gui, "SD CARD")[1],
            "EXFAT, 20GB FREE OF 64GB, MISTER STORAGE"
        );
        assert_eq!(row(&gui, "USB 0")[2], "EJECT");
        assert!(watching());

        // the drive is pulled out: the list follows, and so does the switch
        f.mount_event(vec![drive(StorageKind::Sd, "/media/fat", "exfat", true)]);
        pump_until(|| labels(&gui).len() == 6);
        assert_eq!(
            labels(&gui),
            [
                "STORAGE",
                "SWITCH TO USB",
                "SD CARD",
                "BACKUP USER DATA",
                "PHYSICAL DISCS",
                "NETWORK SHARES"
            ]
        );
        assert_eq!(row(&gui, "SWITCH TO USB")[1], "NO USB DRIVE FOUND");

        // closing stops the watch
        back(&env);
        assert!(!watching());
    }

    #[test]
    fn physical_discs_are_set_at_once() {
        use crate::app::guis::gui_settings::test_util::KEY_RIGHT;
        use crate::app::mister::system::disc;
        use crate::core::settings;

        let env = Env::new();
        let f = FakeStorage::new();
        open_with(f.clone());
        let gui = wait_for_menu("STORAGE");
        assert_eq!(row(&gui, "PHYSICAL DISCS")[2], "OFF");
        focus(&gui, "PHYSICAL DISCS");
        env.press(KEY_RIGHT);
        assert_eq!(settings::get_string(disc::SETTING), "ask");
        env.press(KEY_RIGHT);
        assert_eq!(settings::get_string(disc::SETTING), "auto");
        env.press(KEY_RIGHT);
        assert_eq!(settings::get_string(disc::SETTING), "off");
        back(&env);
        physical_discs::stop();
    }

    #[test]
    fn eject_asks_then_ejects() {
        let env = Env::new();
        let f = FakeStorage::new();
        open_with(f.clone());
        let gui = wait_for_menu("STORAGE");
        select(&env, &gui, "USB 0");
        assert_eq!(top_message().unwrap(), "EJECT USB 0?");
        press_button("YES");
        pump_until(|| !f.calls.lock().unwrap().is_empty() && top_menu_title().is_some());
        assert_eq!(*f.calls.lock().unwrap(), ["eject /media/usb0"]);
        back(&env);
    }

    #[test]
    fn the_storage_switch_warns_then_offers_the_restart() {
        let env = Env::new();
        let f = FakeStorage::new();
        open_with(f.clone());
        let gui = wait_for_menu("STORAGE");
        select(&env, &gui, "SWITCH TO USB");
        assert!(top_message().unwrap().contains("WAITS 30 SECONDS"));
        press_button("YES");
        pump_until(|| top_message().is_some_and(|m| m.contains("RESTART NOW?")));
        assert_eq!(*f.calls.lock().unwrap(), ["storage Usb"]);
        press_button("RESTART");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        assert_eq!(f.calls.lock().unwrap()[1], "restart");
        back(&env);
    }

    #[test]
    fn usb_root_skips_ext4_drives() {
        let drives = vec![
            drive(StorageKind::Usb, "/media/usb0", "ext4", false),
            drive(StorageKind::Usb, "/media/usb1", "exfat", false),
        ];
        assert_eq!(usb_root_of(&drives), Some(PathBuf::from("/media/usb1")));
        assert_eq!(usb_root_of(&drives[..1]), None);
    }

    #[test]
    fn shares_are_edited_mounted_and_saved() {
        let env = Env::new();
        let f = FakeStorage::new();
        open_shares_with(f.clone());
        let gui = wait_for_menu("NETWORK SHARES");
        assert_eq!(value(&gui, "STATUS"), "NOT MOUNTED");
        assert_eq!(value(&gui, "SERVER"), "nas");

        // a value the INI cannot hold is refused
        type_next("a\"b");
        select(&env, &gui, "SHARE");
        assert!(top_message().unwrap().contains("INVALID CHARACTER"));
        press_button("OK");

        // edits show at once, the password masked
        type_next("games");
        select(&env, &gui, "SHARE");
        type_next("pw");
        select(&env, &gui, "PASSWORD");
        assert_eq!(editors().last().unwrap().1, "");
        select(&env, &gui, "MOUNT AT BOOT");
        assert_eq!(value(&gui, "SHARE"), "games");
        assert_eq!(value(&gui, "PASSWORD"), "*********");

        // MOUNT NOW saves first, then mounts on its job
        select(&env, &gui, "MOUNT NOW");
        assert!(share_job_running());
        assert_eq!(value(&gui, "STATUS"), "MOUNTING...");
        pump_until(|| !share_job_running());
        pump_until(|| value(&gui, "STATUS") == "MOUNTED");
        assert_eq!(*f.calls.lock().unwrap(), ["mount nas"]);
        let saved = f.saved.lock().unwrap().clone();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].get("SHARE"), "games");
        assert_eq!(saved[0].get("PASSWORD"), "pw");
        assert_eq!(saved[0].get("MOUNT_AT_BOOT"), "true");
        assert!(labels(&gui).contains(&"/MEDIA/FAT/CIFS".to_owned()));

        // closing without changes writes nothing more
        back(&env);
        window::flush_deferred();
        assert_eq!(f.saved.lock().unwrap().len(), 1);
    }

    #[test]
    fn unmount_all_unmounts_shares_set_elsewhere() {
        let env = Env::new();
        let f = FakeStorage::new();
        {
            // no server here, but a share mounted by another program
            let mut shares = f.shares.lock().unwrap();
            let s = shares.as_mut().unwrap();
            s.status.config = CifsConfig::default();
            s.status.mounts = vec![MountEntry {
                source: "//other/share".into(),
                target: "/media/fat/games/other".into(),
                fstype: "cifs".into(),
            }];
        }
        open_shares_with(f.clone());
        let gui = wait_for_menu("NETWORK SHARES");
        assert_eq!(value(&gui, "STATUS"), "NO SERVER SET");
        let rows = labels(&gui);
        assert!(!rows.contains(&"MOUNT NOW".to_owned()));
        assert!(!rows.contains(&"UNMOUNT".to_owned()));
        assert_eq!(
            row(&gui, "UNMOUNT ALL")[1],
            "EVERY NETWORK SHARE, SET HERE OR NOT"
        );

        select(&env, &gui, "UNMOUNT ALL");
        assert!(share_job_running());
        assert_eq!(value(&gui, "STATUS"), "UNMOUNTING...");
        pump_until(|| !share_job_running());
        // reloaded: the share is gone, and so is UNMOUNT ALL
        pump_until(|| !labels(&gui).contains(&"/MEDIA/FAT/GAMES/OTHER".to_owned()));
        assert_eq!(*f.calls.lock().unwrap(), ["unmount all"]);
        assert!(!labels(&gui).contains(&"UNMOUNT ALL".to_owned()));
    }

    #[test]
    fn nothing_mounted_offers_no_unmount() {
        let _env = Env::new();
        let f = FakeStorage::new();
        open_shares_with(f.clone());
        let gui = wait_for_menu("NETWORK SHARES");
        let rows = labels(&gui);
        assert!(rows.contains(&"MOUNT NOW".to_owned()));
        assert!(!rows.contains(&"UNMOUNT".to_owned()));
        assert!(!rows.contains(&"UNMOUNT ALL".to_owned()));
    }

    #[test]
    fn closing_saves_changed_share_settings() {
        let env = Env::new();
        let f = FakeStorage::new();
        open_shares_with(f.clone());
        let gui = wait_for_menu("NETWORK SHARES");
        type_next("me");
        select(&env, &gui, "USER NAME");
        back(&env);
        pump_until(|| !f.saved.lock().unwrap().is_empty());
        assert_eq!(f.saved.lock().unwrap()[0].get("USERNAME"), "me");
    }
}
