//! Bands copied to the display's page as they are drawn (MiSTerStation,
//! not in ES; S1 of the performance study of 2026-11-29).
//!
//! With MiSTer's two UI pages, a frame was drawn into the renderer's frame,
//! then the main thread copied its dirty rectangles into the page the core
//! does not show: 13 ms for a whole 1080p frame (measured on the board),
//! serial while the helper thread sleeps, the frame read back from RAM. The
//! reason not to copy each band as soon as it is drawn (one framebuffer,
//! scanned out while it is written: a frame drawn in more than a refresh
//! would tear) went away with the two pages: the page being written is not
//! the one shown.
//!
//! So when the page is free before the frame is drawn (the core left it:
//! the previous frame was published at least a refresh ago), the surface
//! hands it over ([`Surface::band_page`](super::Surface::band_page)) with
//! the rectangles it needs (this frame's changes and what that page
//! missed), and each band is copied into it by the thread that drew it,
//! right after drawing it, while its rows are still in the L2 cache
//! (`BAND_PIXELS`: the two threads' bands fit in the DE10-Nano's 512 KB):
//! the copy is shared by both threads and reads the cache instead of RAM
//! (measured on the board: 956 against 760 MB/s for one thread). The rows
//! of those rectangles outside the dirty area are bands too, copied from
//! the frame as they are. The page gets the frame's pixels, copied by the
//! same kernel ([`copy_pixels`]); the surface then shows it at the end of
//! the frame, as before ([`Surface::band_page_done`](super::Surface::band_page_done)).
//!
//! A page not yet free (a fast frame, published less than a refresh after
//! the previous one), a frame with a video key (its second pass changes the
//! frame after the bands) or with screen effects (applied by the
//! surface's own copy) keep the copy after the frame.
//!
//! **Streamed frames.** A frame that repaints the whole screen right after
//! another one did (a view fade, a slide, a carousel at native size: the
//! half-size frames' moments when those are not shown) does not need the
//! frame at all: each thread draws its bands into a band buffer of its own
//! (`BAND_PIXELS`, 192 KB, the two of them in the L2 cache) and copies it
//! into the page, then reuses it for its next band ([`Streams`]). The 8.3
//! MB of a 1080p frame are no longer written to RAM as the cache evicts
//! them, then read back for the copy: the page store is the frame's only
//! traffic. The frame is then stale; a still frame leaves it so (the page
//! holds the picture), the first frame that changes less than the whole
//! screen repaints it whole (the path that already follows the half-size
//! frames), and a capture draws it again first. The layer cache keeps
//! working: it holds what the first commands draw whatever the frame
//! holds. A single whole repaint (a view's first frame) still goes into
//! the frame: the frame after it, often a small change, would otherwise
//! repaint everything.
//!
//! **The last layer applied while copying.** When a streamed frame's list
//! ends, over a band's rows, with one translucent layer of one color per
//! row across the whole width and nothing over it (ES's view fade and
//! launch fade, the `fade` carousel style outside its logos, the
//! screensaver's dim: [`fuse_candidate`], [`band_layer`]), the band is
//! drawn without it and the layer is applied to each row on its way to
//! the page ([`fused_copy`]: the row in the L1 cache, the flat layers'
//! own kernels, `flat::apply_row`), one pass over the band less. When
//! the layer cache holds exactly what is under the layer over the whole
//! band (a still view under ES's fade), nothing is drawn: each row goes
//! from the cache through the layer into the page ([`fused_from_cache`]),
//! instead of the cache copied into the band, the layer blended over it
//! and the band copied. Those copies are not timed as the cache's copies
//! (`LayerCache::done`): reading the cache's rows is the copy the page
//! needs anyway. A dedicated NEON kernel fusing the blend with the store
//! was not written: the composition of the existing kernels on a row in
//! the L1 cache is what it would save, unmeasured on the board.
//!
//! **Free when unused**: a call to the surface per drawn frame (`None`
//! without the menu core's two pages); the band buffers (2 x 192 KB at
//! 1920x1080) are made by the first streamed frame and freed after
//! [`layer_cache::IDLE_FRAMES`] frames without one; no thread.

use super::blocks::Buffer;
use super::flat::{self, FlatLayer};
use super::{
    Base, Columns, DirtyRects, DisplayList, Layer, Rect, Target, copy_pixels, covering, layer,
    layer_cache,
};

/// A page of the display the bands of a frame are copied into as they are
/// drawn ([`Surface::band_page`](super::Surface::band_page)).
pub struct BandPage<'a> {
    /// The page from the screen's first pixel: screen pixel (`x`, `y`) is
    /// `px[y * stride + x]`.
    px: &'a mut [u32],
    stride: usize,
    /// The screen's rectangles to copy into it.
    copy: DirtyRects,
}

impl<'a> BandPage<'a> {
    /// The page `px` of a `width` x `height` screen, screen pixel (`x`,
    /// `y`) at `px[y * stride + x]`, to get the `copy` rectangles of the
    /// frame (its changes and what the page missed). `None` when `px`
    /// cannot hold the screen that way.
    pub fn new(
        px: &'a mut [u32],
        stride: usize,
        width: i32,
        height: i32,
        copy: &[Rect],
    ) -> Option<Self> {
        let (w, h) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        if w == 0 || h == 0 || stride < w || px.len() < (h - 1) * stride + w {
            return None;
        }
        let screen = Rect::new(0, 0, width, height);
        let mut rects = DirtyRects::default();
        for r in copy {
            rects.add(r.intersect(&screen));
        }
        Some(Self {
            px,
            stride,
            copy: rects,
        })
    }

    /// The page's pixels, its stride and the rectangles to copy.
    pub(super) fn into_parts(self) -> (&'a mut [u32], usize, DirtyRects) {
        (self.px, self.stride, self.copy)
    }
}

/// Copies the parts of `copy` (screen rectangles) inside the rows of band
/// `t` (drawn: all its rows hold the frame's pixels) into `page`, the same
/// rows of the display's page, a row every `stride` pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "a band's rows and columns: inside the screen, from 0 to far below 2^31"
)]
pub(super) fn copy_band(t: &Target<'_>, page: &mut [u32], stride: usize, copy: &[Rect]) {
    let rows = (t.px.len() / t.stride.max(1) as usize) as i32;
    let band = Rect::new(0, t.top, t.stride, rows);
    for r in copy {
        let r = r.intersect(&band);
        if r.is_empty() {
            continue;
        }
        let (x0, x1) = (r.x as usize, (r.x + r.w) as usize);
        for y in r.y - t.top..r.y - t.top + r.h {
            let src = y as usize * t.stride as usize;
            let dst = y as usize * stride;
            copy_pixels(&mut page[dst + x0..dst + x1], &t.px[src + x0..src + x1]);
        }
    }
}

/// The command a streamed frame of `list` may leave to its bands' copies
/// ([`band_layer`]): the last one drawing across the whole width of a
/// `width`-pixel screen, when it is a flat layer over each row that reads
/// what is under it (ES's view and launch fades, the `fade` carousel
/// style, the screensaver's dim).
pub(super) fn fuse_candidate(list: &DisplayList, width: i32) -> Option<usize> {
    let (i, cmd) = list.cmds().iter().enumerate().rev().find(|(_, c)| {
        let r = c.bounds.intersect(&c.clip);
        r.x <= 0 && r.x + r.w >= width && !r.is_empty()
    })?;
    let verts = list.verts(cmd);
    let r = cmd.bounds.intersect(&cmd.clip);
    (flat::candidate(cmd, verts) && !matches!(layer(cmd, verts, r), Layer::Opaque(_))).then_some(i)
}

/// The last layer of a streamed band (rows `band`, its pieces `rects` and
/// their `bases`) left to its copy: command `f` of `list` when it covers
/// the band's rows as one flat layer and no later command draws there, and
/// the commands under it are drawn (or copied from the layer cache) in the
/// band. With `true` when the layer cache holds exactly the commands under
/// it over the whole band: the copy reads the cache's rows, nothing is
/// drawn.
pub(super) fn band_layer(
    list: &DisplayList,
    f: usize,
    rects: &[Rect],
    bases: &[Base],
    band: Rect,
    built_mips: bool,
) -> Option<(FlatLayer, bool)> {
    let cmds = list.cmds();
    // nothing over it in these rows
    if cmds[f + 1..].iter().any(|c| {
        let clip = c.clip.intersect(&band);
        !clip.is_empty() && !c.bounds.intersect(&clip).is_empty()
    }) {
        return None;
    }
    let mut from_cache = true;
    for (r, &base) in rects.iter().zip(bases) {
        let area = r.intersect(&band);
        if area.is_empty() {
            continue;
        }
        match base {
            Base::Draw => from_cache = false,
            Base::Capture(n) if n <= f => from_cache = false,
            Base::Copy(n) if n <= f => from_cache &= n == f && covering(list, area, f) < n,
            // the cached layers include it, or the frame holds them
            Base::Capture(_) | Base::Copy(_) | Base::Over(_) => return None,
        }
    }
    let cmd = &cmds[f];
    let layer = flat::whole_rows(cmd, list.verts(cmd), band, built_mips)?;
    Some((layer, from_cache))
}

/// Copies band `t` (drawn without its last layer) into `page` (the same
/// rows, `stride` pixels apart), applying `layer` to each row on the way:
/// the whole band's rows (a streamed frame copies whole rows).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the screen's width and a band's rows: from 0 to far below 2^31"
)]
pub(super) fn fused_copy(
    t: &mut Target<'_>,
    page: &mut [u32],
    stride: usize,
    layer: &FlatLayer,
    cols: &mut Columns,
) {
    let w = t.stride as usize;
    for (k, row) in t.px.chunks_exact_mut(w).enumerate() {
        flat::apply_row(layer, row, t.top + k as i32, &mut cols.flat);
        copy_pixels(&mut page[k * stride..k * stride + w], row);
    }
}

/// [`fused_copy`] of the band whose pixels under its last layer are the
/// layer cache's rows (`cache`, laid out as the band): each row taken from
/// the cache into the band's first row, the layer applied there, then
/// copied into the page.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the screen's width and a band's rows: from 0 to far below 2^31"
)]
pub(super) fn fused_from_cache(
    cache: &[u32],
    t: &mut Target<'_>,
    page: &mut [u32],
    stride: usize,
    layer: &FlatLayer,
    cols: &mut Columns,
) {
    let w = t.stride as usize;
    let row = &mut t.px[..w];
    for (k, cached) in cache.chunks_exact(w).enumerate() {
        copy_pixels(row, cached);
        flat::apply_row(layer, row, t.top + k as i32, &mut cols.flat);
        copy_pixels(&mut page[k * stride..k * stride + w], row);
    }
}

/// The streamed frames' state across frames (see the module
/// documentation).
#[derive(Default)]
pub(super) struct Streams {
    /// The last full-size frame drawn repainted the whole screen.
    prev_whole: bool,
    /// The frame does not hold the last frame shown: it was streamed.
    pub(super) stale: bool,
    /// The two band buffers, one after the other (empty when unused).
    bufs: Buffer,
    /// Rendered frames since the last streamed one (the buffers are freed
    /// after [`layer_cache::IDLE_FRAMES`]).
    idle: u32,
    /// Tests: frames streamed, bands whose last layer was applied while
    /// copying them, and those of them copied from the layer cache.
    #[cfg(test)]
    pub(super) streamed: u32,
    #[cfg(test)]
    pub(super) fused: u64,
    #[cfg(test)]
    pub(super) from_cache: u64,
}

impl Streams {
    /// Whether a frame repainting the whole screen (`whole`) may be
    /// streamed: the previous full-size frame did too (a single whole
    /// repaint, a view's first frame, goes into the frame: the next
    /// frame, likely a small change, would otherwise repaint it whole).
    pub(super) fn may_stream(&self, whole: bool) -> bool {
        whole && self.prev_whole
    }

    /// The two band buffers, `pixels` each, made by the first streamed
    /// frame and kept until unused for a while.
    pub(super) fn buffers(&mut self, pixels: usize) -> [&mut [u32]; 2] {
        self.idle = 0;
        if self.bufs.len() != 2 * pixels {
            self.bufs = Buffer::new(2 * pixels);
        }
        let (a, b) = self.bufs.split_at_mut(pixels);
        [a, b]
    }

    /// A full-size frame was drawn (`whole`: it repainted the whole
    /// screen; `empty`: it changed nothing), `streamed` or into the frame.
    pub(super) fn full_frame(&mut self, whole: bool, empty: bool, streamed: bool) {
        if !empty {
            self.prev_whole = whole;
        }
        if streamed {
            self.stale = true;
            #[cfg(test)]
            {
                self.streamed += 1;
            }
        } else if !empty {
            self.stale = false;
        }
        if !streamed && !self.bufs.is_empty() {
            self.idle += 1;
            if self.idle >= layer_cache::IDLE_FRAMES {
                self.bufs = Buffer::default();
                self.idle = 0;
            }
        }
    }

    /// A half-size frame was shown (P1080-6): not a whole full-size one.
    pub(super) fn half_frame(&mut self) {
        self.prev_whole = false;
        self.stale = false;
    }
}

#[cfg(test)]
mod tests;
