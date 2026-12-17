//! `mister::framebuffer`: not an ES file (platform layer).
//!
//! Owning the screen on the MiSTer menu core. What Main_MiSTer does (see
//! `docs/MISTER.md` for the code references):
//!
//! * The Linux framebuffer `/dev/fb0` (`MiSTer_fb` kernel driver) is shown
//!   only when Main routes it to the scaler: `video_fb_enable(1, 0)`. On the
//!   menu core with `fb_terminal=1`, that is the **F9** key while the OSD
//!   has keyboard focus (`menu.cpp`, `case KEY_F9`), which also does
//!   `video_chvt(1)`. **F12** (or a pad's menu button) hides it again.
//! * Showing it resets the kernel mode to the console size
//!   (`fb_write_module_params`, asynchronously), then calls
//!   `input_switch(0)`: Main **ungrabs** every evdev device it has open, so
//!   other processes receive input. Hiding it, or giving the OSD keyboard
//!   focus, grabs them again (`EVIOCGRAB`). Main opens every
//!   `/dev/input/event*` except its own "MiSTer virtual input".
//! * `fb_cmd1 <fmt> <rb> <w> <h>` on `/dev/MiSTer_cmd` (only honored while
//!   the fb is shown on the menu core, `video_cmd`) sets our size; Main
//!   integer-scales it, and writes `"<fmt> <rb> <w> <h> <stride>"` to
//!   `/sys/module/MiSTer_fb/parameters/mode`, with
//!   `stride = (w * bpp + 15) & ~15`. The driver then clears the buffer and
//!   bumps `res_count`.
//!
//! How MiSTerStation uses this:
//!
//! * a uinput **virtual keyboard** sends F9/F12 (held 150 ms: Main's menu
//!   keys are debounced for 20 ms, a press and release in the same window
//!   would be lost);
//! * **readiness**: Main has opened our keyboard when one of its
//!   `/proc/<pid>/fd` links points at our event node;
//! * **visibility**: since Main grabs or ungrabs *every* device it opened,
//!   our own keyboard included, an `EVIOCGRAB` probe on our node tells the
//!   state: `EBUSY` means Main holds the grab (fb hidden or OSD focused),
//!   success (immediately released) means the fb is shown;
//! * the console: F9 makes VT1 active and fbcon would draw the login prompt
//!   over us, so the active VT is put in `KD_GRAPHICS` while we draw, and
//!   its keyboard muted (`K_OFF`, `core::backend::console_kbd`, SDL's way:
//!   the keys would also type into that login prompt).

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::command::{Command, CommandWriter, FbFormat};
use super::fb_pages::{self, Console, Hold};
use super::{MisterError, Result, paths, sys};
use crate::core::backend::console_kbd::{self, KbdIo, KbdMute, Tty};
use crate::core::sys::{input, kd, signal};

/// Running on a MiSTer: the MiSTer kernel framebuffer driver is there.
/// Detected once per process: the driver is built into MiSTer's kernel, it cannot appear or
/// go while MiSTerStation runs (one `stat` at the first call instead of
/// one per call; the system menus ask about ten times per SYSTEM SETTINGS
/// build).
pub fn is_mister() -> bool {
    #[cfg(test)]
    if let Some(fake) = TEST_IS_MISTER.with(std::cell::Cell::get) {
        return fake;
    }
    static IS_MISTER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS_MISTER.get_or_init(|| Path::new(paths::FB_MODE).exists())
}

#[cfg(test)]
thread_local! {
    static TEST_IS_MISTER: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Tests: makes [`is_mister`] answer `fake` on this thread (`None`: the
/// real detection again).
#[cfg(test)]
pub(crate) fn set_test_is_mister(fake: Option<bool>) {
    TEST_IS_MISTER.with(|f| f.set(fake));
}

/// Mode of the `MiSTer_fb` driver
/// (`/sys/module/MiSTer_fb/parameters/mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FbMode {
    pub format: FbFormat,
    pub rb: bool,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

impl FbMode {
    /// Parses `"<format> <rb> <width> <height> <stride>"`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.split_whitespace().map(|v| v.parse::<u32>().ok());
        let mut next = || it.next().flatten();
        let (f, rb, w, h, st) = (next()?, next()?, next()?, next()?, next()?);
        Some(Self {
            // The driver treats every unknown format as 8888.
            format: FbFormat::from_code(f).unwrap_or(FbFormat::Rgb8888),
            rb: rb != 0,
            width: w,
            height: h,
            stride: st,
        })
    }

    pub fn read(path: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?)
    }

    /// The line [`Self::parse`] reads, as Main writes it
    /// (`"%d %d %d %d %d\n"`).
    pub fn line(&self) -> String {
        format!(
            "{} {} {} {} {}\n",
            self.format.code(),
            u8::from(self.rb),
            self.width,
            self.height,
            self.stride
        )
    }

    /// Writes this mode to the driver's `mode` parameter (`path`): the
    /// driver sets it and clears the start of its memory.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        fs::write(path, self.line())
    }

    /// The same mode with twice the rows: two pages one after the other
    /// (P1080-1).
    pub fn doubled(&self) -> Self {
        Self {
            height: self.height * 2,
            ..*self
        }
    }

    /// Whether this is the mode `fb_cmd1 fmt rb w h` produces.
    pub fn matches(&self, format: FbFormat, rb: bool, width: u32, height: u32) -> bool {
        // Main forces rb = 0 for the palette format.
        let rb = rb && format != FbFormat::Pal8;
        self.format == format
            && self.rb == rb
            && self.width == width
            && self.height == height
            && self.stride == expected_stride(format, width)
    }
}

/// Stride Main computes for `fb_cmd*` (`video_cmd`).
pub fn expected_stride(format: FbFormat, width: u32) -> u32 {
    (width * format.bytes_per_pixel() + 15) & !15
}

/// Memory layout of a pixel in `/dev/fb0`, from the driver's
/// `setup_fb_info` (`rb` swaps the red and blue offsets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelLayout {
    /// 32 bpp little-endian `u32 = 0x00RRGGBB` (bytes B, G, R, X):
    /// `8888` with `rb = 1`, Main's default.
    Xrgb8888,
    /// 32 bpp `u32 = 0x00BBGGRR` (bytes R, G, B, X): `8888`, `rb = 0`.
    Xbgr8888,
    /// 16 bpp, red in the high bits (`565`, `rb = 1`).
    Rgb565,
    /// 16 bpp, blue in the high bits (`565`, `rb = 0`).
    Bgr565,
    /// 16 bpp, `0RRRRRGGGGGBBBBB` (`1555`, `rb = 1`).
    Rgb1555,
    /// 16 bpp, `0BBBBBGGGGGRRRRR` (`1555`, `rb = 0`).
    Bgr1555,
    /// 8 bpp palette.
    Pal8,
}

impl PixelLayout {
    pub fn of(format: FbFormat, rb: bool) -> Self {
        match (format, rb) {
            (FbFormat::Rgb8888, true) => Self::Xrgb8888,
            (FbFormat::Rgb8888, false) => Self::Xbgr8888,
            (FbFormat::Rgb565, true) => Self::Rgb565,
            (FbFormat::Rgb565, false) => Self::Bgr565,
            (FbFormat::Rgb1555, true) => Self::Rgb1555,
            (FbFormat::Rgb1555, false) => Self::Bgr1555,
            (FbFormat::Pal8, _) => Self::Pal8,
        }
    }
}

/// The framebuffer MiSTerStation draws into once [`FbOwner::acquire`]
/// returned. The display backend opens [`Self::device`], checks the
/// geometry with `FBIOGET_*SCREENINFO`, and must repaint everything (the
/// driver clears the buffer on every mode change).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FbGeometry {
    pub device: PathBuf,
    pub width: u32,
    pub height: u32,
    /// Bytes per line.
    pub stride: u32,
    pub layout: PixelLayout,
    /// Size of the console mode Main set when showing the fb (video output
    /// size divided by `fb_size`).
    pub native_width: u32,
    pub native_height: u32,
}

/// Render resolution policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Resolution {
    /// Keep the console size Main chose (full output size with
    /// `fb_size=0` on 1080p: expensive for a CPU renderer).
    Native,
    /// `native / n`.
    Divisor(u32),
    /// This size (clamped to the native size; Main centers and
    /// integer-scales it).
    Fixed { width: u32, height: u32 },
    /// Largest `native / n` fitting in `max_width x max_height`: always an
    /// exact integer scale of the output (with 960x540: 1080p → 960x540,
    /// 720p → 640x360, 1024x768 → 512x384; with 1920x1080: the output's
    /// size up to 1080p, 2160p → 1920x1080).
    Auto { max_width: u32, max_height: u32 },
    /// The default: `Auto` within 1920x1080 with MiSTerStation's menu
    /// core, whose FPGA layers make that size smooth on the DE10-Nano,
    /// and within 960x540 on the official menu core, where the CPU draws
    /// every pixel (the owner's decision of 2026-11-15,
    /// docs/research/mister-fpga-acceleration.md §3.1).
    #[default]
    ByCore,
}

impl Resolution {
    /// The policy to apply, `menu_core` telling whether MiSTerStation's
    /// menu core runs.
    pub fn resolve(self, menu_core: bool) -> Self {
        match self {
            Self::ByCore if menu_core => Self::Auto {
                max_width: 1920,
                max_height: 1080,
            },
            Self::ByCore => Self::Auto {
                max_width: 960,
                max_height: 540,
            },
            other => other,
        }
    }
}

/// Smallest size Main accepts for `fb_cmd1` (`video_cmd`: below it Main
/// uses the full output size).
pub const MIN_FB_SIZE: u32 = 120;

/// The size to request for `policy` given the native console size
/// ([`Resolution::ByCore`] as on the official menu core, see
/// [`Resolution::resolve`]).
pub fn choose_size(native_w: u32, native_h: u32, policy: Resolution) -> (u32, u32) {
    let (w, h) = match policy.resolve(false) {
        Resolution::ByCore => unreachable!("resolved"),
        Resolution::Native => (native_w, native_h),
        Resolution::Divisor(n) => {
            let n = n.max(1);
            (native_w / n, native_h / n)
        }
        Resolution::Fixed { width, height } => (width.min(native_w), height.min(native_h)),
        Resolution::Auto {
            max_width,
            max_height,
        } => {
            let mut d = 1;
            while d < 16 && (native_w / d > max_width || native_h / d > max_height) {
                d += 1;
            }
            (native_w / d, native_h / d)
        }
    };
    (
        w.max(MIN_FB_SIZE).min(native_w.max(MIN_FB_SIZE)),
        h.max(MIN_FB_SIZE).min(native_h.max(MIN_FB_SIZE)),
    )
}

/// PIDs of the processes named `comm` (`/proc/<pid>/comm`).
pub fn pids_by_comm(comm: &str) -> Vec<i32> {
    let Ok(rd) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|&pid| process_is(pid, comm))
        .collect()
}

/// Main_MiSTer's `comm`.
const MAIN_COMM: &str = "MiSTer";

/// PIDs of Main_MiSTer (`comm` is `MiSTer`).
pub fn main_pids() -> Vec<i32> {
    pids_by_comm(MAIN_COMM)
}

/// Whether process `pid` runs and is named `comm`.
///
/// Perf: three system calls, `open` (rustix's, without the `fcntl` musl's
/// `open` adds for `O_CLOEXEC`), one `read` into a stack buffer (a `comm`
/// is at most 15 bytes and its newline) and the `close`; `read_to_string`
/// through musl made six (`fcntl`, `statx`, a second `read` to see the
/// end). A scan of the process table (about 130 processes on a MiSTer)
/// runs this for each one, at every start and every return from a core.
fn process_is(pid: i32, comm: &str) -> bool {
    use rustix::fs::{Mode, OFlags};
    let Ok(fd) = rustix::fs::open(
        format!("/proc/{pid}/comm"),
        OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return false;
    };
    let mut buf = [0u8; 64];
    let Ok(n) = rustix::io::read(&fd, &mut buf) else {
        return false;
    };
    buf[..n].trim_ascii_end() == comm.as_bytes()
}

/// The Main process that has our keyboard open, remembered between the
/// periodic checks: finding it scans every process's `comm` and Main's
/// open fds (150 to 400 syscalls on a MiSTer), checking it again is one
/// `comm` read. Main gets a new pid when it restarts (`app_restart` forks
/// and `exec`s), which makes it scan again.
struct MainWatch {
    comm: &'static str,
    pid: Cell<Option<i32>>,
}

impl MainWatch {
    fn new(comm: &'static str) -> Self {
        Self {
            comm,
            pid: Cell::new(None),
        }
    }

    /// Whether a process named `comm` has `node` open. `verify`: look
    /// again, not trusting the remembered process (a state change is
    /// about to be acted on).
    ///
    /// Perf: a verification first looks at the remembered process's fds
    /// (one directory listing): if it is still named `comm` and has `node`
    /// open, the answer is the same as the scan's, without reading every
    /// process's `comm` (the screen hand-over verifies right after the F9
    /// it just sent, when Main's pid is known).
    fn has_open(&self, node: &Path, verify: bool) -> bool {
        if let Some(pid) = self.pid.get()
            && process_is(pid, self.comm)
            && (!verify || process_has_open(pid, node))
        {
            return true;
        }
        let found = pids_by_comm(self.comm)
            .into_iter()
            .find(|&pid| process_has_open(pid, node));
        self.pid.set(found);
        found.is_some()
    }
}

/// `/tmp/CORENAME`, read again only when it was rewritten (an inotify
/// watch on `/tmp`, one fd; read without a watch when none could be
/// made).
struct CoreName {
    path: PathBuf,
    watch: Option<super::launcher::CoreNameWatcher>,
    value: RefCell<Option<String>>,
    stale: Cell<bool>,
}

impl CoreName {
    fn new(path: PathBuf) -> Self {
        let watch = super::launcher::CoreNameWatcher::new(&path)
            .map_err(|e| log::warn!("MiSTer: {} not watched: {e}", path.display()))
            .ok();
        Self {
            path,
            watch,
            value: RefCell::new(None),
            stale: Cell::new(true),
        }
    }

    fn get(&self) -> Option<String> {
        let Some(watch) = &self.watch else {
            return read_core_name(&self.path);
        };
        // an error reading the watch: read the file, as without one
        if watch.changed().unwrap_or(true) || self.stale.replace(false) {
            *self.value.borrow_mut() = read_core_name(&self.path);
        }
        self.value.borrow().clone()
    }
}

/// Whether process `pid` has `node` open.
pub fn process_has_open(pid: i32, node: &Path) -> bool {
    let Ok(rd) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    rd.flatten()
        .any(|e| fs::read_link(e.path()).is_ok_and(|t| t == node))
}

/// Active virtual terminal, from `/sys/class/tty/tty0/active` (`tty1`).
pub fn active_vt() -> Option<u32> {
    parse_vt(&fs::read_to_string("/sys/class/tty/tty0/active").ok()?)
}

pub(crate) fn parse_vt(s: &str) -> Option<u32> {
    s.trim().strip_prefix("tty")?.parse().ok()
}

/// Reads the `MiSTer_fb` `res_count` (mode changes since boot).
fn res_count() -> Option<u32> {
    fs::read_to_string(paths::FB_RES_COUNT)
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Content of `/tmp/CORENAME`, trimmed.
pub fn read_core_name(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// A uinput keyboard, kept for the whole life of the process (Main rescans
/// all devices when one appears or disappears).
pub struct VirtualKeyboard {
    fd: OwnedFd,
    node: PathBuf,
    /// Open on our own event node, for the grab probe.
    probe: OwnedFd,
}

/// Name of MiSTerStation's virtual keyboard.
pub const KEYBOARD_NAME: &str = crate::core::backend::evdev::MISTERSTATION_UINPUT_NAME;

impl VirtualKeyboard {
    /// Creates the device and waits for its `/dev/input/eventN` node.
    pub fn create(name: &str) -> Result<Self> {
        let ctx = |what: &str| format!("uinput: {what}");
        let fd = sys::open(Path::new("/dev/uinput"), libc::O_WRONLY | libc::O_NONBLOCK)
            .map_err(|e| MisterError::io(ctx("open /dev/uinput"), e))?;
        input::uinput_set_evbit(&fd, sys::EV_KEY)
            .map_err(|e| MisterError::io(ctx("UI_SET_EVBIT"), e))?;
        input::uinput_set_evbit(&fd, sys::EV_SYN)
            .map_err(|e| MisterError::io(ctx("UI_SET_EVBIT"), e))?;
        // A full keyboard, like Main's own uinput device.
        for k in 1..256 {
            input::uinput_set_keybit(&fd, k)
                .map_err(|e| MisterError::io(ctx("UI_SET_KEYBIT"), e))?;
        }
        let mut dev = sys::UinputUserDev {
            id: input::InputId {
                bustype: sys::BUS_USB,
                vendor: 0x4D53,
                product: 0x5354,
                version: 1,
            },
            ..bytemuck::Zeroable::zeroed()
        };
        let n = name.len().min(79);
        dev.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        sys::write_all_once(&fd, bytemuck::bytes_of(&dev))
            .map_err(|e| MisterError::io(ctx("setup"), e))?;
        input::uinput_create(&fd).map_err(|e| MisterError::io(ctx("UI_DEV_CREATE"), e))?;

        let mut sysname = [0u8; 64];
        input::uinput_get_sysname(&fd, &mut sysname)
            .map_err(|e| MisterError::io(ctx("UI_GET_SYSNAME"), e))?;
        let len = sysname
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(sysname.len());
        let sysname = String::from_utf8_lossy(&sysname[..len]).into_owned();
        let class = PathBuf::from("/sys/class/input").join(&sysname);

        let deadline = Instant::now() + Duration::from_secs(3);
        let node = loop {
            let found = fs::read_dir(&class).ok().and_then(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .find(|n| n.starts_with("event"))
            });
            if let Some(ev) = found {
                let node = PathBuf::from("/dev/input").join(ev);
                if node.exists() {
                    break node;
                }
            }
            if Instant::now() >= deadline {
                return Err(MisterError::Timeout(format!(
                    "event node of {}",
                    class.display()
                )));
            }
            thread::sleep(Duration::from_millis(20));
        };
        let probe = sys::open(&node, libc::O_RDONLY | libc::O_NONBLOCK)
            .map_err(|e| MisterError::io(format!("open {}", node.display()), e))?;
        log::info!("virtual keyboard \"{name}\" is {}", node.display());
        Ok(Self { fd, node, probe })
    }

    /// The `/dev/input/eventN` node of the keyboard.
    #[cfg(test)]
    pub fn node(&self) -> &Path {
        &self.node
    }

    fn emit(&self, kind: u16, code: u16, value: i32) -> io::Result<()> {
        let ev = sys::InputEvent {
            kind,
            code,
            value,
            ..Default::default()
        };
        sys::write_all_once(&self.fd, bytemuck::bytes_of(&ev))
    }

    /// Presses or releases `key` (Linux key code), with `SYN_REPORT`.
    pub fn key(&self, key: u16, down: bool) -> Result<()> {
        self.emit(sys::EV_KEY, key, i32::from(down))
            .and_then(|()| self.emit(sys::EV_SYN, sys::SYN_REPORT, 0))
            .map_err(|e| MisterError::io("uinput: write event", e))
    }

    /// Press, hold, release.
    pub fn tap(&self, key: u16, hold: Duration) -> Result<()> {
        self.key(key, true)?;
        thread::sleep(hold);
        self.key(key, false)
    }

    /// Press, hold until `done` (asked every `step`) or for `hold` at
    /// most, release. Returns whether `done` said so. The key is released
    /// on an error of `done` too.
    ///
    /// # Errors
    ///
    /// Writing the key events failed, or `done` failed.
    pub fn press_until(
        &self,
        key: u16,
        hold: Duration,
        step: Duration,
        mut done: impl FnMut() -> Result<bool>,
    ) -> Result<bool> {
        self.key(key, true)?;
        let deadline = Instant::now() + hold;
        let reacted = loop {
            match done() {
                Ok(true) => break Ok(true),
                Ok(false) if Instant::now() >= deadline => break Ok(false),
                Ok(false) => thread::sleep(step.min(deadline - Instant::now())),
                Err(e) => break Err(e),
            }
        };
        self.key(key, false)?;
        reacted
    }

    /// Whether another process (Main) holds an `EVIOCGRAB` on the
    /// keyboard. Grabs and releases immediately when nobody does.
    pub fn grabbed_by_other(&self) -> Result<bool> {
        match input::grab(&self.probe, true) {
            Ok(()) => {
                input::grab(&self.probe, false)
                    .map_err(|e| MisterError::io("EVIOCGRAB release", e))?;
                Ok(false)
            }
            Err(e) if e.raw_os_error() == Some(libc::EBUSY) => Ok(true),
            Err(e) => Err(MisterError::io("EVIOCGRAB probe", e)),
        }
    }

    /// Whether Main has our keyboard open (it then receives our keys and
    /// grabs/ungrabs it with the others).
    pub fn opened_by_main(&self) -> bool {
        main_pids()
            .into_iter()
            .any(|pid| process_has_open(pid, &self.node))
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        let _ = input::uinput_destroy(&self.fd);
    }
}

/// Keeps fbcon from drawing over us: `KD_GRAPHICS` on a VT.
pub struct ConsoleGuard {
    tty: OwnedFd,
    previous: libc::c_int,
    /// The VT (`tty<vt>`).
    vt: u32,
    /// Its keyboard's saved mode and mute ([`Console::keyboard`]).
    kbd: KbdMute,
}

impl ConsoleGuard {
    /// Puts VT `vt` in graphics mode. `kbd_marker`: where its keyboard's
    /// mute is noted for the next start after a kill.
    ///
    /// # Errors
    ///
    /// The terminal cannot be opened or put in graphics mode.
    pub fn graphics(vt: u32, kbd_marker: PathBuf) -> Result<Self> {
        let path = PathBuf::from(format!("/dev/tty{vt}"));
        let tty = Self::open_tty(vt)
            .map_err(|e| MisterError::io(format!("open {}", path.display()), e))?;
        let previous = kd::get_mode(&tty).unwrap_or(sys::KD_TEXT);
        kd::set_mode(&tty, sys::KD_GRAPHICS)
            .map_err(|e| MisterError::io(format!("KDSETMODE on {}", path.display()), e))?;
        Ok(Self {
            tty,
            previous,
            vt,
            kbd: KbdMute::new(Tty::Vt(vt), Some(kbd_marker)),
        })
    }

    /// The keyboard muted (its mode saved first) or its saved mode back,
    /// on the guard's descriptor (opened again when hung up).
    fn set_keyboard(&mut self, muted: bool) {
        let Self { tty, vt, kbd, .. } = self;
        let mut io = GuardKbd { tty, vt: *vt };
        if muted {
            if kbd.saved().is_none() && kbd.save(&mut io) {
                kbd.mute(&mut io);
            }
        } else {
            kbd.restore(&mut io);
        }
    }

    fn open_tty(vt: u32) -> io::Result<OwnedFd> {
        sys::open(
            Path::new(&format!("/dev/tty{vt}")),
            libc::O_RDWR | libc::O_NOCTTY,
        )
    }

    /// `op` on the tty, once more on a fresh descriptor when this one was
    /// hung up (`EIO`: init respawning the VT's getty calls `vhangup`,
    /// after which every ioctl on a descriptor opened before fails; the
    /// VT's mode itself is kept).
    fn on_tty<T>(&mut self, op: impl Fn(&OwnedFd) -> io::Result<T>) -> io::Result<T> {
        let vt = self.vt;
        retry_hung_up(&mut self.tty, || Self::open_tty(vt), op)
    }
}

/// `op` on `fd`; when it fails with `EIO` (a hung-up tty), `fd` is
/// replaced by `reopen`'s and `op` runs once more.
fn retry_hung_up<T>(
    fd: &mut OwnedFd,
    reopen: impl FnOnce() -> io::Result<OwnedFd>,
    op: impl Fn(&OwnedFd) -> io::Result<T>,
) -> io::Result<T> {
    match op(fd) {
        Err(e) if e.raw_os_error() == Some(libc::EIO) => {
            log::warn!("MiSTer: the console's descriptor was hung up, opened again");
            *fd = reopen()?;
            op(fd)
        }
        other => other,
    }
}

/// The held VT's keyboard mode, on the guard's descriptor; `EIO` (a getty
/// respawn hung it up) opens it again once.
struct GuardKbd<'a> {
    tty: &'a mut OwnedFd,
    vt: u32,
}

impl KbdIo for GuardKbd<'_> {
    fn get(&mut self) -> io::Result<libc::c_int> {
        let vt = self.vt;
        retry_hung_up(
            self.tty,
            || ConsoleGuard::open_tty(vt),
            |t| kd::get_kb_mode(t),
        )
    }

    fn set(&mut self, mode: libc::c_int) -> io::Result<()> {
        let vt = self.vt;
        retry_hung_up(
            self.tty,
            || ConsoleGuard::open_tty(vt),
            |t| kd::set_kb_mode(t, mode),
        )
    }
}

impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        // the keyboard first (a no-op when the hold gave it back)
        self.set_keyboard(false);
        let mode = if self.previous == sys::KD_GRAPHICS {
            sys::KD_TEXT
        } else {
            self.previous
        };
        if let Err(e) = self.on_tty(|tty| kd::set_mode(tty, mode)) {
            log::warn!("MiSTer: cannot give tty{} back to text mode: {e}", self.vt);
        }
    }
}

impl Console for ConsoleGuard {
    fn active(&self) -> bool {
        active_vt() == Some(self.vt)
    }

    fn ensure_graphics(&mut self) -> bool {
        let r = self.on_tty(|tty| {
            if kd::get_mode(tty)? != sys::KD_GRAPHICS {
                kd::set_mode(tty, sys::KD_GRAPHICS)?;
            }
            kd::get_mode(tty)
        });
        match r {
            Ok(mode) if mode == sys::KD_GRAPHICS => true,
            Ok(mode) => {
                log::warn!("MiSTer: tty{} in mode {mode}, not graphics", self.vt);
                false
            }
            Err(e) => {
                log::warn!("MiSTer: KDGETMODE / KDSETMODE on tty{}: {e}", self.vt);
                false
            }
        }
    }

    fn keyboard(&mut self, muted: bool) {
        self.set_keyboard(muted);
    }
}

/// Main's INI (its `MiSTer.ini`, or the alternative selected in its OSD)
/// as one acquisition reads it: at most once (about 20 KB), and only when
/// something needs it (the CRT console's check, direct video, SCREEN
/// ROTATION's AUTO). Builds without the MiSTer system layer have no INI
/// reader (not the shipped DE10-Nano build): never read.
#[derive(Default)]
pub struct MainIni {
    #[cfg(any(feature = "mister-system", test))]
    read: IniRead<super::system::ini::Config>,
}

/// Something of Main's INI as an acquisition read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IniRead<T> {
    /// The INI was not read.
    #[default]
    NotRead,
    /// Read: the value, `None` when the INI could not be read or is gone.
    Read(Option<T>),
}

impl MainIni {
    /// An INI already read (tests).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_config(config: Option<super::system::ini::Config>) -> Self {
        Self {
            read: IniRead::Read(config),
        }
    }

    /// The INI parsed in the menu core's context, read the first time.
    #[cfg(any(feature = "mister-system", test))]
    pub(crate) fn config(&mut self) -> Option<&super::system::ini::Config> {
        if matches!(self.read, IniRead::NotRead) {
            let roots = super::system::Roots::system();
            self.read = IniRead::Read(super::system::ini::main_config(
                &roots,
                &super::system::main_root_dir(&roots),
            ));
        }
        match &self.read {
            IniRead::Read(config) => config.as_ref(),
            IniRead::NotRead => None,
        }
    }

    /// Main's `direct_video`: Main then offsets its framebuffer window by
    /// the direct-video borders, which an explicit UI layer does not
    /// model, so the UI stays on one page (`FOLLOW_LFB`). An INI that
    /// cannot be read or parsed counts as direct video (one page), and so
    /// do builds without the INI reader.
    #[cfg(any(feature = "mister-system", test))]
    fn direct_video(&mut self) -> bool {
        direct_video_of(self.config().map(|c| c.uint("direct_video")))
    }

    #[cfg(not(any(feature = "mister-system", test)))]
    #[allow(clippy::unused_self)]
    fn direct_video(&mut self) -> bool {
        true
    }

    /// Main's `osd_rotate` (`None`: no INI).
    #[cfg(any(feature = "mister-system", test))]
    pub fn osd_rotate(&mut self) -> Option<u32> {
        self.config().and_then(|c| c.uint("osd_rotate"))
    }

    #[cfg(not(any(feature = "mister-system", test)))]
    #[allow(clippy::unused_self)]
    pub fn osd_rotate(&mut self) -> Option<u32> {
        None
    }

    /// [`Self::osd_rotate`] if the INI was read.
    #[cfg(any(feature = "mister-system", test))]
    fn osd_rotate_if_read(&self) -> IniRead<u32> {
        match &self.read {
            IniRead::Read(config) => {
                IniRead::Read(config.as_ref().and_then(|c| c.uint("osd_rotate")))
            }
            IniRead::NotRead => IniRead::NotRead,
        }
    }

    #[cfg(not(any(feature = "mister-system", test)))]
    #[allow(clippy::unused_self)]
    fn osd_rotate_if_read(&self) -> IniRead<u32> {
        IniRead::NotRead
    }
}

/// Whether the two pages may come back after a command: nobody wrote the
/// driver's mode since the pause (`rewritten`: `res_count` moved), and it
/// is still `main`, the mode the pages were left for.
fn may_resume(rewritten: bool, mode: Option<FbMode>, main: FbMode) -> bool {
    !rewritten && mode == Some(main)
}

/// [`direct_video`] from the INI read (`None`: not read) and its value
/// (`None`: not set, Main's default 0).
#[cfg(any(feature = "mister-system", test))]
fn direct_video_of(value: Option<Option<u32>>) -> bool {
    match value {
        None => true,
        Some(v) => v.is_some_and(|v| v != 0),
    }
}

static RECLAIM_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Installs a `SIGUSR1` handler recording a "take the screen back" request
/// (sent by `misterstation.sh` when run from Main's Scripts menu while
/// MiSTerStation is already running: gamepad users have no F9). Installed
/// without `SA_RESTART`, so a blocking wait returns `EINTR`.
pub fn install_reclaim_signal_handler() -> Result<()> {
    signal::catch(
        signal::SIGUSR1,
        signal::Catch {
            flag: &RECLAIM_REQUESTED,
            wake: None,
            thread: None,
        },
    )
    .map_err(|e| MisterError::io("sigaction SIGUSR1", e))
}

/// Asks the main loop to take the screen again, as `SIGUSR1` does (MiSTer's
/// DISPLAY rows: the display recreated with the new rotation and
/// offsets).
pub fn request_reclaim() {
    RECLAIM_REQUESTED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Returns and clears the pending `SIGUSR1` reclaim request; when true,
/// call [`FbOwner::acquire`] (it dismisses a finished Scripts session).
pub fn take_reclaim_request() -> bool {
    RECLAIM_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Where the framebuffer is, as far as we can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visibility {
    /// Main is not running or has not opened our keyboard yet.
    MainNotReady,
    /// Another core than the menu is running.
    OtherCore(String),
    /// Menu core, fb hidden (Main's OSD / menu background is on screen).
    Hidden,
    /// Menu core, fb shown, with this VT active (2 = a script or a document
    /// from Main's menu is running on tty2).
    Shown { vt: Option<u32> },
}

/// What [`FbOwner::poll`] noticed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FbEvent {
    Unchanged,
    /// The user left to Main's menu (F12 / menu button): stop drawing; input
    /// is grabbed by Main, nothing will arrive.
    Hidden,
    /// The fb is ours again (the user pressed F9 in Main's menu). The mode
    /// was re-applied and the buffer cleared: recreate the display and
    /// repaint everything.
    Shown(FbGeometry),
    /// A core was loaded from Main's menu: go to sleep as after a launch.
    CoreRunning(String),
}

/// Settings of [`FbOwner`].
#[derive(Debug, Clone)]
pub struct FbConfig {
    pub resolution: Resolution,
    pub format: FbFormat,
    pub rb: bool,
    pub device: PathBuf,
    pub keyboard_name: String,
    pub corename: PathBuf,
    pub fb_mode: PathBuf,
    /// Give up acquiring after this long.
    pub acquire_timeout: Duration,
    /// How long a virtual key stays down.
    pub key_hold: Duration,
    /// How long to wait for Main to react to one key.
    pub toggle_timeout: Duration,
    /// How long to wait for a mode change.
    pub mode_timeout: Duration,
    /// Put the active VT in `KD_GRAPHICS` while we draw.
    pub console_graphics: bool,
    /// MiSTerStation's menu core, loaded when the official menu runs
    /// ([`super::menu_core`]); `None`: never loaded.
    pub menu_core: Option<PathBuf>,
    /// With the menu core, two UI pages flipped by the core (P1080-1)
    /// instead of drawing into the page on screen: the display's `VSync`
    /// (the flips are vertical-blank synced).
    pub two_pages: bool,
    /// [`fb_pages::PAGES_MARKER`].
    pub pages_marker: PathBuf,
    /// [`console_kbd::MARKER`].
    pub kbd_marker: PathBuf,
}

impl Default for FbConfig {
    fn default() -> Self {
        Self {
            resolution: Resolution::default(),
            format: FbFormat::Rgb8888,
            rb: true,
            device: PathBuf::from("/dev/fb0"),
            keyboard_name: KEYBOARD_NAME.to_string(),
            corename: PathBuf::from(paths::CORENAME),
            fb_mode: PathBuf::from(paths::FB_MODE),
            acquire_timeout: Duration::from_secs(30),
            key_hold: Duration::from_millis(150),
            toggle_timeout: Duration::from_millis(1500),
            mode_timeout: Duration::from_secs(3),
            console_graphics: true,
            menu_core: None,
            two_pages: true,
            pages_marker: PathBuf::from(fb_pages::PAGES_MARKER),
            kbd_marker: PathBuf::from(console_kbd::MARKER),
        }
    }
}

/// How often the hand-over's waits look again (the grab probe, `res_count`,
/// the mode: a few system calls each). Perf: 25 ms before, which added
/// 12 ms on average to each wait of the start and of every return from a
/// core.
const POLL_STEP: Duration = Duration::from_millis(5);

/// Owner of the screen on the menu core. Create it once at startup and keep
/// it for the life of the process.
pub struct FbOwner {
    cfg: FbConfig,
    kbd: VirtualKeyboard,
    writer: CommandWriter,
    /// The console and the two-page mode while we draw.
    hold: Hold<ConsoleGuard>,
    /// [`Self::pause_pages`] left the two pages for a command.
    pages_paused: bool,
    /// Main's mode (ours, `fb_cmd1`'s) at the last acquisition with the
    /// menu core, for the two pages again after a command.
    main_mode: Option<FbMode>,
    geometry: Option<FbGeometry>,
    shown: bool,
    main: MainWatch,
    core_name: CoreName,
    menu_core: super::menu_core::MenuCore,
    /// Main's `osd_rotate` from its INI when the last acquisition read it
    /// ([`Self::osd_rotate`]).
    osd_rotate: IniRead<u32>,
}

impl FbOwner {
    /// Creates the virtual keyboard. Does not touch the display yet.
    pub fn new(cfg: FbConfig) -> Result<Self> {
        if !cfg.fb_mode.exists() {
            return Err(MisterError::NotMister(format!(
                "{} not found",
                cfg.fb_mode.display()
            )));
        }
        let kbd = VirtualKeyboard::create(&cfg.keyboard_name)?;
        let core_name = CoreName::new(cfg.corename.clone());
        let menu_core =
            super::menu_core::MenuCore::new(cfg.menu_core.clone(), cfg.corename.clone());
        // P1080-1: what a killed run left, and the crash path of this one
        fb_pages::recover_pages(&cfg.fb_mode, &cfg.pages_marker);
        console_kbd::recover(&cfg.kbd_marker);
        fb_pages::install_crash_cleanup();
        Ok(Self {
            cfg,
            menu_core,
            kbd,
            writer: CommandWriter::default(),
            hold: Hold::default(),
            pages_paused: false,
            main_mode: None,
            geometry: None,
            shown: false,
            main: MainWatch::new(MAIN_COMM),
            core_name,
            osd_rotate: IniRead::NotRead,
        })
    }

    /// Main's `osd_rotate` (SCREEN ROTATION's AUTO): from the INI the last
    /// acquisition read, else read once now (until the next acquisition).
    pub fn osd_rotate(&mut self) -> Option<u32> {
        if matches!(self.osd_rotate, IniRead::NotRead) {
            self.osd_rotate = IniRead::Read(MainIni::default().osd_rotate());
        }
        match self.osd_rotate {
            IniRead::Read(value) => value,
            IniRead::NotRead => None,
        }
    }

    /// The geometry of the last successful [`Self::acquire`].
    pub fn geometry(&self) -> Option<&FbGeometry> {
        self.geometry.as_ref()
    }

    /// Current state (no side effect besides the grab probe).
    ///
    /// Perf: called every second, it used to read `/tmp/CORENAME`, scan
    /// every process for Main and list Main's fds each time; the core name
    /// is now read again only when Main rewrote it, and Main's pid is
    /// remembered ([`MainWatch`]). A change that would be acted on (the
    /// fb shown while we think it hidden) checks Main's fds again first.
    pub fn visibility(&self) -> Result<Visibility> {
        let core = self.core_name.get();
        match core.as_deref() {
            None => return Ok(Visibility::MainNotReady),
            Some(paths::MENU_CORE_NAME) => {}
            Some(other) => return Ok(Visibility::OtherCore(other.to_string())),
        }
        if !self.main.has_open(&self.kbd.node, false) {
            return Ok(Visibility::MainNotReady);
        }
        if self.kbd.grabbed_by_other()? {
            return Ok(Visibility::Hidden);
        }
        // not grabbed while we did not draw: Main may as well have closed
        // our keyboard (it reopens every device when one is plugged)
        if !self.shown && !self.main.has_open(&self.kbd.node, true) {
            return Ok(Visibility::MainNotReady);
        }
        Ok(Visibility::Shown { vt: active_vt() })
    }

    fn wait_for(
        &self,
        timeout: Duration,
        mut done: impl FnMut(&Self) -> Result<bool>,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if done(self)? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            thread::sleep(POLL_STEP);
        }
    }

    /// Makes the Linux framebuffer visible and ours: waits for Main, sends
    /// F9 as needed (dismissing a finished Scripts session on tty2 first),
    /// sets our resolution with `fb_cmd1`, and puts the console in graphics
    /// mode. Returns the geometry to open `/dev/fb0` with.
    ///
    /// On the official menu, MiSTerStation's menu core is loaded first
    /// when its file is there ([`super::menu_core`]): Main restarts with
    /// the framebuffer hidden, and the screen is taken again.
    pub fn acquire(&mut self) -> Result<FbGeometry> {
        // taken again while ours (SIGUSR1): the table off and Main's mode
        // back first, the console still in graphics mode, so that the mode
        // read below is Main's
        self.pages_paused = false;
        if fb_pages::mode_kept() {
            super::compositor::release();
            if !self.hold.leave_pages() {
                return Err(MisterError::Timeout(
                    "the framebuffer's mode back to one page".to_string(),
                ));
            }
        }
        // a table an earlier run left on a UI page would show it once the
        // framebuffer is shown
        if self.core_name.get().as_deref() == Some(paths::MENU_CORE_NAME) {
            super::compositor::clear_stale_table();
        }
        // Main's INI, read at most once by what needs it below
        self.osd_rotate = IniRead::NotRead;
        let mut ini = MainIni::default();
        let mut write_landed;
        let mut crt;
        let core = loop {
            write_landed = self.show()?;
            // Main's console on the analog output (CRT OUTPUT, phase 1):
            // its console size, and the INI when that size is a CRT one
            crt = FbMode::read(&self.cfg.fb_mode)
                .and_then(|m| super::crt::detect(m.width, m.height, &mut ini));
            // MiSTerStation's menu core, if it runs instead of the official
            // one (the default size depends on it)
            let core = super::compositor::probe();
            match self
                .menu_core
                .after_probe(core.is_some(), crt.is_some(), &self.writer)
            {
                super::menu_core::Next::Continue => break core,
                super::menu_core::Next::Reacquire => {}
            }
        };
        if let Some(kind) = crt {
            log::info!("MiSTer: CRT output ({kind:?}): Main's console size kept");
        }
        super::crt::set_console(crt);
        let geometry = self.apply_mode(core.is_some(), crt.is_some(), write_landed)?;
        self.hold.release();
        if self.cfg.console_graphics
            && let Some(vt) = active_vt()
        {
            match ConsoleGuard::graphics(vt, self.cfg.kbd_marker.clone()) {
                Ok(g) => self.hold.hold_console(g),
                Err(e) => log::warn!("cannot hide the console: {e}"),
            }
        }
        // P1080-1: two UI pages flipped by the core, only where the display
        // will use them: VSync on, an output the core measured (Main's
        // window), Main's `8888 1` layout (the explicit UI layer's), not
        // direct video (whose window Main offsets)
        let main_mode = FbMode {
            format: self.cfg.format,
            rb: true,
            width: geometry.width,
            height: geometry.height,
            stride: geometry.stride,
        };
        self.main_mode = core.is_some().then_some(main_mode);
        let pages_wanted = core
            .as_ref()
            .is_some_and(super::compositor::Probe::output_measured)
            && self.cfg.two_pages
            && geometry.layout == PixelLayout::Xrgb8888
            && !ini.direct_video();
        // SCREEN ROTATION's AUTO without a second read
        self.osd_rotate = ini.osd_rotate_if_read();
        // the rasterizer's memory mapped write-combined, once a process
        // (`compositor::fast`), only where the motion frames can use the
        // rasterizer (they need the two pages) and the console is held:
        // Main's mode with a stride reaching it while the window is mapped,
        // under the console's rules of the two pages
        if pages_wanted
            && self.hold.holds_console()
            && let Some(plan) = core.as_ref().and_then(|p| p.fast_plan(&self.cfg.device))
        {
            let wide = plan
                .stride(main_mode.height, main_mode.stride)
                .map(|stride| FbMode {
                    stride,
                    ..main_mode
                });
            let mut plan = Some(plan);
            let mapped = wide.and_then(|wide| {
                self.hold.with_mode(
                    &self.mode_io(),
                    &self.cfg.pages_marker,
                    main_mode,
                    wide,
                    || plan.take().is_some_and(super::compositor::FastPlan::map),
                )
            });
            // the mode refused or not applied: not tried again
            if mapped.is_none()
                && let Some(plan) = plan
            {
                plan.give_up();
            }
        }
        let two_pages = pages_wanted
            && self
                .hold
                .enter_pages(self.mode_io(), &self.cfg.pages_marker, main_mode);
        fb_pages::note_res_count();
        self.shown = true;
        self.geometry = Some(geometry.clone());
        super::compositor::on_screen_acquired(geometry.width, geometry.height, core, two_pages);
        Ok(geometry)
    }

    /// The first part of [`Self::acquire`]: waits for Main and shows the
    /// framebuffer (F9), then lets Main's console mode land. Returns
    /// whether that console-mode write was seen landing (`res_count`
    /// moved after our F9): Main writes nothing else to the mode until
    /// the framebuffer is hidden again or the video mode changes.
    fn show(&self) -> Result<bool> {
        let deadline = Instant::now() + self.cfg.acquire_timeout;
        let mut res_before_show: Option<Option<u32>> = None;
        loop {
            if Instant::now() >= deadline {
                return Err(MisterError::Timeout(
                    "the Linux framebuffer to be shown".to_string(),
                ));
            }
            match self.visibility()? {
                Visibility::MainNotReady => thread::sleep(Duration::from_millis(100)),
                Visibility::OtherCore(core) => return Err(MisterError::NotOnMenu(core)),
                Visibility::Hidden => {
                    // OSD has keyboard focus: F9 shows the fb (menu.cpp).
                    // With tty2 active this is a finished Scripts session
                    // (MENU_SCRIPTS_FB2 gave the OSD the focus): the key's
                    // release only dismisses it, the next F9 shows the fb.
                    let timeout = if active_vt() == Some(2) {
                        Duration::from_millis(500)
                    } else {
                        self.cfg.toggle_timeout
                    };
                    let before = res_count();
                    // Perf: F9 is let go as soon as Main acted on it (the
                    // grab released: `menu_key_get` took the key after its
                    // 20 ms debounce, `video_fb_enable` ran), at most after
                    // the hold; it used to be held the whole 150 ms. Main
                    // gets the same press and release; a key Main did not
                    // act on (the OSD woken, a Scripts session dismissed on
                    // the release) is held as long as before.
                    let shown =
                        self.kbd
                            .press_until(sys::key::F9, self.cfg.key_hold, POLL_STEP, || {
                                Ok(!self.kbd.grabbed_by_other()?)
                            })?;
                    if shown || self.wait_for(timeout, |s| Ok(!s.kbd.grabbed_by_other()?))? {
                        res_before_show = Some(before);
                    }
                }
                Visibility::Shown { vt: Some(2) } => {
                    // A script/document runs on tty2 (Scripts menu): once it
                    // ended, Main waits for a key release to hide the fb.
                    self.kbd.tap(sys::key::F9, self.cfg.key_hold)?;
                    self.wait_for(self.cfg.toggle_timeout, |s| s.kbd.grabbed_by_other())?;
                }
                Visibility::Shown { .. } => break,
            }
        }

        // Showing the fb queues fb_write_module_params (console mode) on
        // Main's offload thread: let it land before setting ours.
        let mut landed = false;
        if let Some(before) = res_before_show {
            landed = self.wait_for(self.cfg.mode_timeout, |_| {
                Ok(before.is_none() || res_count() != before)
            })? && before.is_some();
            if before.is_none() {
                thread::sleep(Duration::from_millis(300));
            }
        }
        Ok(landed)
    }

    /// Sends `fb_cmd1` for the configured resolution until the driver
    /// reports it (Main may still overwrite it with the console mode).
    /// `write_landed`: [`Self::show`] saw Main's console-mode write land.
    /// `crt`: Main's console is on the analog output, which shows the
    /// framebuffer 1:1: its size is kept, whatever the resolution policy.
    fn apply_mode(&self, menu_core: bool, crt: bool, write_landed: bool) -> Result<FbGeometry> {
        let native = FbMode::read(&self.cfg.fb_mode).ok_or_else(|| {
            MisterError::NotMister(format!("cannot read {}", self.cfg.fb_mode.display()))
        })?;
        let policy = if crt {
            Resolution::Native
        } else {
            self.cfg.resolution.resolve(menu_core)
        };
        let (w, h) = choose_size(native.width, native.height, policy);
        let (format, rb) = (
            self.cfg.format,
            self.cfg.rb && self.cfg.format != FbFormat::Pal8,
        );
        for attempt in 0..3 {
            let current = FbMode::read(&self.cfg.fb_mode);
            let sent = !current.is_some_and(|m| m.matches(format, rb, w, h));
            if sent {
                self.writer.send(&Command::FbCmd1 {
                    format,
                    rb,
                    width: w,
                    height: h,
                })?;
            }
            let ok = self.wait_for(self.cfg.mode_timeout, |s| {
                Ok(FbMode::read(&s.cfg.fb_mode).is_some_and(|m| m.matches(format, rb, w, h)))
            })?;
            if ok {
                // Settle: a late console-mode write would undo ours. Perf:
                // skipped when Main's console mode already was ours and
                // its write was seen landing after our F9 (the usual start
                // and return from a core, the console size being the size
                // wanted): no `fb_cmd1` was sent, and the only late write
                // would be that same mode again, which the check below
                // could not tell from ours anyway (the poll's
                // `fb_pages::mode_rewritten` reports it).
                if sent || attempt > 0 || !write_landed {
                    thread::sleep(Duration::from_millis(100));
                }
                if let Some(m) = FbMode::read(&self.cfg.fb_mode)
                    && m.matches(format, rb, w, h)
                {
                    return Ok(FbGeometry {
                        device: self.cfg.device.clone(),
                        width: m.width,
                        height: m.height,
                        stride: m.stride,
                        layout: PixelLayout::of(m.format, m.rb),
                        native_width: native.width,
                        native_height: native.height,
                    });
                }
            }
            log::warn!("fb mode {w}x{h} not applied (attempt {})", attempt + 1);
        }
        Err(MisterError::Timeout(format!("fb mode {w}x{h}")))
    }

    /// Cheap periodic check (call it about once a second from the UI loop,
    /// and while hidden): CORENAME read + one grab probe.
    pub fn poll(&mut self) -> Result<FbEvent> {
        match self.visibility()? {
            Visibility::MainNotReady => Ok(FbEvent::Unchanged),
            Visibility::OtherCore(core) => {
                self.shown = false;
                super::compositor::release();
                self.hold.release();
                Ok(FbEvent::CoreRunning(core))
            }
            Visibility::Hidden if self.shown => {
                self.shown = false;
                // the table off (the core ignores it while the framebuffer
                // is hidden; Main's F9 would show its page at once), then
                // Main's mode, then the console
                super::compositor::release();
                self.hold.release();
                Ok(FbEvent::Hidden)
            }
            Visibility::Shown { vt } if !self.shown && vt != Some(2) => {
                // Shown again by the user's F9: Main reset the console mode.
                thread::sleep(Duration::from_millis(300));
                let g = self.acquire()?;
                Ok(FbEvent::Shown(g))
            }
            Visibility::Shown { vt }
                if self.shown && vt != Some(2) && fb_pages::mode_rewritten() =>
            {
                // Main wrote its mode while the screen stayed ours (F12 then
                // F9 within one poll): the write cleared page 0 and the top
                // of page 1, take the screen again and repaint everything
                log::info!("MiSTer: the framebuffer mode was rewritten, taking the screen again");
                let g = self.acquire()?;
                Ok(FbEvent::Shown(g))
            }
            _ => Ok(FbEvent::Unchanged),
        }
    }

    /// The driver's `mode` parameter.
    fn mode_io(&self) -> std::sync::Arc<dyn fb_pages::ModeIo> {
        std::sync::Arc::new(fb_pages::SysfsMode(self.cfg.fb_mode.clone()))
    }

    /// Before loading a core: give the console back. The fb itself is
    /// dropped by Main when the core loads.
    pub fn release_for_core(&mut self) {
        super::compositor::release();
        self.hold.release();
        self.shown = false;
    }

    /// Before a MiSTer script's terminal session on tty2
    /// (`system::scripts`): the console given back as before a core (Main's
    /// mode written back first, then the VT in `KD_TEXT`, which lets the
    /// session switch VTs: the kernel ignores a switch away from a VT in
    /// `KD_GRAPHICS`), then Main's console mode set again with `fb_cmd1` at
    /// the console size Main chose when it showed the framebuffer
    /// ([`FbGeometry::native_width`]): the terminal size a script gets from
    /// Main's Scripts menu, and the size the next [`Self::acquire`] divides
    /// from. The framebuffer stays shown, so Main keeps every input device
    /// ungrabbed (the keyboard types on the active VT, the pads through
    /// Main's virtual keys).
    pub fn release_for_console(&mut self) {
        self.release_for_core();
        let Some((width, height)) = self
            .geometry
            .as_ref()
            .map(|g| (g.native_width, g.native_height))
        else {
            return;
        };
        let console = |m: &FbMode| m.matches(FbFormat::Rgb8888, true, width, height);
        if FbMode::read(&self.cfg.fb_mode).is_some_and(|m| console(&m)) {
            return;
        }
        let sent = self.writer.send(&Command::FbCmd1 {
            format: FbFormat::Rgb8888,
            rb: true,
            width,
            height,
        });
        if let Err(e) = sent {
            log::warn!("MiSTer: cannot set the console mode back: {e}");
            return;
        }
        let applied = self.wait_for(self.cfg.mode_timeout, |s| {
            Ok(FbMode::read(&s.cfg.fb_mode).is_some_and(|m| console(&m)))
        });
        if !matches!(applied, Ok(true)) {
            log::warn!("MiSTer: the console mode {width}x{height} was not applied");
        }
    }

    /// Before a command that is not a core runs (the screen stays ours,
    /// the console in graphics mode): the console keyboard's mode back
    /// (the command may read the console); with two UI pages, the table off and
    /// Main's mode back, since the command may switch the console to text
    /// (see [`fb_pages`]). The core shows Main's framebuffer (`FOLLOW_LFB`),
    /// cleared by the mode write. When Main's mode cannot be written back,
    /// the two pages stay (and the console in graphics mode).
    pub fn pause_pages(&mut self) {
        // the console keyboard types again while the command runs
        self.hold.console_keyboard(false);
        if fb_pages::pages_on() {
            super::compositor::set_two_pages(false);
            if self.hold.leave_pages() {
                self.pages_paused = true;
            } else {
                super::compositor::set_two_pages(true);
            }
            fb_pages::note_res_count();
        } else if fb_pages::mode_kept() {
            // a wide mode not written back (`with_mode`): Main's mode
            // before the command may switch the console to text
            self.hold.leave_pages();
            fb_pages::note_res_count();
        }
    }

    /// After that command, before the display opens again: the two pages
    /// again, while the console is still held in graphics mode (set again
    /// if the command switched it to text). No new acquisition: Main did
    /// not change anything; nothing blocks. One page when that fails.
    ///
    /// Only when nobody wrote the driver's mode while the command ran (Main's
    /// F12 / F9, a core loaded) and it is still Main's mode as saved:
    /// otherwise one page, and the next poll takes the screen again. The
    /// held VT must still be the active one ([`Console::ensure_graphics`]).
    pub fn resume_pages(&mut self) {
        // muted again, if the console is still held
        self.hold.console_keyboard(true);
        if !std::mem::take(&mut self.pages_paused) {
            return;
        }
        let Some(main) = self.main_mode else {
            return;
        };
        if !may_resume(
            fb_pages::mode_rewritten(),
            FbMode::read(&self.cfg.fb_mode),
            main,
        ) {
            log::info!("MiSTer: the framebuffer mode changed during the command, one page");
            return;
        }
        if self
            .hold
            .enter_pages(self.mode_io(), &self.cfg.pages_marker, main)
            && !super::compositor::set_two_pages(true)
        {
            // the compositor went meanwhile: nothing would use page 1
            self.hold.leave_pages();
        }
        fb_pages::note_res_count();
    }

    /// On exit: give the console back and, if `hide`, send F12 so Main
    /// shows its own menu again.
    pub fn shutdown(&mut self, hide: bool) -> Result<()> {
        super::compositor::release();
        self.hold.release();
        if hide && matches!(self.visibility()?, Visibility::Shown { vt } if vt != Some(2)) {
            self.kbd.tap(sys::key::F12, self.cfg.key_hold)?;
            self.wait_for(self.cfg.toggle_timeout, |s| s.kbd.grabbed_by_other())?;
        }
        self.shown = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_mister_is_detected_once_and_can_be_faked() {
        let real = is_mister();
        assert_eq!(real, Path::new(paths::FB_MODE).exists());
        set_test_is_mister(Some(!real));
        assert_eq!(is_mister(), !real);
        set_test_is_mister(None);
        assert_eq!(is_mister(), real);
    }

    #[test]
    fn mode_parsing() {
        let m = FbMode::parse("8888 1 640 360 2560\n").unwrap();
        assert_eq!(
            m,
            FbMode {
                format: FbFormat::Rgb8888,
                rb: true,
                width: 640,
                height: 360,
                stride: 2560
            }
        );
        assert!(m.matches(FbFormat::Rgb8888, true, 640, 360));
        assert!(!m.matches(FbFormat::Rgb8888, false, 640, 360));
        assert!(FbMode::parse("8888 1 640").is_none());
        assert!(FbMode::parse("").is_none());
        let p = FbMode::parse("8 0 320 240 320").unwrap();
        assert!(p.matches(FbFormat::Pal8, true, 320, 240));
    }

    #[test]
    fn modes_are_written_as_main_writes_them() {
        let m = FbMode::parse("8888 1 1920 1080 7680").unwrap();
        assert_eq!(m.line(), "8888 1 1920 1080 7680\n");
        assert_eq!(m.doubled().line(), "8888 1 1920 2160 7680\n");
        assert_eq!(FbMode::parse(&m.doubled().line()), Some(m.doubled()));
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("mode");
        m.write(&path).unwrap();
        assert_eq!(FbMode::read(&path), Some(m));
    }

    /// The review's F8: an INI that cannot be read counts as direct video
    /// (one page).
    #[test]
    fn direct_video_unless_main_s_ini_says_otherwise() {
        assert!(direct_video_of(None));
        assert!(!direct_video_of(Some(None)));
        assert!(!direct_video_of(Some(Some(0))));
        assert!(direct_video_of(Some(Some(1))));
    }

    /// The INI an acquisition read answers direct video and SCREEN
    /// ROTATION's `osd_rotate` without another read.
    #[test]
    fn main_s_ini_read_once_per_acquisition() {
        use crate::app::mister::system::ini::{ParseContext, parse};
        let config = |text: &str| parse(Some(text.as_bytes()), &ParseContext::menu(None)).config;
        let mut ini = MainIni::with_config(Some(config(
            "[MiSTer]\ndirect_video=1\nosd_rotate=2\n[arcade_vertical]\nosd_rotate=1\n",
        )));
        assert!(ini.direct_video());
        assert_eq!(ini.osd_rotate(), Some(2));
        assert_eq!(ini.osd_rotate_if_read(), IniRead::Read(Some(2)));
        // the menu core's own section wins, as in Main
        let mut ini = MainIni::with_config(Some(config(
            "[MiSTer]\nosd_rotate=2\n[Menu]\nosd_rotate=0\n",
        )));
        assert_eq!(ini.osd_rotate(), Some(0));
        assert!(!ini.direct_video());
        // not set: Main's default; unreadable: none
        let mut ini = MainIni::with_config(Some(config("[MiSTer]\nvideo_info=1\n")));
        assert_eq!(ini.osd_rotate(), Some(0));
        let mut ini = MainIni::with_config(None);
        assert_eq!(ini.osd_rotate_if_read(), IniRead::Read(None));
        assert_eq!(ini.osd_rotate(), None);
        assert!(ini.direct_video());
        // nothing read yet
        assert_eq!(MainIni::default().osd_rotate_if_read(), IniRead::NotRead);
        // outside MiSTer: no INI to read, read once
        if !std::path::Path::new("/media/fat/MiSTer.ini").exists() {
            let mut ini = MainIni::default();
            assert_eq!(ini.osd_rotate(), None);
            assert_eq!(ini.osd_rotate_if_read(), IniRead::Read(None));
        }
    }

    /// The review's N1 (b): after a command, the two pages come back only
    /// over Main's mode as it was left, written by nobody since.
    #[test]
    fn the_pages_come_back_only_over_the_mode_left() {
        let main = FbMode::parse("8888 1 1920 1080 7680").unwrap();
        assert!(may_resume(false, Some(main), main));
        // res_count moved (Main's F12 / F9, a core)
        assert!(!may_resume(true, Some(main), main));
        // another mode (a core's console), or none read
        let other = FbMode::parse("8888 1 1280 720 5120").unwrap();
        assert!(!may_resume(false, Some(other), main));
        assert!(!may_resume(false, None, main));
    }

    /// The review's R2: a console descriptor hung up (init respawning the
    /// VT's getty) fails every ioctl with `EIO`: it is opened again and the
    /// ioctl retried, once; other errors are not retried.
    #[test]
    fn a_hung_up_console_is_opened_again_once() {
        let t = tempfile::tempdir().unwrap();
        let open =
            |name: &str| -> OwnedFd { fs::File::create(t.path().join(name)).unwrap().into() };
        let calls = Cell::new(0);
        let mut fd = open("first");
        let first = format!("{:?}", fd);
        let r = retry_hung_up(
            &mut fd,
            || Ok(open("second")),
            |_| {
                calls.set(calls.get() + 1);
                if calls.get() == 1 {
                    Err(io::Error::from_raw_os_error(libc::EIO))
                } else {
                    Ok(7)
                }
            },
        );
        assert_eq!(r.unwrap(), 7);
        assert_eq!(calls.get(), 2);
        assert_ne!(format!("{:?}", fd), first, "a new descriptor");
        // hung up again after the reopen: not retried forever
        calls.set(0);
        let r: io::Result<()> = retry_hung_up(
            &mut fd,
            || Ok(open("third")),
            |_| {
                calls.set(calls.get() + 1);
                Err(io::Error::from_raw_os_error(libc::EIO))
            },
        );
        assert!(r.is_err());
        assert_eq!(calls.get(), 2);
        // another error: no reopen
        calls.set(0);
        let r: io::Result<()> = retry_hung_up(
            &mut fd,
            || panic!("reopened"),
            |_| {
                calls.set(calls.get() + 1);
                Err(io::Error::from_raw_os_error(libc::ENOTTY))
            },
        );
        assert!(r.is_err());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn stride_like_video_cmd() {
        assert_eq!(expected_stride(FbFormat::Rgb8888, 640), 2560);
        assert_eq!(expected_stride(FbFormat::Rgb8888, 641), 2576);
        assert_eq!(expected_stride(FbFormat::Rgb565, 321), 656);
        assert_eq!(expected_stride(FbFormat::Pal8, 100), 112);
    }

    #[test]
    fn pixel_layouts_follow_the_driver() {
        assert_eq!(
            PixelLayout::of(FbFormat::Rgb8888, true),
            PixelLayout::Xrgb8888
        );
        assert_eq!(
            PixelLayout::of(FbFormat::Rgb8888, false),
            PixelLayout::Xbgr8888
        );
        assert_eq!(PixelLayout::of(FbFormat::Rgb565, true), PixelLayout::Rgb565);
        assert_eq!(PixelLayout::of(FbFormat::Pal8, true), PixelLayout::Pal8);
    }

    #[test]
    fn resolution_choice() {
        // the default: by the menu core
        assert_eq!(Resolution::default(), Resolution::ByCore);
        assert_eq!(choose_size(1920, 1080, Resolution::ByCore), (960, 540));
        assert_eq!(
            choose_size(1920, 1080, Resolution::Native.resolve(true)),
            (1920, 1080)
        );
        let auto = Resolution::ByCore.resolve(true);
        assert_eq!(choose_size(1920, 1080, auto), (1920, 1080));
        assert_eq!(choose_size(3840, 2160, auto), (1920, 1080));
        assert_eq!(choose_size(1280, 720, auto), (1280, 720));
        assert_eq!(choose_size(1280, 1024, auto), (1280, 1024));
        assert_eq!(choose_size(1024, 768, auto), (1024, 768));
        assert_eq!(choose_size(720, 576, auto), (720, 576));
        assert_eq!(choose_size(640, 480, auto), (640, 480));
        // on the official menu core
        let half = Resolution::ByCore.resolve(false);
        assert_eq!(
            half,
            Resolution::Auto {
                max_width: 960,
                max_height: 540,
            }
        );
        assert_eq!(choose_size(1920, 1080, half), (960, 540));
        assert_eq!(choose_size(3840, 2160, half), (960, 540));
        assert_eq!(choose_size(1280, 720, half), (640, 360));
        assert_eq!(choose_size(1280, 1024, half), (640, 512));
        assert_eq!(choose_size(1024, 768, half), (512, 384));
        assert_eq!(choose_size(720, 576, half), (360, 288));
        assert_eq!(choose_size(960, 540, half), (960, 540));
        assert_eq!(choose_size(1920, 1080, Resolution::Native), (1920, 1080));
        assert_eq!(choose_size(1920, 1080, Resolution::Divisor(2)), (960, 540));
        assert_eq!(
            choose_size(1920, 1080, Resolution::Divisor(0)),
            (1920, 1080)
        );
        assert_eq!(
            choose_size(
                1280,
                720,
                Resolution::Fixed {
                    width: 1920,
                    height: 300
                }
            ),
            (1280, 300)
        );
        assert_eq!(
            choose_size(
                1280,
                720,
                Resolution::Fixed {
                    width: 50,
                    height: 50
                }
            ),
            (MIN_FB_SIZE, MIN_FB_SIZE)
        );
    }

    #[test]
    fn vt_names() {
        assert_eq!(parse_vt("tty1\n"), Some(1));
        assert_eq!(parse_vt("tty12"), Some(12));
        assert_eq!(parse_vt("ttyS0"), None);
    }

    #[test]
    fn proc_fd_lookup_finds_our_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node");
        fs::write(&path, b"").unwrap();
        let path = path.canonicalize().unwrap();
        let me = std::process::id() as i32;
        assert!(!process_has_open(me, &path));
        let _f = fs::File::open(&path).unwrap();
        assert!(process_has_open(me, &path));
        let comm = fs::read_to_string("/proc/self/comm").unwrap();
        assert!(pids_by_comm(comm.trim_end()).contains(&me));
        assert!(pids_by_comm("no-such-process-name").is_empty());
    }

    #[test]
    fn main_is_remembered_and_verified_on_demand() {
        // this test process plays Main
        let comm = fs::read_to_string("/proc/self/comm").unwrap();
        let comm: &'static str = Box::leak(comm.trim_end().to_owned().into_boxed_str());
        let t = tempfile::tempdir().unwrap();
        let node = t.path().join("event9");
        fs::write(&node, b"").unwrap();
        let w = MainWatch::new(comm);
        assert!(!w.has_open(&node, false));
        let f = fs::File::open(&node).unwrap();
        assert!(w.has_open(&node, false));
        assert_eq!(w.pid.get(), Some(std::process::id() as i32));
        drop(f);
        // remembered: no fd scan
        assert!(w.has_open(&node, false));
        // verified: scanned again
        assert!(!w.has_open(&node, true));
        assert_eq!(w.pid.get(), None);
        // another name: never found
        assert!(!MainWatch::new("no-such-process-name").has_open(&node, false));
    }

    #[test]
    fn the_core_name_is_read_again_when_rewritten() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("CORENAME");
        let c = CoreName::new(path.clone());
        assert!(c.watch.is_some());
        assert_eq!(c.get(), None);
        crate::test_support::write_by_child(&path, "MENU", 0o644);
        assert_eq!(c.get().as_deref(), Some("MENU"));
        assert_eq!(c.get().as_deref(), Some("MENU"));
        crate::test_support::write_by_child(&path, "SNES\n", 0o644);
        assert_eq!(c.get().as_deref(), Some("SNES"));
        // other files of the folder change nothing
        fs::write(t.path().join("OTHER"), "x").unwrap();
        assert_eq!(c.get().as_deref(), Some("SNES"));
        // a rename over it, as an atomic write does
        crate::test_support::write_by_child(t.path().join("CORENAME.tmp"), "MENU", 0o644);
        fs::rename(t.path().join("CORENAME.tmp"), &path).unwrap();
        assert_eq!(c.get().as_deref(), Some("MENU"));
    }

    #[test]
    fn reclaim_signal_sets_the_flag() {
        install_reclaim_signal_handler().unwrap();
        assert!(!take_reclaim_request());
        signal::raise_in_process(signal::SIGUSR1).unwrap();
        // delivered to one of the process' threads
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                RECLAIM_REQUESTED.load(std::sync::atomic::Ordering::SeqCst)
            }),
            "not delivered"
        );
        assert!(take_reclaim_request());
        assert!(!take_reclaim_request());
    }

    /// Needs write access to /dev/uinput (root on MiSTer); skipped otherwise.
    #[test]
    fn virtual_keyboard_grab_probe() {
        let Ok(kbd) = VirtualKeyboard::create("misterstation test keyboard") else {
            return;
        };
        assert!(!kbd.grabbed_by_other().unwrap());
        let other = sys::open(kbd.node(), libc::O_RDONLY).unwrap();
        input::grab(&other, true).unwrap();
        assert!(kbd.grabbed_by_other().unwrap());
        input::grab(&other, false).unwrap();
        assert!(!kbd.grabbed_by_other().unwrap());
        kbd.tap(sys::key::F12, Duration::from_millis(1)).unwrap();
    }
}
