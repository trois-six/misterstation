//! The bottom image of a frame shown by the video layer of
//! `mister::compositor` (prototype P of
//! `docs/research/mister-fpga-background-layer.md`): while a theme's
//! full-screen background moves (Hypermax-Plus-PixN's wallpaper), or lies
//! still under the frames of a half-size motion (carbon-batocera's), the
//! software renderer draws the frame without it, keeping each pixel's
//! alpha (its `background` module), and the core composes the UI
//! premultiplied over the picture, which its video layer scales
//! (bilinear) and places from the table, and fades with its opacity.
//!
//! * **The picture**: the texture's texels, tinted by the quad's color
//!   (`mul255` of each channel, as the renderer modulates a texel; a
//!   white quad's are left as they are), converted once to planar 4:2:0
//!   (full-range BT.601, chroma centred: the `yuvj420p` layout the layer
//!   already shows), by a thread of its own that lives for the upload,
//!   into one of two buffers in the free region before Main's framebuffers
//!   (`BUF0`: the video ring is in `BUF1`), through the uncached
//!   `/dev/mem` mapping (98 MB/s: about 32 ms for 1920x1080). The texels
//!   are copied first on the UI thread (the texture is not shared with
//!   other threads): 8.3 MB of RAM for 1920x1080, freed with the upload.
//!   A new picture goes into the buffer the core does not read; the frames
//!   before it is ready draw the image themselves.
//! * **Only with the video layer free** ([`background_possible`]): two UI
//!   pages (the menu core, the layouts they allow), no video playing (a
//!   view with a video keeps its background in the frame), a framebuffer
//!   that keeps the renderer's alpha, no rotation, no screen effect.
//! * **Only pictures that stay**: the renderer asks for an upload only
//!   once the same picture was the bottom image for several frames of a
//!   motion (a held carousel's systems' pictures, a new one every step,
//!   are never uploaded: the board's first run uploaded eight of them in
//!   three seconds, for nothing); the upload thread runs at the lowest
//!   priority, on the time the frames leave. A tiled picture is asked
//!   for at once and made while the screen rests ([`prepare_background`]);
//!   its rows are converted once per tile period, the others copied. A
//!   bottom image of one color with color layers over it (knulli's) is
//!   made from its numbers ([`ColorStack::row`]) by the upload thread: no
//!   texels copied; made while the screen rests too.
//! * **Per frame**: the renderer gives the quad ([`show_background`]);
//!   the table at the end of the frame shows it (the UI premultiplied),
//!   in the same table as the frame's page, so both change on the same
//!   output frame. A frame that does not give it turns the layer off.
//!
//! Nothing is mapped, allocated or started before a background moves (or
//! lies still under the frames of a half-size motion).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::JoinHandle;

use super::abi::{self, Descriptor, RgbFormat};
use super::video::{PictureInfo, Placement, PlaneLayout, Window, video_layer};
use super::{Compositor, State, current, lock};
use crate::core::renderer::{BackgroundQuad, ColorStack, Pixels, Tile};

/// The pictures: in the free region before Main's framebuffers.
const BG_ADDR: u32 = abi::BUF0_ADDR;
/// Two buffers: one shown, one filled.
const SLOTS: usize = 2;
/// Bytes per buffer (4,190,208: a 1920x1080 picture takes 3,110,400).
const SLOT_BYTES: u32 = (abi::BUF0_SIZE / 2) & !0xFFF;
const _: () = assert!(SLOTS == 2);

/// The picture of a texture, at a version and a size, its rows in that
/// order or the other, tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    texture: u64,
    version: u32,
    width: u32,
    height: u32,
    flipped: bool,
    /// `0xRRGGBB` ([`WHITE`]: as the texels are).
    tint: u32,
    /// A tile repeated over `width` x `height` pixels.
    tile: Option<Tile>,
    /// One color with color layers over it: the picture made from them
    /// (the texture, `flipped` and `tint` then name its first command).
    stack: Option<ColorStack>,
}

/// A quad's color that leaves the texels as they are.
const WHITE: u32 = 0xFF_FFFF;

/// An upload's state, shared with its thread.
const UPLOADING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

struct Upload {
    slot: usize,
    key: Key,
    state: Arc<AtomicU8>,
    thread: Option<JoinHandle<()>>,
}

/// The background part of the compositor's state.
#[derive(Default)]
pub(super) struct BgState {
    /// The picture in each buffer.
    pictures: [Option<Key>; SLOTS],
    upload: Option<Upload>,
    /// A picture that could not be made (too large, no mapping): not tried
    /// again while the image stays the same.
    failed: Option<Key>,
    /// This frame's: the buffer shown, where, and the layer's opacity
    /// (cleared at the end of each frame).
    pub(super) placement: Option<(usize, Placement, u8)>,
}

impl BgState {
    /// A picture is being written into `BUF0`.
    pub(super) fn uploading(&self) -> bool {
        self.upload.is_some()
    }

    /// A camera group's page was written over the pictures (`page`).
    pub(super) fn forget(&mut self) {
        self.pictures = [None; SLOTS];
    }

    /// Tests: whether a picture is in the buffers.
    #[cfg(test)]
    pub(super) fn has_pictures(&self) -> bool {
        self.pictures.iter().any(Option::is_some)
    }
}

// (the pictures lie in `BUF0`, mapped whole by `Mem::buf0`)
const _: () = assert!(BG_ADDR == abi::BUF0_ADDR && SLOT_BYTES * 2 <= abi::BUF0_SIZE);

fn slot_base(slot: usize) -> u32 {
    BG_ADDR + u32::try_from(slot).expect("one of the two buffers") * SLOT_BYTES
}

/// Whether the video layer can show a frame's bottom image now (see the
/// module docs). False without the core: one thread-local read.
#[must_use]
pub fn background_possible() -> bool {
    current().is_some_and(|c| {
        c.active.load(Ordering::Acquire) && {
            let st = lock(&c.state);
            st.pages.is_some()
                && st.out.0 > 0
                && st.out.1 > 0
                && st.video.owner.is_none()
                && st.video.display.is_some_and(|d| d.alpha && d.rotate == 0)
        }
    }) && !crate::core::renderer::has_screen_effects()
}

/// Whether table `d` shows a layer from `BUF0`, the pictures' buffer (a
/// camera page in the cores' DDR3 leaves it alone).
fn shows_buf0(d: &Descriptor) -> bool {
    d.bg.enable && (abi::BUF0_ADDR..abi::BUF0_ADDR + abi::BUF0_SIZE).contains(&d.bg.base)
}

/// The video layer shows `quad` under this frame (see the module docs):
/// true when its picture is ready; false while it is being made (with
/// `may_upload`, an upload starts here when none runs), or when it cannot be.
#[must_use]
pub fn show_background(quad: &BackgroundQuad<'_>, may_upload: bool) -> bool {
    picture(quad, true, may_upload)
}

/// The picture of `quad` made now for later frames, shown by none of this
/// frame's (a tiled background while the screen rests: ready when a
/// motion starts): an upload starts when none runs.
pub fn prepare_background(quad: &BackgroundQuad<'_>) {
    let _ = picture(quad, false, true);
}

/// [`show_background`] (`show`) or [`prepare_background`]: whether the
/// picture is ready.
fn picture(quad: &BackgroundQuad<'_>, show: bool, may_upload: bool) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let tex = quad.texture;
    let (width, height) = match (&quad.stack, quad.tile) {
        (Some(s), _) => (s.width(), s.height()),
        (None, Some(t)) => (t.width, t.height),
        (None, None) => (tex.width(), tex.height()),
    };
    let key = Key {
        texture: tex.id(),
        version: tex.version(),
        width,
        height,
        flipped: quad.flipped,
        tint: quad.tint & WHITE,
        tile: quad.tile,
        stack: quad.stack,
    };
    let mut st = lock(&c.state);
    finish_upload(&mut st.bg);
    if let Some(slot) = st.bg.pictures.iter().position(|p| *p == Some(key)) {
        if !show {
            return true;
        }
        st.bg.placement = Some((
            slot,
            Placement {
                rect: quad.rect,
                tex: quad.tex,
                clip: quad.clip,
                saturation: abi::SATURATION_ONE,
            },
            quad.alpha,
        ));
        return true;
    }
    // (`BUF0` holds a camera group's page, being written or shown)
    if !may_upload
        || st.bg.upload.is_some()
        || st.bg.failed == Some(key)
        || st.page.uploading()
        || st.published.as_ref().is_some_and(shows_buf0)
    {
        return false;
    }
    let layout = PlaneLayout::new(key.width, key.height);
    if key.width == 0
        || key.height == 0
        || key.width > abi::MAX_VIDEO_W
        || key.height > 4095
        || layout.bytes() > SLOT_BYTES
    {
        log::info!(
            "MiSTer compositor: a {}x{} background is too large for the video layer",
            key.width,
            key.height
        );
        st.bg.failed = Some(key);
        return false;
    }
    // the buffer the core does not read: not in the last table, which the
    // core applied (an empty one first)
    let shown = st
        .published
        .filter(|p| p.video.enable)
        .map(|p| p.video.base_y);
    let Some(slot) = (0..SLOTS)
        .filter(|&s| shown != Some(slot_base(s)))
        .min_by_key(|&s| st.bg.pictures[s].is_some())
    else {
        return false;
    };
    if !abi::seq_reached(c.mem.status().applied_seq, st.seq) {
        return false;
    }
    start_upload(&c, &mut st, key, tex, slot, layout);
    false
}

/// Starts the upload of `tex`'s picture `key` (`layout`) into buffer
/// `slot`, by a thread of its own; a picture that cannot be made is not
/// tried again.
fn start_upload(
    c: &Arc<Compositor>,
    st: &mut State,
    key: Key,
    tex: &crate::core::renderer::TextureRef,
    slot: usize,
    layout: PlaneLayout,
) {
    let (tw, th) = (tex.width() as usize, tex.height() as usize);
    // (a color stack's picture is made from its numbers)
    let mut texels = match &*tex.pixels() {
        _ if key.stack.is_some() => Vec::new(),
        Pixels::Rgba(p) if p.len() == tw * th && tw > 0 && th > 0 => p.clone(),
        _ => {
            st.bg.failed = Some(key);
            return;
        }
    };
    if c.mem.buf0().is_none() {
        st.bg.failed = Some(key);
        return;
    }
    st.bg.pictures[slot] = None;
    st.page.forget();
    let state = Arc::new(AtomicU8::new(UPLOADING));
    let comp = c.clone();
    let done = state.clone();
    let thread = std::thread::Builder::new()
        .name("bg-upload".into())
        .spawn(move || {
            // the lowest priority: the frames keep both cores (Linux sets a
            // thread's own nice value; nothing to do where it can't)
            let _ = rustix::process::setpriority_process(None, 19);
            if key.stack.is_none() {
                tint(&mut texels, key.tint);
            }
            let source = Source {
                texels,
                width: tw,
                height: th,
                flipped: key.flipped,
                tile: key.tile,
                stack: key.stack,
            };
            let ok = upload(&comp, slot, &layout, &source);
            done.store(if ok { DONE } else { FAILED }, Ordering::Release);
        });
    match thread {
        Ok(thread) => {
            st.bg.upload = Some(Upload {
                slot,
                key,
                state,
                thread: Some(thread),
            });
        }
        Err(e) => {
            log::error!("MiSTer compositor: cannot start the background upload: {e}");
            st.bg.failed = Some(key);
        }
    }
}

/// An upload that ended: its picture is ready (or failed).
fn finish_upload(bg: &mut BgState) {
    let Some(u) = &bg.upload else {
        return;
    };
    let state = u.state.load(Ordering::Acquire);
    if state == UPLOADING {
        return;
    }
    let Some(mut u) = bg.upload.take() else {
        return;
    };
    if let Some(t) = u.thread.take() {
        // (finished: the join does not wait)
        let _ = t.join();
    }
    if state == DONE {
        bg.pictures[u.slot] = Some(u.key);
    } else {
        bg.failed = Some(u.key);
    }
}

/// The video layer of the table to write when no video uses it and the
/// frame gave a bottom image (the UI then premultiplied).
pub(super) fn table(st: &State, want: &mut Descriptor) {
    if want.video.enable {
        return;
    }
    let Some((slot, p, alpha)) = st.bg.placement else {
        return;
    };
    let (Some(key), Some(d)) = (st.bg.pictures[slot], st.video.display) else {
        return;
    };
    let pic = PictureInfo {
        layout: PlaneLayout::new(key.width, key.height),
        full_range: true,
    };
    if let Some(mut layer) = video_layer(
        &pic,
        &p,
        &d,
        &Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1),
        st.out,
        slot_base(slot),
    ) {
        layer.opacity = alpha;
        want.video = layer;
        want.ui.fmt = RgbFormat::Pargb8888;
    }
}

/// The luma of [`yuv`] alone (each pixel's: the chroma is the 2x2
/// average's).
fn luma(red: i32, green: i32, blue: i32) -> u8 {
    let luma = (19_595 * red + 38_470 * green + 7_471 * blue + 32_768) >> 16;
    u8::try_from(luma.clamp(0, 255)).unwrap_or(u8::MAX)
}

/// Full-range BT.601 (JFIF) of a `0xAARRGGBB` texel's color: `[y, u, v]`
/// with the coefficients in 16.16, rounded; what the layer's
/// `CSC_BT601_FULL` turns back into the color within a level or two.
fn yuv(red: i32, green: i32, blue: i32) -> [u8; 3] {
    let luma = (19_595 * red + 38_470 * green + 7_471 * blue + 32_768) >> 16;
    let cb = ((-11_059 * red - 21_709 * green + 32_768 * blue + 32_768) >> 16) + 128;
    let cr = ((32_768 * red - 27_439 * green - 5_329 * blue + 32_768) >> 16) + 128;
    [luma, cb, cr].map(|c| u8::try_from(c.clamp(0, 255)).unwrap_or(u8::MAX))
}

/// `a * b / 255`, rounded: the renderer's `mul255` (how it modulates a
/// texel by a vertex color).
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// `texels` (`0xAARRGGBB`) modulated by `tint` (`0xRRGGBB`), as the renderer
/// draws them with that vertex color; nothing to do for [`WHITE`].
fn tint(texels: &mut [u32], tint: u32) {
    if tint == WHITE {
        return;
    }
    let k = tint.to_le_bytes().map(u32::from);
    for t in texels {
        let c = t.to_le_bytes().map(u32::from);
        *t = (*t & 0xFF00_0000)
            | mul255(c[2], k[2]) << 16
            | mul255(c[1], k[1]) << 8
            | mul255(c[0], k[0]);
    }
}

fn rgb(t: u32) -> [i32; 3] {
    let [blue, green, red, _] = t.to_le_bytes();
    [red, green, blue].map(i32::from)
}

/// Converts two texel rows (`r1` the same as `r0` at an odd last row) into
/// two luma rows and one row of each chroma plane (the 2x2 average,
/// centred; the last column repeated at an odd width).
fn convert_rows(r0: &[u32], r1: &[u32], y0: &mut [u8], y1: &mut [u8], u: &mut [u8], v: &mut [u8]) {
    let w = r0.len();
    for (x, (&a, &b)) in r0.iter().zip(r1).enumerate() {
        let (ca, cb) = (rgb(a), rgb(b));
        y0[x] = luma(ca[0], ca[1], ca[2]);
        y1[x] = luma(cb[0], cb[1], cb[2]);
    }
    for cx in 0..w.div_ceil(2) {
        let (xa, xb) = (2 * cx, (2 * cx + 1).min(w - 1));
        let mut sum = [0i32; 3];
        for t in [r0[xa], r0[xb], r1[xa], r1[xb]] {
            for (s, c) in sum.iter_mut().zip(rgb(t)) {
                *s += c;
            }
        }
        let [_, cu, cv] = yuv((sum[0] + 2) >> 2, (sum[1] + 2) >> 2, (sum[2] + 2) >> 2);
        u[cx] = cu;
        v[cx] = cv;
    }
}

/// What an upload reads: a texture's texels (`width` x `height`, bottom
/// row first when `flipped`), or a tile of them repeated ([`Tile`]: a
/// tiled image drawn one texel per pixel, the picture what the frame
/// draws), or a color stack (its rows made from its numbers).
struct Source {
    texels: Vec<u32>,
    width: usize,
    height: usize,
    flipped: bool,
    tile: Option<Tile>,
    stack: Option<ColorStack>,
}

impl Source {
    /// The picture's row `r` (top row first), `buf.len()` pixels: the
    /// texels' row, or the tile's repeated into `buf`, or the color
    /// stack's made in `buf`.
    fn row<'a>(&'a self, r: usize, buf: &'a mut [u32]) -> &'a [u32] {
        if let Some(s) = &self.stack {
            s.row(u32::try_from(r).unwrap_or(u32::MAX), buf);
            return buf;
        }
        let Some(t) = self.tile else {
            let r = if self.flipped { self.height - 1 - r } else { r };
            return &self.texels[r * self.width..(r + 1) * self.width];
        };
        let (tw, th) = (self.width, self.height);
        let r = r % th;
        let row = if t.down {
            (t.row as usize + r) % th
        } else {
            (t.row as usize + th - r) % th
        };
        let texels = &self.texels[row * tw..(row + 1) * tw];
        let col = t.col as usize % tw;
        for (x, out) in buf.iter_mut().enumerate() {
            *out = texels[(col + x) % tw];
        }
        buf
    }
}

/// The upload thread: the picture of `source` (the layout's size) as
/// 4:2:0 planes into buffer `slot`, top row first, two rows at a time
/// through row buffers (whole aligned rows, so that the uncached stores
/// stay aligned). False once the compositor was released (the mapping may
/// be a core that is gone) or without the mapping.
fn upload(comp: &Compositor, slot: usize, layout: &PlaneLayout, source: &Source) -> bool {
    let Some(map) = comp.mem.buf0() else {
        return false;
    };
    let base = (slot_base(slot) - BG_ADDR) as usize;
    let (sy, sc) = (layout.stride_y as usize, layout.stride_c as usize);
    #[cfg(feature = "perf-stats")]
    let _write = crate::core::perf_stats::DdrWrite::start("background", u64::from(layout.bytes()));
    let (mut y0, mut y1) = (vec![0u8; sy], vec![0u8; sy]);
    // (the chroma rows: blue and red differences)
    let (mut blue_diff, mut red_diff) = (vec![0u8; sc], vec![0u8; sc]);
    let (width, height) = (layout.width as usize, layout.height as usize);
    // (a tiled picture's rows, made from the tile; a color stack's)
    let row_len = if source.tile.is_some() || source.stack.is_some() {
        width
    } else {
        0
    };
    let (mut r0, mut r1) = (vec![0u32; row_len], vec![0u32; row_len]);
    // a tiled picture's rows repeat with the tile's height (two of them
    // for an odd one: the chroma's rows go by pairs): the rows of one
    // period are converted once, the others copied
    let period = source.tile.map_or(0, |_| {
        if source.height.is_multiple_of(2) {
            source.height / 2
        } else {
            source.height
        }
    });
    let mut converted: Vec<[Vec<u8>; 4]> = Vec::with_capacity(period);
    let start = std::time::Instant::now();
    for j in 0..height.div_ceil(2) {
        if !comp.active.load(Ordering::Acquire) {
            return false;
        }
        let (top, bottom) = (2 * j, (2 * j + 1).min(height - 1));
        if period > 0 && j >= period && bottom != top {
            let [a, b, u, v] = &converted[j % period];
            y0.copy_from_slice(a);
            y1.copy_from_slice(b);
            blue_diff.copy_from_slice(u);
            red_diff.copy_from_slice(v);
        } else {
            convert_rows(
                source.row(top, &mut r0),
                source.row(bottom, &mut r1),
                &mut y0,
                &mut y1,
                &mut blue_diff,
                &mut red_diff,
            );
            if j < period && bottom != top {
                converted.push([y0.clone(), y1.clone(), blue_diff.clone(), red_diff.clone()]);
            }
        }
        map.copy_from(base + top * sy, &y0);
        if bottom != top {
            map.copy_from(base + bottom * sy, &y1);
        }
        map.copy_from(base + layout.off_u as usize + j * sc, &blue_diff);
        map.copy_from(base + layout.off_v as usize + j * sc, &red_diff);
    }
    log::debug!(
        "MiSTer compositor: {}x{} background uploaded in {} ms",
        layout.width,
        layout.height,
        start.elapsed().as_millis()
    );
    true
}

#[cfg(test)]
mod tests;
