//! The video layer of `mister::compositor` (see the module docs): the
//! ring of picture buffers in the free DDR region, the mapping of a video's
//! quad onto the output, and what the FFmpeg player and the decoder thread
//! call.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::abi::{self, Descriptor, RgbFormat, VideoLayer};
use super::{CURRENT, Compositor, Mem, State, lock};
use crate::core::renderer::Rect;
use crate::core::sys::mmap::DeviceMap;

/// Video buffers: in the free region after Main's framebuffers.
const RING_ADDR: u32 = abi::BUF1_ADDR;
/// Bytes per buffer: a 4:2:0 picture of up to about 349,000 pixels (640x480
/// is 460,800 bytes). `/dev/mem` writes about 98 MB/s on the DE10-Nano: a
/// full buffer costs about 5 ms of the decoder thread.
pub const SLOT_BYTES: u32 = 0x8_0000;
/// Buffers in the ring: the decoder's queue (3), the one it fills, the one
/// shown, one retiring, and two for a change of video.
pub const SLOTS: usize = 8;
const RING_SIZE: u32 = SLOT_BYTES * SLOTS as u32;
const _: () = assert!(RING_SIZE <= abi::BUF1_SIZE);

/// The address of the ring's buffer `index` (below [`SLOTS`]).
fn slot_base(index: usize) -> u32 {
    u32::try_from(index).map_or(RING_ADDR, |i| RING_ADDR + i * SLOT_BYTES)
}

fn align16(n: u32) -> u32 {
    (n + 15) & !15
}

impl Mem {
    /// The ring's mapping, made at the first use.
    fn ring(&self) -> Option<&DeviceMap> {
        self.ring
            .get_or_init(|| {
                DeviceMap::map(&self.file, RING_SIZE as usize, u64::from(RING_ADDR), true)
                    .map_err(|e| {
                        log::error!("MiSTer compositor: cannot map the video buffers: {e}")
                    })
                    .ok()
            })
            .as_ref()
    }
}

// ---------------------------------------------------------------------------
// Pictures

/// How a picture's planes sit in a buffer: luma, then U, then V, each row
/// 16-byte aligned (the copies into uncached memory stay aligned).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneLayout {
    pub width: u32,
    pub height: u32,
    pub stride_y: u32,
    pub stride_c: u32,
    pub off_u: u32,
    pub off_v: u32,
}

impl PlaneLayout {
    /// The layout of a `width` x `height` picture (chroma `(w + 1) / 2` x
    /// `(h + 1) / 2`).
    pub fn new(width: u32, height: u32) -> Self {
        let stride_y = align16(width);
        let stride_c = align16(width.div_ceil(2));
        let off_u = stride_y * height;
        let off_v = off_u + stride_c * height.div_ceil(2);
        Self {
            width,
            height,
            stride_y,
            stride_c,
            off_u,
            off_v,
        }
    }

    /// The plane's offset, row stride and rows (0 luma, 1 U, 2 V).
    pub fn plane(&self, i: usize) -> (u32, u32, u32) {
        match i {
            0 => (0, self.stride_y, self.height),
            1 => (self.off_u, self.stride_c, self.height.div_ceil(2)),
            _ => (self.off_v, self.stride_c, self.height.div_ceil(2)),
        }
    }

    /// Bytes the picture takes.
    pub fn bytes(&self) -> u32 {
        self.off_v + self.stride_c * self.height.div_ceil(2)
    }

    /// Whether the picture fits a buffer and the core's line memories.
    pub fn fits(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= abi::MAX_VIDEO_W
            && self.height <= 4095
            && self.bytes() <= SLOT_BYTES
    }
}

/// The size a `width` x `height` picture is copied at: its own when it
/// fits a buffer, else the largest even size of the same aspect that does
/// (the FPGA scales it to the screen). `None` when none does: a picture
/// so narrow that, 2 pixels wide, it is still over 4095 lines high (the
/// core's limit) or too large for a buffer; it is then drawn by the
/// software path.
pub fn fit_picture(width: u32, height: u32) -> Option<(u32, u32)> {
    let (width, height) = (width.max(1), height.max(1));
    if PlaneLayout::new(width, height).fits() {
        return Some((width, height));
    }
    // 1.5 bytes per pixel plus the row alignment
    let scale = (f64::from(SLOT_BYTES) / 1.5 / (f64::from(width) * f64::from(height)))
        .sqrt()
        .min(f64::from(abi::MAX_VIDEO_W) / f64::from(width))
        .min(1.0);
    let mut w = ((f64::from(width) * scale) as u32 & !1).max(2);
    let mut h = ((f64::from(height) * scale) as u32 & !1).max(2);
    while !PlaneLayout::new(w, h).fits() && w > 2 && h > 2 {
        w -= 2;
        h = ((u64::from(w) * u64::from(height) / u64::from(width)) as u32 & !1).max(2);
    }
    PlaneLayout::new(w, h).fits().then_some((w, h))
}

/// The most a picture is shrunk vertically by the core: its line fetcher
/// keeps four source lines per layer and fetches at most three output
/// lines ahead, so beyond a 2x vertical downscale it falls behind and
/// those output lines show black (the status block's `underruns`; the
/// core's `docs/design.md`, "Known limits"). The theme sweep's FPGA pass
/// met it: pixel-metadata's video view draws a 640x480 video 232 lines
/// high, about 16 black lines per frame.
pub const MAX_DOWNSCALE_Y: u32 = 2;

/// The size a `width` x `height` picture is copied at for the video layer
/// when the whole picture shows `drawn` output pixels large (`None`: not
/// placed yet): [`fit_picture`], or, when that is more than
/// [`MAX_DOWNSCALE_Y`] times the drawn height or when no size of the
/// picture's aspect fits, the drawn size itself (no larger than the
/// picture; the decoder scales it with libswscale, as the software path
/// does to its drawn size). `None` when nothing fits a buffer: the
/// software path draws the picture.
pub fn layer_picture_size(
    width: u32,
    height: u32,
    drawn: Option<(u32, u32)>,
) -> Option<(u32, u32)> {
    let fitted = fit_picture(width, height);
    match drawn {
        Some((dw, dh)) if fitted.is_none_or(|(_, h)| h > MAX_DOWNSCALE_Y * dh.max(1)) => {
            let (w, h) = fitted.unwrap_or((width.max(1), height.max(1)));
            fit_picture((dw.min(w) & !1).max(2), (dh.min(h) & !1).max(2))
        }
        _ => fitted,
    }
}

/// A picture copied into a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureInfo {
    pub layout: PlaneLayout,
    /// Full range (JPEG, `yuvj420p`): BT.601 full and centred chroma;
    /// else BT.601 limited, MPEG-2 siting (what libswscale assumes for
    /// the software path).
    pub full_range: bool,
}

/// A buffer of the ring, held by a decoder thread (filling it) or queued
/// with its picture; freed when dropped unless shown.
pub struct Slot {
    comp: Arc<Compositor>,
    index: usize,
    shown: bool,
}

impl Slot {
    /// Copies `rows` rows of a plane (`plane` 0 luma, 1 U, 2 V of
    /// `layout`) from `src` (`src_stride` bytes per row; at least the
    /// plane's width). Returns false once the compositor was released, and
    /// for a layout that does not fit a buffer ([`PlaneLayout::fits`]:
    /// its planes would run into the next buffers or past the ring).
    pub fn write_plane(
        &self,
        layout: &PlaneLayout,
        plane: usize,
        src: &[u8],
        src_stride: usize,
    ) -> bool {
        if !layout.fits() || !self.comp.active.load(Ordering::Acquire) {
            return false;
        }
        let Some(ring) = self.comp.mem.ring() else {
            return false;
        };
        let (off, stride, rows) = layout.plane(plane);
        let base = self.index * SLOT_BYTES as usize + off as usize;
        let (stride, rows) = (stride as usize, rows as usize);
        #[cfg(feature = "perf-stats")]
        let _write = crate::core::perf_stats::DdrWrite::start("video", (stride * rows) as u64);
        if src_stride == stride && src.len() >= stride * rows {
            ring.copy_from(base, &src[..stride * rows]);
            return true;
        }
        let width = if plane == 0 {
            layout.width as usize
        } else {
            layout.width.div_ceil(2) as usize
        };
        for r in 0..rows {
            let start = r * src_stride;
            // the whole aligned row when the source has it (its padding
            // is never shown), else its pixels
            let len = if src.len() >= start + stride && src_stride >= stride {
                stride
            } else {
                width
            };
            let Some(row) = src.get(start..start + len) else {
                return false;
            };
            ring.copy_from(base + r * stride, row);
        }
        true
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.shown {
            let mut st = lock(&self.comp.state);
            if st.video.slots[self.index] == SlotState::Busy {
                st.video.slots[self.index] = SlotState::Free;
            }
        }
    }
}

/// Where a buffer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Free,
    /// Held by a [`Slot`].
    Busy,
    /// The picture the video layer shows (or will at the next table).
    Shown,
    /// No longer in the wanted table; maybe still in the published one.
    Retiring,
    /// Free once the core applied this table's sequence.
    Retired(u32),
}

// ---------------------------------------------------------------------------
// Geometry

/// The framebuffer as the display backend presents it (`fbdev`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
    pub fb_width: u32,
    pub fb_height: u32,
    /// `ScreenOffsetX/Y`: where the screen's top-left is in the
    /// framebuffer.
    pub offset_x: i32,
    pub offset_y: i32,
    /// `ScreenRotate`: only 0 is composed.
    pub rotate: i32,
    /// The renderer's top byte reaches the framebuffer (32 bpp, alpha in
    /// the top byte, copied as is).
    pub alpha: bool,
}

/// Main's framebuffer window on the output (`video_cmd`'s `fb_cmd1`: the
/// largest integer scale fitting both ways, centred).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub x: u32,
    pub y: u32,
    pub scale: u32,
    pub width: u32,
    pub height: u32,
}

impl Window {
    /// The window of a `fb_w` x `fb_h` framebuffer on a `out_w` x `out_h`
    /// output.
    pub fn new(fb_w: u32, fb_h: u32, out_w: u32, out_h: u32) -> Self {
        let (fb_w, fb_h) = (fb_w.max(1), fb_h.max(1));
        let mut k = 1;
        while fb_w * (k + 1) <= out_w && fb_h * (k + 1) <= out_h {
            k += 1;
        }
        Self {
            x: out_w.saturating_sub(fb_w * k) / 2,
            y: out_h.saturating_sub(fb_h * k) / 2,
            scale: k,
            width: fb_w * k,
            height: fb_h * k,
        }
    }
}

/// Where the video is drawn in a frame: its quad on the screen and its
/// texture coordinates (a crop), clipped by the scissor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Left, top, right, bottom, in screen pixels.
    pub rect: [f32; 4],
    /// `u0, v0, u1, v1`.
    pub tex: [f32; 4],
    pub clip: Rect,
    /// Batocera's `saturation` of the picture, in 8-bit fixed point
    /// ([`abi::SATURATION_ONE`]: none), folded into the colour matrix
    /// ([`Csc::saturated`](abi::Csc::saturated)).
    pub saturation: i32,
}

/// The video layer showing `pic` at `p`: the quad mapped through the
/// screen offset and Main's window onto the output, the source sampled at
/// its pixel centres (as `mst_scale_centered` for a whole picture), the
/// destination clipped to the scissor, Main's window and the output (the
/// layer cannot start left of or above the output: the offsets move
/// instead). `None` when nothing shows.
pub fn video_layer(
    pic: &PictureInfo,
    p: &Placement,
    d: &Display,
    win: &Window,
    out: (u32, u32),
    base: u32,
) -> Option<VideoLayer> {
    let l = &pic.layout;
    let k = f64::from(win.scale);
    let to_x = |x: f64| f64::from(win.x) + (x + f64::from(d.offset_x)) * k;
    let to_y = |y: f64| f64::from(win.y) + (y + f64::from(d.offset_y)) * k;
    let (x0, y0) = (to_x(f64::from(p.rect[0])), to_y(f64::from(p.rect[1])));
    let (x1, y1) = (to_x(f64::from(p.rect[2])), to_y(f64::from(p.rect[3])));
    let [u0, v0, u1, v1] = p.tex.map(f64::from);
    if !(x1 > x0 && y1 > y0 && u1 > u0 && v1 > v0) || !(x0.is_finite() && y0.is_finite()) {
        return None;
    }
    // the visible part, in output pixels: the quad, the scissor, Main's
    // window and the output
    let c = &p.clip;
    let range = |a: f64, b: f64, c0: i32, c1: i32, to: &dyn Fn(f64) -> f64, w0: u32, wn: u32| {
        let lo = a.round().max(to(f64::from(c0))).max(f64::from(w0)).max(0.0);
        let hi = b.round().min(to(f64::from(c1))).min(f64::from(w0 + wn));
        (lo, hi)
    };
    let (dx0, dx1) = range(x0, x1, c.x, c.x + c.w, &to_x, win.x, win.width);
    let (dy0, dy1) = range(y0, y1, c.y, c.y + c.h, &to_y, win.y, win.height);
    let (dx1, dy1) = (dx1.min(f64::from(out.0)), dy1.min(f64::from(out.1)));
    if dx1 <= dx0 || dy1 <= dy0 || dx0 > 4095.0 || dy0 > 4095.0 {
        return None;
    }
    let (w, h) = (f64::from(l.width), f64::from(l.height));
    let step_x = (u1 - u0) * w / (x1 - x0);
    let step_y = (v1 - v0) * h / (y1 - y0);
    // source position (pixel centres at integers) of the first output
    // pixel's centre
    let sx = u0 * w + (dx0 + 0.5 - x0) * step_x - 0.5;
    let sy = v0 * h + (dy0 + 0.5 - y0) * step_y - 0.5;
    let fx = |v: f64| (v * 65536.0).round();
    if fx(step_x) >= f64::from(u32::MAX) || fx(step_y) >= f64::from(u32::MAX) {
        return None;
    }
    let matrix = if pic.full_range {
        abi::CSC_BT601_FULL
    } else {
        abi::CSC_BT601_LIMITED
    };
    let csc = matrix.saturated(p.saturation)?;
    let (step_x, step_y) = (fx(step_x) as u32, fx(step_y) as u32);
    let (offs_x, offs_y) = (fx(sx) as i32, fx(sy) as i32);
    // chroma: half the steps; MPEG-2 / H.264 left-sited horizontally,
    // JPEG centred, both centred vertically
    let coffs_x = if pic.full_range {
        offs_x / 2 - 0x4000
    } else {
        offs_x / 2
    };
    Some(VideoLayer {
        enable: true,
        fmt: 0,
        opacity: 255,
        base_y: base,
        base_u: base + l.off_u,
        base_v: base + l.off_v,
        stride_y: l.stride_y,
        stride_c: l.stride_c,
        src_w: l.width,
        src_h: l.height,
        dst_x: dx0 as u32,
        dst_y: dy0 as u32,
        dst_w: ((dx1 - dx0) as u32).min(4095),
        dst_h: ((dy1 - dy0) as u32).min(4095),
        step_x,
        step_y,
        offs_x,
        offs_y,
        cstep_x: step_x / 2,
        cstep_y: step_y / 2,
        coffs_x,
        coffs_y: offs_y / 2 - 0x4000,
        csc,
    })
}

// ---------------------------------------------------------------------------
// The layer's state

/// The video part of the compositor's state.
pub(super) struct VideoState {
    pub(super) display: Option<Display>,
    pub(super) owner: Option<u64>,
    slots: [SlotState; SLOTS],
    /// The shown buffer and its picture.
    shown: Option<(usize, PictureInfo)>,
    /// Where the video is drawn this frame (`None` once a frame ended).
    placement: Option<Placement>,
    /// Where the last rendered frame drew it, and for which owner: where
    /// [`Compositor::publish_unrendered`] shows the pictures of the frames
    /// not rendered.
    last_placement: Option<(Placement, u64)>,
    /// Where the last written table shows the video, and for which owner
    /// (`None` when it shows none): where [`Compositor::present`] shows a
    /// picture at once.
    pub(super) published_at: Option<(Placement, u64)>,
    /// The whole picture's size on the output where its player (the
    /// owner) last placed it (its quad through Main's window, uncropped),
    /// for [`Compositor::picture_size`]; kept when the player gives the
    /// layer up, for its next video (a game list's next game).
    drawn: Option<(u64, (u32, u32))>,
}

impl VideoState {
    pub(super) fn new() -> Self {
        Self {
            display: None,
            owner: None,
            slots: [SlotState::Free; SLOTS],
            shown: None,
            placement: None,
            last_placement: None,
            published_at: None,
            drawn: None,
        }
    }
}

/// The video layer of the table to write, and the UI's format with it
/// (premultiplied alpha while a video shows through the key).
/// Returns where the layer shows the video, and for which owner (`None`:
/// it shows none).
pub(super) fn table(st: &State, want: &mut Descriptor) -> Option<(Placement, u64)> {
    want.video = VideoLayer::default();
    want.ui.fmt = RgbFormat::Xrgb8888;
    let v = &st.video;
    let (Some((index, pic)), Some(p), Some(d), Some(owner)) =
        (v.shown, v.placement, v.display, v.owner)
    else {
        return None;
    };
    let layer = video_layer(
        &pic,
        &p,
        &d,
        &Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1),
        st.out,
        slot_base(index),
    )?;
    want.video = layer;
    // the hole the renderer leaves holds premultiplied alpha
    want.ui.fmt = RgbFormat::Pargb8888;
    Some((p, owner))
}

/// After a table was written (or found unchanged): the buffers the last
/// table does not show are free once the core applied it (the older
/// tables may still show them until then).
pub(super) fn retire(st: &mut State) {
    let in_use = st
        .published
        .filter(|p| p.video.enable)
        .map(|p| p.video.base_y);
    let seq = st.seq;
    for (i, s) in st.video.slots.iter_mut().enumerate() {
        if *s == SlotState::Retiring && in_use != Some(slot_base(i)) {
            *s = SlotState::Retired(seq);
        }
    }
}

/// Owners of the video layer: one per player.
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// A new owner id for [`Compositor::claim_video`].
pub fn new_owner() -> u64 {
    NEXT_OWNER.fetch_add(1, Ordering::Relaxed)
}

impl Compositor {
    /// Whether a video can be composed now: active, a framebuffer that
    /// keeps the renderer's alpha, no rotation, and no screen effects
    /// (batocera `screenshader`s) over the frame.
    pub fn video_possible(&self) -> bool {
        self.active.load(Ordering::Acquire)
            && {
                let st = lock(&self.state);
                // (an output the core has not measured yet places nothing)
                st.out.0 > 0
                    && st.out.1 > 0
                    && st.video.display.is_some_and(|d| d.alpha && d.rotate == 0)
            }
            && !crate::core::renderer::has_screen_effects()
    }

    /// Takes the video layer for `owner`; false when another player has it.
    pub fn claim_video(&self, owner: u64) -> bool {
        let mut st = lock(&self.state);
        match st.video.owner {
            Some(o) => o == owner,
            None => {
                st.video.owner = Some(owner);
                true
            }
        }
    }

    /// Gives the video layer up: it is switched off at the next table.
    pub fn release_video(&self, owner: u64) {
        let mut st = lock(&self.state);
        if st.video.owner != Some(owner) {
            return;
        }
        st.video.owner = None;
        st.video.placement = None;
        if let Some((index, _)) = st.video.shown.take() {
            st.video.slots[index] = SlotState::Retiring;
        }
    }

    /// A free buffer for `owner`'s next picture (buffers retired by a
    /// table the core applied are free again), or `None` for now.
    pub fn acquire_slot(self: &Arc<Self>, owner: u64) -> Option<Slot> {
        if !self.active.load(Ordering::Acquire) {
            return None;
        }
        self.mem.ring()?;
        let mut st = lock(&self.state);
        if st.video.owner != Some(owner) {
            return None;
        }
        if st
            .video
            .slots
            .iter()
            .any(|s| matches!(s, SlotState::Retired(_)))
        {
            let applied = self.mem.status().applied_seq;
            for s in &mut st.video.slots {
                if let SlotState::Retired(seq) = *s
                    && abi::seq_reached(applied, seq)
                {
                    *s = SlotState::Free;
                }
            }
        }
        let index = st.video.slots.iter().position(|s| *s == SlotState::Free)?;
        st.video.slots[index] = SlotState::Busy;
        Some(Slot {
            comp: self.clone(),
            index,
            shown: false,
        })
    }

    /// Shows `slot`'s picture in the video layer from the next table; the
    /// picture it replaces retires.
    pub fn show(&self, owner: u64, mut slot: Slot, pic: PictureInfo) {
        slot.shown = true;
        let mut st = lock(&self.state);
        if st.video.owner != Some(owner) {
            st.video.slots[slot.index] = SlotState::Free;
            return;
        }
        if let Some((old, _)) = st.video.shown.replace((slot.index, pic)) {
            st.video.slots[old] = SlotState::Retiring;
        }
        st.video.slots[slot.index] = SlotState::Shown;
    }

    /// MiSTerStation (frame elision): publishes `owner`'s picture shown
    /// between two rendered frames (the UI frame unchanged, so not
    /// rendered), placed where the last rendered frame drew the video.
    /// False when that frame did not draw it for `owner`, or once the
    /// compositor was released: a frame must be rendered.
    pub fn publish_unrendered(&self, owner: u64) -> bool {
        // (a released compositor writes no table: its mapping may be a
        // core that is gone)
        if !self.active.load(Ordering::Acquire) {
            return false;
        }
        let mut st = lock(&self.state);
        let Some((p, _)) = st.video.last_placement.filter(|&(_, o)| o == owner) else {
            return false;
        };
        if st.video.owner != Some(owner) {
            return false;
        }
        // (between two frames: no frame's placement to keep)
        let current = st.video.placement.replace(p);
        self.publish_locked(&mut st);
        st.video.placement = current;
        true
    }

    /// MiSTerStation: shows `slot`'s picture at once, from the thread that
    /// filled it, between the UI's frames: the last written table again,
    /// its video layer showing this picture where that table showed
    /// `owner`'s video, everything else as it was (the page shown, the
    /// other layers). A video's pictures then reach the screen at their
    /// own pace, not only once per rendered frame (the UI's loop held on
    /// several refreshes, by its pacing or by slow frames, took one
    /// picture per frame and dropped the others). The slot comes back
    /// (`Err`) when the last table does not show `owner`'s video (the next
    /// rendered frame places it), the layer is another player's, the
    /// picture would not show, or the compositor was released.
    ///
    /// # Errors
    ///
    /// The slot, unshown, when the picture cannot be shown so (above).
    pub fn present(&self, owner: u64, mut slot: Slot, pic: PictureInfo) -> Result<(), Slot> {
        // (a released compositor writes no table: its mapping may be a
        // core that is gone)
        if !self.active.load(Ordering::Acquire) {
            return Err(slot);
        }
        let mut st = lock(&self.state);
        let (Some(published), Some((p, o)), Some(d)) =
            (st.published, st.video.published_at, st.video.display)
        else {
            return Err(slot);
        };
        if o != owner || st.video.owner != Some(owner) {
            return Err(slot);
        }
        let Some(layer) = video_layer(
            &pic,
            &p,
            &d,
            &Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1),
            st.out,
            slot_base(slot.index),
        ) else {
            return Err(slot);
        };
        // (shown: its drop at the end leaves the state alone)
        slot.shown = true;
        if let Some((old, _)) = st.video.shown.replace((slot.index, pic)) {
            st.video.slots[old] = SlotState::Retiring;
        }
        st.video.slots[slot.index] = SlotState::Shown;
        let seq = st.seq.wrapping_add(2);
        let want = Descriptor {
            seq,
            video: layer,
            ..published
        };
        self.mem.write_locked(&want);
        st.seq = seq;
        st.published = Some(Descriptor { seq: 0, ..want });
        retire(&mut st);
        Ok(())
    }

    /// Whether `owner` has a picture in the layer.
    pub fn has_picture(&self, owner: u64) -> bool {
        let st = lock(&self.state);
        st.video.owner == Some(owner) && st.video.shown.is_some()
    }

    /// Where `owner`'s video is drawn this frame (the renderer leaves the
    /// hole there).
    pub fn place(&self, owner: u64, p: Placement) {
        let mut st = lock(&self.state);
        if st.video.owner == Some(owner) {
            st.video.placement = Some(p);
            let k = Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1).scale as f32;
            let whole = |a: f32, b: f32, t0: f32, t1: f32| (b - a) * k / (t1 - t0);
            let w = whole(p.rect[0], p.rect[2], p.tex[0], p.tex[2]);
            let h = whole(p.rect[1], p.rect[3], p.tex[1], p.tex[3]);
            // (whole output pixels, rounded down: the layer's step stays
            // within the limit)
            st.video.drawn = (w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0)
                .then_some((owner, (w as u32, h as u32)));
        }
    }

    /// The size `owner`'s next `width` x `height` picture is copied at
    /// ([`layer_picture_size`] where the video was last placed); `None`
    /// when none fits a buffer (the software path draws the picture).
    pub fn picture_size(&self, owner: u64, width: u32, height: u32) -> Option<(u32, u32)> {
        let drawn = {
            let st = lock(&self.state);
            st.video
                .drawn
                .filter(|&(o, _)| o == owner && st.video.owner == Some(owner))
                .map(|(_, size)| size)
        };
        layer_picture_size(width, height, drawn)
    }
}

// ---------------------------------------------------------------------------
// The UI thread's side

/// The compositor, when it can compose a video now
/// ([`Compositor::video_possible`]).
pub fn video_compositor() -> Option<Arc<Compositor>> {
    super::current().filter(|c| c.video_possible())
}

/// The display backend's framebuffer (`fbdev`), after each opening.
pub fn set_display(d: Display) {
    if let Some(c) = super::current() {
        lock(&c.state).video.display = Some(d);
    }
}

/// The end of a frame (after the swap): the table is written if it
/// changed. Nothing without the core.
pub fn frame_end() {
    CURRENT.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            let mut st = lock(&c.state);
            c.publish_locked(&mut st);
            // a video not drawn in a frame has no hole to show through
            st.video.last_placement = st.video.placement.take().zip(st.video.owner);
            // nor a bottom image or a page not shown by it
            st.bg.placement = None;
            st.page.placement = None;
            st.pics.placement = None;
            st.sprites.frame = None;
        }
    });
}

/// Tests: installs a compositor on `dev_mem` (a file) as if detected,
/// with this display.
#[cfg(all(test, feature = "ffmpeg"))]
pub(crate) fn install_for_test(
    dev_mem: &std::path::Path,
    fb: (u32, u32),
    out: (u32, u32),
    display: Display,
) -> Arc<Compositor> {
    let mem = Mem::open(dev_mem).expect("test /dev/mem");
    let status = abi::Status {
        out_w: out.0,
        out_h: out.1,
        ..abi::Status::default()
    };
    let c = Compositor::new(mem, fb, status);
    lock(&c.state).video.display = Some(display);
    super::install(c);
    super::current().unwrap()
}

#[cfg(test)]
mod tests;
