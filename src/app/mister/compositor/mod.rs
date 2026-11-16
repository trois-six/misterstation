//! `mister::compositor`: not an ES file. MiSTerStation's side of its own
//! menu core's compositor (step 3 of `docs/research/mister-fpga-acceleration.md`):
//! when that core runs in place of the official `menu.rbf`, the FPGA
//! composes the UI (Main's Linux framebuffer, which MiSTerStation keeps
//! rendering into exactly as before) over a YUV video layer it converts
//! and scales itself, driven by a descriptor table in DDR
//! ([`abi`], the core's `docs/compositor-abi.md`).
//!
//! * **Detection** ([`probe`]): only on a MiSTer, each time
//!   [`super::framebuffer::FbOwner::acquire`] took the screen on the menu
//!   core (`/tmp/CORENAME` is `MENU`): the status block's magic **and** a
//!   frame counter that moves within 100 ms (the official menu leaves a
//!   stale block in DDR, counter frozen). A few `/dev/mem` reads; nothing
//!   stays mapped or allocated when the core is not there.
//! * **UI layer**: the descriptor enables it with `FOLLOW_LFB` in Main's
//!   window, opaque, the guard set to our framebuffer size: the picture is
//!   the one the official menu shows. Giving the screen to a core or
//!   quitting clears `ENABLE` ([`release`]).
//! * **Video layer** ([`Compositor::claim_video`]...): the FFmpeg player
//!   copies each picture's planes into a ring of [`SLOTS`] buffers in a free
//!   DDR region and places the layer under the video's on-screen rectangle;
//!   the renderer leaves that rectangle transparent in the UI
//!   ([`crate::core::renderer::draw_video_key`]), with premultiplied
//!   alpha, so what is drawn over the video stays drawn by the UI.
//!   A buffer is reused once the core's applied sequence passed the table
//!   that stopped showing it.
//!
//! All state lives on the UI thread ([`current`]); the decoder threads
//! hold an `Arc` of the compositor to fill their buffers. No thread of its
//! own, no polling: the table is written at the end of a frame
//! ([`frame_end`]) when it changed.

pub mod abi;
mod video;

#[cfg(all(test, feature = "ffmpeg"))]
pub(crate) use video::install_for_test;
pub use video::{
    Display, MAX_DOWNSCALE_Y, PictureInfo, Placement, PlaneLayout, SLOT_BYTES, SLOTS, Slot, Window,
    fit_picture, frame_end, layer_picture_size, new_owner, set_display, video_compositor,
    video_layer,
};

use std::cell::RefCell;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering, fence};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use abi::{Descriptor, RgbFormat, RgbLayer, Status};

use crate::core::sys::mmap::DeviceMap;

/// Where the physical memory is reached.
pub const DEV_MEM: &str = "/dev/mem";

/// The descriptor's page: the table and the status block.
const PAGE: usize = 4096;
/// How long detection waits for the frame counter to move, in steps.
const DETECT_STEP: Duration = Duration::from_millis(20);
const DETECT_STEPS: u32 = 5;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------
// Physical memory

/// The `/dev/mem` mappings: the descriptor's page from detection on, the
/// video ring from the first video.
struct Mem {
    file: File,
    desc: DeviceMap,
    ring: OnceLock<Option<DeviceMap>>,
}

impl Mem {
    /// Opens `path` (`/dev/mem`; any file in tests) and maps the
    /// descriptor's page.
    fn open(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_SYNC | libc::O_CLOEXEC)
            .open(path)?;
        let desc = DeviceMap::map(&file, PAGE, u64::from(abi::DESC_ADDR), true)?;
        Ok(Self {
            file,
            desc,
            ring: OnceLock::new(),
        })
    }

    fn status(&self) -> Status {
        let base = (abi::STAT_ADDR - abi::DESC_ADDR) as usize;
        let mut w = [0u32; 9];
        for (i, w) in w.iter_mut().enumerate() {
            *w = self.desc.read_u32_volatile(base + 4 * i);
        }
        Status::from_words(&w)
    }

    fn desc_word(&self, off: usize) -> u32 {
        self.desc.read_u32_volatile(off)
    }

    /// Writes the table under the sequence lock: `seq - 1` (odd), the
    /// other fields, then `seq` (even), with a barrier (`dmb`) after each
    /// step, as the ABI asks.
    fn write_locked(&self, d: &Descriptor) {
        let w = d.pack();
        let seq = abi::OFF_SEQ / 4;
        self.desc
            .write_u32_volatile(abi::OFF_SEQ, d.seq.wrapping_sub(1));
        fence(Ordering::SeqCst);
        for (i, &v) in w.iter().enumerate() {
            if i != seq {
                self.desc.write_u32_volatile(4 * i, v);
            }
        }
        fence(Ordering::SeqCst);
        self.desc.write_u32_volatile(abi::OFF_SEQ, d.seq);
        fence(Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// The compositor

struct State {
    /// The table to show; written at the next [`Compositor::publish`] when
    /// it differs from `published`.
    want: Descriptor,
    published: Option<Descriptor>,
    /// The last sequence written (even).
    seq: u32,
    /// Our framebuffer (Main's) and the output, at detection.
    fb: (u32, u32),
    out: (u32, u32),
    video: video::VideoState,
}

/// The menu core's compositor, once detected.
pub struct Compositor {
    mem: Mem,
    active: AtomicBool,
    state: Mutex<State>,
}

/// MiSTerStation's menu core found running ([`probe`]), before the
/// framebuffer's size is known: [`on_screen_acquired`] takes it.
pub struct Probe {
    mem: Mem,
    status: Status,
}

impl Probe {
    /// Opens `dev_mem` and checks for the core (see the module docs);
    /// `sleep` waits between two reads of the frame counter.
    fn detect(dev_mem: &Path, sleep: impl Fn(Duration)) -> Option<Self> {
        let mem = match Mem::open(dev_mem) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("MiSTer compositor: cannot map {}: {e}", dev_mem.display());
                return None;
            }
        };
        let first = mem.status();
        if !first.is_valid() {
            log::debug!("MiSTer compositor: no status block, official menu core");
            return None;
        }
        for _ in 0..DETECT_STEPS {
            sleep(DETECT_STEP);
            let s = mem.status();
            if s.is_valid() && s.frame != first.frame {
                return Some(Self { mem, status: s });
            }
        }
        log::info!(
            "MiSTer compositor: status block left by an earlier core (frame counter stopped), official menu core"
        );
        None
    }
}

impl Compositor {
    /// [`Probe::detect`], then the compositor for a `fb` framebuffer.
    #[cfg(test)]
    fn detect(dev_mem: &Path, fb: (u32, u32), sleep: impl Fn(Duration)) -> Option<Self> {
        Probe::detect(dev_mem, sleep).map(|p| Self::new(p.mem, fb, p.status))
    }

    fn new(mem: Mem, fb: (u32, u32), status: Status) -> Self {
        let seq = mem.desc_word(abi::OFF_SEQ);
        let want = Descriptor {
            flags: abi::FLAG_ENABLE,
            lfb_guard: (fb.0 & 0xFFFF) | fb.1 << 16,
            ui: ui_layer(RgbFormat::Xrgb8888),
            ..Descriptor::default()
        };
        log::info!(
            "MiSTer compositor: menu core detected (output {}x{}, framebuffer {}x{})",
            status.out_w,
            status.out_h,
            fb.0,
            fb.1
        );
        Self {
            mem,
            active: AtomicBool::new(true),
            state: Mutex::new(State {
                want,
                published: None,
                // the next table gets the next even sequence after
                // whatever is there
                seq: (seq | 1).wrapping_sub(1),
                fb,
                out: (status.out_w, status.out_h),
                video: video::VideoState::new(),
            }),
        }
    }

    /// Writes the wanted table if it changed; buffers it no longer shows
    /// retire with its sequence.
    fn publish(&self) {
        let mut st = lock(&self.state);
        self.publish_locked(&mut st);
    }

    fn publish_locked(&self, st: &mut State) {
        let mut want = st.want;
        video::table(st, &mut want);
        let unchanged = st
            .published
            .is_some_and(|p| Descriptor { seq: 0, ..p } == want);
        if !unchanged {
            let seq = st.seq.wrapping_add(2);
            want.seq = seq;
            self.mem.write_locked(&want);
            st.seq = seq;
            want.seq = 0;
            st.published = Some(want);
        }
        video::retire(st);
    }

    /// Clears `ENABLE` (the core shows Main's framebuffer as the official
    /// menu) and stops every use of the buffers.
    fn deactivate(&self) {
        self.active.store(false, Ordering::Release);
        let mut st = lock(&self.state);
        let off = Descriptor {
            seq: st.seq.wrapping_add(2),
            ..Descriptor::default()
        };
        self.mem.write_locked(&off);
        st.seq = off.seq;
        st.published = Some(Descriptor { seq: 0, ..off });
    }
}

/// The UI layer: Main's framebuffer in Main's window, opaque (`Xrgb8888`,
/// exactly what the official menu shows) or with the renderer's
/// premultiplied alpha where a video shows through.
fn ui_layer(fmt: RgbFormat) -> RgbLayer {
    RgbLayer {
        enable: true,
        follow_lfb: true,
        fmt,
        opacity: 255,
        ..RgbLayer::default()
    }
}

// ---------------------------------------------------------------------------
// The UI thread's compositor

thread_local! {
    static CURRENT: RefCell<Option<Arc<Compositor>>> = const { RefCell::new(None) };
}

/// The compositor detected when the screen was last taken, if any.
pub fn current() -> Option<Arc<Compositor>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// While [`super::framebuffer::FbOwner::acquire`] takes the screen on the
/// menu core, before it sets the framebuffer's size (the default size
/// depends on the core): detects MiSTerStation's menu core (see the
/// module docs), the compositor of an earlier acquisition released first.
/// Only on a MiSTer.
pub fn probe() -> Option<Probe> {
    release();
    if !super::framebuffer::is_mister() {
        return None;
    }
    Probe::detect(Path::new(DEV_MEM), std::thread::sleep)
}

/// Tests: [`probe`] on `dev_mem` (a file standing in for `/dev/mem`),
/// `sleep` waiting between two reads of the frame counter.
#[cfg(test)]
pub(crate) fn probe_at(dev_mem: &Path, sleep: impl Fn(Duration)) -> Option<Probe> {
    Probe::detect(dev_mem, sleep)
}

/// After [`super::framebuffer::FbOwner::acquire`] took the screen with a
/// `fb_w` x `fb_h` framebuffer: enables the UI layer of the core
/// [`probe`] found.
pub fn on_screen_acquired(fb_w: u32, fb_h: u32, probe: Option<Probe>) {
    release();
    if let Some(p) = probe {
        install(Compositor::new(p.mem, (fb_w, fb_h), p.status));
    }
}

fn install(c: Compositor) {
    c.publish();
    CURRENT.with(|cur| *cur.borrow_mut() = Some(Arc::new(c)));
}

/// Before a core loads, and at exit: the table's `ENABLE` is cleared and
/// the mappings go (once the decoder threads let go of them).
pub fn release() {
    if let Some(c) = CURRENT.with(|c| c.borrow_mut().take()) {
        c.deactivate();
        log::info!("MiSTer compositor: released");
    }
}

#[cfg(test)]
mod tests;
