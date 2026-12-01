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
//!   page's content (`same_content`), the surface shows the page under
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

/// The time a step of a page drawn ahead may take, nanoseconds (drawn
/// and written: a quarter of a 60 Hz frame).
const STEP_NS: u64 = 4_000_000;

/// The pages drawn ahead before the camera moves again: two for a view at
/// rest (its moves either way), two more for a view whose content changed
/// meanwhile. A page let go as soon as drawn (a surface whose slot keeps
/// being taken) is not drawn again and again.
const AHEAD_PAGES: u8 = 4;

/// A page the surface holds or uploads.
struct Built {
    id: u64,
    key: u64,
    layout: PageLayout,
    /// Its commands, in page space (what the frames' groups are compared
    /// with).
    content: DisplayList,
    /// When it was last shown or asked for: the surface holding fewer,
    /// the oldest goes first.
    used: u64,
}

/// A page drawn ahead (see [`SoftwareBackend::page_ahead`]): a few rows
/// in each frame that presents nothing.
struct Ahead {
    id: u64,
    key: u64,
    layout: PageLayout,
    content: DisplayList,
    width: i32,
    height: i32,
    /// The next row to draw.
    top: i32,
    /// The rows a step draws.
    rows: i32,
    /// A step's pixels, then the same in RGB565 (allocated with the page,
    /// freed with it).
    chunk: Vec<u32>,
    out: Vec<u16>,
    /// Nanoseconds drawing, and drawing and writing, so far; the steps.
    drawn_ns: u64,
    spent_ns: u64,
    steps: u32,
}

/// The pages' state across frames (see the module documentation).
#[derive(Default)]
pub(super) struct Pages {
    /// The pages the surface holds (at most its slots).
    built: Vec<Built>,
    /// The use counter of `built`.
    clock: u64,
    /// The surface's slots (0 without a page layer).
    slots: usize,
    /// The page being drawn ahead.
    ahead: Option<Box<Ahead>>,
    /// This frame's group continues it.
    ahead_seen: bool,
    /// Pages drawn ahead since the camera last moved over a page
    /// ([`AHEAD_PAGES`]).
    ahead_drawn: u8,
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
        pixels * self.cost_ns() / 1000
    }

    /// A pixel's drawing (as measured) and upload, nanoseconds.
    fn cost_ns(&self) -> u64 {
        if self.drawn_ns == 0 {
            COST_NS
        } else {
            self.drawn_ns + UPLOAD_NS
        }
    }

    /// The page of `key` and `layout` the surface holds, if any.
    fn find(&self, key: u64, layout: PageLayout) -> Option<usize> {
        self.built
            .iter()
            .position(|b| b.key == key && b.layout == layout)
    }

    /// Tells the views the pages ready ([`crate::core::renderer::page_ready`]).
    fn publish(&self) {
        crate::core::renderer::set_pages_ahead(self.slots, self.built.iter().map(|b| b.key));
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the rows a step of a page drawn ahead draws (0: from its
    /// cost, [`STEP_NS`]).
    static STEP_ROWS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// Asks for the next frame, soon (a page drawn ahead goes on in it).
fn want_frame() {
    crate::core::frame_elision::request();
    crate::core::power_saver::wake_in(0);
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
        let asked = crate::core::renderer::take_pages_asked();
        self.pages.ahead_seen = false;
        if layer && allowed {
            self.held_pages();
        } else if self.pages.slots != 0 {
            self.pages.slots = 0;
            self.pages.publish();
        }
        let Some(p) = page
            .filter(|p| layer && allowed && self.effects.is_empty() && p.start == 0 && p.end > 0)
        else {
            return self.page_off(page.is_some(), asked);
        };
        let over =
            |c: &super::ListCmd| (c.src, c.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        // (above the page: the whole frame from the group's first command
        // a page may leave out)
        if list.video_key().is_some() || !list.cmds().iter().all(over) {
            return self.page_off(true, asked);
        }
        self.pages.idle = 0;
        if p.spec.ahead {
            // the camera at rest: a page of the next move, drawn ahead
            self.ahead_frame(p);
            return self.page_off(true, asked);
        }
        let (key, layout) = (p.spec.key, p.spec.layout);
        // the page holds the group's first commands while the frame's
        // group starts with them
        let found = self.pages.find(key, layout);
        let matching = found.filter(|&i| {
            let b = &self.pages.built[i];
            common_prefix(&b.content, p.list) == b.content.cmds().len()
        });
        if let Some(i) = found
            && matching.is_none()
        {
            // (its views changed since: drawn again at rest)
            let b = self.pages.built.remove(i);
            log::info!(
                "Software renderer: page {} no longer shows its views, let go",
                b.id
            );
            self.pages.publish();
        }
        let built = matching.and_then(|i| {
            let b = &self.pages.built[i];
            p.frame_head(b.content.cmds().len())
                .map(|head| (i, b.id, head))
        });
        if let Some((i, id, head)) = built {
            let (x, y) = layout.offset(p.spec.camera, self.width, self.height);
            if !self.surface.show_page(id, x, y) {
                // (still uploading, or its slot taken since)
                if !self.surface.page_held(id) {
                    self.pages.built.remove(i);
                    self.pages.publish();
                }
                return self.page_off(true, asked);
            }
            self.pages.clock += 1;
            self.pages.built[i].used = self.pages.clock;
            // (the camera moved: pages are drawn ahead again at rest)
            self.pages.ahead_drawn = 0;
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
        self.make_page(p);
        self.page_off(true, asked)
    }

    /// Another page for a moving camera (or its content changed): made of
    /// the first commands that held for two frames, when the surface can
    /// take it and the camera moves long enough for the page to be worth
    /// it: half of what is left of the motion at least over it, after its
    /// drawing and its upload (a held key's camera leaves the page's two
    /// screens before: none).
    fn make_page(&mut self, p: &PageFrame<'_>) {
        let (key, layout) = (p.spec.key, p.spec.layout);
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
            if self.surface.upload_page(image) {
                self.keep_page(Built {
                    id,
                    key,
                    layout,
                    content,
                    used: 0,
                });
            }
        }
    }

    /// No page under this frame (`group`: the frame had a camera group;
    /// `asked`: a view asked whether a page is ready).
    fn page_off(&mut self, group: bool, asked: bool) -> usize {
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
        if group || asked {
            self.pages.idle = 0;
        } else if !self.pages.built.is_empty() {
            self.pages.idle += 1;
            if self.pages.idle >= layer_cache::IDLE_FRAMES {
                // (their textures go; the surface keeps the pixels)
                self.pages.built.clear();
                self.pages.head = DisplayList::new();
                self.pages.publish();
            }
        }
        0
    }

    /// The pages the surface no longer holds (another page took their
    /// slot, a core was loaded since) are let go; the views are told the
    /// slots and the pages ready.
    fn held_pages(&mut self) {
        let slots = self.surface.page_slots();
        let before = self.pages.built.len();
        let surface = &mut self.surface;
        self.pages.built.retain(|b| surface.page_held(b.id));
        if slots != self.pages.slots || self.pages.built.len() != before {
            self.pages.slots = slots;
            self.pages.publish();
        }
    }

    /// Keeps `page`, the surface holding it: the one used least recently
    /// goes when the surface holds no more.
    fn keep_page(&mut self, mut page: Built) {
        let pages = &mut self.pages;
        pages.clock += 1;
        page.used = pages.clock;
        while pages.built.len() >= pages.slots.max(1) {
            let Some(oldest) = (0..pages.built.len()).min_by_key(|&i| pages.built[i].used) else {
                break;
            };
            pages.built.remove(oldest);
        }
        pages.built.push(page);
        pages.publish();
    }

    /// A frame whose camera group is at rest ([`PageSpec::ahead`]): its
    /// page, when the surface does not hold it yet, is drawn ahead in
    /// the next frames that present nothing ([`page_ahead`]). Made of the
    /// group's first commands that held for two frames, as during a
    /// motion; at most [`AHEAD_PAGES`] before the camera moves again.
    ///
    /// [`PageSpec::ahead`]: crate::core::renderer::PageSpec::ahead
    /// [`page_ahead`]: Self::page_ahead
    fn ahead_frame(&mut self, p: &PageFrame<'_>) {
        let (key, layout) = (p.spec.key, p.spec.layout);
        if let Some(i) = self.pages.find(key, layout) {
            let b = &self.pages.built[i];
            if common_prefix(&b.content, p.list) == b.content.cmds().len() {
                self.pages.clock += 1;
                self.pages.built[i].used = self.pages.clock;
                return;
            }
            log::info!(
                "Software renderer: page {} no longer shows its views, let go",
                b.id
            );
            self.pages.built.remove(i);
            self.pages.publish();
        }
        if let Some(job) = &self.pages.ahead {
            if job.key == key
                && job.layout == layout
                && common_prefix(&job.content, p.list) == job.content.cmds().len()
            {
                self.pages.ahead_seen = true;
                return;
            }
            self.drop_ahead("its views changed");
        }
        if self.pages.ahead_drawn >= AHEAD_PAGES {
            return;
        }
        let Some(prev) = p.prev else {
            // (the next frame tells which commands hold)
            want_frame();
            return;
        };
        let held = common_prefix(prev, p.list).min(p.limit);
        if held == 0 {
            return;
        }
        if !self.surface.page_free() {
            // (in the cores' DDR3, a slot is free once the core applied
            // the last table: a frame or two)
            if self.pages.slots > 1 {
                want_frame();
            }
            return;
        }
        let (width, height) = layout.size(self.width, self.height);
        if width <= 0 || height <= 0 {
            return;
        }
        self.pages.made += 1;
        self.pages.ahead_drawn += 1;
        let id = self.pages.made;
        let per_row = self.pages.cost_ns() * u64::from(width.unsigned_abs());
        let rows = i32::try_from(STEP_NS / per_row.max(1))
            .unwrap_or(i32::MAX)
            .clamp(1, height);
        #[cfg(test)]
        let rows = match STEP_ROWS.get() {
            0 => rows,
            r => r.clamp(1, height),
        };
        let pixels = usize::try_from(width * rows).unwrap_or(0);
        log::info!(
            "Software renderer: page {id} ({width}x{height}, {held} of {} commands) drawn ahead, {rows} rows a frame",
            p.list.cmds().len()
        );
        self.pages.ahead = Some(Box::new(Ahead {
            id,
            key,
            layout,
            content: p.list.copy_prefix(held),
            width,
            height,
            top: 0,
            rows,
            chunk: vec![0; pixels],
            out: vec![0; pixels],
            drawn_ns: 0,
            spent_ns: 0,
            steps: 0,
        }));
        self.pages.ahead_seen = true;
        want_frame();
    }

    /// [`crate::core::renderer::Backend::page_ahead`]: after a frame
    /// whose camera group is the page drawn ahead, and which presented
    /// nothing (an animation on the screen, `presented`, takes the time),
    /// its next rows are drawn and written to the surface, and the next
    /// frame is asked for until the page is whole. A frame without that
    /// group (the camera moves, a menu opens, another view) drops it.
    pub(super) fn page_ahead(&mut self, presented: bool) {
        if self.pages.ahead.is_none() {
            return;
        }
        if !std::mem::take(&mut self.pages.ahead_seen) {
            self.drop_ahead("the screen no longer rests");
            return;
        }
        want_frame();
        if presented {
            return;
        }
        let Some(mut job) = self.pages.ahead.take() else {
            return;
        };
        let start = std::time::Instant::now();
        let n = job.rows.min(job.height - job.top);
        let pixels = usize::try_from(job.width * n).unwrap_or(0);
        self.render_rows(
            &job.content,
            job.width,
            job.top,
            n,
            &mut job.chunk[..pixels],
            &mut job.out[..pixels],
        );
        let drawn = start.elapsed();
        let written = self.surface.write_page_rows(
            job.id,
            job.width.unsigned_abs(),
            job.height.unsigned_abs(),
            job.top.unsigned_abs(),
            &job.out[..pixels],
        );
        let nanos = |d: std::time::Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        job.drawn_ns += nanos(drawn);
        job.spent_ns += nanos(start.elapsed());
        job.steps += 1;
        job.top += n;
        if !written {
            log::info!(
                "Software renderer: page {} drawn ahead let go: its slot was taken",
                job.id
            );
            return;
        }
        if job.top < job.height {
            self.pages.ahead = Some(job);
            return;
        }
        let area = u64::from(job.width.unsigned_abs()) * u64::from(job.height.unsigned_abs());
        self.pages.drawn_ns = (job.drawn_ns / area.max(1)).max(1);
        log::info!(
            "Software renderer: page {} drawn ahead in {} frames, {} ms of idle time ({} ms drawing)",
            job.id,
            job.steps,
            job.spent_ns / 1_000_000,
            job.drawn_ns / 1_000_000
        );
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::page_made(area, job.spent_ns / 1000);
        let Ahead {
            id,
            key,
            layout,
            content,
            ..
        } = *job;
        self.keep_page(Built {
            id,
            key,
            layout,
            content,
            used: 0,
        });
    }

    /// The page drawn ahead stops (`why`): the surface lets its rows go.
    fn drop_ahead(&mut self, why: &str) {
        if let Some(job) = self.pages.ahead.take() {
            log::info!(
                "Software renderer: page {} drawn ahead dropped at row {} of {}: {why}",
                job.id,
                job.top,
                job.height
            );
            self.surface.drop_page(job.id);
        }
    }

    /// Whether this frame is drawn over a page (the half-size frames'
    /// rule then leaves it at the full size).
    pub(super) fn over_page(&self) -> bool {
        self.pages.active
    }

    /// `content` (a group in page space) drawn over black into a `w` x
    /// `h` page, in chunks of rows by the frame's bands (and the helper
    /// thread), each chunk turned into RGB565 (`rgb565`).
    fn render_page(&mut self, content: &DisplayList, w: i32, h: i32) -> Vec<u16> {
        let pixels = |rows: i32| usize::try_from(w * rows).unwrap_or(0);
        let mut out = vec![0u16; pixels(h)];
        if w <= 0 || h <= 0 {
            return out;
        }
        let chunk_rows = (CHUNK_PIXELS / w).clamp(1, h);
        let mut chunk = vec![0u32; pixels(chunk_rows)];
        let mut top = 0;
        for rows_out in out.chunks_mut(pixels(chunk_rows)) {
            let n = chunk_rows.min(h - top);
            self.render_rows(content, w, top, n, &mut chunk[..pixels(n)], rows_out);
            top += n;
        }
        out
    }

    /// Rows `top..top + n` of a `w` pixels wide page of `content` drawn
    /// over black into `px` by the frame's bands (and the helper thread),
    /// and in RGB565 into `out` (`rgb565`).
    fn render_rows(
        &mut self,
        content: &DisplayList,
        w: i32,
        top: i32,
        n: i32,
        px: &mut [u32],
        out: &mut [u16],
    ) {
        // the page is the bottom layer: opaque, over the core's black,
        // the mip levels built as a full-size frame builds them
        let keep = super::KEEP_ALPHA.replace(false);
        let mips = super::BUILT_MIPS_ONLY.replace(false);
        let area = [Rect::new(0, top, w, n)];
        prepare_list(content, area[0]);
        {
            let job = RenderJob::new(
                content,
                &area,
                &[Base::Draw],
                Bands::rows((px, out), w, top, n, band_rows(w), &self.sources),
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
        super::KEEP_ALPHA.set(keep);
        super::BUILT_MIPS_ONLY.set(mips);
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
#[cfg(test)]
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
#[cfg(any(test, feature = "perf-stats"))]
#[must_use]
pub fn decode565(p: u16) -> u32 {
    let p = u32::from(p);
    let (r, g, b) = ((p >> 11) & 31, (p >> 5) & 63, p & 31);
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

/// `rgb565` as tables: for each of the 16 Bayer thresholds, each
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
/// rows in RGB565 (`rgb565`, through [`LUT`]).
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
/// again. `MISTERSTATION_PERF_PAGE_SLOTS`: the pages it holds at once (4,
/// the menu core of ABI 1.4; 1 before). `inner` without the variable.
#[cfg(feature = "perf-stats")]
#[must_use]
pub fn simulated(inner: Box<dyn super::Surface>) -> Box<dyn super::Surface> {
    match std::env::var("MISTERSTATION_PERF_PAGES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        Some(ms) => {
            let slots = std::env::var("MISTERSTATION_PERF_PAGE_SLOTS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(4)
                .clamp(1, 4);
            log::info!("perf-stats: a page layer simulated, {slots} pages, uploads of {ms} ms");
            Box::new(PageSim {
                inner,
                delay: std::time::Duration::from_millis(ms),
                slots,
                pages: Vec::new(),
                pending: None,
                writing: None,
                placement: None,
                shown: None,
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
    slots: usize,
    /// The pages held, the one used least recently first.
    pages: Vec<PageImage>,
    pending: Option<(PageImage, std::time::Instant)>,
    /// A page drawn ahead, and its rows written so far.
    writing: Option<(PageImage, u32)>,
    /// This frame's page and offset.
    placement: Option<(u64, i32, i32)>,
    /// The page the last frame presented was over.
    shown: Option<u64>,
    composed: Vec<u32>,
}

#[cfg(feature = "perf-stats")]
impl PageSim {
    fn tick(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= self.delay)
            && let Some((page, _)) = self.pending.take()
        {
            self.pages.push(page);
        }
    }

    /// Room for a new page: the one used least recently that is not on
    /// the screen goes when all the slots are taken; false when none can.
    fn make_room(&mut self) -> bool {
        if self.pending.is_some() || self.writing.is_some() {
            return false;
        }
        if self.pages.len() < self.slots {
            return true;
        }
        let shown = self.shown;
        match self.pages.iter().position(|p| Some(p.id) != shown) {
            Some(i) => {
                self.pages.remove(i);
                true
            }
            None => false,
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
        let Some((id, x, y)) = self.placement.take() else {
            self.shown = None;
            self.inner
                .present_rects(frame, width, height, rects, bounds);
            return;
        };
        let Some(page) = self.pages.iter().find(|p| p.id == id) else {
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
        self.shown = Some(id);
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
        self.pending.is_none()
            && self.writing.is_none()
            && (self.pages.len() < self.slots
                || self.pages.iter().any(|p| Some(p.id) != self.shown))
    }

    fn upload_page(&mut self, page: PageImage) -> bool {
        self.tick();
        if !self.make_room() {
            return false;
        }
        self.pending = Some((page, std::time::Instant::now()));
        true
    }

    fn show_page(&mut self, id: u64, x: i32, y: i32) -> bool {
        self.tick();
        let Some(i) = self.pages.iter().position(|p| p.id == id) else {
            return false;
        };
        // (the one used last, at the end)
        let page = self.pages.remove(i);
        self.pages.push(page);
        self.placement = Some((id, x, y));
        true
    }

    fn page_slots(&mut self) -> usize {
        self.slots
    }

    fn page_held(&mut self, id: u64) -> bool {
        self.pages.iter().any(|p| p.id == id)
            || self.pending.as_ref().is_some_and(|(p, _)| p.id == id)
            || self.writing.as_ref().is_some_and(|(p, _)| p.id == id)
    }

    fn write_page_rows(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        top: u32,
        rows: &[u16],
    ) -> bool {
        self.tick();
        let w = width as usize;
        if top == 0 {
            if !self.make_room() {
                return false;
            }
            self.writing = Some((
                PageImage {
                    id,
                    width,
                    height,
                    pixels: vec![0; w * height as usize],
                },
                0,
            ));
        }
        let Some((page, next)) = &mut self.writing else {
            return false;
        };
        let start = top as usize * w;
        if page.id != id || *next != top || start + rows.len() > page.pixels.len() {
            return false;
        }
        page.pixels[start..start + rows.len()].copy_from_slice(rows);
        *next = top + u32::try_from(rows.len() / w.max(1)).unwrap_or(0);
        if *next == height
            && let Some((page, _)) = self.writing.take()
        {
            self.pages.push(page);
        }
        true
    }

    fn drop_page(&mut self, id: u64) {
        self.pages.retain(|p| p.id != id);
        if self.writing.as_ref().is_some_and(|(p, _)| p.id == id) {
            self.writing = None;
        }
    }
}

#[cfg(test)]
mod tests;
