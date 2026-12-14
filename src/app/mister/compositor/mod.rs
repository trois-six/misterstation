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
//! * **Two UI pages** (P1080-1, [`page_mode`], [`use_pages`]...): when the
//!   framebuffer owner doubled the rows of `MiSTer_fb`'s mode, the display
//!   backend maps two pages and the UI layer reads the page last drawn
//!   from an explicit base, in Main's window as `FOLLOW_LFB` places it:
//!   the core flips between them at its frame start, so the backend no
//!   longer races the beam. A page is written again once the core's
//!   applied sequence reached the table that moved the UI off it.
//! * **Video layer** ([`Compositor::claim_video`]...): the FFmpeg player
//!   copies each picture's planes into a ring of buffers (`video::SLOTS`)
//!   in a free DDR region and places the layer under the video's
//!   on-screen rectangle;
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
mod background;
mod fast;
mod page;
mod picture;
mod raster;
mod sprite;
mod video;

pub use background::{background_possible, prepare_background, show_background};
pub use fast::FastPlan;
pub use page::{
    drop_page, page_format, page_free, page_held, page_possible, page_slots, show_camera_page,
    upload_page, write_page_rows,
};
pub use picture::{
    MAX_PICTURES, PictureHint, name_pictures, picture_at_rest, picture_motion, pictures_possible,
    show_pair,
};
pub use raster::{
    AHEAD_JOBS, AHEAD_MIN_BYTES, AheadTexels, ahead_pending, raster_finish, raster_lookup,
    raster_ready, raster_start, raster_texture, raster_turned, upload_ahead, uploads_ahead,
    write_ahead_jobs,
};
pub use sprite::{
    SpriteWindow, drop_sprite_source, show_sprites, sprite_source_held, sprite_window,
    upload_sprite_source,
};
#[cfg(all(test, feature = "ffmpeg"))]
pub(crate) use video::install_for_test;
pub use video::{
    Display, PictureInfo, Placement, PlaneLayout, Slot, frame_end, new_owner, set_display,
    video_compositor,
};

use std::cell::RefCell;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering, fence};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use abi::{Descriptor, RgbFormat, RgbLayer, Status};

use crate::core::renderer::{FrameBorder, HalfPlace, Halved, Rect};
use crate::core::sys::mmap::DeviceMap;

/// Where the physical memory is reached.
pub const DEV_MEM: &str = "/dev/mem";

/// The descriptor's page: the table and the status block.
const PAGE: usize = 4096;
/// How long detection waits for the frame counter to move, in steps (100 ms
/// in all: a counter at 10 Hz or more moves). Perf: 2 ms steps, so that a
/// running core is seen about a frame after the first read (8 ms on
/// average at 60 Hz) instead of 20 ms, at every start and every return
/// from a core; a status read is one load from the mapped page.
const DETECT_STEP: Duration = Duration::from_millis(2);
const DETECT_STEPS: u32 = 50;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------
// Physical memory

/// The `/dev/mem` mappings: the descriptor's page from detection on, the
/// video ring from the first video, the free region before Main's
/// framebuffers (`BUF0`: the background pictures, a camera group's page)
/// from the first one.
struct Mem {
    file: File,
    desc: DeviceMap,
    ring: OnceLock<Option<DeviceMap>>,
    buf0: OnceLock<Option<DeviceMap>>,
    ddr3: OnceLock<Option<DeviceMap>>,
    sprites: OnceLock<Option<DeviceMap>>,
    raster: OnceLock<Option<DeviceMap>>,
    /// The rasterizer's memory write-combined, when the framebuffer owner
    /// mapped it ([`fast`]): taken by [`Self::raster`] before `/dev/mem`.
    fast: Option<Arc<fast::FastMap>>,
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
            buf0: OnceLock::new(),
            ddr3: OnceLock::new(),
            sprites: OnceLock::new(),
            raster: OnceLock::new(),
            fast: None,
        })
    }

    /// The sprite layer's blocks and sources in the cores' DDR3 (ABI 1.6,
    /// see `sprite`), `len` bytes mapped at the first source (device
    /// memory, no RAM).
    fn sprites(&self, len: usize) -> Option<&DeviceMap> {
        self.sprites
            .get_or_init(|| {
                DeviceMap::map(&self.file, len, u64::from(sprite::SPRITES_ADDR), true)
                    .map_err(|e| {
                        log::error!("MiSTer compositor: cannot map the sprites' memory: {e}");
                    })
                    .ok()
            })
            .as_ref()
    }

    /// The rasterizer's lists and textures in the cores' DDR3 (ABI
    /// 1.8-draft, see `raster`): the write-combined window when it holds
    /// `len` bytes ([`fast`]), otherwise `len` bytes of `/dev/mem` mapped at
    /// its first use (device memory, no RAM; `len` does not change while a
    /// core runs).
    fn raster(&self, len: usize) -> Option<&DeviceMap> {
        if let Some(map) = self
            .fast
            .as_ref()
            .and_then(|f| f.covering(raster::ARENA_ADDR, len))
        {
            return Some(map);
        }
        self.raster
            .get_or_init(|| {
                DeviceMap::map(&self.file, len, u64::from(raster::ARENA_ADDR), true)
                    .map_err(|e| {
                        log::error!("MiSTer compositor: cannot map the rasterizer's memory: {e}");
                    })
                    .ok()
            })
            .as_ref()
    }

    /// The camera pages' slots in the cores' DDR3 (ABI 1.4, see `page`),
    /// `len` bytes mapped at the first page there (32 MiB of device
    /// memory, 64 MiB from ABI 1.5; no RAM). The core's version, and so
    /// `len`, does not change while it runs.
    fn ddr3(&self, len: usize) -> Option<&DeviceMap> {
        self.ddr3
            .get_or_init(|| {
                DeviceMap::map(&self.file, len, u64::from(page::DDR3_PAGES), true)
                    .map_err(|e| {
                        log::error!("MiSTer compositor: cannot map the cores' DDR3: {e}");
                    })
                    .ok()
            })
            .as_ref()
    }

    /// The free region before Main's framebuffers (`BUF0`), mapped at its
    /// first use (8 MB of device memory, no RAM).
    fn buf0(&self) -> Option<&DeviceMap> {
        self.buf0
            .get_or_init(|| {
                DeviceMap::map(
                    &self.file,
                    abi::BUF0_SIZE as usize,
                    u64::from(abi::BUF0_ADDR),
                    true,
                )
                .map_err(|e| {
                    log::error!("MiSTer compositor: cannot map {:#x}: {e}", abi::BUF0_ADDR);
                })
                .ok()
            })
            .as_ref()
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

    /// Writes a table with `ENABLE` clear after whatever sequence is in
    /// DDR, without the compositor's state (the crash path, a stale table
    /// at start-up): the core shows Main's framebuffer.
    fn clear_table(&self) {
        let seq = (self.desc_word(abi::OFF_SEQ) | 1).wrapping_add(1);
        self.write_locked(&Descriptor {
            seq,
            ..Descriptor::default()
        });
    }

    /// Before a doorbell (the table, the rasterizer's control block): the
    /// stores made through the write-combined window (and the UI pages')
    /// are in the memory the core reads ([`fast::FastMap::sync`]). Nothing
    /// without the window: `/dev/mem`'s stores are complete when made.
    fn write_barrier(&self) {
        if let Some(f) = &self.fast {
            f.sync();
        }
    }

    /// Writes the table under the sequence lock: `seq - 1` (odd), the
    /// other fields, then `seq` (even), with a barrier (`dmb`) after each
    /// step, as the ABI asks; the write-combined stores drained first
    /// ([`Self::write_barrier`]).
    fn write_locked(&self, d: &Descriptor) {
        self.write_barrier();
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
        // ABI 1.7: layer 2's descriptor, read by the core with its flag
        // only (never written for an older core)
        if d.flags & abi::FLAG_LAYER2 != 0 {
            let base = (abi::L2_ADDR - abi::DESC_ADDR) as usize;
            for (i, &v) in d.pack_layer2().iter().enumerate() {
                self.desc.write_u32_volatile(base + 4 * i, v);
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
    /// The bottom image of the frame in the video layer (prototype).
    bg: background::BgState,
    /// The page of a camera group in the background layer (stage A).
    page: page::PageState,
    /// The sprite layer (ABI 1.6, stage C).
    sprites: sprite::SpriteState,
    /// Two pictures in the background layer and layer 2 (ABI 1.7).
    pics: picture::PicState,
    /// The rasterizer (ABI 1.8-draft, phase P1).
    raster: raster::RasterState,
    /// The framebuffer owner doubled the rows of `MiSTer_fb`'s mode: the
    /// display backend may map two UI pages ([`page_mode`]).
    two_pages: bool,
    /// The two UI pages, once the display backend mapped them
    /// ([`use_pages`]); `None`: the UI follows Main's framebuffer.
    pages: Option<UiPages>,
    /// The page the wanted table shows.
    ui_page: usize,
    /// What that page holds (P1080-6).
    ui_size: PageSize,
    /// The page the last written table shows, and the sequence of the
    /// first table that showed it: the other page is free once the core
    /// applied that sequence.
    page_shown: Option<(usize, u32)>,
}

/// What the UI page shown holds (P1080-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageSize {
    /// A frame of the framebuffer's size.
    Full,
    /// A frame of half that size, scaled 2x: of the whole screen, or of
    /// what lies inside a frame of one color the layer leaves to the
    /// table's background color; halved both ways, or along one axis
    /// (the software renderer's Q1); or, with a window (Batocera's screen
    /// margin), of the whole layout screen scaled into it.
    Half(HalfPlace),
}

/// Two UI pages one after the other in the framebuffer's memory
/// (P1080-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiPages {
    /// Physical address of page 0 (Main's framebuffer: `smem_start`).
    pub base: u32,
    /// Bytes from one page to the next (`stride * height`).
    pub page_bytes: u32,
    /// Bytes per line.
    pub stride: u32,
}

/// The menu core's compositor, once detected.
pub struct Compositor {
    mem: Mem,
    active: AtomicBool,
    state: Mutex<State>,
    /// When a frame of a motion was last drawn ([`picture_motion`], in
    /// [`picture`]'s clock): the picture upload thread waits for a still
    /// screen. Per compositor, so tests installing their own do not
    /// share it.
    last_motion_ms: std::sync::atomic::AtomicU64,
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

    /// Whether the core measured its output (Main's window, which two UI
    /// pages need, is computed from it).
    pub fn output_measured(&self) -> bool {
        self.status.out_w > 0 && self.status.out_h > 0
    }

    /// The plan to map the rasterizer's memory write-combined through `fb`
    /// (`/dev/fb0`, see [`fast`]): only once a process, when this core has
    /// the rasterizer.
    #[must_use]
    pub fn fast_plan(&self, fb: &Path) -> Option<FastPlan> {
        #[cfg(feature = "perf-stats")]
        if std::env::var("MISTERSTATION_PERF_FAST").as_deref() == Ok("off") {
            return None;
        }
        if !raster::has_rasterizer(&self.mem) {
            return None;
        }
        fast::plan(&self.mem.file, fb, raster::ARENA_ADDR, raster::ARENA_LEN)
    }
}

impl Compositor {
    /// [`Probe::detect`], then the compositor for a `fb` framebuffer.
    #[cfg(test)]
    fn detect(dev_mem: &Path, fb: (u32, u32), sleep: impl Fn(Duration)) -> Option<Self> {
        Probe::detect(dev_mem, sleep).map(|p| Self::new(p.mem, fb, p.status))
    }

    fn new(mut mem: Mem, fb: (u32, u32), status: Status) -> Self {
        mem.fast = fast::current();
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
            last_motion_ms: std::sync::atomic::AtomicU64::new(0),
            state: Mutex::new(State {
                want,
                published: None,
                // the next table gets the next even sequence after
                // whatever is there
                seq: (seq | 1).wrapping_sub(1),
                fb,
                out: (status.out_w, status.out_h),
                video: video::VideoState::new(),
                bg: background::BgState::default(),
                page: page::PageState::default(),
                sprites: sprite::SpriteState::default(),
                pics: picture::PicState::default(),
                raster: raster::RasterState::default(),
                two_pages: false,
                pages: None,
                ui_page: 0,
                ui_size: PageSize::Full,
                page_shown: None,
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
        if let Some(p) = &st.pages {
            want.ui = page_layer(p, st.ui_page, st.fb, st.out);
            if let PageSize::Half(place) = st.ui_size {
                want.ui = match place.window {
                    Some(window) => window_page_layer(want.ui, window, place.halved),
                    None => half_page_layer(want.ui, place.border.as_ref(), place.halved),
                };
                if let Some(b) = place.border {
                    want.bg_color = b.color;
                }
            }
        }
        let video_at = video::table(st, &mut want);
        background::table(st, &mut want);
        page::table(st, &mut want);
        picture::table(st, &mut want);
        sprite::table(st, &mut want);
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
            sprite::published(st, seq);
            if st.pages.is_some() && st.page_shown.map(|(p, _)| p) != Some(st.ui_page) {
                st.page_shown = Some((st.ui_page, seq));
            }
        }
        st.video.published_at = video_at;
        video::retire(st);
    }

    /// One read of the status block for the page flip (see
    /// [`PageStatus`]). An output size that changed since detection (an
    /// HDMI mode change keeping the framebuffer's size) moves Main's
    /// window, and so the explicit UI layer, from the next table.
    fn page_status(&self) -> PageStatus {
        let s = self.mem.status();
        let mut st = lock(&self.state);
        if s.out_w > 0 && s.out_h > 0 && (s.out_w, s.out_h) != st.out {
            log::info!("MiSTer compositor: output {}x{} now", s.out_w, s.out_h);
            st.out = (s.out_w, s.out_h);
        }
        #[cfg(feature = "perf-stats")]
        raster::note_underruns(&mut st, &self.mem, &s);
        PageStatus {
            fb_shown: s.state & abi::ST_FB_SHOWN != 0,
            applied: st
                .page_shown
                .is_none_or(|(_, seq)| abi::seq_reached(s.applied_seq, seq)),
            frame: s.frame,
        }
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
        st.video.published_at = None;
        st.pages = None;
        st.page_shown = None;
    }
}

/// The UI layer on page `page` of `p`: what `FOLLOW_LFB` with `dst_size`
/// 0 shows, read from an explicit base. Main's window (`video_cmd`'s
/// `fb_cmd1`, [`video::Window`]), the core's default nearest placement
/// (`lfb_window` in the model: `step = (src << 16) / dst`,
/// `offs = step / 2`), the pixel layout of Main's `8888 1` mode (no red
/// and blue swap): the same pixels at the same place (the framebuffer
/// owner only sets the two-page mode up in that mode, outside direct
/// video, whose window Main offsets).
fn page_layer(p: &UiPages, page: usize, fb: (u32, u32), out: (u32, u32)) -> RgbLayer {
    let win = video::Window::new(fb.0, fb.1, out.0, out.1);
    let step = |src: u32, dst: u32| {
        let step = (u64::from(src) << 16) / u64::from(dst.max(1));
        u32::try_from(step & 0x0FFF_FFFF).unwrap_or(0)
    };
    let (step_x, step_y) = (step(fb.0, win.width), step(fb.1, win.height));
    RgbLayer {
        base: p.base.wrapping_add(page as u32 * p.page_bytes),
        stride: p.stride,
        src_w: fb.0,
        src_h: fb.1,
        dst_x: win.x,
        dst_y: win.y,
        dst_w: win.width,
        dst_h: win.height,
        step_x,
        step_y,
        offs_x: (step_x >> 1) as i32,
        offs_y: (step_y >> 1) as i32,
        follow_lfb: false,
        ..ui_layer(RgbFormat::Xrgb8888)
    }
}

/// `layer` ([`page_layer`]) reading a frame of half its source size from
/// the same base and stride, in the same window (P1080-6): the core's
/// default nearest placement of that size, `step = (src / 2 << 16) / dst`
/// and `offs = step / 2` (0x8000 and 0x4000 for a 1920x1080 framebuffer
/// on a 1080p output: each pixel shown 2x2, as the official menu's 960x540
/// framebuffer is).
///
/// With a `border` (a frame of one color around the screen, which the
/// display shows itself), the window shrinks to what lies inside it, the
/// frame read is half of that, and the color of the table's background
/// shows around the window ([`Compositor::publish_locked`] sets it): the
/// border at the full size, whatever the page holds.
///
/// `halved`: the frame is half the size along these axes only, the other
/// one read at its size (Q1 of the software renderer's `ladder`: 960x1080
/// shown with `step_x` 0x8000 and `step_y` 0x10000 for a 1920x1080
/// framebuffer on a 1080p output, or 1920x540 the other way).
fn half_page_layer(layer: RgbLayer, border: Option<&FrameBorder>, halved: Halved) -> RgbLayer {
    let step = |src: u32, dst: u32| {
        let step = (u64::from(src) << 16) / u64::from(dst.max(1));
        u32::try_from(step & 0x0FFF_FFFF).unwrap_or(0)
    };
    let side = |v: i32| u32::try_from(v).unwrap_or(0);
    let (left, top, right, bottom) = border.map_or((0, 0, 0, 0), |b| {
        (side(b.left), side(b.top), side(b.right), side(b.bottom))
    });
    // (the window is the framebuffer scaled by a whole number: the
    // border's pixels are the framebuffer's)
    let (kx, ky) = (
        (layer.dst_w / layer.src_w.max(1)).max(1),
        (layer.dst_h / layer.src_h.max(1)).max(1),
    );
    let dst_w = layer.dst_w.saturating_sub((left + right) * kx);
    let dst_h = layer.dst_h.saturating_sub((top + bottom) * ky);
    // (half of the screen inside the border, in the framebuffer's pixels,
    // along the axes halved)
    let half = |v: u32, halved: bool| if halved { v / 2 } else { v };
    let src_w = half(layer.src_w.saturating_sub(left + right), halved.x());
    let src_h = half(layer.src_h.saturating_sub(top + bottom), halved.y());
    let (step_x, step_y) = (step(src_w, dst_w), step(src_h, dst_h));
    RgbLayer {
        src_w,
        src_h,
        dst_x: layer.dst_x + left * kx,
        dst_y: layer.dst_y + top * ky,
        dst_w,
        dst_h,
        step_x,
        step_y,
        offs_x: (step_x >> 1) as i32,
        offs_y: (step_y >> 1) as i32,
        ..layer
    }
}

/// `layer` ([`page_layer`]) reading a frame of half its source size along
/// the axes `halved` names (the whole framebuffer: the layout screen of
/// Batocera's screen margin, see `renderer::margin::Layout`) from the same
/// base and stride, shown scaled into `window`, a rectangle of the
/// framebuffer (the margin's inside), in Main's window: the core's nearest
/// placement of that size, `step = (src << 16) / dst` and `offs = step /
/// 2` (960x540 into the 1868x1028 inside of a 26-pixel border on a 1080p
/// output: `step_x` 0x8390, `step_y` 0x8679). The pixel of the window at
/// `x` shows the layout's pixels about `(x + 0.5) / dx` from its left,
/// `dx` the margin's scale: where the full-size frame shows them. The
/// table's background color (the border's) shows around the window.
fn window_page_layer(layer: RgbLayer, window: Rect, halved: Halved) -> RgbLayer {
    let step = |src: u32, dst: u32| {
        let step = (u64::from(src) << 16) / u64::from(dst.max(1));
        u32::try_from(step & 0x0FFF_FFFF).unwrap_or(0)
    };
    let side = |v: i32| u32::try_from(v).unwrap_or(0);
    // (the window is the framebuffer scaled by a whole number)
    let (kx, ky) = (
        (layer.dst_w / layer.src_w.max(1)).max(1),
        (layer.dst_h / layer.src_h.max(1)).max(1),
    );
    let (x, y) = (
        side(window.x).min(layer.src_w),
        side(window.y).min(layer.src_h),
    );
    let dst_w = side(window.w).min(layer.src_w - x) * kx;
    let dst_h = side(window.h).min(layer.src_h - y) * ky;
    let half = |v: u32, halved: bool| if halved { v / 2 } else { v };
    let src_w = half(layer.src_w, halved.x());
    let src_h = half(layer.src_h, halved.y());
    let (step_x, step_y) = (step(src_w, dst_w), step(src_h, dst_h));
    RgbLayer {
        src_w,
        src_h,
        dst_x: layer.dst_x + x * kx,
        dst_y: layer.dst_y + y * ky,
        dst_w,
        dst_h,
        step_x,
        step_y,
        offs_x: i32::try_from(step_x >> 1).unwrap_or(0),
        offs_y: i32::try_from(step_y >> 1).unwrap_or(0),
        ..layer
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

/// The installed compositor, for [`clear_on_crash`] (a panic may happen on
/// any thread; `CURRENT` is the UI thread's). Per thread in tests, which
/// install compositors in parallel.
#[cfg(not(test))]
static CRASH: Mutex<Option<Arc<Compositor>>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    static CRASH: Mutex<Option<Arc<Compositor>>> = const { Mutex::new(None) };
}

fn with_crash<R>(f: impl FnOnce(&Mutex<Option<Arc<Compositor>>>) -> R) -> R {
    #[cfg(not(test))]
    return f(&CRASH);
    #[cfg(test)]
    CRASH.with(f)
}

/// The compositor detected when the screen was last taken, if any.
pub fn current() -> Option<Arc<Compositor>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// `f` on the installed compositor, if any, without taking a reference
/// (a frame's call).
fn with_current(f: impl FnOnce(&Compositor)) {
    CURRENT.with(|c| {
        if let Some(c) = c.borrow().as_deref() {
            f(c);
        }
    });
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
/// [`probe`] found. `two_pages`: the owner doubled the rows of
/// `MiSTer_fb`'s mode (P1080-1), the display backend may map two pages.
pub fn on_screen_acquired(fb_w: u32, fb_h: u32, probe: Option<Probe>, two_pages: bool) {
    release();
    if let Some(p) = probe {
        let c = Compositor::new(p.mem, (fb_w, fb_h), p.status);
        lock(&c.state).two_pages = two_pages;
        install(c);
    }
}

fn install(c: Compositor) {
    c.publish();
    let c = Arc::new(c);
    with_crash(|k| *lock(k) = Some(c.clone()));
    CURRENT.with(|cur| *cur.borrow_mut() = Some(c));
}

/// Before a core loads, when Main hides the framebuffer, and at exit: the
/// table's `ENABLE` is cleared and the mappings go (once the decoder
/// threads let go of them).
pub fn release() {
    if let Some(c) = CURRENT.with(|c| c.borrow_mut().take()) {
        c.deactivate();
        with_crash(|k| {
            let mut crash = lock(k);
            if crash.as_ref().is_some_and(|k| Arc::ptr_eq(k, &c)) {
                *crash = None;
            }
        });
        log::info!("MiSTer compositor: released");
    }
}

/// The crash path (a panic hook): clears the table's `ENABLE` without
/// taking any lock the panicking thread may hold, so that a table showing
/// a UI page Main does not know is not left to a core loaded later (the
/// table outlives the process, and a reloaded core obeys it).
pub fn clear_on_crash() {
    with_crash(|k| {
        if let Ok(c) = k.try_lock()
            && let Some(c) = c.as_ref()
        {
            c.mem.clear_table();
        }
    });
}

/// Before taking the screen without a compositor installed (start-up, the
/// return from a core): a table left enabled by an earlier run (killed,
/// crashed) is cleared, so that the core does not show its page while the
/// screen is being taken. Only when the status block says this ABI's core
/// wrote there (the official menu leaves its stale block); one `/dev/mem`
/// mapping, nothing written otherwise.
pub fn clear_stale_table() {
    if CURRENT.with(|c| c.borrow().is_some()) || !super::framebuffer::is_mister() {
        return;
    }
    clear_stale_table_at(Path::new(DEV_MEM));
}

fn clear_stale_table_at(dev_mem: &Path) -> bool {
    let Ok(mem) = Mem::open(dev_mem) else {
        return false;
    };
    let stale = mem.status().is_valid()
        && mem.desc_word(abi::OFF_MAGIC) == abi::MAGIC
        && mem.desc_word(abi::OFF_FLAGS) & abi::FLAG_ENABLE != 0;
    if stale {
        mem.clear_table();
        log::info!("MiSTer compositor: cleared a table left enabled by an earlier run");
    }
    stale
}

// ---------------------------------------------------------------------------
// Two UI pages (P1080-1), on the UI thread

/// The framebuffer's visible size when the two-page mode is on with the
/// core: the display backend maps two pages of it and draws at this size
/// (the driver's `yres` is twice it). `None`: one page, as before.
pub fn page_mode() -> Option<(u32, u32)> {
    CURRENT.with(|c| {
        let c = c.borrow();
        let st = lock(&c.as_ref()?.state);
        st.two_pages.then_some(st.fb)
    })
}

/// The display backend mapped the two pages: the UI layer shows page 0
/// (the table is written at once). False when they cannot be used (no
/// two-page mode, an output the core has not measured: Main's window is
/// not known); the UI then keeps following Main's framebuffer.
pub fn use_pages(pages: UiPages) -> bool {
    let Some(c) = current() else {
        return false;
    };
    let mut st = lock(&c.state);
    if !st.two_pages || st.out.0 == 0 || st.out.1 == 0 || !c.active.load(Ordering::Acquire) {
        return false;
    }
    st.pages = Some(pages);
    st.ui_page = 0;
    st.ui_size = PageSize::Full;
    st.page_shown = None;
    c.publish_locked(&mut st);
    log::info!(
        "MiSTer compositor: two UI pages at {:#x} ({} bytes each), flipped by the core",
        pages.base,
        pages.page_bytes
    );
    true
}

/// Whether the UI is on two pages ([`use_pages`], not released since).
pub fn pages_in_use() -> bool {
    CURRENT.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|c| lock(&c.state).pages.is_some())
    })
}

/// What the page flip needs of the status block (one read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageStatus {
    /// Main shows the framebuffer (state bit 1): the core applies tables;
    /// otherwise Main shows its OSD and may draw its menu background in
    /// its buffers 1 and 2, over page 1.
    pub fb_shown: bool,
    /// The core applied the table that moved the UI to the page last
    /// shown, i.e. no longer reads the other one.
    pub applied: bool,
    /// The core's frame counter (one per output frame, written a few
    /// microseconds after the vertical blank): the frame pacing's clock
    /// (P1080-5).
    pub frame: u32,
}

/// [`PageStatus`] now; shown and applied without a compositor or pages.
pub fn page_status() -> PageStatus {
    CURRENT.with(|c| {
        c.borrow().as_ref().map_or(
            PageStatus {
                fb_shown: true,
                applied: true,
                frame: 0,
            },
            |c| c.page_status(),
        )
    })
}

/// The framebuffer owner turned the two-page mode on or off (a command
/// running, the display backend declining page 1): off, the UI follows
/// Main's framebuffer again from a table written at once. False without a
/// compositor.
pub fn set_two_pages(on: bool) -> bool {
    let Some(c) = current() else {
        return false;
    };
    let mut st = lock(&c.state);
    st.two_pages = on;
    if !on && st.pages.take().is_some() {
        st.ui_page = 0;
        st.ui_size = PageSize::Full;
        st.page_shown = None;
        c.publish_locked(&mut st);
    }
    true
}

/// The UI layer shows `page` from the next table (written at the end of
/// the frame, [`frame_end`]).
pub fn show_page(page: usize) {
    show(page, PageSize::Full);
}

/// The UI layer shows `page`, holding a frame of half the framebuffer's
/// size in its top-left corner (the framebuffer's stride), scaled 2x from
/// the next table (P1080-6, [`half_page_layer`]), as `place` says: with
/// a `border` (see [`half_border`]), a frame of half the size of what
/// lies inside it, shown in the window the border leaves, over the
/// border's color; with a `window` (Batocera's screen margin), a frame of
/// half the size of the whole framebuffer scaled into it
/// ([`window_page_layer`]), over the border's color. `halved`: the axes
/// along which the frame is half the size (the other one at the full size,
/// Q1).
pub fn show_half_page(page: usize, place: HalfPlace) {
    show(page, PageSize::Half(place));
}

fn show(page: usize, size: PageSize) {
    CURRENT.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            let mut st = lock(&c.state);
            st.ui_page = page;
            st.ui_size = size;
        }
    });
}

/// Whether a half-size frame can be shown inside a frame of one color
/// ([`show_half_page`]'s `border`, or its `window` inside it): the UI
/// window covers the whole output,
/// so that nothing else shows the background color (the black bars of a
/// framebuffer smaller than the output stay black).
#[must_use]
pub fn half_border() -> bool {
    CURRENT.with(|c| {
        c.borrow().as_ref().is_some_and(|c| {
            let st = lock(&c.state);
            st.pages.is_some() && {
                let win = video::Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1);
                (win.x, win.y, win.width, win.height) == (0, 0, st.out.0, st.out.1)
            }
        })
    })
}

#[cfg(test)]
mod tests;
