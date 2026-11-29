//! Frames drawn over the page of their camera group (MiSTerStation, not
//! in ES): stage A of the FPGA layered composition
//! (`docs/research/mister-fpga-layered-composition.md`, the owner's
//! decisions "FPGA layered composition" of 2026-11-28).
//!
//! The views mark the commands that move with a camera (the carousel's
//! extras, the views of a slide transition) as the frame's **camera
//! group**, recorded in page space as well (`renderer::pages`). While the
//! camera moves:
//!
//! * **The page.** Once the group's first page-space commands are the
//!   same in two frames in a row (from the first that changes, an image
//!   fading in, a text scrolling, a storyboard, the group stays in
//!   software over the page), they are drawn once, over black, by
//!   the frame's own pixel loops, bands and helper thread, a chunk of rows
//!   at a time, and turned into RGB565 with an ordered dither (the 4x4
//!   Bayer matrix: the error is noise, not bands, and moves with the
//!   picture): the only full-width format that fits under a 1080p UI in
//!   the core's bandwidth. The surface uploads it
//!   ([`super::Surface::upload_page`]: MiSTerStation's menu core, its background
//!   layer, through `/dev/mem`).
//! * **The frames over it.** While the frame's group still draws the
//!   page's content ([`same_content`]), the surface shows the page under
//!   the frame with the camera in whole pixels ([`PageLayout::offset`]),
//!   the group's commands leave the frame, and the rest is drawn over
//!   transparent black keeping each pixel's alpha: the prototype's path
//!   (`background`, `Target::keep`), which the core composes
//!   premultiplied over the layer. Only the UI moves in the dirty
//!   rectangles: the carousel's logos, the help.
//! * **Exact still frames.** A frame without a group (the camera at rest,
//!   the motion's last frame), a page not ready yet, a group whose content
//!   changed: drawn in software as before (half-size while the screen
//!   moves, P1080-6); turning the page on or off repaints the whole
//!   screen (the alpha changes everywhere). Frames over a page are drawn
//!   at the full size: they draw a tenth of the pixels.
//! * **Only where the core can.** The surface ([`super::Surface::page_layer`]:
//!   the menu core's two UI pages, no video playing: a page, the UI and a
//!   video are over the core's 853 MB/s), no screen effect, no menu or
//!   screensaver over the view (`allowed`), no video key in the frame, no
//!   blend reading the destination above the page (it would read a
//!   partial sum).
//!
//! **Free when unused**: without a page layer, one call to the surface per
//! frame and the views open no group. RAM while a page is made: the RGB565
//! page (4 or 8.3 MB at 1080p) until the surface has uploaded it, a chunk
//! of rows (1.5 MB) while it is drawn; nothing allocated per frame over a
//! page (the dropped commands kept for a capture reuse their list).

use super::{
    Bands, Base, DisplayList, RenderJob, SoftwareBackend, band_rows, layer_cache, prepare_list,
};
use crate::core::renderer::pages::{PageFrame, PageLayout, common_prefix};
use crate::core::renderer::{Blend, Rect};

/// An RGB565 page for the surface's layer ([`super::Surface::upload_page`]).
pub struct PageImage {
    /// The page's number (each page made gets a new one).
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height` pixels `RRRRRGGGGGGBBBBB`, top row first.
    pub pixels: Vec<u16>,
}

/// Pixels of a chunk of rows drawn at a time: eight bands.
const CHUNK_PIXELS: i32 = 8 * super::BAND_PIXELS;

/// What a page costs before it shows, nanoseconds a pixel, until one was
/// made ([`Pages::cost`]): a guess at the drawing with the conversion in
/// the bands (40; the DE10-Nano's first measurement, 2026-11-29, gave
/// 150 for carbon's 3840x1080 page with the conversion on one thread
/// after the drawing) and the `/dev/mem` upload of its two bytes (20).
/// The first page made measures the drawing: a board where it costs more
/// makes no other until the motion is long enough.
const COST_NS: u64 = 40 + UPLOAD_NS;
/// The upload's nanoseconds a pixel (two bytes at 98 MB/s), added to the
/// drawing measured.
const UPLOAD_NS: u64 = 20;

/// The page the surface holds or uploads.
struct Built {
    id: u64,
    key: u64,
    layout: PageLayout,
    /// Its commands, in page space (what the frames' groups are compared
    /// with).
    content: DisplayList,
}

/// The pages' state across frames (see the module documentation).
#[derive(Default)]
pub(super) struct Pages {
    built: Option<Built>,
    /// Pages made so far (their numbers).
    made: u64,
    /// The frame is drawn over the page.
    pub(super) active: bool,
    /// The commands of the frame on display the page shows (screen
    /// space), drawn back by a capture; emptied when no page is shown.
    head: DisplayList,
    /// Frames in a row without a group: the page's content (its
    /// textures) is let go after [`layer_cache::IDLE_FRAMES`].
    idle: u32,
    /// Frames shown over pages since the last frame without one (logged
    /// when they stop).
    run: u32,
    /// The last page made: its drawing's nanoseconds a pixel (0 before
    /// one), what a page costs before it can show ([`COST_NS`]).
    drawn_ns: u64,
}

impl Pages {
    /// What a page of `pixels` pixels costs before it shows, in
    /// microseconds: its drawing (as the last page measured) and its
    /// upload.
    fn cost(&self, pixels: u64) -> u64 {
        let ns = if self.drawn_ns == 0 {
            COST_NS
        } else {
            self.drawn_ns + UPLOAD_NS
        };
        pixels * ns / 1000
    }
}

impl SoftwareBackend {
    /// [`crate::core::renderer::Backend::page_head`]: how many of the
    /// first commands of `list` the page shows in this frame (see the
    /// module documentation), else 0.
    pub(super) fn page_head(
        &mut self,
        list: &DisplayList,
        page: Option<&PageFrame<'_>>,
        allowed: bool,
    ) -> usize {
        let layer = self.surface.page_layer();
        crate::core::renderer::set_pages_wanted(layer && allowed);
        let Some(p) = page
            .filter(|p| layer && allowed && self.effects.is_empty() && p.start == 0 && p.end > 0)
        else {
            return self.page_off(page.is_some());
        };
        let over =
            |c: &super::ListCmd| (c.src, c.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        // (above the page: the whole frame from the group's first command
        // a page may leave out)
        if list.video_key().is_some() || !list.cmds().iter().all(over) {
            return self.page_off(true);
        }
        self.pages.idle = 0;
        let (key, layout) = (p.spec.key, p.spec.layout);
        // the page holds the group's first commands while the frame's
        // group starts with them
        let built = self
            .pages
            .built
            .as_ref()
            .filter(|b| b.key == key && b.layout == layout)
            .and_then(|b| {
                let k = b.content.cmds().len();
                (common_prefix(&b.content, p.list) == k)
                    .then(|| p.frame_head(k))
                    .flatten()
                    .map(|head| (b.id, head))
            });
        if let Some((id, head)) = built {
            let (x, y) = layout.offset(p.spec.camera, self.width, self.height);
            if !self.surface.show_page(id, x, y) {
                // (still uploading)
                return self.page_off(true);
            }
            if !self.pages.active {
                log::info!("Software renderer: page {id} shown under the frames");
            }
            self.pages.active = true;
            self.pages.run += 1;
            #[cfg(feature = "perf-stats")]
            crate::core::perf_stats::page_shown(x, y);
            self.pages.head.cmds.clear();
            self.pages.head.verts.clear();
            for (cmd, verts) in list.iter().take(head) {
                self.pages.head.push_cmd(cmd, verts);
            }
            return head;
        }
        // another page (or its content changed): made of the first
        // commands that held for two frames, when the surface can take it
        // and the camera moves long enough for the page to be worth it:
        // half of what is left of the motion at least over it, after its
        // drawing and its upload (a held key's camera leaves the page's
        // two screens before: none)
        let held = p.prev.map_or(0, |q| common_prefix(q, p.list).min(p.limit));
        let (w, h) = layout.size(self.width, self.height);
        let area = u64::from(w.unsigned_abs()) * u64::from(h.unsigned_abs());
        let cost = self.pages.cost(area);
        let worth = u64::from(p.spec.left_ms) * 1000 >= 2 * cost;
        if worth && p.frame_head(held).is_some() && self.surface.page_free() {
            self.pages.made += 1;
            let id = self.pages.made;
            let content = p.list.copy_prefix(held);
            let start = std::time::Instant::now();
            let pixels = self.render_page(&content, w, h);
            let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
            self.pages.drawn_ns = (ns / area.max(1)).max(1);
            log::info!(
                "Software renderer: page {id} ({w}x{h}, {held} of {} commands) drawn in {} ms, {} ms of the motion left",
                p.list.cmds().len(),
                ns / 1_000_000,
                p.spec.left_ms
            );
            let image = PageImage {
                id,
                width: w.unsigned_abs(),
                height: h.unsigned_abs(),
                pixels,
            };
            #[cfg(feature = "perf-stats")]
            crate::core::perf_stats::page_made(area, ns / 1000);
            self.pages.built = self.surface.upload_page(image).then_some(Built {
                id,
                key,
                layout,
                content,
            });
        }
        self.page_off(true)
    }

    /// No page under this frame (`group`: the frame had a camera group).
    fn page_off(&mut self, group: bool) -> usize {
        if self.pages.active {
            log::info!(
                "Software renderer: {} frames over the page, then the whole screen",
                std::mem::take(&mut self.pages.run)
            );
            self.pages.active = false;
        }
        if !self.pages.head.cmds.is_empty() {
            self.pages.head.cmds.clear();
            self.pages.head.verts.clear();
        }
        if group {
            self.pages.idle = 0;
        } else if self.pages.built.is_some() {
            self.pages.idle += 1;
            if self.pages.idle >= layer_cache::IDLE_FRAMES {
                // (its textures go; the surface keeps the pixels)
                self.pages.built = None;
                self.pages.head = DisplayList::new();
            }
        }
        0
    }

    /// Whether this frame is drawn over a page (the half-size frames'
    /// rule then leaves it at the full size).
    pub(super) fn over_page(&self) -> bool {
        self.pages.active
    }

    /// `content` (a group in page space) drawn over black into a `w` x
    /// `h` page, in chunks of rows by the frame's bands (and the helper
    /// thread), each chunk turned into RGB565 ([`rgb565`]).
    fn render_page(&mut self, content: &DisplayList, w: i32, h: i32) -> Vec<u16> {
        let pixels = |rows: i32| usize::try_from(w * rows).unwrap_or(0);
        let mut out = vec![0u16; pixels(h)];
        if w <= 0 || h <= 0 {
            return out;
        }
        let chunk_rows = (CHUNK_PIXELS / w).clamp(1, h);
        let mut chunk = vec![0u32; pixels(chunk_rows)];
        let mut out_rest: &mut [u16] = &mut out;
        // the page is the bottom layer: opaque, over the core's black,
        // the mip levels built as a full-size frame builds them
        let keep = super::KEEP_ALPHA.replace(false);
        let mips = super::BUILT_MIPS_ONLY.replace(false);
        prepare_list(content, Rect::new(0, 0, w, h));
        let rows = band_rows(w);
        let mut top = 0;
        while top < h {
            let n = chunk_rows.min(h - top);
            let area = [Rect::new(0, top, w, n)];
            let px = &mut chunk[..pixels(n)];
            let (rows_out, rest) = std::mem::take(&mut out_rest).split_at_mut(pixels(n));
            out_rest = rest;
            {
                let job = RenderJob::new(
                    content,
                    &area,
                    &[Base::Draw],
                    Bands::rows((px, rows_out), w, top, n, rows, &self.sources),
                );
                if self.helper.is_none() && !self.no_helper {
                    self.helper = super::Helper::spawn();
                    self.no_helper = self.helper.is_none();
                }
                match &mut self.helper {
                    Some(helper) => helper.run(&job, &mut self.cols),
                    None => job.run(&mut self.cols),
                }
            }
            top += n;
        }
        super::KEEP_ALPHA.set(keep);
        super::BUILT_MIPS_ONLY.set(mips);
        out
    }

    /// Before the frame on display is read back (`shown`: its list): when
    /// it was drawn over a page, the whole frame with the page's commands
    /// is drawn into the full-size frame (not shown), and the next frame
    /// repaints everything. False otherwise.
    pub(super) fn page_for_capture(&mut self, shown: &DisplayList) -> bool {
        if !self.pages.active {
            return false;
        }
        let mut full = self.pages.head.copy();
        for (cmd, verts) in shown.iter() {
            full.push_cmd(cmd, verts);
        }
        full.frame_border = shown.frame_border;
        self.draw_for_capture(&full);
        true
    }
}

/// The 4x4 Bayer matrix (0 to 15).
const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// `0xAARRGGBB` at page pixel (`x`, `y`) in RGB565, dithered: each channel
/// `c` becomes `(c * max + t) / 255` (`max` 31 or 63), `t` the Bayer
/// threshold `(2b + 1) * 255 / 32` (7 to 247), so that the levels the core
/// decodes (`v << 3 | v >> 2`, `v << 2 | v >> 4`: `v * 255 / max` to
/// rounding) average to `c` over the matrix.
#[inline]
#[must_use]
pub fn rgb565(pixel: u32, x: i32, y: i32) -> u16 {
    let threshold =
        (2 * BAYER[(y & 3).unsigned_abs() as usize][(x & 3).unsigned_abs() as usize] + 1) * 255
            / 32;
    let [blue, green, red, _] = pixel.to_le_bytes();
    let level = |c: u8, max: u32| (u32::from(c) * max + threshold) / 255;
    u16::try_from(level(red, 31) << 11 | level(green, 63) << 5 | level(blue, 31))
        .unwrap_or(u16::MAX)
}

/// The color the core shows for an RGB565 pixel (the ABI's decoding).
#[must_use]
pub fn decode565(p: u16) -> u32 {
    let p = u32::from(p);
    let (r, g, b) = ((p >> 11) & 31, (p >> 5) & 63, p & 31);
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

/// [`rgb565`] as tables: for each of the 16 Bayer thresholds, each
/// 8-bit value's red, green and blue bits in place (24 KB, built at
/// compile time).
static LUT: [[[u16; 256]; 3]; 16] = lut();

#[allow(clippy::large_stack_arrays)] // (evaluated at compile time only)
const fn lut() -> [[[u16; 256]; 3]; 16] {
    let mut t = [[[0u16; 256]; 3]; 16];
    let mut phase = 0;
    while phase < 16 {
        let threshold = (2 * BAYER[phase / 4][phase % 4] + 1) * 255 / 32;
        let mut c = 0;
        while c < 256 {
            #[allow(clippy::cast_possible_truncation)] // (5 and 6 bits)
            {
                t[phase][0][c] = (((c as u32 * 31 + threshold) / 255) << 11) as u16;
                t[phase][1][c] = (((c as u32 * 63 + threshold) / 255) << 5) as u16;
                t[phase][2][c] = ((c as u32 * 31 + threshold) / 255) as u16;
            }
            c += 1;
        }
        phase += 1;
    }
    t
}

/// Rows `top..` of a page (`px`, `w` pixels a row) into `out`, the same
/// rows in RGB565 ([`rgb565`], through [`LUT`]).
pub(super) fn to_rgb565(px: &[u32], w: i32, top: i32, out: &mut [u16]) {
    let w = usize::try_from(w.max(1)).unwrap_or(1);
    for (y, (row, dst)) in px.chunks_exact(w).zip(out.chunks_exact_mut(w)).enumerate() {
        let phase_y = (usize::try_from(top).unwrap_or(0) + y) % 4 * 4;
        // (the four thresholds of the row, in turn along it)
        let lut = [
            &LUT[phase_y],
            &LUT[phase_y + 1],
            &LUT[phase_y + 2],
            &LUT[phase_y + 3],
        ];
        let (pixels, rest) = row.as_chunks::<4>();
        let (outs, out_rest) = dst.as_chunks_mut::<4>();
        for (p, d) in pixels.iter().zip(outs) {
            for k in 0..4 {
                let [blue, green, red, _] = p[k].to_le_bytes();
                let l = lut[k];
                d[k] = l[0][usize::from(red)] | l[1][usize::from(green)] | l[2][usize::from(blue)];
            }
        }
        for (k, (&p, d)) in rest.iter().zip(out_rest).enumerate() {
            let [blue, green, red, _] = p.to_le_bytes();
            let l = lut[k];
            *d = l[0][usize::from(red)] | l[1][usize::from(green)] | l[2][usize::from(blue)];
        }
    }
}

/// The measurement harness (feature `perf-stats`): a page layer simulated
/// on the PC for the layer census (`tools/layer-census`), when
/// `MISTERSTATION_PERF_PAGES` gives an upload's time in milliseconds (85:
/// the menu core's `/dev/mem` copy of a 3840x1080 page). The surface
/// shows the frames composed over the page with the core's formula; a
/// frame where only the page moved (nothing presented) is not shown
/// again. `inner` without the variable.
#[cfg(feature = "perf-stats")]
#[must_use]
pub fn simulated(inner: Box<dyn super::Surface>) -> Box<dyn super::Surface> {
    match std::env::var("MISTERSTATION_PERF_PAGES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        Some(ms) => {
            log::info!("perf-stats: a page layer simulated, uploads of {ms} ms");
            Box::new(PageSim {
                inner,
                delay: std::time::Duration::from_millis(ms),
                page: None,
                pending: None,
                placement: None,
                shown: false,
                composed: Vec::new(),
            })
        }
        None => inner,
    }
}

#[cfg(feature = "perf-stats")]
struct PageSim {
    inner: Box<dyn super::Surface>,
    delay: std::time::Duration,
    page: Option<PageImage>,
    pending: Option<(PageImage, std::time::Instant)>,
    /// This frame's page offset.
    placement: Option<(i32, i32)>,
    /// The last frame presented was over the page.
    shown: bool,
    composed: Vec<u32>,
}

#[cfg(feature = "perf-stats")]
impl PageSim {
    fn tick(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= self.delay)
        {
            self.page = self.pending.take().map(|(p, _)| p);
        }
    }
}

#[cfg(feature = "perf-stats")]
impl super::Surface for PageSim {
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
        self.present_rects(frame, width, height, &[dirty], dirty);
    }

    fn present_rects(
        &mut self,
        frame: &[u32],
        width: i32,
        height: i32,
        rects: &[Rect],
        bounds: Rect,
    ) {
        let Some((x, y)) = self.placement.take() else {
            self.shown = false;
            self.inner
                .present_rects(frame, width, height, rects, bounds);
            return;
        };
        let Some(page) = &self.page else {
            return;
        };
        // the core's blend of the premultiplied UI over the page
        self.composed.resize(frame.len(), 0);
        let (w, pw) = (width.max(1) as usize, page.width as usize);
        for (i, (o, &ui)) in self.composed.iter_mut().zip(frame).enumerate() {
            let (sx, sy) = (i % w + x as usize, i / w + y as usize);
            let bg = decode565(page.pixels[sy * pw + sx]);
            let a = ui >> 24;
            let a9 = a + (a >> 7);
            let mut out = 0xFF00_0000;
            for shift in [16, 8, 0] {
                let (s, d) = ((ui >> shift) & 0xFF, (bg >> shift) & 0xFF);
                out |= ((s * 256 + d * (256 - a9) + 128) >> 8).min(255) << shift;
            }
            *o = out;
        }
        self.shown = true;
        let screen = Rect::new(0, 0, width, height);
        self.inner.present(&self.composed, width, height, screen);
    }

    fn set_screen_effects(
        &mut self,
        effects: &[crate::core::renderer::effects::ScreenEffectRegion],
    ) -> bool {
        self.inner.set_screen_effects(effects)
    }

    fn synced(&self) -> bool {
        self.inner.synced()
    }

    fn page_layer(&self) -> bool {
        true
    }

    fn page_free(&mut self) -> bool {
        self.tick();
        self.pending.is_none() && !self.shown
    }

    fn upload_page(&mut self, page: PageImage) -> bool {
        self.page = None;
        self.pending = Some((page, std::time::Instant::now()));
        true
    }

    fn show_page(&mut self, id: u64, x: i32, y: i32) -> bool {
        self.tick();
        let ok = self.page.as_ref().is_some_and(|p| p.id == id);
        if ok {
            self.placement = Some((x, y));
        }
        ok
    }
}

#[cfg(test)]
mod tests;
