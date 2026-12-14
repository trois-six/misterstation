//! CPU rasterizer backend, for the DE10-Nano and boards without a GPU.
//!
//! ES repaints the whole screen every frame, which a Cortex-A9 can't afford.
//! Each frame's display list is compared with the previous one, command by
//! command: only the screen areas covered by the commands that differ (a
//! few rectangles, see [`DirtyRects`]) are cleared and replayed. A static
//! menu costs nothing; a moving cursor costs the rows it touches; images
//! fading in at both ends of a menu cost their own pixels, not the menu
//! between them. The previous frame's list is the
//! renderer's (handed to [`Backend::render_list`] with the new one): nothing
//! is copied, and the comparison reads both vertex arenas in place.
//!
//! Axis-aligned textured quads (every image, glyph and rectangle ES draws
//! unless rotated) take a fixed-point fast path; anything else goes through a
//! generic affine triangle rasterizer.

use super::effects::{self, ScreenEffectRegion};
use super::{
    AlphaRuns, Backend, BackgroundQuad, Blend, DisplayList, DrawCmd, FrameBorder, HalfPlace,
    Halved, ListCmd, PageFrame, Pixels, Primitive, Rect, Swap, TextureType, Vertex, VideoKey,
};
use crate::core::math;
#[cfg(test)]
use crate::core::math::Vec2;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

mod appended;
mod background;
pub mod blocks;
mod box_cache;
mod box_filter;
mod flat;
mod gradient;
mod half;
mod ladder;
mod layer_cache;
mod linear;
mod motion_mips;
pub mod page;
mod raster;
mod simd;
mod source_cache;
pub mod sprite;
mod stream;
mod triangle;
#[cfg(feature = "perf-stats")]
use crate::core::perf_stats::{self, Timer};
use box_cache::BoxCache;
use layer_cache::{LayerCache, Pieces};
pub use simd::copy_pixels;
pub(crate) use simd::copy_to_device;
use source_cache::SourceCache;
pub use stream::BandPage;

#[cfg(feature = "perf-stats")]
thread_local! {
    /// The measurement harness's timers (feature `perf-stats`): the pixel
    /// loop the last quad drawn took, read by [`repaint`] after each command.
    static DRAW_PATH: std::cell::Cell<Timer> = const { std::cell::Cell::new(Timer::General) };
}

/// Records the pixel loop a quad takes (feature `perf-stats`).
#[cfg(feature = "perf-stats")]
fn note_path(t: Timer) {
    DRAW_PATH.set(t);
}

/// Starts a timer when the harness's timers are on.
#[cfg(feature = "perf-stats")]
fn timer_start() -> Option<u64> {
    perf_stats::timing().then(perf_stats::now_ns)
}

/// Ends a timer started by [`timer_start`].
#[cfg(feature = "perf-stats")]
fn timer_end(start: Option<u64>, t: Timer) {
    if let Some(s) = start {
        perf_stats::add_time(t, perf_stats::now_ns().saturating_sub(s));
    }
}

/// Where finished frames go: a framebuffer device, a window, a test buffer.
pub trait Surface {
    /// `frame` is `width * height` pixels of `0xFFRRGGBB`; only `dirty`
    /// changed since the previous call (unless it's the first).
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect);

    /// Presents a frame in which only `rects` (disjoint, `bounds` being
    /// their bounding box) changed. The pixels between them are unchanged:
    /// by default the whole `bounds` is presented; a surface copying the
    /// frame itself (the framebuffer) copies only the rectangles.
    fn present_rects(
        &mut self,
        frame: &[u32],
        width: i32,
        height: i32,
        rects: &[Rect],
        bounds: Rect,
    ) {
        let _ = rects;
        self.present(frame, width, height, bounds);
    }

    /// The page the bands of the next frame, `width` x `height` and
    /// changing `rects`, can be copied into as they are drawn, by the
    /// threads drawing them (MiSTer's two UI pages, when the core no
    /// longer reads the hidden one, see `stream`); shown by
    /// [`band_page_done`](Self::band_page_done) once the frame is in it.
    /// `None` (the default): the frame is presented after it is drawn.
    fn band_page(&mut self, width: i32, height: i32, rects: &[Rect]) -> Option<BandPage<'_>> {
        let _ = (width, height, rects);
        None
    }

    /// The frame changing `rects` that [`band_page`](Self::band_page)
    /// gave the page for is in it: shown as
    /// [`present_rects`](Self::present_rects) shows a frame.
    fn band_page_done(&mut self, rects: &[Rect]) {
        let _ = rects;
    }

    /// The screen effects to fold into the next presents (batocera
    /// themes' `screenshader` elements). Returns true when the surface
    /// applies them itself while copying the frame (the framebuffer's
    /// per-row copy); false lets the backend apply them to a copy of the
    /// dirty area.
    fn set_screen_effects(&mut self, _effects: &[ScreenEffectRegion]) -> bool {
        false
    }

    /// After a frame that changed nothing: waits for the next vertical
    /// blank when the surface paces its frames on them (MiSTer's menu core
    /// with two pages), returning true; false (nothing waited) otherwise.
    /// See [`Backend::wait_refresh`](crate::core::renderer::Backend::wait_refresh).
    fn wait_refresh(&mut self) -> bool {
        false
    }

    /// Whether the last [`present`](Self::present) waited for the vertical
    /// blank (a framebuffer with `FBIO_WAITFORVSYNC`); windows don't.
    fn synced(&self) -> bool {
        false
    }

    /// Whether the surface can show a frame of half the screen's size
    /// scaled 2x now ([`present_half`](Self::present_half)): MiSTer's menu
    /// core (P1080-6, see `half`).
    fn half_frames(&self) -> bool {
        false
    }

    /// Whether the surface can show a half-size frame inside a frame of
    /// one color at the full size ([`present_half`](Self::present_half)'s
    /// `border`), or scaled into a window inside it (its `window`), now:
    /// the screen is the whole output (MiSTer's menu core shows the
    /// picture in a window and the color around it).
    fn half_border(&self) -> bool {
        false
    }

    /// Shows `frame`, `width` x `height` pixels, as `place` says
    /// ([`HalfPlace`]): scaled 2x along the axes `place.halved` names, half
    /// the screen's size along them, or, with a `border`
    /// ([`half_border`](Self::half_border)), half the screen inside it (for
    /// [`Halved::Both`], `width * 2` and `height * 2` pixels right of the
    /// border's `left` and below its `top`), the border's pixels around
    /// that window in its color, at the full size; with a `window` (the
    /// screen margin's inside, `border` around it), the frame (half the
    /// layout screen along those axes) scaled into the window. Only
    /// `rects` changed since the last call when no other present came
    /// between (and `place` did not change). Returns false when it was not
    /// shown (the frame is then drawn and presented at the full size).
    fn present_half(
        &mut self,
        frame: &[u32],
        width: i32,
        height: i32,
        rects: &[Rect],
        place: HalfPlace,
    ) -> bool {
        let _ = (frame, width, height, rects, place);
        false
    }

    /// Whether the surface has a rasterizer that draws half-size motion
    /// frames from their quads now (MiSTer's menu core with its
    /// rasterizer, see `raster`): asked once per motion frame.
    fn raster_frames(&mut self) -> bool {
        false
    }

    /// Whether that rasterizer draws turned textured triangles too (the
    /// core's AFFINE op, phase P3): asked with [`raster_frames`](Self::raster_frames).
    fn raster_turned(&mut self) -> bool {
        false
    }

    /// The texture `key` if it is resident in the rasterizer's memory
    /// (nothing uploaded).
    fn raster_lookup(
        &mut self,
        key: crate::core::renderer::raster::RasterKey,
    ) -> Option<crate::core::renderer::raster::RasterTexture> {
        let _ = key;
        None
    }

    /// The texture `key` (its `texels`) resident in the rasterizer's
    /// memory, uploaded if it is not; `None` when it cannot be now (the
    /// frame is then drawn by the CPU).
    fn raster_texture(
        &mut self,
        key: crate::core::renderer::raster::RasterKey,
        texels: crate::core::renderer::raster::RasterTexels<'_>,
    ) -> Option<crate::core::renderer::raster::RasterTexture> {
        let _ = (key, texels);
        None
    }

    /// The part of the next frame the rasterizer draws (`size`, shown as
    /// `place`) that the page it goes into misses, given the part
    /// `changed` since the frame it drew last (`None`: all of it): `None`
    /// when the whole frame is drawn (by default; the page holds another
    /// picture). [`present_half_raster`](Self::present_half_raster) then
    /// takes a frame of that part alone (its `area`).
    fn raster_area(
        &mut self,
        changed: Option<Rect>,
        size: (i32, i32),
        place: HalfPlace,
    ) -> Option<Rect> {
        let _ = (changed, size, place);
        None
    }

    /// Has the rasterizer draw `frame` and shows it as
    /// [`present_half`](Self::present_half) shows a half-size frame
    /// (`place`). False when it was not drawn or not shown (the CPU then
    /// draws the frame).
    fn present_half_raster(
        &mut self,
        frame: &crate::core::renderer::raster::RasterFrame<'_>,
        place: HalfPlace,
    ) -> bool {
        let _ = (frame, place);
        false
    }

    /// The frame the rasterizer drew last ([`present_half_raster`](Self::present_half_raster)),
    /// shown now if it is not yet: a frame of the motion that changes
    /// nothing comes next, and draws nothing. Nothing to do without a
    /// rasterizer, or when its frames are shown as soon as they are drawn.
    fn raster_shown(&mut self) {}

    /// The own time of the last frame presented (from the end of the frame
    /// before it, the wait for the display left out) and the refresh
    /// period, as the frame pacing measured them (MiSTer's menu core,
    /// P1080-5), once: `None` when no frame was measured since the last
    /// call, or the surface does not pace its frames. The quality of the
    /// frames while the screen moves follows it (`ladder`).
    fn frame_time(&mut self) -> Option<(std::time::Duration, std::time::Duration)> {
        None
    }

    /// Whether the surface can show a frame's bottom image in a layer
    /// under the frame now (MiSTer's menu core, see `background`): asked
    /// first, once per frame.
    fn background_layer(&self) -> bool {
        false
    }

    /// Shows `quad` in the layer under this frame (the frame, drawn
    /// without it, keeps each pixel's alpha). False when it cannot yet
    /// (its picture is being prepared, or not, without `upload`): the
    /// frame keeps it.
    fn show_background(&mut self, quad: &BackgroundQuad<'_>, upload: bool) -> bool {
        let _ = (quad, upload);
        false
    }

    /// Makes the picture of `quad` for later frames without showing it (a
    /// tiled background while the screen rests). Nothing by default.
    fn prepare_background(&mut self, quad: &BackgroundQuad<'_>) {
        let _ = quad;
    }

    /// Shows two large pictures in two layers under this frame, `lower`
    /// then `upper` over it (MiSTer's menu core from ABI 1.7: a cross-fade
    /// or a slide, see `background`); the frame, drawn without them, keeps
    /// each pixel's alpha. False when it cannot: their pictures were not
    /// uploaded ahead (none is uploaded for this). None by default.
    fn show_pair(&mut self, lower: &BackgroundQuad<'_>, upper: &BackgroundQuad<'_>) -> bool {
        let _ = (lower, upper);
        false
    }

    /// The bottom image of a frame at rest (`None`: none the layer could
    /// show): the pictures named ahead are uploaded once a frame at rest
    /// draws one of them (MiSTer's menu core). Nothing by default.
    fn picture_at_rest(&mut self, quad: Option<&BackgroundQuad<'_>>) {
        let _ = quad;
    }

    /// A frame of a motion is drawn: what uploads ahead waits for the
    /// screen to be still (MiSTer's menu core). Nothing by default.
    fn picture_motion(&mut self) {}

    /// Whether the surface can show the page of a camera group under the
    /// frame now (MiSTer's menu core, see `page`): asked first, once per
    /// frame.
    fn page_layer(&self) -> bool {
        false
    }

    /// Whether the surface can take a new page now
    /// ([`upload_page`](Self::upload_page)): no upload running, and its
    /// buffer no longer shown.
    fn page_free(&mut self) -> bool {
        false
    }

    /// The pixels of the pages it takes now: RGB565 shown at whole
    /// pixels, or (MiSTer's menu core from ABI 1.5) XRGB8888 shown at
    /// fractions of a pixel. A page of another format is refused.
    fn page_format(&mut self) -> page::PageFormat {
        page::PageFormat::Rgb565
    }

    /// Takes `page` to show it later ([`show_page`](Self::show_page)),
    /// in place of the one it held; false when it cannot.
    fn upload_page(&mut self, page: page::PageImage) -> bool {
        let _ = page;
        false
    }

    /// Shows page `id` under this frame, the screen's corner at (`x`,
    /// `y`) of it, in 16.16 fixed point (a fraction only for an XRGB8888
    /// page; the frame, drawn without the page's commands, keeps each
    /// pixel's alpha). False when the page is not ready (its upload
    /// runs).
    fn show_page(&mut self, id: u64, x: i32, y: i32) -> bool {
        let _ = (id, x, y);
        false
    }

    /// How many pages the surface holds at once (0: none).
    fn page_slots(&mut self) -> usize {
        0
    }

    /// Whether page `id` is held (or on its way there): false once
    /// another page took its place.
    fn page_held(&mut self, id: u64) -> bool {
        let _ = id;
        false
    }

    /// Takes rows `top..` of page `id` (`width` x `height`, `rows` whole
    /// rows in its format), drawn ahead a few at a time; the first rows
    /// (`top` 0) take a place for it, and the page shows once its last
    /// rows are written. False when it cannot: the page is dropped.
    fn write_page_rows(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        top: u32,
        rows: page::PageRows<'_>,
    ) -> bool {
        let _ = (id, width, height, top, rows);
        false
    }

    /// Lets page `id` go (a page drawn ahead and left unfinished).
    fn drop_page(&mut self, id: u64) {
        let _ = id;
    }

    /// Where a sprite layer under the UI shows sprites now (MiSTer's menu
    /// core from ABI 1.6, see `sprite`): asked once per frame. `None`
    /// (the default): no sprite layer.
    fn sprite_window(&mut self) -> Option<crate::app::mister::compositor::SpriteWindow> {
        None
    }

    /// Takes `source` to show it later as sprites; false when it cannot.
    fn upload_sprite_source(&mut self, source: &sprite::SpriteSource) -> bool {
        let _ = source;
        false
    }

    /// Whether source `id` is held: false once another one took its
    /// place.
    fn sprite_source_held(&mut self, id: u64) -> bool {
        let _ = id;
        false
    }

    /// Lets source `id` go.
    fn drop_sprite_source(&mut self, id: u64) {
        let _ = id;
    }

    /// Shows `sprites` (each its source's number and the core's
    /// descriptor, by increasing `dst_x`) under this frame, which is drawn
    /// without them keeping each pixel's alpha. False when they cannot be
    /// shown: the frame then draws them.
    fn show_sprites(
        &mut self,
        sprites: &[(u64, crate::app::mister::compositor::abi::Sprite)],
    ) -> bool {
        let _ = sprites;
        false
    }
}

pub struct SoftwareBackend {
    width: i32,
    height: i32,
    frame: Vec<u32>,
    surface: Box<dyn Surface>,
    /// Screen effects of the current frame (empty for RetroPie themes).
    effects: Vec<ScreenEffectRegion>,
    /// Area to repaint because the effects changed.
    effects_dirty: Rect,
    /// The surface applies the effects itself.
    surface_fuses: bool,
    /// The frame with the effects applied, for surfaces that don't fuse
    /// them (allocated only while effects are active).
    scratch: Vec<u32>,
    /// What the last [`Backend::render_list`] did.
    last_swap: Swap,
    /// Texel columns of the quad being drawn (see [`Columns`]): at most a
    /// screen row of `u32`s, reused from quad to quad.
    cols: Columns,
    /// The thread drawing half of the large repaints ([`Helper`]): started
    /// by the first one, `None` before (or if it could not start).
    helper: Option<Helper>,
    /// The helper could not be started: frames are drawn by one thread.
    no_helper: bool,
    /// The layers under an animation, kept while it runs.
    layers: LayerCache,
    /// The sources of the turned images drawn again from frame to frame.
    sources: SourceCache,
    /// Frames drawn (the prepare pass's frame numbers).
    frames: u64,
    /// MiSTer's FPGA compositor ([`VideoKey`]): the dirty part of the
    /// key drawn with the quad in white at the frame's coordinates (see
    /// [`rasterize_area_into`]), and the quad's recolored vertices (empty
    /// until a key is drawn; then reused frame to frame).
    key_scratch: Vec<u32>,
    key_verts: Vec<Vertex>,
    /// Rendered frames in a row without a key: the two buffers above are
    /// freed after [`layer_cache::IDLE_FRAMES`] of them, as the layer
    /// cache (up to 8 MB at 1920x1080 once a full-screen video was shown).
    key_idle: u32,
    /// `frame` holds the previous display list (the `prev` of the next
    /// [`Backend::render_list`]) drawn at full size: what the dirty
    /// rectangles, and the parts drawn over the frame ([`appended`]),
    /// rely on. Set by every frame drawn at full size; a half-size motion
    /// frame shown in its place clears it, and the next frame drawn at
    /// full size is then repainted whole (the motion's rule still sees the
    /// real changes).
    frame_is_prev: bool,
    /// Full-screen motion drawn at half the size (MiSTer's menu core).
    motion: half::Motion,
    /// Whole-screen frames streamed to the display's page (`stream`).
    stream: stream::Streams,
    /// The bottom image shown by the FPGA under the frame (MiSTer's menu
    /// core).
    bg: background::Background,
    /// The page of the frame's camera group shown by the FPGA under the
    /// frame (MiSTer's menu core).
    pages: page::Pages,
    /// The elements shown by the FPGA's sprite layer under the frame
    /// (MiSTer's menu core, ABI 1.6).
    sprites: sprite::Sprites,
    /// Tests: the band height and the repaint size drawn by two threads.
    #[cfg(test)]
    test_bands: Option<(i32, u64)>,
    /// Tests: the parts drawn over the frame ([`appended`]), and the
    /// frames that skipped the split as too small.
    #[cfg(test)]
    test_over: u64,
    #[cfg(test)]
    test_small: u64,
}

impl SoftwareBackend {
    pub fn new(width: i32, height: i32, surface: Box<dyn Surface>) -> Self {
        Self {
            width,
            height,
            frame: vec![0xFF00_0000; (width * height) as usize],
            surface,
            effects: Vec::new(),
            effects_dirty: Rect::default(),
            surface_fuses: false,
            scratch: Vec::new(),
            last_swap: Swap::Unchanged,
            cols: Columns::default(),
            helper: None,
            no_helper: false,
            layers: LayerCache::default(),
            sources: SourceCache::default(),
            frames: 0,
            key_scratch: Vec::new(),
            key_verts: Vec::new(),
            key_idle: 0,
            // (black: the empty list drawn)
            frame_is_prev: true,
            motion: half::Motion::default(),
            stream: stream::Streams::default(),
            bg: background::Background::default(),
            pages: page::Pages::default(),
            sprites: sprite::Sprites::default(),
            #[cfg(test)]
            test_bands: None,
            #[cfg(test)]
            test_over: 0,
            #[cfg(test)]
            test_small: 0,
        }
    }

    #[cfg(test)]
    pub fn frame(&self) -> &[u32] {
        &self.frame
    }
}

impl Backend for SoftwareBackend {
    /// The CPU renderer has no driver: the graphics API only.
    fn driver_information(&mut self) -> Vec<(String, String)> {
        vec![("GRAPHICS API".to_owned(), "SOFTWARE".to_owned())]
    }

    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        #[cfg(feature = "perf-stats")]
        let frame_start = timer_start();
        // MiSTer's menu core: drawn without its bottom image, over the
        // FPGA's layer (a switch either way repaints everything)
        let force = self.background_frame() || force;
        let screen = Rect::new(0, 0, self.width, self.height);
        let mut dirty = DirtyRects::default();
        self.sources.frame();
        let mut prefix = if force {
            dirty.add(screen);
            None
        } else {
            #[cfg(feature = "perf-stats")]
            let t = timer_start();
            let prefix = diff_rects(prev, list, screen, &mut dirty);
            #[cfg(feature = "perf-stats")]
            timer_end(t, Timer::Diff);
            Some(prefix)
        };
        if !self.effects_dirty.is_empty() {
            dirty.add(self.effects_dirty.intersect(&screen));
            self.effects_dirty = Rect::default();
        }
        // MiSTer: a video key that appears, moves, goes or changes its
        // color changes the alpha of its area
        let key = list.video_key_area();
        if key != prev.video_key_area() {
            for (area, _) in [key, prev.video_key_area()].into_iter().flatten() {
                dirty.add(area.intersect(&screen));
            }
        }
        self.last_swap = Swap::Unchanged;
        // what the frame changes (before a stale frame's whole repaint),
        // for the streamed frames' rule (`stream`); the layer cache keeps
        // the real common prefix even when the frame is repainted whole:
        // its pixels hold what the first commands draw whatever the frame
        // holds
        let whole = dirty.rects() == [screen];
        let empty = dirty.is_empty();
        let cache_prefix = prefix;
        // MiSTer's menu core: full-screen motion is drawn at the rung of the
        // quality ladder (P1080-6, Q1, Q2, see `half` and `ladder`); a
        // half-size frame shown leaves the frame stale (nothing left to draw
        // here), and the full-size frame after it (the one that ends the
        // motion) is a whole repaint, as after frames with nearest texels
        let motion = self.motion_frame(list, prev, &mut dirty, force);
        let half = motion == half::MotionFrame::Half;
        // (what the views' videos are converted for; a capture's repaint
        // is not a frame shown)
        if !self.motion.capturing {
            crate::core::renderer::set_frame_halved(half.then_some(self.motion.drawn));
        }
        // the frame does not hold `prev` (a frame drawn elsewhere was
        // shown: a half-size motion frame; or not exactly: nearest texels):
        // nothing can be kept, nothing drawn over it, the frame is repainted
        // whole below (after the motion's rule, which measures the real
        // changes)
        let stale = !self.frame_is_prev;
        if half {
            self.frame_is_prev = false;
            self.stream.half_frame();
        } else if stale && self.stream.stale && empty {
            // nothing changed since a streamed frame: the page holds it,
            // the frame stays stale until something changes
        } else {
            self.frame_is_prev = true;
            if stale {
                dirty = DirtyRects::default();
                dirty.add(screen);
                prefix = None;
            }
        }
        // the pieces drawn: the dirty rectangles, cut where only commands
        // appended past the common prefix draw (drawn over the frame, see
        // `appended`; the frame's alpha byte is the key's: only while the
        // key keeps its area) and where the layer cache holds part of them.
        // Free when nothing is appended past the prefix or the repaint is
        // small. (`prefix` is `None` when the frame does not hold `prev`.)
        let mut split = appended::Split::default();
        let pixels: u64 = dirty.rects().iter().map(area).sum();
        let dirty_pixels = pixels;
        let appending = prefix.filter(|&p| list.cmds().len() > p && key == prev.video_key_area());
        let over = appending.filter(|_| appended::worth(pixels));
        #[cfg(test)]
        {
            self.test_small += u64::from(appending.is_some() && over.is_none() && pixels > 0);
        }
        let replayed = match over {
            Some(p) if !dirty.is_empty() => {
                appended::split(prev, p, dirty.rects(), &mut split);
                split.rest()
            }
            _ => dirty.rects(),
        };
        let mut pieces = Pieces::default();
        let cache = self
            .layers
            .plan(list, cache_prefix, replayed, &mut pieces, self.frame.len());
        if let Some(p) = over {
            for &r in split.over() {
                pieces.push_over(r, p);
            }
            #[cfg(test)]
            {
                self.test_over += split.over().len() as u64;
            }
        }
        let mut streamed = false;
        if !dirty.is_empty() {
            self.frames += 1;
            for &area in dirty.rects() {
                prepare_frame(list, area, self.frames);
            }
            // what lies between the rectangles is unchanged: a surface may
            // present their bounding box (one present per frame, as
            // before) or only them
            let bounds = dirty.bounds();
            let (rows, parallel) = (band_rows(self.width), parallel_pixels());
            #[cfg(test)]
            let (rows, parallel) = self.test_bands.unwrap_or((rows, parallel));
            // the page each band is copied into once drawn (`stream`): not
            // when the video key's pass or the screen effects change the
            // frame after its bands
            let page = if list.video_key().is_none() && self.effects.is_empty() {
                self.surface
                    .band_page(self.width, self.height, dirty.rects())
            } else {
                None
            };
            let paged = page.is_some();
            let (page, page_stride, copy) = match page {
                Some(page) => page.into_parts(),
                None => (&mut [][..], 0, DirtyRects::default()),
            };
            // a whole-screen frame after another one goes to the page
            // alone, through the threads' band buffers (`stream`): not
            // into the frame, which is then stale
            streamed = paged
                && self.stream.may_stream(whole)
                && pieces.bases().iter().all(|b| !matches!(b, Base::Over(_)));
            let frame: &mut [u32] = if streamed { &mut [] } else { &mut self.frame };
            // a motion's frame at the full size with the moving quads on the
            // nearest texel (Q2, see `ladder`)
            let moving: &[bool] = if motion == half::MotionFrame::Nearest {
                &self.motion.quality.moving
            } else {
                &[]
            };
            // (the rows the page misses are bands too, copied as they are)
            let mut job = RenderJob::new(
                list,
                pieces.rects(),
                pieces.bases(),
                Bands::new(
                    frame,
                    cache,
                    self.width,
                    bounds.union(&copy.bounds()),
                    rows,
                    (&self.sources, None),
                )
                .motion(moving, false),
            )
            .with_page(page, page_stride, copy.rects());
            if streamed {
                #[allow(
                    clippy::cast_sign_loss,
                    reason = "a band's rows and the screen's width: positive"
                )]
                let pixels = (rows * self.width) as usize;
                job = job.streamed(
                    self.stream.buffers(pixels),
                    stream::fuse_candidate(list, self.width),
                );
            }
            if pixels >= parallel && self.helper.is_none() && !self.no_helper {
                self.helper = Helper::spawn();
                self.no_helper = self.helper.is_none();
            }
            match &mut self.helper {
                Some(helper) if pixels >= parallel => helper.run(&job, &mut self.cols),
                _ => job.run(&mut self.cols),
            }
            #[cfg(feature = "perf-stats")]
            {
                let area = (bounds.w as u64) * (bounds.h as u64);
                let drawn = job.drawn.load(Ordering::Relaxed);
                let cleared = job.cleared.load(Ordering::Relaxed);
                crate::core::perf_stats::software_frame(cleared, drawn, area);
            }
            let (capture_ns, copy_ns) = (
                job.capture_ns.load(Ordering::Relaxed),
                job.copy_ns.load(Ordering::Relaxed),
            );
            #[cfg(test)]
            let fused = (
                job.fused.load(Ordering::Relaxed),
                job.from_cache.load(Ordering::Relaxed),
            );
            self.layers.done(&pieces, capture_ns, copy_ns);
            #[cfg(test)]
            {
                self.stream.fused += fused.0;
                self.stream.from_cache += fused.1;
            }
            if let Some(key) = list.video_key() {
                self.key_alpha(list, key, dirty.rects());
            }
            if streamed {
                self.frame_is_prev = false;
            }
            if paged {
                self.surface.band_page_done(dirty.rects());
            } else if self.effects.is_empty() || self.surface_fuses {
                self.surface.present_rects(
                    &self.frame,
                    self.width,
                    self.height,
                    dirty.rects(),
                    bounds,
                );
            } else {
                self.present_with_effects(bounds);
            }
            self.last_swap = if self.surface.synced() {
                Swap::Synced
            } else {
                Swap::Presented
            };
        }
        if !half {
            self.stream.full_frame(whole, empty, streamed);
        }
        self.warm_blocks(half, dirty_pixels);
        self.free_key_buffers(list);
        KEEP_ALPHA.set(false);
        // (a motion's frame: its time to the quality ladder)
        self.motion_measured();
        #[cfg(feature = "perf-stats")]
        timer_end(frame_start, Timer::Frame);
    }

    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        self.render_list(&DisplayList::from_cmds(cmds), &DisplayList::new(), true);
    }

    fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
        if effects == self.effects.as_slice() {
            return;
        }
        // repaint where an effect appears, moves or goes away
        self.effects_dirty = self
            .effects_dirty
            .union(&effects::regions_bounds(&self.effects))
            .union(&effects::regions_bounds(effects));
        self.effects.clear();
        self.effects.extend_from_slice(effects);
        self.surface_fuses = self.surface.set_screen_effects(&self.effects);
        if self.effects.is_empty() || self.surface_fuses {
            self.scratch = Vec::new();
        }
    }

    fn capture_frame(&mut self, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        f(&self.frame, self.width, self.height);
        true
    }

    fn capture_shown(&mut self, shown: &DisplayList, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        // a frame read back is the full size's, with its bottom image or
        // its page's commands, and the elements its sprites showed
        let full = self.sprites_for_capture();
        let shown = full.as_ref().unwrap_or(shown);
        if !self.page_for_capture(shown) && !self.background_for_capture(shown) {
            self.full_size_for_capture(shown);
        }
        self.capture_frame(f)
    }

    fn last_swap(&self) -> Swap {
        self.last_swap
    }

    fn wait_refresh(&mut self) -> bool {
        self.surface.wait_refresh()
    }

    fn hidden_head(&self, list: &DisplayList) -> usize {
        // the last command covering the screen with opaque pixels: what
        // the ones before it draw is never seen (`repaint` already starts
        // there; dropped, they also leave the diff and the common prefix)
        covering(
            list,
            Rect::new(0, 0, self.width, self.height),
            list.cmds().len(),
        )
    }

    fn background_head(&mut self, list: &mut DisplayList, allowed: bool) -> usize {
        self.background(list, allowed)
    }

    fn page_head(
        &mut self,
        list: &DisplayList,
        page: Option<&PageFrame<'_>>,
        allowed: bool,
    ) -> usize {
        SoftwareBackend::page_head(self, list, page, allowed)
    }

    fn page_ahead(&mut self, presented: bool) {
        SoftwareBackend::page_ahead(self, presented);
    }

    fn sprite_frame(
        &mut self,
        list: &mut DisplayList,
        frame: Option<&crate::core::renderer::SpriteFrame<'_>>,
        allowed: bool,
    ) {
        SoftwareBackend::sprite_frame(self, list, frame, allowed);
    }

    fn sprite_ahead(
        &mut self,
        list: &DisplayList,
        frame: Option<&crate::core::renderer::SpriteFrame<'_>>,
        presented: bool,
    ) {
        SoftwareBackend::sprite_ahead(self, list, frame, presented);
    }
}

impl SoftwareBackend {
    /// The pool of large blocks ([`blocks`]) after a frame that repainted
    /// `pixels` pixels (at the full size unless `half`): blocks unused for
    /// a while are unmapped; when the frame repainted most of the screen
    /// (a view or a menu entered, a motion's first frame) and neither the
    /// layer cache nor the pool holds a frame-sized block, the helper
    /// thread populates one, so that the cache's first save takes no page
    /// fault.
    fn warm_blocks(&mut self, half: bool, pixels: u64) {
        blocks::expire();
        let Some(helper) = &mut self.helper else {
            return;
        };
        if helper.warming()
            || half
            || pixels * 2 < self.frame.len() as u64
            || self.layers.holds_buffer()
            || blocks::holds(self.frame.len())
        {
            return;
        }
        helper.warm(self.frame.len());
    }

    /// MiSTer's FPGA compositor: in the parts of `rects` (just repainted,
    /// the key drawn black) the key covers, the top byte of each pixel
    /// becomes how much of the video does not show through: 255 minus the
    /// difference a white key makes ([`VideoKey`]). The color stays the
    /// black pass's: the UI premultiplied by that alpha. The picture is
    /// linear in the video's value under alpha blending, so the core's
    /// `UI + video * (255 - alpha) / 255` is the frame drawn with the
    /// video (to rounding); the larger channel difference is taken when a
    /// blend mode makes them differ.
    fn key_alpha(&mut self, list: &DisplayList, key: VideoKey, rects: &[Rect]) {
        key_alpha_into(
            &mut self.frame,
            self.width,
            list,
            key,
            rects,
            &mut self.key_scratch,
            &mut self.cols,
            &mut self.key_verts,
        );
    }

    /// Frees the video key's buffers once [`layer_cache::IDLE_FRAMES`]
    /// rendered frames in a row had no key (`list`: this frame's).
    fn free_key_buffers(&mut self, list: &DisplayList) {
        if list.video_key().is_some() {
            self.key_idle = 0;
        } else if self.key_scratch.capacity() != 0 || self.key_verts.capacity() != 0 {
            self.key_idle += 1;
            if self.key_idle >= layer_cache::IDLE_FRAMES {
                self.key_scratch = Vec::new();
                self.key_verts = Vec::new();
                self.key_idle = 0;
            }
        }
    }

    /// Presents the frame with the screen effects applied to a copy of the
    /// dirty area (surfaces that can't fold them into their own copy).
    fn present_with_effects(&mut self, dirty: Rect) {
        let n = self.frame.len();
        let mut dirty = dirty;
        if self.scratch.len() != n {
            self.scratch = self.frame.clone();
            dirty = Rect::new(0, 0, self.width, self.height);
        }
        let w = self.width as usize;
        for y in dirty.y..dirty.y + dirty.h {
            let start = y as usize * w + dirty.x as usize;
            let end = start + dirty.w as usize;
            let row = &mut self.scratch[start..end];
            row.copy_from_slice(&self.frame[start..end]);
            effects::apply_row(&self.effects, row, dirty.x, y);
        }
        self.surface
            .present(&self.scratch, self.width, self.height, dirty);
    }
}

/// [`SoftwareBackend::key_alpha`] over `frame`, `width` pixels wide;
/// `scratch`, `cols` and `white` are reused buffers (see
/// [`rasterize_area_into`]).
#[allow(clippy::too_many_arguments)]
fn key_alpha_into(
    frame: &mut [u32],
    width: i32,
    list: &DisplayList,
    key: VideoKey,
    rects: &[Rect],
    scratch: &mut Vec<u32>,
    cols: &mut Columns,
    white: &mut Vec<Vertex>,
) {
    let Some(bounds) = list.cmds().get(key.cmd).map(|c| c.bounds) else {
        return;
    };
    let width = width as usize;
    for &r in rects {
        let area = r.intersect(&bounds);
        if area.is_empty() {
            continue;
        }
        // the white pass at the frame's own coordinates: what it draws
        // outside the key is the frame's pixels, bit for bit
        rasterize_area_into(list, area, Some(key), scratch, cols, white);
        let (x, w) = (area.x as usize, area.w as usize);
        for (y, white) in scratch[x..].chunks_exact(w).enumerate() {
            let start = (area.y as usize + y) * width + x;
            for (b, &wp) in frame[start..start + w].iter_mut().zip(white) {
                let diff = |shift: u32| ((wp >> shift) & 0xFF).saturating_sub((*b >> shift) & 0xFF);
                let k = diff(16).max(diff(8)).max(diff(0));
                *b = (255 - k) << 24 | (*b & 0x00FF_FFFF);
            }
        }
    }
}

/// Rasterizes `list` over a black `width` x `height` buffer (offscreen
/// rendering: text glow baking), returning `0xFFRRGGBB` pixels.
///
/// With a GPU backend, the textures drawn may have released their RAM
/// copy: they get it back first ([`Texture::ensure_texels`]; nothing to do
/// with the software renderer).
pub fn rasterize(list: &DisplayList, width: i32, height: i32) -> Vec<u32> {
    let mut buf = vec![0xFF00_0000; (width.max(0) * height.max(0)) as usize];
    let screen = Rect::new(0, 0, width, height);
    let mut cols = Columns::default();
    for (cmd, verts) in list.iter() {
        let clip = cmd.clip.intersect(&screen);
        if !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty() {
            if let Some(tex) = &cmd.texture {
                tex.ensure_texels();
            }
            prepare(cmd, verts, clip);
            draw(
                &mut Target::new(&mut buf, width),
                clip,
                cmd,
                verts,
                &mut cols,
            );
        }
    }
    buf
}

/// Rasterizes the commands of `list` over `area` (screen pixels, at or
/// right of and below the screen's origin) on a black background:
/// `area.w * area.h` pixels (`0xFFRRGGBB`), the first one being the
/// screen pixel (`area.x`, `area.y`). The pixels are those [`rasterize`]
/// gives there, bit for bit: the commands are drawn at their screen
/// coordinates, clipped to the area (their textures' texels brought back
/// to RAM first, as there).
pub fn rasterize_area(list: &DisplayList, area: Rect) -> Vec<u32> {
    let mut buf = Vec::new();
    rasterize_area_into(
        list,
        area,
        None,
        &mut buf,
        &mut Columns::default(),
        &mut Vec::new(),
    );
    // (the area's pixels follow its first column's offset)
    buf.drain(..buf.len().min(area.x.max(0) as usize));
    buf
}

/// Draws the commands of `list` over `area` into `buf`, black where
/// nothing is drawn, with the quad of `key` drawn in its white color (see
/// [`VideoKey`]). The commands keep their screen coordinates and the
/// frame's own arithmetic, so the area's pixels are the frame's bit for
/// bit: `buf` holds `area.x` unused pixels, then the area's `area.w *
/// area.h` pixels row after row (a [`Target`] whose rows are indexed by
/// the screen column, each overlapping the previous one's unused part);
/// empty for an empty area. `cols` and `white` (the key's recolored
/// vertices) are reused buffers.
fn rasterize_area_into(
    list: &DisplayList,
    area: Rect,
    key: Option<VideoKey>,
    buf: &mut Vec<u32>,
    cols: &mut Columns,
    white: &mut Vec<Vertex>,
) {
    debug_assert!(area.x >= 0 && area.y >= 0, "area {area:?} off the screen");
    let (x, w, h) = (area.x.max(0), area.w.max(0), area.h.max(0));
    buf.clear();
    if w == 0 || h == 0 {
        return;
    }
    buf.resize((x + w * h) as usize, 0xFF00_0000);
    let mut t = Target {
        px: buf,
        stride: w,
        width: x + w,
        top: area.y,
        prepare: false,
        built_mips: BUILT_MIPS_ONLY.get(),
        sources: None,
        boxes: None,
        keep: false,
        motion: MotionDraw::default(),
    };
    for (i, (cmd, verts)) in list.iter().enumerate() {
        let clip = cmd.clip.intersect(&area);
        if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
            continue;
        }
        if let Some(tex) = &cmd.texture {
            tex.ensure_texels();
        }
        let verts = match key.filter(|k| k.cmd == i) {
            Some(k) => {
                white.clear();
                white.extend(verts.iter().map(|v| Vertex { col: k.white, ..*v }));
                &white[..]
            }
            None => verts,
        };
        prepare(cmd, verts, clip);
        draw(&mut t, clip, cmd, verts, cols);
    }
}

/// Draws the commands of `list` over a `w` x `h` picture of transparent
/// black, keeping each pixel's alpha (premultiplied `0xAARRGGBB`, the
/// pixels of a frame drawn over a hardware layer): a sprite's source
/// (MiSTer's menu core, see `sprite`), its commands recorded with the
/// picture's corner at the screen's origin.
#[must_use]
pub fn rasterize_keep(list: &DisplayList, w: i32, h: i32) -> Vec<u32> {
    let (w, h) = (w.max(0), h.max(0));
    let mut buf = vec![0u32; usize::try_from(w * h).unwrap_or(0)];
    if buf.is_empty() {
        return buf;
    }
    let area = Rect::new(0, 0, w, h);
    let mut t = Target {
        keep: true,
        ..Target::new(&mut buf, w)
    };
    let mut cols = Columns::default();
    for (cmd, verts) in list.iter() {
        let clip = cmd.clip.intersect(&area);
        if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
            continue;
        }
        if let Some(tex) = &cmd.texture {
            tex.ensure_texels();
        }
        prepare(cmd, verts, clip);
        draw(&mut t, clip, cmd, verts, &mut cols);
    }
    buf
}

/// What a band's repaint of a dirty rectangle does with the layer cache
/// ([`LayerCache`]): the first `n` commands of the list are the cached
/// layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    /// Every command is drawn (no cache).
    Draw,
    /// Every command is drawn; the pixels the first `n` give (over black)
    /// are copied into the cache on the way.
    Capture(usize),
    /// The pixels the first `n` commands give are copied from the cache;
    /// the others are drawn over them.
    Copy(usize),
    /// The frame already holds the pixels the first `n` commands give
    /// (commands appended over the previous frame's, see [`appended`]):
    /// the others are drawn over them, nothing is cleared. Not a use of
    /// the cache.
    Over(usize),
}

/// What [`repaint`] did, for the `perf-stats` frame log and the layer
/// cache's choice.
#[derive(Debug, Default, Clone, Copy)]
struct Painted {
    /// Pixels drawn (draw-command bounds clipped to the area, an upper
    /// bound) and cleared.
    drawn: u64,
    cleared: u64,
    /// Nanoseconds spent on the cached layers: drawing them
    /// ([`Base::Capture`], the copy into the cache left out) or copying
    /// them ([`Base::Copy`]).
    base_ns: u64,
}

/// Clears `dirty` and replays the commands of `list` over it, the first
/// ones taken from or saved into `cache` (the cache's rows of `t`, empty
/// with [`Base::Draw`]) or already in the frame ([`Base::Over`]) as `base`
/// says, with the first `end` commands (the whole list but for a streamed
/// band that leaves its last layer to its copy, see `stream`: what the
/// whole list's repaint holds before command `end`, when the commands from
/// `end` on draw over `dirty` only a layer reading every pixel there; the
/// pixels still black are cleared, as that layer would clear them).
fn repaint(
    t: &mut Target<'_>,
    list: &DisplayList,
    dirty: Rect,
    cols: &mut Columns,
    base: Base,
    cache: &mut [u32],
    end: usize,
) -> Painted {
    repaint_n::<false>(t, list, dirty, cols, base, cache, end)
}

/// [`repaint`]; with `N`, the commands [`MotionDraw::moving`] flags are
/// drawn by [`draw_moving`] (a motion's frame at the quality ladder's Q1
/// or Q2). A copy of its own: the frames without moving quads run the
/// code they ran (a test of the flags in the loop, or in [`rect`], moved
/// the register allocation of the span loops it inlines: 2.7 % more ARMv7
/// instructions on `spans/game list`).
#[allow(clippy::too_many_arguments)]
fn repaint_n<const N: bool>(
    t: &mut Target<'_>,
    list: &DisplayList,
    dirty: Rect,
    cols: &mut Columns,
    base: Base,
    cache: &mut [u32],
    end: usize,
) -> Painted {
    debug_assert!(
        !matches!(base, Base::Capture(n) | Base::Copy(n) | Base::Over(n) if n > end),
        "{base:?} past command {end}"
    );
    // The dirty area is cleared to black before the commands are replayed
    // over it, except where the first command drawing a pixel writes it
    // opaque (a background, or the two backgrounds of adjacent systems
    // during a carousel scroll): that command ignores the black under it.
    // `pending` holds the pixels no command has drawn yet; each is cleared
    // just before the first command that may read it.
    let mut pending = Pending::new(dirty);
    let mut out = Painted::default();
    let mut capture = None;
    // what the commands before the last one covering the area with opaque
    // pixels draw there doesn't show: they are skipped (a saved cache
    // needs the commands before the save point)
    let below = match base {
        Base::Capture(n) => n,
        Base::Draw | Base::Copy(_) | Base::Over(_) => end,
    };
    let mut first = covering(list, dirty, below);
    match base {
        Base::Draw => {}
        // the frame holds what the first `n` commands draw there (unless a
        // later command covers it)
        Base::Over(n) => {
            pending = Pending::new(Rect::default());
            first = first.max(n);
        }
        Base::Capture(n) => capture = Some((n, std::time::Instant::now())),
        Base::Copy(n) if first < n => {
            // the cache holds what the first `n` commands draw there over
            // black: nothing is pending past them
            let start = std::time::Instant::now();
            copy_rows(cache, t, dirty, true);
            out.base_ns = start.elapsed().as_nanos() as u64;
            pending = Pending::new(Rect::default());
            first = n;
        }
        // a later command covers the cached layers
        Base::Copy(_) => {}
    }
    let cmds = &list.cmds()[..end];
    let mut i = first;
    // the first command a run of flat layers may start at
    let mut probe = first;
    while i < cmds.len() {
        if let Some((n, start)) = capture
            && i == n
        {
            out.base_ns = start.elapsed().as_nanos() as u64;
            out.cleared += save_base(t, &mut pending, dirty, cache);
            capture = None;
        }
        let cmd = &cmds[i];
        let clip = cmd.clip.intersect(&dirty);
        if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
            i += 1;
            continue;
        }
        // stacked flat layers, drawn a row at a time (not past the cache's
        // save point): what each one clears or covers first is the same
        // before all of them as before each one (a pixel still pending was
        // drawn by none of the layers before it)
        let end = capture.map_or(cmds.len(), |(n, _)| n);
        let run = if i < probe {
            None
        } else {
            match flat::run(list, i, end, dirty, t.built_mips, &mut cols.flat) {
                Ok(len) => Some(len),
                Err(next) => {
                    // no run starts before `next`
                    probe = next;
                    None
                }
            }
        };
        if let Some(len) = run {
            for cmd in &cmds[i..i + len] {
                let clip = cmd.clip.intersect(&dirty);
                let r = cmd.bounds.intersect(&clip);
                if !clip.is_empty() && !r.is_empty() {
                    out.cleared += settle(&mut pending, t, cmd, list.verts(cmd), dirty, clip);
                    out.drawn += (r.w as u64) * (r.h as u64);
                }
            }
            #[cfg(feature = "perf-stats")]
            let tm = timer_start();
            // (the frame's alpha kept, see `draw_quads`)
            if t.keep {
                flat::draw::<true>(t, &mut cols.flat);
            } else {
                flat::draw::<false>(t, &mut cols.flat);
            }
            #[cfg(feature = "perf-stats")]
            {
                if perf_stats::dumping() {
                    for cmd in &cmds[i..i + len] {
                        dump_cmd(cmd, list.verts(cmd), cmd.clip.intersect(&dirty), tm);
                    }
                }
                timer_end(tm, DRAW_PATH.get());
            }
            i += len;
            continue;
        }
        let verts = list.verts(cmd);
        out.cleared += settle(&mut pending, t, cmd, verts, dirty, clip);
        let r = cmd.bounds.intersect(&clip);
        out.drawn += (r.w as u64) * (r.h as u64);
        #[cfg(feature = "perf-stats")]
        let tm = timer_start();
        // (a motion's frame: a command that moves takes the nearest texel,
        // Q2)
        if N && t.motion.moving.get(i).is_some_and(|&m| m) {
            draw_moving(t, clip, cmd, verts, cols);
        } else {
            draw(t, clip, cmd, verts, cols);
        }
        #[cfg(feature = "perf-stats")]
        {
            if perf_stats::dumping() {
                dump_cmd(cmd, verts, clip, tm);
            }
            timer_end(tm, DRAW_PATH.get());
        }
        i += 1;
    }
    if let Some((_, start)) = capture {
        // every command is a cached layer
        out.base_ns = start.elapsed().as_nanos() as u64;
        out.cleared += save_base(t, &mut pending, dirty, cache);
    }
    // nothing drawn there: black
    #[cfg(feature = "perf-stats")]
    let tm = timer_start();
    out.cleared += pending.clear_in(t, dirty);
    #[cfg(feature = "perf-stats")]
    timer_end(tm, Timer::Clear);
    out
}

/// What [`repaint`] does to the pixels no command drew yet before `cmd`
/// (with vertices `verts`) draws over `dirty`, inside `clip`: those it may
/// read are cleared, those it writes without reading are no longer
/// pending. Returns the pixels cleared.
fn settle(
    pending: &mut Pending,
    t: &mut Target<'_>,
    cmd: &ListCmd,
    verts: &[Vertex],
    dirty: Rect,
    clip: Rect,
) -> u64 {
    if pending.is_empty() {
        return 0;
    }
    #[cfg(feature = "perf-stats")]
    let tm = timer_start();
    let cleared = match layer(cmd, verts, dirty) {
        // draws nothing there (an adjacent system's background seen
        // through its clip): the next command decides
        Layer::Empty => 0,
        Layer::Opaque(covered) => pending.cover(t, covered),
        Layer::Other => pending.clear_in(t, cmd.bounds.intersect(&clip)),
    };
    #[cfg(feature = "perf-stats")]
    timer_end(tm, Timer::Clear);
    cleared
}

/// The last of the first `below` commands of `list` that writes every
/// pixel of `area` with a value that doesn't depend on what is under it
/// ([`Layer::Opaque`] over the whole area), or 0: drawing from there gives
/// the area's pixels.
fn covering(list: &DisplayList, area: Rect, below: usize) -> usize {
    let cmds = &list.cmds()[..below];
    cmds.iter()
        .rposition(|cmd| {
            cmd.bounds.intersect(&area) == area
                && cmd.clip.intersect(&area) == area
                && layer(cmd, list.verts(cmd), area) == Layer::Opaque(area)
        })
        .unwrap_or(0)
}

/// Copies the `area` pixels between `t` and `cache` (the cache's rows of
/// `t`, laid out as them): into `t` when `to_target`, else into the cache.
fn copy_rows(cache: &mut [u32], t: &mut Target<'_>, area: Rect, to_target: bool) {
    let (x0, x1) = (area.x as usize, (area.x + area.w) as usize);
    for y in area.y..area.y + area.h {
        let start = ((y - t.top) * t.stride) as usize;
        let c = &mut cache[start + x0..start + x1];
        let row = &mut t.row(y)[x0..x1];
        if to_target {
            row.copy_from_slice(c);
        } else {
            c.copy_from_slice(row);
        }
    }
}

/// The cached layers of `area` are drawn: the pixels none of them drew are
/// cleared (black, as under them), then the area is copied into the cache.
/// Returns the pixels cleared.
fn save_base(t: &mut Target<'_>, pending: &mut Pending, area: Rect, cache: &mut [u32]) -> u64 {
    let cleared = pending.clear_in(t, area);
    copy_rows(cache, t, area, false);
    cleared
}

// ---------------------------------------------------------------------------
// Bands and the helper thread.
//
// A repaint is drawn a band of rows at a time, every command over one band
// before the next band: the band's pixels stay in the cache (512 KB of L2
// on the DE10-Nano's Cortex-A9) from one layer to the next instead of
// streaming the whole dirty area through memory once per layer (a
// background, a fade, a bar, logos...). Each pixel gets what the whole
// area's repaint gives it: [`repaint`] of a part of an area is that area's
// repaint there (the quads sample from their own first pixel, see `rect`).
//
// Large repaints are drawn by two threads, the main thread and a helper,
// taking the bands in turn ([`RenderJob`]): the DE10-Nano's second core is
// idle while MiSTerStation's screen is shown (Main_MiSTer's process uses
// it only while a core runs or its menu is open). The helper starts with
// the first large repaint and then sleeps on a condition variable between
// frames: no thread before, no wakeup while the screen is still.

/// Pixels of a band ([`band_rows`]): 192 KB of `u32`s, so that the two
/// threads' bands stay in the L2 cache. Each band replays the commands
/// over it (each quad's set-up again), so smaller bands cost more than
/// the cache saves: measured on the DE10-Nano, a 1920x1080 carousel frame
/// takes 60 ms of CPU with 12 K-pixel bands, 55 ms with 24 K, 52 ms with
/// 48 K and 51 ms with 520-row bands, whose 3 bands share the work badly
/// between the threads in smaller repaints.
const BAND_PIXELS: i32 = 48 * 1024;

/// Repaints of at least this many pixels are drawn by both threads; below,
/// waking the helper costs more than it saves.
const PARALLEL_PIXELS: u64 = 32 * 1024;

/// Rows of a band of a frame `width` pixels wide.
fn band_rows(width: i32) -> i32 {
    #[cfg(feature = "perf-stats")]
    let band = perf_knob("MISTERSTATION_PERF_BAND_PIXELS", BAND_PIXELS as u64) as i32;
    #[cfg(not(feature = "perf-stats"))]
    let band = BAND_PIXELS;
    (band / width.max(1)).max(4)
}

/// [`PARALLEL_PIXELS`] (the harness can change it: `u64::MAX` keeps every
/// frame on one thread).
fn parallel_pixels() -> u64 {
    #[cfg(feature = "perf-stats")]
    return perf_knob("MISTERSTATION_PERF_PARALLEL_PIXELS", PARALLEL_PIXELS);
    #[cfg(not(feature = "perf-stats"))]
    PARALLEL_PIXELS
}

/// A tuning value from the environment, read once (the harness only).
#[cfg(feature = "perf-stats")]
fn perf_knob(name: &'static str, default: u64) -> u64 {
    use std::sync::OnceLock;
    static BAND: OnceLock<u64> = OnceLock::new();
    static PARALLEL: OnceLock<u64> = OnceLock::new();
    let cell = if name.contains("BAND") {
        &BAND
    } else {
        &PARALLEL
    };
    *cell.get_or_init(|| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    })
}

/// The rows of a repaint cut into bands, handed out top to bottom, each
/// one a [`Band`] of its own rows: disjoint slices of the frame, of the
/// layer cache (empty without one) and of the page the bands are copied
/// into (empty without one).
struct Bands<'a> {
    /// The rows not handed out yet, from `top` to `end` (empty: a
    /// streamed frame).
    rest: &'a mut [u32],
    /// The same rows of the layer cache (empty without one).
    cache: &'a mut [u32],
    /// The same rows of the display's page ([`stream::BandPage`]), a row
    /// every `page_stride` pixels (empty without one).
    page: &'a mut [u32],
    page_stride: usize,
    /// A camera page's chunk (see `page`): the same rows in RGB565,
    /// written by the thread that drew each band, right after it (empty
    /// for a frame).
    out: &'a mut [u16],
    top: i32,
    end: i32,
    rows: i32,
    /// What the bands' targets share.
    ctx: BandCtx<'a>,
}

/// What the targets of a repaint's bands share.
#[derive(Clone, Copy)]
struct BandCtx<'a> {
    stride: i32,
    /// [`Target::built_mips`] of the bands (read on the main thread, which
    /// builds the job; the helper draws bands too).
    built_mips: bool,
    /// [`Target::sources`] of the bands.
    sources: &'a SourceCache,
    /// [`Target::boxes`] of the bands.
    boxes: Option<&'a BoxCache>,
    /// [`Target::keep`] of the bands (read on the main thread, as
    /// `built_mips`).
    keep: bool,
    /// [`Target::motion`] of the bands.
    motion: MotionDraw<'a>,
}

impl<'a> BandCtx<'a> {
    /// The target of a band: `px` holds its rows from frame row `top`.
    fn target<'b>(&self, px: &'b mut [u32], top: i32) -> Target<'b>
    where
        'a: 'b,
    {
        Target {
            px,
            stride: self.stride,
            width: self.stride,
            top,
            prepare: false,
            built_mips: self.built_mips,
            sources: Some(self.sources),
            boxes: self.boxes,
            keep: self.keep,
            motion: self.motion,
        }
    }
}

/// A band of rows: `rows` rows from frame row `top`, with its slices of
/// the frame (empty in a streamed frame), of the layer cache and of the
/// page (empty without them).
struct Band<'a> {
    top: i32,
    rows: i32,
    frame: &'a mut [u32],
    cache: &'a mut [u32],
    page: &'a mut [u32],
    /// A camera page's rows in RGB565 (empty for a frame).
    out: &'a mut [u16],
}

/// The first `n` pixels of `all` (all of them when fewer), and the rest.
fn take_rows<T>(all: &mut [T], n: usize) -> (&mut [T], &mut [T]) {
    let n = n.min(all.len());
    all.split_at_mut(n)
}

impl<'a> Bands<'a> {
    /// The rows of `bounds` in bands of `rows` rows; `frame` is empty (a
    /// streamed frame, see `stream`) or laid out as `cache`, which is
    /// empty or laid out as the frame; the turned images keep their
    /// sources in `sources`, a half-size frame's still images their
    /// averages in `boxes`.
    fn new(
        frame: &'a mut [u32],
        cache: &'a mut [u32],
        stride: i32,
        bounds: Rect,
        rows: i32,
        (sources, boxes): (&'a SourceCache, Option<&'a BoxCache>),
    ) -> Self {
        let (top, end) = (bounds.y, bounds.y + bounds.h);
        let range = (top * stride) as usize..(end * stride) as usize;
        let rows_of = |px: &'a mut [u32]| {
            if px.is_empty() {
                px
            } else {
                &mut px[range.clone()]
            }
        };
        Self {
            rest: rows_of(frame),
            cache: rows_of(cache),
            page: &mut [],
            page_stride: 0,
            out: &mut [],
            top,
            end,
            rows,
            ctx: BandCtx {
                stride,
                built_mips: BUILT_MIPS_ONLY.get(),
                sources,
                boxes,
                keep: KEEP_ALPHA.get(),
                motion: MotionDraw::default(),
            },
        }
    }

    /// The bands of a motion's frame (see `ladder`): the commands `moving`
    /// flags take the nearest texel (Q2; empty: none), and `columns`, a
    /// frame halved along its columns only (Q1), draws the images at two
    /// texels per pixel across with the 2x1 box filter.
    fn motion(mut self, moving: &'a [bool], columns: bool) -> Self {
        self.ctx.motion = MotionDraw { moving, columns };
        self
    }

    /// The bands are also copied into `page`: the screen's rows from the
    /// first, a row every `stride` pixels ([`stream::BandPage`]).
    fn with_page(&mut self, page: &'a mut [u32], stride: usize) {
        let start = (usize::try_from(self.top).unwrap_or(0) * stride).min(page.len());
        self.page = &mut page[start..];
        self.page_stride = stride;
    }

    /// The rows `top..top + h` that `px` holds exactly (`stride` pixels
    /// each, no layer cache), in bands of `rows` rows, each band turned
    /// into RGB565 into the same rows of `out` once drawn (none when `out`
    /// is empty: an XRGB8888 page): a chunk of a camera page (see
    /// `page`).
    fn rows(
        (px, out): (&'a mut [u32], &'a mut [u16]),
        stride: i32,
        top: i32,
        h: i32,
        rows: i32,
        sources: &'a SourceCache,
    ) -> Self {
        debug_assert_eq!(Some(px.len()), usize::try_from(stride * h).ok());
        debug_assert!(out.is_empty() || px.len() == out.len());
        Self {
            rest: px,
            cache: &mut [],
            page: &mut [],
            page_stride: 0,
            out,
            top,
            end: top + h,
            rows,
            ctx: BandCtx {
                stride,
                built_mips: BUILT_MIPS_ONLY.get(),
                sources,
                boxes: None,
                keep: KEEP_ALPHA.get(),
                motion: MotionDraw::default(),
            },
        }
    }

    #[allow(
        clippy::cast_sign_loss,
        reason = "a band's rows and the screen's width: positive"
    )]
    fn next(&mut self) -> Option<Band<'a>> {
        if self.top >= self.end {
            return None;
        }
        let h = self.rows.min(self.end - self.top);
        let n = (h * self.ctx.stride) as usize;
        let frame;
        let cache;
        let page;
        let out;
        (frame, self.rest) = take_rows(std::mem::take(&mut self.rest), n);
        (cache, self.cache) = take_rows(std::mem::take(&mut self.cache), n);
        (page, self.page) = take_rows(
            std::mem::take(&mut self.page),
            h as usize * self.page_stride,
        );
        (out, self.out) = take_rows(std::mem::take(&mut self.out), n);
        let band = Band {
            top: self.top,
            rows: h,
            frame,
            cache,
            page,
            out,
        };
        self.top += h;
        Some(band)
    }
}

/// One frame's repaint: the dirty rectangles of `list`, drawn band by band
/// by every thread calling [`run`](Self::run), each band copied into the
/// display's page when there is one ([`stream`]).
struct RenderJob<'a> {
    list: &'a DisplayList,
    rects: &'a [Rect],
    /// What each rectangle does with the layer cache (`rects.len()` of
    /// them).
    bases: &'a [Base],
    bands: Mutex<Bands<'a>>,
    ctx: BandCtx<'a>,
    /// The rectangles each band copies into the page (its part of them).
    copy: &'a [Rect],
    page_stride: usize,
    /// A streamed frame: the threads' band buffers, one taken by each
    /// thread drawing (none otherwise).
    buffers: Mutex<[Option<&'a mut [u32]>; 2]>,
    streamed: bool,
    /// A streamed frame's last flat layer, applied while copying the bands
    /// it is the last layer of ([`stream::band_layer`]).
    fuse: Option<usize>,
    /// The harness's counters ([`repaint`]'s return).
    drawn: AtomicU64,
    cleared: AtomicU64,
    /// Time the bands spent drawing the layers they saved into the
    /// layer cache, and copying them from it ([`Painted`]).
    capture_ns: AtomicU64,
    copy_ns: AtomicU64,
    /// Bands whose last layer was applied while copying them, and those
    /// of them copied from the layer cache.
    fused: AtomicU64,
    from_cache: AtomicU64,
}

// SAFETY: the display list (`Rc` textures with `Cell` and `RefCell` state)
// is not `Sync`, but while a job runs the threads only read it: drawing
// changes no reference count (commands and textures are borrowed, never
// cloned or dropped) and takes no `RefCell` borrow (`with_sampler` reads the
// texels and mip levels the `prepare` pass built, without borrowing), and
// nothing writes the textures' `Cell`s while a frame is drawn (the main
// thread, the only one that changes textures, is drawing). Each band is a
// slice of its own rows, handed out once under the mutex.
#[allow(unsafe_code)]
unsafe impl Sync for RenderJob<'_> {}

impl<'a> RenderJob<'a> {
    fn new(list: &'a DisplayList, rects: &'a [Rect], bases: &'a [Base], bands: Bands<'a>) -> Self {
        debug_assert_eq!(rects.len(), bases.len());
        Self {
            list,
            rects,
            bases,
            ctx: bands.ctx,
            bands: Mutex::new(bands),
            copy: &[],
            page_stride: 0,
            buffers: Mutex::new([None, None]),
            streamed: false,
            fuse: None,
            drawn: AtomicU64::new(0),
            cleared: AtomicU64::new(0),
            capture_ns: AtomicU64::new(0),
            copy_ns: AtomicU64::new(0),
            fused: AtomicU64::new(0),
            from_cache: AtomicU64::new(0),
        }
    }

    /// Each band is copied into `page` once drawn, by the thread that drew
    /// it: its part of `copy` ([`stream::BandPage`]).
    fn with_page(mut self, page: &'a mut [u32], stride: usize, copy: &'a [Rect]) -> Self {
        self.bands
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .with_page(page, stride);
        self.copy = copy;
        self.page_stride = stride;
        self
    }

    /// A streamed frame (its bands without the frame): each thread draws
    /// its bands into one of `buffers` (a band's pixels each); `fuse`: the
    /// last flat layer to apply while copying ([`stream::fuse_candidate`]).
    fn streamed(mut self, buffers: [&'a mut [u32]; 2], fuse: Option<usize>) -> Self {
        let [a, b] = buffers;
        self.buffers = Mutex::new([Some(a), Some(b)]);
        self.streamed = true;
        self.fuse = fuse;
        self
    }

    /// Draws bands until none is left.
    fn run(&self, cols: &mut Columns) {
        // a streamed frame: this thread's band buffer
        let mut own = None;
        if self.streamed {
            own = self
                .buffers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter_mut()
                .find_map(Option::take);
            if own.is_none() {
                return;
            }
        }
        loop {
            let band = self
                .bands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .next();
            let Some(Band {
                top,
                rows,
                frame,
                cache,
                page,
                out,
            }) = band
            else {
                break;
            };
            #[allow(
                clippy::cast_sign_loss,
                reason = "a band's rows and the screen's width: positive"
            )]
            let px: &mut [u32] = match own.as_deref_mut() {
                Some(buf) => &mut buf[..(rows * self.ctx.stride) as usize],
                None => frame,
            };
            let mut t = self.ctx.target(px, top);
            let area = Rect::new(0, top, self.ctx.stride, rows);
            // a streamed band whose last layer is left to its copy (not in
            // a frame keeping its alpha: the flat tables store opaque
            // pixels)
            let last = match self.fuse {
                Some(f) if !t.keep && !page.is_empty() => {
                    stream::band_layer(self.list, f, self.rects, self.bases, area, t.built_mips)
                        .map(|(layer, from_cache)| (f, layer, from_cache))
                }
                _ => None,
            };
            if !last.is_some_and(|(.., from_cache)| from_cache) {
                let end = last.map_or(self.list.cmds().len(), |(f, ..)| f);
                self.draw_band(&mut t, area, end, cols, cache);
            }
            // a camera page's band, still in the cache
            if !out.is_empty() {
                page::to_rgb565(t.px, t.stride, t.top, out);
            }
            if page.is_empty() {
                continue;
            }
            #[cfg(feature = "perf-stats")]
            let tm = timer_start();
            match last {
                Some((_, layer, true)) => {
                    stream::fused_from_cache(cache, &mut t, page, self.page_stride, &layer, cols);
                    self.fused.fetch_add(1, Ordering::Relaxed);
                    self.from_cache.fetch_add(1, Ordering::Relaxed);
                }
                Some((_, layer, false)) => {
                    stream::fused_copy(&mut t, page, self.page_stride, &layer, cols);
                    self.fused.fetch_add(1, Ordering::Relaxed);
                }
                None => stream::copy_band(&t, page, self.page_stride, self.copy),
            }
            #[cfg(feature = "perf-stats")]
            timer_end(tm, crate::core::perf_stats::Timer::Blit);
        }
    }

    /// Repaints the pieces of the rectangles over a band (`area`: its
    /// rows) with the first `end` commands.
    fn draw_band(
        &self,
        t: &mut Target<'_>,
        area: Rect,
        end: usize,
        cols: &mut Columns,
        cache: &mut [u32],
    ) {
        for (r, &base) in self.rects.iter().zip(self.bases) {
            let area = r.intersect(&area);
            if area.is_empty() {
                continue;
            }
            let p = if t.motion.moving.is_empty() {
                repaint(t, self.list, area, cols, base, cache, end)
            } else {
                repaint_n::<true>(t, self.list, area, cols, base, cache, end)
            };
            self.drawn.fetch_add(p.drawn, Ordering::Relaxed);
            self.cleared.fetch_add(p.cleared, Ordering::Relaxed);
            match base {
                Base::Draw | Base::Over(_) => {}
                Base::Capture(_) => {
                    self.capture_ns.fetch_add(p.base_ns, Ordering::Relaxed);
                }
                Base::Copy(_) => {
                    self.copy_ns.fetch_add(p.base_ns, Ordering::Relaxed);
                }
            }
        }
    }
}

/// The helper thread's side of [`Helper`].
#[derive(Default)]
struct HelperShared {
    state: Mutex<HelperState>,
    cv: Condvar,
}

#[derive(Default)]
struct HelperState {
    /// The job to draw, taken by the helper.
    job: Option<JobPtr>,
    /// The helper is done with the job it took (or none was taken).
    done: bool,
    /// Drawing panicked in the helper.
    panicked: bool,
    quit: bool,
    /// A block to populate for the pool between two jobs
    /// ([`blocks::populate`]).
    warm: Warm,
}

/// Where the helper is with the block of the pool asked for.
#[derive(Default)]
enum Warm {
    /// None asked for, or the last one taken.
    #[default]
    Idle,
    /// A block of this many pixels asked for.
    Asked(usize),
    /// The helper populates it.
    Populating,
    /// Done: the block (`None` if it could not be mapped).
    Done(Option<crate::core::sys::mmap::AnonMap>),
}

/// A [`RenderJob`] borrowed by the helper thread.
#[derive(Clone, Copy)]
struct JobPtr(*const RenderJob<'static>);

// SAFETY: the job is `Sync`, and `Helper::run` keeps it alive (its
// borrows included) until the helper is done with it.
#[allow(unsafe_code)]
unsafe impl Send for JobPtr {}

/// The second thread drawing large repaints with the main thread.
struct Helper {
    shared: Arc<HelperShared>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The helper populates a block for the pool ([`blocks`]).
    warming: bool,
}

impl Helper {
    /// Starts the helper thread; `None` if the system refuses.
    fn spawn() -> Option<Self> {
        let shared = Arc::new(HelperShared::default());
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("renderer".to_owned())
            .stack_size(256 * 1024)
            .spawn(move || helper_main(&theirs));
        #[cfg(all(test, feature = "perf-stats"))]
        if thread.is_ok() {
            HELPERS[0].fetch_add(1, Ordering::SeqCst);
        }
        match thread {
            Ok(thread) => Some(Self {
                shared,
                thread: Some(thread),
                warming: false,
            }),
            Err(e) => {
                log::warn!("Software renderer: no helper thread ({e}), one thread draws");
                None
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HelperState> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Asks the helper to populate a block of `pixels` pixels for the
    /// pool ([`blocks`]) when it has no job; returns at once.
    fn warm(&mut self, pixels: usize) {
        if pixels != 0 {
            blocks::reserve();
            self.lock().warm = Warm::Asked(pixels);
        }
        self.shared.cv.notify_all();
        self.warming = true;
    }

    /// Whether the helper still populates the block asked for. Once it is
    /// done, the block (when it could be mapped) goes to the pool
    /// ([`blocks::give`]).
    fn warming(&mut self) -> bool {
        if self.warming && self.warmed() {
            self.warming = false;
        }
        self.warming
    }

    /// Whether the helper is done with the block asked for; the block,
    /// when it could be mapped, then goes to the pool ([`blocks::give`]).
    fn warmed(&self) -> bool {
        let block = {
            let mut st = self.lock();
            match std::mem::take(&mut st.warm) {
                Warm::Done(block) => block,
                Warm::Idle => None,
                busy @ (Warm::Asked(_) | Warm::Populating) => {
                    st.warm = busy;
                    return false;
                }
            }
        };
        if let Some(block) = block {
            blocks::give(block);
        }
        true
    }

    /// Draws `job` on both threads; returns once both are done with it.
    fn run(&mut self, job: &RenderJob<'_>, cols: &mut Columns) {
        {
            let mut st = self.lock();
            st.job = Some(JobPtr(std::ptr::from_ref(job).cast()));
            st.done = false;
        }
        self.shared.cv.notify_all();
        /// Waits for the helper to be done with the job, also when drawing
        /// panics here: the helper reads the job until then.
        struct Wait<'a>(&'a Helper);
        impl Drop for Wait<'_> {
            fn drop(&mut self) {
                let mut st = self.0.lock();
                if st.job.take().is_some() {
                    // not taken yet: every band is drawn, it has nothing to do
                    st.done = true;
                }
                while !st.done {
                    st = self
                        .0
                        .shared
                        .cv
                        .wait(st)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
        }
        let wait = Wait(self);
        job.run(cols);
        drop(wait);
        assert!(
            !self.lock().panicked,
            "the renderer's helper thread panicked"
        );
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.lock().quit = true;
        self.shared.cv.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The helper thread: waits for a job, draws bands of it, says it is done.
/// Helper threads spawned and started (the allocation tests wait for every
/// spawned one to run: a thread's start allocates, on that thread, at a
/// time the system picks).
#[cfg(all(test, feature = "perf-stats"))]
static HELPERS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Waits until every helper thread spawned has started (see [`HELPERS`]).
#[cfg(all(test, feature = "perf-stats"))]
pub(crate) fn wait_helpers_started() {
    while HELPERS[1].load(Ordering::SeqCst) < HELPERS[0].load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
}

fn helper_main(shared: &HelperShared) {
    #[cfg(all(test, feature = "perf-stats"))]
    HELPERS[1].fetch_add(1, Ordering::SeqCst);
    let mut cols = Columns::default();
    let lock = || {
        shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    loop {
        let job = {
            let mut st = lock();
            loop {
                if st.quit {
                    return;
                }
                if let Some(job) = st.job.take() {
                    break job;
                }
                if let Warm::Asked(pixels) = st.warm {
                    // (a job given meanwhile waits for the block: one is
                    // asked for between motions)
                    st.warm = Warm::Populating;
                    drop(st);
                    let block = blocks::populate(pixels);
                    st = lock();
                    st.warm = Warm::Done(block);
                    continue;
                }
                st = shared
                    .cv
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        let drew = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[allow(unsafe_code)]
            // SAFETY: `Helper::run` keeps the job alive until `done` is set
            // below (see `JobPtr`).
            let job = unsafe { &*job.0 };
            job.run(&mut cols);
        }));
        let mut st = lock();
        st.done = true;
        st.panicked |= drew.is_err();
        drop(st);
        shared.cv.notify_all();
    }
}

/// Logs a draw command and its time (the harness's `MISTERSTATION_PERF_DUMP`).
#[cfg(feature = "perf-stats")]
fn dump_cmd(cmd: &ListCmd, verts: &[Vertex], clip: Rect, start: Option<u64>) {
    let tex = cmd.texture.as_ref().map(|t| {
        (
            t.width(),
            t.height(),
            t.kind() == TextureType::Alpha,
            t.repeat(),
            t.linear(),
            t.is_opaque(),
        )
    });
    log::info!(
        "perf-dump {:?} {}us clip={:?} bounds={:?} verts={} col={:08x} blend={:?}/{:?} smooth={} tex={:?} v0={:?} v3={:?}",
        DRAW_PATH.get(),
        start.map_or(0, |s| (perf_stats::now_ns() - s) / 1000),
        clip,
        cmd.bounds,
        verts.len(),
        verts[0].col,
        cmd.src,
        cmd.dst,
        cmd.smooth,
        tex,
        (verts[0].pos, verts[0].tex),
        verts.get(3).map(|v| (v.pos, v.tex)),
    );
}

/// The pixels of a repainted area that no command drew yet and that are
/// not cleared yet ([`repaint`]): disjoint rectangles, on the stack.
struct Pending {
    rects: [Rect; Pending::MAX],
    len: usize,
}

impl Pending {
    /// Beyond this many rectangles, the pieces left over are cleared at
    /// once (clearing a pixel no command drew yet, early, is the same).
    const MAX: usize = 16;

    fn new(area: Rect) -> Self {
        let mut p = Self {
            rects: [Rect::default(); Self::MAX],
            len: 0,
        };
        if !area.is_empty() {
            p.rects[0] = area;
            p.len = 1;
        }
        p
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Removes `r` from the pending pixels, clearing them first when
    /// `clear` (returns the pixels cleared): each pending rectangle it
    /// overlaps is replaced by the up to four bands around the overlap.
    fn remove(&mut self, t: &mut Target<'_>, r: Rect, clear: bool) -> u64 {
        let mut cleared = 0;
        let mut i = 0;
        while i < self.len {
            let p = self.rects[i];
            let o = p.intersect(&r);
            if o.is_empty() {
                i += 1;
                continue;
            }
            if clear {
                fill(t, o, t.clear());
                cleared += area(&o);
            }
            // this one goes; its bands around `o` are added at the end
            self.len -= 1;
            self.rects[i] = self.rects[self.len];
            let (right, bottom) = (o.x + o.w, o.y + o.h);
            let bands = [
                Rect::new(p.x, p.y, p.w, o.y - p.y),
                Rect::new(p.x, bottom, p.w, p.y + p.h - bottom),
                Rect::new(p.x, o.y, o.x - p.x, o.h),
                Rect::new(right, o.y, p.x + p.w - right, o.h),
            ];
            for b in bands {
                if b.is_empty() {
                    continue;
                }
                if self.len < Self::MAX {
                    self.rects[self.len] = b;
                    self.len += 1;
                } else {
                    fill(t, b, t.clear());
                    cleared += area(&b);
                }
            }
            // (the bands don't overlap `r`: they are skipped when reached)
        }
        cleared
    }

    /// A command writes every pixel of `covered` without reading it: they
    /// are no longer pending, uncleared.
    fn cover(&mut self, t: &mut Target<'_>, covered: Rect) -> u64 {
        self.remove(t, covered, false)
    }

    /// A command may read the pixels of `r`: the pending ones are cleared.
    fn clear_in(&mut self, t: &mut Target<'_>, r: Rect) -> u64 {
        self.remove(t, r, true)
    }
}

/// The areas a frame repaints: at most [`DirtyRects::MAX`] rectangles that
/// don't overlap, so that a few small changes far apart (images fading in
/// at both ends of a menu) don't repaint everything between them. Held on
/// the stack: no allocation.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct DirtyRects {
    rects: [Rect; DirtyRects::MAX],
    len: usize,
}

impl DirtyRects {
    /// Beyond this, the two rectangles whose bounding box adds the least
    /// area are merged: each rectangle costs a walk of the display list.
    const MAX: usize = 8;

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn rects(&self) -> &[Rect] {
        &self.rects[..self.len]
    }

    /// The bounding box of the rectangles.
    fn bounds(&self) -> Rect {
        self.rects()
            .iter()
            .fold(Rect::default(), |acc, r| acc.union(r))
    }

    /// Adds `r`: merged with every rectangle it overlaps, or whose
    /// bounding box with it is no larger than both (adjacent or aligned
    /// rectangles), so that no pixel is painted twice.
    pub(crate) fn add(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        let mut r = r;
        // a merged box can reach other rectangles: until none is left
        let mut i = 0;
        while i < self.len {
            let o = self.rects[i];
            if !o.intersect(&r).is_empty() || area(&o.union(&r)) <= area(&o) + area(&r) {
                r = r.union(&o);
                self.len -= 1;
                self.rects[i] = self.rects[self.len];
                i = 0;
            } else {
                i += 1;
            }
        }
        if self.len < Self::MAX {
            self.rects[self.len] = r;
            self.len += 1;
            return;
        }
        // full: the pair (`r` included, as number `len`) whose bounding
        // box adds the least area is merged
        let at = |i: usize| if i == self.len { r } else { self.rects[i] };
        let mut best = (u64::MAX, 0, 0);
        for a in 0..=self.len {
            for b in a + 1..=self.len {
                let (ra, rb) = (at(a), at(b));
                let growth = area(&ra.union(&rb)).saturating_sub(area(&ra) + area(&rb));
                if growth < best.0 {
                    best = (growth, a, b);
                }
            }
        }
        let (_, a, b) = best;
        let merged = at(a).union(&at(b));
        if b < self.len {
            // two of the list: `r` takes the place of one
            self.rects[b] = r;
        }
        self.len -= 1;
        self.rects[a] = self.rects[self.len];
        // (the box may overlap others)
        self.add(merged);
    }
}

/// The pixels of a rectangle.
fn area(r: &Rect) -> u64 {
    (r.w.max(0) as u64) * (r.h.max(0) as u64)
}

/// The screen areas that differ between two frames, added to `dirty`.
/// Past the common prefix and suffix (commands equal as [`DrawCmd`]s: same
/// state, same vertices), the commands are compared pair by pair (the
/// `i`-th of each list's rest): a pair that differs adds the bounds of
/// both, a command beyond the other list's end its own. A pixel none of
/// these bounds cover is drawn by the same commands in the same order in
/// both frames: it is unchanged. Returns the length of the common prefix:
/// the first commands of `cur` are those of `prev` (see [`LayerCache`]).
fn diff_rects(
    prev: &DisplayList,
    cur: &DisplayList,
    screen: Rect,
    dirty: &mut DirtyRects,
) -> usize {
    let (p, c) = (prev.cmds(), cur.cmds());
    let same = |a: &ListCmd, b: &ListCmd| prev.same_cmd(a, cur, b);
    let prefix = p.iter().zip(c).take_while(|(a, b)| same(a, b)).count();
    let suffix = p[prefix..]
        .iter()
        .rev()
        .zip(c[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let (p, c) = (&p[prefix..p.len() - suffix], &c[prefix..c.len() - suffix]);
    let bounds = |x: Option<&ListCmd>| x.map_or(Rect::default(), |x| x.bounds);
    // consecutive changes that touch (the glyphs of a text) are gathered
    // before they are added
    let mut pending = Rect::default();
    for i in 0..p.len().max(c.len()) {
        let (a, b) = (p.get(i), c.get(i));
        if let (Some(a), Some(b)) = (a, b)
            && same(a, b)
        {
            continue;
        }
        let changed = bounds(a).union(&bounds(b)).intersect(&screen);
        if changed.is_empty() {
            continue;
        }
        if pending.is_empty() || !pending.intersect(&changed).is_empty() {
            pending = pending.union(&changed);
        } else {
            dirty.add(pending);
            pending = changed;
        }
    }
    dirty.add(pending);
    prefix
}

fn fill(t: &mut Target<'_>, r: Rect, color: u32) {
    for y in r.y..r.y + r.h {
        fill_pixels(&mut t.row(y)[r.x as usize..(r.x + r.w) as usize], color);
    }
}

/// `pixels.fill(color)`, eight pixels per store pair: on ARMv7 `fill`
/// stores one pixel at a time (about 3.5 instructions per pixel under
/// qemu-arm, 1.7 this way: `bench_flat_and_appended`).
#[inline]
fn fill_pixels(pixels: &mut [u32], color: u32) {
    let (chunks, rest) = pixels.as_chunks_mut::<8>();
    for c in chunks {
        *c = [color; 8];
    }
    rest.fill(color);
}

/// The pixels a repaint draws into: rows `top..` of the frame (all of it,
/// or a band of rows drawn by one thread), `stride` pixels each.
struct Target<'a> {
    px: &'a mut [u32],
    /// Pixels from a row to the next: pixel (`x`, `y`) is
    /// `px[(y - top) * stride + x]`.
    stride: i32,
    /// The pixels of a row [`row`](Self::row) gives, from the screen's
    /// column 0: `stride` for the frame's rows. More for the rows of an
    /// area that does not start at column 0 ([`rasterize_area_into`]):
    /// a row then overlaps the end of the previous one, where nothing is
    /// drawn (drawing stays in its clip, inside the area).
    width: i32,
    /// The frame row of `px`'s first row.
    top: i32,
    /// Nothing is drawn: the mip levels the commands sample are built
    /// ([`prepare`]).
    prepare: bool,
    /// A half-size frame (P1080-6, see `half`): no mip level is built
    /// but the motion's half-size copies ([`motion_mips`]); the levels
    /// already built are sampled, the base level when none is
    /// ([`BUILT_MIPS_ONLY`]).
    built_mips: bool,
    /// Where turned images keep their sources from a frame to the next
    /// ([`SourceCache`]): the bands of a frame's repaint, not the other
    /// rasterizations.
    sources: Option<&'a SourceCache>,
    /// The still images' 2x2 averages kept by the half-size frames
    /// ([`BoxCache`]): their bands only.
    boxes: Option<&'a BoxCache>,
    /// The frame keeps each pixel's alpha (see `background`): cleared to
    /// transparent black, drawn by the loops that compute the alpha
    /// ([`KEEP_ALPHA`] of the thread that made the frame's bands).
    keep: bool,
    /// A motion's frame at the quality ladder's Q1 or Q2 (see `ladder`).
    motion: MotionDraw<'a>,
}

/// What a frame of a motion at the quality ladder's Q1 or Q2 draws
/// differently (see `ladder`; the default: nothing, every other frame).
#[derive(Debug, Default, Clone, Copy)]
struct MotionDraw<'a> {
    /// The commands that move (Q2), one flag per command of the list
    /// drawn (empty: none).
    moving: &'a [bool],
    /// A frame halved along its columns only (Q1, see `half`): images at
    /// two texels per pixel across and one down take the 2x1 box filter
    /// ([`box_filter::candidate_columns`]).
    columns: bool,
}

impl<'a> Target<'a> {
    /// The color a repaint clears to: black, or transparent black in a
    /// frame keeping its alpha ([`keep`](Self::keep)).
    #[inline]
    fn clear(&self) -> u32 {
        if self.keep { 0 } else { 0xFF00_0000 }
    }

    /// The whole frame, `stride` pixels wide.
    fn new(px: &'a mut [u32], stride: i32) -> Self {
        Self {
            px,
            stride,
            width: stride,
            top: 0,
            prepare: false,
            built_mips: BUILT_MIPS_ONLY.get(),
            sources: None,
            boxes: None,
            keep: false,
            motion: MotionDraw::default(),
        }
    }

    /// The pixels of frame row `y`, indexed by the column.
    #[inline(always)]
    fn row(&mut self, y: i32) -> &mut [u32] {
        let start = ((y - self.top) * self.stride) as usize;
        &mut self.px[start..start + self.width as usize]
    }
}

/// Builds the mip levels `cmd` samples where it draws inside `clip`
/// (`cmd.clip` within the area drawn): what the drawing itself built when
/// it first needed them, done before, so that drawing only reads the
/// textures (see [`with_sampler`]). The same quads, footprints and levels
/// as [`draw_quads`], which this runs without drawing.
fn prepare(cmd: &ListCmd, v: &[Vertex], clip: Rect) {
    if cmd.texture.is_none() {
        return;
    }
    let mut t = Target {
        px: &mut [],
        stride: 0,
        width: 0,
        top: 0,
        prepare: true,
        built_mips: BUILT_MIPS_ONLY.get(),
        sources: None,
        boxes: None,
        keep: false,
        motion: MotionDraw::default(),
    };
    draw_quads(&mut t, clip, cmd, v, None);
}

thread_local! {
    /// The number of the frame the main thread's prepare pass works for
    /// (from 1; 0 for offscreen rasterizations): textures build their
    /// alpha runs when a second frame draws them unchanged
    /// ([`Texture::prepare_alpha_runs`](super::Texture::prepare_alpha_runs)).
    static PREPARE_FRAME: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The main thread draws a half-size frame (P1080-6, see `half`): the
    /// targets made meanwhile build no mip level ([`Target::built_mips`])
    /// but the half-size copies of [`motion_mips`], which go with the
    /// motion.
    static BUILT_MIPS_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The main thread draws a frame composed over the FPGA's background
    /// layer (`background`): the bands made meanwhile keep each pixel's
    /// alpha ([`Target::keep`]).
    static KEEP_ALPHA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`prepare_list`] for the frame numbered `frame` (see `PREPARE_FRAME`).
fn prepare_frame(list: &DisplayList, area: Rect, frame: u64) {
    PREPARE_FRAME.set(frame);
    prepare_list(list, area);
    PREPARE_FRAME.set(0);
}

/// [`prepare`] of each command of `list` drawn over `area`.
fn prepare_list(list: &DisplayList, area: Rect) {
    for (cmd, verts) in list.iter() {
        let clip = cmd.clip.intersect(&area);
        if !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty() {
            prepare(cmd, verts, clip);
        }
    }
}

fn draw(t: &mut Target<'_>, clip: Rect, cmd: &ListCmd, v: &[Vertex], cols: &mut Columns) {
    draw_quads(t, clip, cmd, v, Some(cols));
}

/// [`draw`] of a command that moves in a motion's frame at the quality
/// ladder's Q1 or Q2 ([`MotionDraw::moving`]): its `GL_LINEAR` quads take
/// the nearest texel ([`moving_quad`]): an image (one axis-aligned quad);
/// any other command is drawn as [`draw`] draws it. Out of line and cold,
/// called from [`repaint_n`]'s own copy: the other frames' code stays as
/// it was (no function the frames' code inlines because it has one caller
/// gets a second one).
#[cold]
#[inline(never)]
fn draw_moving(t: &mut Target<'_>, clip: Rect, cmd: &ListCmd, v: &[Vertex], cols: &mut Columns) {
    let image = cmd.kind == Primitive::TriangleStrip && v.len() == 4 && is_rect(v);
    let drawn = image
        && if t.keep {
            moving_quad::<true>(t, clip, cmd, v, cols)
        } else {
            moving_quad::<false>(t, clip, cmd, v, cols)
        };
    if !drawn {
        draw_quads(t, clip, cmd, v, Some(cols));
    }
}

/// [`draw`]; `cols: None` keeps every quad on the general pixel loop
/// (the reference the specialized spans are tested against).
fn draw_quads(
    t: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    v: &[Vertex],
    cols: Option<&mut Columns>,
) {
    // a frame drawn over the FPGA's background layer keeps each pixel's
    // alpha (see `background`): its own copy of the pixel loops, so that
    // the other frames run the loops they always ran
    if t.keep {
        draw_quads_k::<true>(t, clip, cmd, v, cols);
    } else {
        draw_quads_k::<false>(t, clip, cmd, v, cols);
    }
}

/// [`draw_quads`], keeping each pixel's alpha with `K` (see [`mix_k`]).
fn draw_quads_k<const K: bool>(
    t: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    v: &[Vertex],
    mut cols: Option<&mut Columns>,
) {
    match cmd.kind {
        // (untextured)
        Primitive::Lines if t.prepare => {}
        Primitive::Lines => {
            for pair in v.as_chunks::<2>().0 {
                line::<K>(t, clip, cmd, &pair[0], &pair[1]);
            }
        }
        Primitive::TriangleStrip => {
            let mut i = 0;
            while i + 2 < v.len() {
                if i + 3 < v.len() && is_rect(&v[i..i + 4]) {
                    rect::<K>(t, clip, cmd, &v[i..i + 4], cols.as_deref_mut());
                    i += 2;
                } else {
                    let tri = [&v[i], &v[i + 1], &v[i + 2]];
                    if cols.is_some() {
                        triangle::draw::<K>(t, clip, cmd, tri);
                    } else {
                        triangle::general::<K>(t, clip, cmd, tri);
                    }
                    i += 1;
                }
            }
        }
    }
}

/// What a command drawn first over `area` does to it (see
/// [`layer`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Writes no pixel of `area`.
    Empty,
    /// Writes every pixel of this rectangle of `area`, and no other, with
    /// a value that doesn't depend on the pixel under it: clearing it
    /// first is useless.
    Opaque(Rect),
    /// Anything else (or not known).
    Other,
}

/// What `cmd` (with vertices `v`) does to `area` when it is the first
/// command drawn there. It is [`Layer::Empty`] or [`Layer::Opaque`] only
/// for a single axis-aligned quad: empty when [`rect`] draws no pixel of
/// it (the same spans), opaque over the pixels [`rect`] draws there when
/// it is blended with `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, with opaque
/// vertex colors and no texture or an opaque one (its mip levels are
/// opaque too): [`blend`] and [`over`] then store the source as is, and
/// [`modulate`] of two alphas of 255 is 255.
fn layer(cmd: &ListCmd, v: &[Vertex], area: Rect) -> Layer {
    if cmd.kind != Primitive::TriangleStrip || v.len() != 4 || !is_rect(v) {
        return Layer::Other;
    }
    let clip = cmd.clip.intersect(&area);
    let (px0, px1) = span(v[0].pos.x, v[2].pos.x, clip.x, clip.x + clip.w);
    let (py0, py1) = span(v[0].pos.y, v[1].pos.y, clip.y, clip.y + clip.h);
    if px0 >= px1 || py0 >= py1 {
        return Layer::Empty;
    }
    let opaque = (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && v.iter().all(|v| v.col & 0xFF == 0xFF)
        && cmd.texture.as_ref().is_none_or(|t| t.is_opaque());
    if opaque {
        Layer::Opaque(Rect::new(px0, py0, px1 - px0, py1 - py0))
    } else {
        Layer::Other
    }
}

/// ES quad layout: 0 = top-left, 1 = bottom-left, 2 = top-right,
/// 3 = bottom-right, with texture coordinates following the edges.
fn is_rect(q: &[Vertex]) -> bool {
    q[0].pos.x == q[1].pos.x
        && q[2].pos.x == q[3].pos.x
        && q[0].pos.y == q[2].pos.y
        && q[1].pos.y == q[3].pos.y
        && q[0].pos.x != q[2].pos.x
        && q[0].pos.y != q[1].pos.y
        && q[0].tex.x == q[1].tex.x
        && q[2].tex.x == q[3].tex.x
        && q[0].tex.y == q[2].tex.y
        && q[1].tex.y == q[3].tex.y
}

/// Unpacks an ES `0xRRGGBBAA` color to `[r, g, b, a]`.
fn rgba(c: u32) -> [u32; 4] {
    [c >> 24, (c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF]
}

#[inline(always)]
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

enum Texels<'a> {
    Rgba(&'a [u32]),
    Alpha(&'a [u8]),
}

struct Sampler<'a> {
    texels: Texels<'a>,
    w: i32,
    h: i32,
    repeat: bool,
}

impl Sampler<'_> {
    /// Texel row (or column, with `n` = the width) of a 16.16 fixed-point
    /// texel coordinate: [`fetch`](Self::fetch)'s wrapping or clamping.
    #[inline(always)]
    fn wrap(&self, t: i64, n: i32) -> i32 {
        let i = (t >> 16) as i32;
        if self.repeat {
            i.rem_euclid(n)
        } else {
            i.clamp(0, n - 1)
        }
    }

    /// Texel at 16.16 fixed-point texel coordinates, as `[r, g, b, a]`.
    #[inline(always)]
    fn fetch(&self, u: i64, v: i64) -> [u32; 4] {
        let (mut x, mut y) = ((u >> 16) as i32, (v >> 16) as i32);
        if self.repeat {
            x = x.rem_euclid(self.w);
            y = y.rem_euclid(self.h);
        } else {
            x = x.clamp(0, self.w - 1);
            y = y.clamp(0, self.h - 1);
        }
        let i = (y * self.w + x) as usize;
        match self.texels {
            Texels::Rgba(p) => {
                let p = p[i];
                [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF, p >> 24]
            }
            Texels::Alpha(p) => [255, 255, 255, u32::from(p[i])],
        }
    }

    /// The two texels (rows or columns, `n` = the height or the width)
    /// `GL_LINEAR` blends at a texel coordinate in 24.8 fixed point, half a
    /// texel already subtracted (see [`Quad::u_linear`]), and the 8-bit
    /// weight of the second: wrapped (`GL_REPEAT`) or clamped
    /// (`GL_CLAMP_TO_EDGE`) like [`wrap`](Self::wrap).
    #[inline(always)]
    fn taps(&self, t: i32, n: i32) -> (u32, u32, u32) {
        let (i, w) = (t >> 8, (t & 0xFF) as u32);
        let (a, b) = if self.repeat {
            (i.rem_euclid(n), (i + 1).rem_euclid(n))
        } else {
            (i.clamp(0, n - 1), (i + 1).clamp(0, n - 1))
        };
        (a as u32, b as u32, w)
    }

    /// The `GL_LINEAR` sample at 24.8 fixed-point texel coordinates (see
    /// [`taps`](Self::taps)), as `[r, g, b, a]`: [`bilinear`] of the four
    /// texels around it (the alpha textures of font atlases are filtered
    /// with Batocera's rendering only, see [`DrawCmd::smooth`]).
    #[inline(always)]
    fn fetch_linear(&self, u: i32, v: i32) -> [u32; 4] {
        let (x0, x1, wx) = self.taps(u, self.w);
        let (y0, y1, wy) = self.taps(v, self.h);
        let (r0, r1) = ((y0 * self.w as u32) as usize, (y1 * self.w as u32) as usize);
        match self.texels {
            Texels::Rgba(p) => {
                let t = bilinear(
                    [p[r0 + x0 as usize], p[r0 + x1 as usize]],
                    [p[r1 + x0 as usize], p[r1 + x1 as usize]],
                    wx,
                    wy,
                );
                [(t >> 16) & 0xFF, (t >> 8) & 0xFF, t & 0xFF, t >> 24]
            }
            Texels::Alpha(p) => {
                // the alpha as the packed texels' blue channel
                let a = |i: usize| u32::from(p[i]);
                let t = bilinear(
                    [a(r0 + x0 as usize), a(r0 + x1 as usize)],
                    [a(r1 + x0 as usize), a(r1 + x1 as usize)],
                    wx,
                    wy,
                );
                [255, 255, 255, t & 0xFF]
            }
        }
    }
}

/// `a + floor((b - a) * w / 256)` of each 8-bit channel of two packed
/// texels, `w` in 0-255: llvmpipe's linear interpolation of 8-bit texels
/// (`lp_build_lerp` with 8-bit weights), written as the non-negative
/// `(a * (256 - w) + b * w) >> 8` so that two channels share a 32-bit
/// lane pair (each lane at most 255 * 256 < 65,536: no carry).
#[inline(always)]
fn lerp_texel(a: u32, b: u32, w: u32) -> u32 {
    let iw = 256 - w;
    let rb = (((a & 0x00FF_00FF) * iw + (b & 0x00FF_00FF) * w) >> 8) & 0x00FF_00FF;
    let ag = (((a >> 8) & 0x00FF_00FF) * iw + ((b >> 8) & 0x00FF_00FF) * w) & 0xFF00_FF00;
    rb | ag
}

/// `GL_LINEAR` of four packed texels (`[left, right]` of the two rows) with
/// 8-bit weights: along the row first, then between the rows, each step
/// rounded to 8 bits, as llvmpipe filters 8-bit textures.
#[inline(always)]
fn bilinear(row0: [u32; 2], row1: [u32; 2], wx: u32, wy: u32) -> u32 {
    lerp_texel(
        lerp_texel(row0[0], row0[1], wx),
        lerp_texel(row1[0], row1[1], wx),
        wy,
    )
}

/// Blends source `[r, g, b, a]` onto a `0xFFRRGGBB` destination pixel.
#[inline]
fn blend(dst: &mut u32, s: [u32; 4], src_f: Blend, dst_f: Blend) {
    blend_k::<false>(dst, s, src_f, dst_f);
}

/// [`blend`]; with `K`, source-over keeps the alpha byte as [`mix_k`]
/// does (the other blends write an opaque pixel: frames drawn over the
/// FPGA's background layer have none, see `background`).
#[inline(always)]
fn blend_k<const K: bool>(dst: &mut u32, s: [u32; 4], src_f: Blend, dst_f: Blend) {
    let d = [(*dst >> 16) & 0xFF, (*dst >> 8) & 0xFF, *dst & 0xFF];
    let out = if (src_f, dst_f) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) {
        match s[3] {
            0 => return,
            255 => [s[0], s[1], s[2]],
            a if K => {
                let ia = 255 - a;
                let alpha = a + mul255(*dst >> 24, ia);
                *dst = alpha << 24
                    | (mul255(s[0], a) + mul255(d[0], ia)) << 16
                    | (mul255(s[1], a) + mul255(d[1], ia)) << 8
                    | (mul255(s[2], a) + mul255(d[2], ia));
                return;
            }
            a => {
                let ia = 255 - a;
                [
                    mul255(s[0], a) + mul255(d[0], ia),
                    mul255(s[1], a) + mul255(d[1], ia),
                    mul255(s[2], a) + mul255(d[2], ia),
                ]
            }
        }
    } else {
        let factor = |f: Blend, c: usize| -> u32 {
            match f {
                Blend::Zero => 0,
                Blend::One => 255,
                Blend::SrcColor => s[c],
                Blend::OneMinusSrcColor => 255 - s[c],
                Blend::SrcAlpha => s[3],
                Blend::OneMinusSrcAlpha => 255 - s[3],
                Blend::DstColor => d[c],
                Blend::OneMinusDstColor => 255 - d[c],
                // The framebuffer has no alpha channel, it reads as 1.
                Blend::DstAlpha => 255,
                Blend::OneMinusDstAlpha => 0,
            }
        };
        let mut o = [0u32; 3];
        for (c, out) in o.iter_mut().enumerate() {
            *out = (mul255(s[c], factor(src_f, c)) + mul255(d[c], factor(dst_f, c))).min(255);
        }
        o
    };
    *dst = 0xFF00_0000 | out[0] << 16 | out[1] << 8 | out[2];
}

#[inline(always)]
fn modulate(t: [u32; 4], c: [u32; 4]) -> [u32; 4] {
    [
        mul255(t[0], c[0]),
        mul255(t[1], c[1]),
        mul255(t[2], c[2]),
        mul255(t[3], c[3]),
    ]
}

fn lerp_col(a: [u32; 4], b: [u32; 4], t: f32) -> [u32; 4] {
    let t = (t.clamp(0.0, 1.0) * 256.0) as u32;
    let mix = |x: u32, y: u32| (x * (256 - t) + y * t) >> 8;
    [
        mix(a[0], b[0]),
        mix(a[1], b[1]),
        mix(a[2], b[2]),
        mix(a[3], b[3]),
    ]
}

/// Pixels `[start, end)` whose centers lie between edges `a` and `b`.
fn span(a: f32, b: f32, lo: i32, hi: i32) -> (i32, i32) {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    (
        (math::ceil(a - 0.5) as i32).max(lo),
        (math::ceil(b - 0.5) as i32).min(hi),
    )
}

/// Runs `f` with a sampler for the command's texture, picking a mip level
/// matching `texels_per_pixel`. `None` means untextured (white).
///
/// With `build` (the [`prepare`] pass), only builds the mip level, and `f`
/// is not run. Otherwise the level was built: drawing reads the textures
/// without borrowing them (no `RefCell` flag, no `Rc` count changes), so
/// that the helper thread and the main thread draw from the same textures
/// at once ([`RenderJob`]). With `built_mips` ([`Target::built_mips`]) no
/// level is built, and the deepest level built so far up to the wanted
/// one is sampled, the base level when none is. `motion`, if not 0: the
/// level of a half-size motion frame's copy ([`motion_mips`]), built by
/// the `build` pass and sampled.
// the textures read during a frame (see the unsafe policy, docs/ARCHITECTURE.md)
#[allow(unsafe_code)]
fn with_sampler(
    cmd: &ListCmd,
    texels_per_pixel: f32,
    build: bool,
    (built_mips, motion): (bool, usize),
    f: impl FnOnce(Option<&Sampler<'_>>),
) {
    let Some(tex) = &cmd.texture else {
        if !build {
            f(None);
        }
        return;
    };
    if build {
        if motion > 0 {
            motion_mips::want(tex, motion, PREPARE_FRAME.get());
            return;
        }
        if tex.mip_wanted(texels_per_pixel) == 0 {
            tex.prepare_alpha_runs(PREPARE_FRAME.get());
        }
        if !built_mips {
            drop(tex.mip_for(texels_per_pixel));
        }
        return;
    }
    let wanted = if motion > 0 {
        motion
    } else {
        tex.mip_wanted(texels_per_pixel)
    };
    if wanted > 0 {
        // SAFETY: no texture changes while a frame is drawn: the levels
        // were built by the `prepare` pass, and the texels and levels are
        // only written between frames (uploads, `clear_mips`), on the main
        // thread, which is drawing now. A shared view of the vector,
        // without its borrow flag, is a read of memory no one writes.
        let mips = unsafe { &*tex.mips.as_ptr() };
        // (a 1x1 texture has no level below its base; a half-size frame
        // builds none)
        debug_assert!(
            !mips.is_empty() || (tex.width <= 1 && tex.height <= 1) || built_mips,
            "mip levels not prepared"
        );
        if let Some(level) = mips.get(wanted - 1).or(mips.last()) {
            let s = Sampler {
                texels: Texels::Rgba(&level.pixels),
                w: level.width as i32,
                h: level.height as i32,
                repeat: tex.repeat(),
            };
            f(Some(&s));
            return;
        }
    }
    // SAFETY: as above, the texels are not written while a frame is drawn.
    let pixels = unsafe { &*tex.pixels.as_ptr() };
    let texels = match pixels {
        Pixels::Rgba(p) => Texels::Rgba(p),
        Pixels::Alpha(p) => Texels::Alpha(p),
    };
    debug_assert_eq!(
        matches!(texels, Texels::Alpha(_)),
        tex.kind() == TextureType::Alpha
    );
    let s = Sampler {
        texels,
        w: tex.width() as i32,
        h: tex.height() as i32,
        repeat: tex.repeat(),
    };
    f(Some(&s));
}

/// An axis-aligned quad, set up for its pixel loops: the pixels it covers
/// (`[px0, px1)` x `[py0, py1)`, clipped), its edges, its corner colors
/// and its 16.16 fixed-point texel stepping.
#[derive(Clone, Copy)]
struct Quad {
    px0: i32,
    px1: i32,
    py0: i32,
    py1: i32,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    /// Top-left, bottom-left, top-right, bottom-right, as `[r, g, b, a]`.
    colors: [[u32; 4]; 4],
    /// The four corners have the same color.
    flat: bool,
    /// `u` of the first pixel of a row, and per pixel.
    u_start: i64,
    u_step: i64,
    /// Top texture coordinate, per pixel, and the texel scale.
    v0: f32,
    dv_dy: f32,
    fy: f32,
    /// Sampled with `GL_LINEAR` (see [`rect`]): left texture coordinate
    /// and per pixel, and the sampled texture's size.
    linear: bool,
    u0: f32,
    du_dx: f32,
    sw: f32,
    sh: f32,
}

impl Quad {
    /// `v` of the pixel row `py`.
    #[inline(always)]
    fn v(&self, py: i32) -> i64 {
        math::to_i64((self.v0 + (py as f32 + 0.5 - self.y0) * self.dv_dy) * self.fy)
    }

    /// `GL_LINEAR`'s texel coordinate of the pixel column `px`, minus half
    /// a texel, in 24.8 fixed point: as llvmpipe computes it (the texture
    /// coordinate at the pixel center times the size and 256, truncated,
    /// minus 128). Computed from the column itself, not stepped, so a
    /// pixel gets the same sample whatever part of the quad is redrawn.
    #[inline(always)]
    fn u_linear(&self, px: i32) -> i32 {
        ((self.u0 + (px as f32 + 0.5 - self.x0) * self.du_dx) * self.sw * 256.0) as i32 - 128
    }

    /// [`u_linear`](Self::u_linear) of the pixel row `py`.
    #[inline(always)]
    fn v_linear(&self, py: i32) -> i32 {
        ((self.v0 + (py as f32 + 0.5 - self.y0) * self.dv_dy) * self.sh * 256.0) as i32 - 128
    }
}

/// `cols: None` draws on the general pixel loop only (see [`draw_quads`]).
fn rect<const K: bool>(
    t: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    q: &[Vertex],
    cols: Option<&mut Columns>,
) {
    with_quad(clip, cmd, q, t.prepare, t.built_mips, |quad, sampler| {
        let fast = cols.is_some_and(|cols| flat_spans::<K>(t, cmd, quad, sampler, cols));
        if !fast {
            rect_general::<K>(t, cmd, quad, sampler);
        }
    });
}

/// The axis-aligned quad `q` of `cmd`, which moves in a motion's frame
/// at the ladder's [`Rung::Nearest`](ladder::Rung::Nearest) or
/// [`Rung::Axis`](ladder::Rung::Axis) (Q2, see `ladder`), when it is
/// sampled with `GL_LINEAR` from RGBA texels in a flat color blended
/// source-over (an image): drawn with the nearest texel of the level its
/// footprint samples, the texel the general loop samples for a nearest
/// quad ([`moving_rows`]); in a frame halved along an axis, an image the
/// box filter takes (two texels per pixel on texel corners) keeps it.
/// Returns false (nothing drawn) for any other quad: [`rect`] draws it.
/// Not ES's pixels: motion frames only (the owner's decision of
/// 2026-11-29).
#[cold]
#[inline(never)]
fn moving_quad<const K: bool>(
    t: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    q: &[Vertex],
    cols: &mut Columns,
) -> bool {
    let mut drawn = false;
    with_quad(clip, cmd, q, t.prepare, t.built_mips, |quad, sampler| {
        let Some(sm) = sampler else {
            return;
        };
        let Texels::Rgba(p) = sm.texels else {
            return;
        };
        if !quad.linear
            || !quad.flat
            || (cmd.src, cmd.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        {
            return;
        }
        let opaque = cmd.texture.as_ref().is_some_and(|t| t.is_opaque());
        drawn = (t.built_mips && half_frame_box::<K>(t, cmd, quad, sampler, cols)) || {
            let runs = if opaque { None } else { alpha_runs(cmd, sm) };
            moving_rows::<K>(t, quad, sm, (p, opaque, runs), cols);
            true
        };
    });
    drawn
}

/// [`moving_quad`]'s pixel loop: the texel column of each pixel column
/// computed once (the 16.16 stepping and the wrapping or clamping of
/// [`Sampler::fetch`]: the texel the general loop samples), then each
/// row's texels gathered, tinted by the quad's color and blended over the
/// frame (`simd::tint`, `simd::over`, as the box filter does; opaque
/// texels in an opaque color are written as they are). A loop of its own,
/// not [`rect_spans`]'s: a second caller of that function (and so of the
/// functions it inlines) moved the register allocation of the span loops
/// the frames inline, 2.7 % more ARMv7 instructions on `spans/game list`,
/// which draws no motion frame.
///
/// With the texture's alpha runs (`runs`, the level sampled), each row
/// draws only the columns from the first to the last whose texel is not
/// transparent ([`visible`]): a transparent texel, tinted, stays
/// transparent, and `over` leaves the pixel under it as it is.
fn moving_rows<const K: bool>(
    t: &mut Target<'_>,
    quad: &Quad,
    sm: &Sampler<'_>,
    (p, opaque, runs): (&[u32], bool, Option<&AlphaRuns>),
    cols: &mut Columns,
) {
    let Columns {
        cols: columns,
        texels,
        ..
    } = cols;
    let (x0, x1) = (
        quad.px0.unsigned_abs() as usize,
        quad.px1.unsigned_abs() as usize,
    );
    columns.clear();
    let mut u = quad.u_start;
    for _ in x0..x1 {
        columns.push(sm.wrap(u, sm.w).unsigned_abs());
        u += quad.u_step;
    }
    let tint = (quad.colors[0] != [255; 4]).then(|| argb(quad.colors[0]));
    let direct = opaque && quad.colors[0][3] == 255;
    if !direct {
        texels.resize(x1 - x0, 0);
    }
    let tw = sm.w.unsigned_abs() as usize;
    // (the texel columns follow the pixels' in order: clamped, as `runs`
    // are only for clamped textures)
    let rising = quad.u_step >= 0;
    for py in quad.py0..quad.py1 {
        let y = sm.wrap(quad.v(py), sm.h).unsigned_abs();
        let (from, to) = match runs {
            None => (0, x1 - x0),
            Some(runs) => {
                let Some((lo, hi)) = visible(runs, y, sm.w.unsigned_abs()) else {
                    continue;
                };
                if rising {
                    (
                        columns.partition_point(|&c| c < lo),
                        columns.partition_point(|&c| c < hi),
                    )
                } else {
                    (
                        columns.partition_point(|&c| c >= hi),
                        columns.partition_point(|&c| c >= lo),
                    )
                }
            }
        };
        let row = &p[y as usize * tw..][..tw];
        let out = &mut t.row(py)[x0 + from..x0 + to];
        let dst: &mut [u32] = if direct { out } else { &mut texels[from..to] };
        for (d, &x) in dst.iter_mut().zip(&columns[from..to]) {
            *d = row[x as usize];
        }
        if let Some(factor) = tint {
            simd::tint(dst, factor);
        }
        if !direct {
            simd::over::<K>(&mut t.row(py)[x0 + from..x0 + to], &texels[from..to]);
        }
    }
}

/// The texel columns `[lo, hi)` of row `y` (of `tw` texels) from the first
/// to the last that is not transparent, by the alpha runs' groups; `None`
/// when the whole row is.
fn visible(runs: &AlphaRuns, y: u32, tw: u32) -> Option<(u32, u32)> {
    let mut span = None;
    let mut it = runs.row(y as usize).peekable();
    while let Some((start, kind)) = it.next() {
        if kind != AlphaRuns::CLEAR {
            let end = it.peek().map_or(tw, |&(next, _)| next);
            span = Some((span.map_or(start, |(lo, _)| lo), end));
        }
    }
    span
}

/// [`rect_spans`], a half-size frame's quads trying [`half_frame_box`]
/// first.
fn flat_spans<const K: bool>(
    t: &mut Target<'_>,
    cmd: &ListCmd,
    quad: &Quad,
    sampler: Option<&Sampler<'_>>,
    cols: &mut Columns,
) -> bool {
    (t.built_mips && half_frame_box::<K>(t, cmd, quad, sampler, cols))
        || rect_spans::<K>(t, cmd, quad, sampler, cols)
}

/// A half-size motion frame's image ([`Target::built_mips`]) at two
/// texels per pixel on texel corners: the 2x2 box average
/// ([`box_filter::draw`]), for the quads [`rect_spans`] would sample with
/// `GL_LINEAR` from RGBA texels (a flat color blended source-over, more
/// than one texel). Returns false (nothing drawn) for any other quad.
///
/// Called before [`rect_spans`], not from its `GL_LINEAR` branch: there,
/// the call made the code of its other loops slower (2 % more
/// instructions per frame on `spans/game list` under qemu-arm, which
/// draws no half-size frame). Out of line, for the same reason.
#[inline(never)]
fn half_frame_box<const K: bool>(
    t: &mut Target<'_>,
    cmd: &ListCmd,
    quad: &Quad,
    sampler: Option<&Sampler<'_>>,
    cols: &mut Columns,
) -> bool {
    let Some(sm) = sampler else {
        return false;
    };
    let Some(p) = box_texels(cmd, quad, sm, t.motion.columns) else {
        return false;
    };
    #[cfg(feature = "perf-stats")]
    note_path(Timer::ImageLinear);
    // (the averages of a still image kept from the frame before)
    let kept = t
        .boxes
        .zip(cmd.texture.as_ref())
        .and_then(|(boxes, tex)| boxes.find((tex.id(), tex.version()), [sm.w, sm.h]));
    let (x0, x1) = (quad.px0.unsigned_abs(), quad.px1.unsigned_abs());
    let (stride, top) = (t.stride, t.top);
    let row = move |py: i32| {
        let start = ((py - top) * stride).unsigned_abs();
        start as usize + x0 as usize..start as usize + x1 as usize
    };
    box_filter::draw::<K>(
        t.px,
        row,
        sm,
        p,
        quad,
        quad.colors[0],
        cmd.texture.as_ref().is_some_and(|t| t.is_opaque()),
        cols,
        kept,
    )
}

/// The RGBA texels `sm` gives the quad `quad` of `cmd` when it is one
/// [`half_frame_box`] may draw with the box filter: a flat color blended
/// source-over, `GL_LINEAR` at two texels per pixel ([`box_filter::candidate`];
/// with `columns`, a frame halved along its columns only, also two
/// across and one down, [`box_filter::candidate_columns`]), more than one
/// texel.
fn box_texels<'s>(
    cmd: &ListCmd,
    quad: &Quad,
    sm: &Sampler<'s>,
    columns: bool,
) -> Option<&'s [u32]> {
    let Texels::Rgba(p) = sm.texels else {
        return None;
    };
    (quad.flat
        && quad.linear
        && (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && (box_filter::candidate(quad) || (columns && box_filter::candidate_columns(quad)))
        && uniform_texel(sm, p, quad).is_none())
    .then_some(p)
}

/// Sets up the axis-aligned quad `q` of `cmd` drawn inside `clip` for its
/// pixel loops, and runs `f` with it and its sampler ([`with_sampler`]),
/// unless it draws no pixel there. With `build` (the [`prepare`] pass),
/// only builds the mip level it samples: `f` is not run. `built_mips`:
/// [`Target::built_mips`].
fn with_quad(
    clip: Rect,
    cmd: &ListCmd,
    q: &[Vertex],
    build: bool,
    built_mips: bool,
    f: impl FnOnce(&Quad, Option<&Sampler<'_>>),
) {
    let (x0, x1) = (q[0].pos.x, q[2].pos.x);
    let (y0, y1) = (q[0].pos.y, q[1].pos.y);
    let (px0, px1) = span(x0, x1, clip.x, clip.x + clip.w);
    let (py0, py1) = span(y0, y1, clip.y, clip.y + clip.h);
    if px0 >= px1 || py0 >= py1 {
        return;
    }
    let colors = [
        rgba(q[0].col),
        rgba(q[1].col),
        rgba(q[2].col),
        rgba(q[3].col),
    ];
    let flat = q.iter().all(|v| v.col == q[0].col);
    // the footprint in texels of the image's own size (`OptimizeVRAM`
    // reduced textures: see `Texture::mip_for`)
    let (tw, th) = cmd.texture.as_ref().map_or((1.0, 1.0), |t| {
        (t.full_width() as f32, t.full_height() as f32)
    });
    let du_dx = (q[2].tex.x - q[0].tex.x) / (x1 - x0);
    let dv_dy = (q[1].tex.y - q[0].tex.y) / (y1 - y0);
    let footprint = (du_dx * tw).abs().max((dv_dy * th).abs());
    // ES's textures minify with `GL_LINEAR` and magnify with `GL_NEAREST`,
    // without mipmaps (`Renderer_GL21` `createTexture`): GL picks the
    // minification filter where the footprint (rho) is above one texel
    // per pixel. Above two, the software renderer samples its box-filtered
    // mip levels instead (`Texture::mip_for`, and `OptimizeVRAM` relies on
    // them); between one and two it samples the base level like GL, with
    // its bilinear filter (a nearest sample there drew minified logos and
    // bars with harder edges than ES).
    //
    // Batocera's rendering filters the textures it creates `linear` both
    // ways (`cmd.smooth`): the same bilinear filter magnifies them, and
    // minifies font atlases (no mip levels) at any footprint. A quad whose
    // pixel centers fall on texel centers (a texture drawn at its size on
    // whole pixels: glyphs, most images) samples one texel: the nearest
    // loops draw it, bit for bit.
    let linear = if cmd.smooth {
        let alpha = cmd
            .texture
            .as_ref()
            .is_some_and(|t| t.kind() == TextureType::Alpha);
        (footprint < 2.0 || alpha) && !on_texel_centers(cmd, q, du_dx, dv_dy)
    } else {
        cmd.texture
            .as_ref()
            .is_some_and(|t| t.linear() && t.kind() == TextureType::Rgba)
            && footprint > 1.0
            && footprint < 2.0
    };
    // a half-size frame of a motion samples a half-size copy of an image
    // it reads at 1.8 texels per pixel or more each way, with the nearest
    // texel (the owner's decision of 2026-12-05, see `motion_mips`)
    #[allow(
        clippy::cast_precision_loss,
        reason = "screen coordinates and texture sizes, far below 2^24"
    )]
    let motion = if built_mips {
        cmd.texture.as_ref().and_then(|tex| {
            // the texel coordinate of the quad's own first pixel center
            // and the texels per pixel, in the texels held
            let along = |a: f32, b: f32, t: f32, d: f32, n: u32| {
                let first = span(a, b, i32::MIN, i32::MAX).0 as f32 + 0.5;
                let n = n as f32;
                ((t + (first - a) * d) * n, d * n)
            };
            let axes = [
                along(x0, x1, q[0].tex.x, du_dx, tex.width()),
                along(y0, y1, q[0].tex.y, dv_dy, tex.height()),
            ];
            motion_mips::level(tex, [du_dx * tw, dv_dy * th], axes, build)
        })
    } else {
        None
    };
    // otherwise it samples the levels already built, the base level when
    // none is (P1080-6): minified with the bilinear filter, as GL's
    // `GL_LINEAR` (between one and two texels per pixel of the level
    // sampled, a 2x2 average at the half-size frame's sample points)
    let linear = motion.is_none()
        && (linear
            || (built_mips
                && cmd
                    .texture
                    .as_ref()
                    .is_some_and(|tex| tex.mip_wanted(footprint) > 0)));
    let levels = (built_mips, motion.map_or(0, |(level, _)| level));
    with_sampler(cmd, footprint, build, levels, |sampler| {
        let (sw, sh) = sampler.map_or((1.0, 1.0), |s| (s.w as f32, s.h as f32));
        let fx = 65536.0 * sw;
        let fy = 65536.0 * sh;
        let u_step = math::to_i64(du_dx * fx);
        // `u` steps from the quad's own first pixel column, wherever the
        // clip starts: a pixel gets the same texel whatever part of the
        // quad is redrawn (a dirty rectangle cutting through an image
        // repaints exactly what was there). Unclipped quads start there.
        let full_px0 = span(x0, x1, i32::MIN, i32::MAX).0;
        let u_start = math::to_i64((q[0].tex.x + (full_px0 as f32 + 0.5 - x0) * du_dx) * fx)
            + (i64::from(px0) - i64::from(full_px0)) * u_step;
        // a motion's copy read on its texel edges: a quarter of a texel on
        // (`motion_mips::on_edges`)
        let (u_start, v0) = match motion {
            Some((_, [across, down])) if across || down => (
                u_start + if across { 0x4000 } else { 0 },
                q[0].tex.y + if down { 0.25 / sh } else { 0.0 },
            ),
            _ => (u_start, q[0].tex.y),
        };
        let quad = Quad {
            px0,
            px1,
            py0,
            py1,
            x0,
            x1,
            y0,
            y1,
            colors,
            flat,
            u_start,
            u_step,
            v0,
            dv_dy,
            fy,
            linear,
            u0: q[0].tex.x,
            du_dx,
            sw,
            sh,
        };
        f(&quad, sampler);
    });
}

/// Whether a `GL_LINEAR` sample of every pixel of the axis-aligned quad
/// `q` is a single texel of the command's texture (its base level): one
/// texel per pixel each way (`du_dx`, `dv_dy`: texture coordinates per
/// pixel), the left and top edges on pixel edges and their texture
/// coordinates on texel edges. Nearest sampling then gives the same
/// texels.
fn on_texel_centers(cmd: &ListCmd, q: &[Vertex], du_dx: f32, dv_dy: f32) -> bool {
    let Some(tex) = &cmd.texture else {
        return true;
    };
    let (w, h) = (tex.width() as f32, tex.height() as f32);
    // a texel edge within 1/512 texel: the filter's 8-bit weight is 0
    let whole = |x: f32| (x - x.round()).abs() < 1.0 / 512.0;
    whole(du_dx.abs() * w)
        && du_dx.abs() * w > 0.5
        && whole(dv_dy.abs() * h)
        && dv_dy.abs() * h > 0.5
        && q[0].pos.x.fract() == 0.0
        && q[0].pos.y.fract() == 0.0
        && whole(q[0].tex.x * w)
        && whole(q[0].tex.y * h)
}

/// The general pixel loop of [`rect`]: any colors, texture and blend
/// factors, one texel fetch, modulation and blend per pixel.
fn rect_general<const K: bool>(
    t: &mut Target<'_>,
    cmd: &ListCmd,
    quad: &Quad,
    sampler: Option<&Sampler<'_>>,
) {
    let Quad {
        px0,
        px1,
        py0,
        py1,
        x0,
        x1,
        y0,
        y1,
        colors,
        flat,
        u_start,
        u_step,
        ..
    } = *quad;
    #[cfg(feature = "perf-stats")]
    note_path(Timer::General);
    // tests: the box filter's reference, the weights near 128 taken as 128
    #[cfg(test)]
    let snap = box_filter::snapping();
    for py in py0..py1 {
        let ty = (py as f32 + 0.5 - y0) / (y1 - y0);
        let v = quad.v(py);
        let v_linear = quad.v_linear(py);
        #[cfg(test)]
        let v_linear = if snap {
            box_filter::snapped(v_linear)
        } else {
            v_linear
        };
        let row = t.row(py);
        let (left, right) = (
            lerp_col(colors[0], colors[1], ty),
            lerp_col(colors[2], colors[3], ty),
        );
        let mut u = u_start;
        for px in px0..px1 {
            let c = if flat {
                colors[0]
            } else {
                lerp_col(left, right, (px as f32 + 0.5 - x0) / (x1 - x0))
            };
            let s = match sampler {
                Some(sm) if quad.linear => {
                    let u_linear = quad.u_linear(px);
                    #[cfg(test)]
                    let u_linear = if snap {
                        box_filter::snapped(u_linear)
                    } else {
                        u_linear
                    };
                    modulate(sm.fetch_linear(u_linear, v_linear), c)
                }
                Some(sm) => modulate(sm.fetch(u, v), c),
                None => c,
            };
            blend_k::<K>(&mut row[px as usize], s, cmd.src, cmd.dst);
            u += u_step;
        }
    }
}

// ---------------------------------------------------------------------------
// Specialized spans.
//
// Nearly every pixel ES draws is a flat-colored quad blended with
// `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`: a solid rectangle, an image (often
// tiled, often with an opacity or a tint) or a font glyph. For those,
// [`rect_spans`] hoists out of the pixel loop everything [`rect_general`]
// decides per pixel (the color interpolation, the texel wrapping, the
// texture kind, the modulation and the blend factors) and blends packed
// `0x00RR00BB` / `0x00AA00GG` channel pairs with two multiplications
// instead of six. The results are bit-identical to the general loop:
// [`mul255x2`] is [`mul255`] on two channels at once, and the tests below
// compare the two paths over random quads.

/// [`mul255`] of the two 8-bit channels of `0x00XX00YY` by `a` (0-255),
/// still as `0x00XX00YY`: each 16-bit lane holds `x * a + 128` < 65,536,
/// so no lane carries into the other.
#[inline(always)]
fn mul255x2(xy: u32, a: u32) -> u32 {
    let t = xy * a + 0x0080_0080;
    ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
}

/// `0xAARRGGBB` source `s` over the `0xFFRRGGBB` pixel `d`, as [`blend`]
/// with `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`.
#[cfg(test)]
#[inline]
fn over(d: &mut u32, s: u32) {
    over_k::<false>(d, s);
}

/// [`over`], keeping the alpha with `K` ([`mix_k`]).
#[inline(always)]
fn over_k<const K: bool>(d: &mut u32, s: u32) {
    match s >> 24 {
        0 => {}
        // the alpha byte is 0xFF: `s` is the opaque pixel
        255 => *d = s,
        a => *d = mix_k::<K>(*d, s, a),
    }
}

/// `s * a + d * (255 - a)` per channel, [`blend`]'s source-over sum: each
/// channel sum is at most `mul255(255, a) + mul255(255, 255 - a)` = 255,
/// so the lanes don't carry. The alpha lane of the `0x00AA00GG` pair is
/// computed for free and dropped.
#[cfg(test)]
#[inline]
fn mix(d: u32, s: u32, a: u32) -> u32 {
    mix_k::<false>(d, s, a)
}

/// [`mix`]; with `K` (a frame drawn over the FPGA's background layer, see
/// `background`) the alpha lane is kept, with the source's alpha taken as
/// 255: `a + mul255(d_alpha, 255 - a)`, the "over" of the two coverages:
/// how much the layers drawn so far hide what is under them, the color
/// premultiplied by it (over an opaque pixel: 255, the pixel [`mix`]
/// gives). Without `K`, the code of [`mix`] as it always was.
#[inline(always)]
fn mix_k<const K: bool>(d: u32, s: u32, a: u32) -> u32 {
    let ia = 255 - a;
    let rb = mul255x2(s & 0x00FF_00FF, a) + mul255x2(d & 0x00FF_00FF, ia);
    if K {
        let ag =
            mul255x2(((s >> 8) & 0xFF) | 0x00FF_0000, a) + mul255x2((d >> 8) & 0x00FF_00FF, ia);
        rb | ag << 8
    } else {
        let ag = mul255x2((s >> 8) & 0x00FF_00FF, a) + mul255x2((d >> 8) & 0x00FF_00FF, ia);
        0xFF00_0000 | rb | (ag & 0xFF) << 8
    }
}

/// Pixels per chunk of [`over_span`].
const OVER_CHUNK: usize = 8;

/// The sources of a span ([`over_span`]), taken in order a chunk of
/// [`OVER_CHUNK`] at a time without a test per pixel (an iterator's
/// `next` tests its end for each one); there are at least as many as the
/// span's pixels.
trait Sources {
    /// The next [`OVER_CHUNK`] sources.
    fn chunk(&mut self) -> [u32; OVER_CHUNK];
    /// The next source.
    fn one(&mut self) -> u32;
}

/// `0xAARRGGBB` texels in a row.
struct Run<'a>(&'a [u32]);

impl Sources for Run<'_> {
    #[inline(always)]
    fn chunk(&mut self) -> [u32; OVER_CHUNK] {
        let (c, rest) = self.0.split_first_chunk().expect("a source per pixel");
        self.0 = rest;
        *c
    }

    #[inline(always)]
    fn one(&mut self) -> u32 {
        let (c, rest) = self.0.split_first().expect("a source per pixel");
        self.0 = rest;
        *c
    }
}

/// The texel columns of a quad's pixels (a tiled, scaled or filtered
/// image), checked once against the texture's width so that each texel row
/// is gathered without a bounds check per texel: the measured shortcut of
/// the unsafe policy (`docs/ARCHITECTURE.md`, measured in
/// `docs/porting/backend-native.md`).
#[allow(unsafe_code)]
mod checked {
    /// Columns all below `width`, made by [`CheckedCols::new`] only.
    #[derive(Clone, Copy)]
    pub(super) struct CheckedCols<'a> {
        cols: &'a [u32],
        width: usize,
    }

    impl<'a> CheckedCols<'a> {
        /// `cols`, all below `width` (they are `Sampler::wrap`ped or
        /// `Sampler::taps`, wrapped or clamped to the texture's width):
        /// one pass the compiler vectorizes, once per quad. Panics
        /// otherwise.
        #[inline]
        pub(super) fn new(cols: &'a [u32], width: usize) -> Self {
            let max = cols.iter().fold(0, |m, &c| m.max(c));
            assert!(
                cols.is_empty() || (max as usize) < width,
                "texel column {max} outside a texture {width} wide"
            );
            Self { cols, width }
        }

        /// The columns `range` of these.
        #[inline]
        pub(super) fn slice(self, range: std::ops::Range<usize>) -> Self {
            Self {
                cols: &self.cols[range],
                width: self.width,
            }
        }

        /// The texels of `row` at each `N` columns in turn (`N` = 2: the
        /// two taps of a filtered pixel column). Panics when `row` holds
        /// fewer texels than the width (one test per row).
        #[inline(always)]
        pub(super) fn gather<const N: usize, T: Copy>(
            self,
            row: &[T],
        ) -> impl Iterator<Item = [T; N]> {
            assert!(
                row.len() >= self.width,
                "a texel row shorter than its texture"
            );
            let texel = move |x: u32| {
                // SAFETY: `x` is one of the columns, all below `width`
                // (`new`), and `row` holds at least `width` texels (above).
                *unsafe { row.get_unchecked(x as usize) }
            };
            self.cols
                .as_chunks::<N>()
                .0
                .iter()
                .map(move |c| c.map(texel))
        }
    }
}

use checked::CheckedCols;

/// `out[i]` = the texel of `row` at the column `cols[i]`, four columns at
/// a time (the compiler unrolls the loop over a chunk: 6 ARMv7
/// instructions a pixel became 4 on a game list's images).
fn gather_into(cols: CheckedCols<'_>, row: &[u32], out: &mut [u32]) {
    let body = out.len() - out.len() % 4;
    let (head, tail) = out.split_at_mut(body);
    let chunks = cols.slice(0..body).gather::<4, _>(row);
    for (o, texels) in head.as_chunks_mut::<4>().0.iter_mut().zip(chunks) {
        *o = texels;
    }
    let rest = cols.slice(body..body + tail.len()).gather::<1, _>(row);
    for (o, [texel]) in tail.iter_mut().zip(rest) {
        *o = texel;
    }
}

/// [`over`] of each source of `src` onto `dst` (a destination pixel is
/// always opaque), in chunks of [`OVER_CHUNK`] pixels: a chunk of
/// transparent sources is skipped, a chunk of opaque ones copied, any other
/// blended without a branch per pixel: [`mix`] by each source's own alpha
/// is [`over`] (`mul255(x, 255)` is x and `mul255(x, 0)` is 0), and the
/// compiler vectorizes the chunk's loop (NEON, SSE2). Bit for bit the
/// per-pixel [`over`], for the large images with soft edges or partial
/// transparency that dominate drawn frames; not for glyphs (see
/// [`alpha_span`]).
#[cfg(test)]
#[inline]
fn over_span(dst: &mut [u32], src: impl Sources) {
    over_span_k::<false>(dst, src);
}

/// [`over_span`], keeping the alpha with `K` ([`mix_k`]).
#[inline(always)]
fn over_span_k<const K: bool>(dst: &mut [u32], mut src: impl Sources) {
    let (chunks, rest) = dst.as_chunks_mut::<OVER_CHUNK>();
    for d in chunks {
        let s = src.chunk();
        let all = s.iter().fold(!0u32, |acc, &x| acc & x) >> 24;
        let any = s.iter().fold(0u32, |acc, &x| acc | x) >> 24;
        if any == 0 {
            continue;
        }
        if all == 255 {
            *d = s;
            continue;
        }
        for (d, &s) in d.iter_mut().zip(&s) {
            *d = mix_k::<K>(*d, s, s >> 24);
        }
    }
    for d in rest {
        over_k::<K>(d, src.one());
    }
}

/// Packs `[r, g, b, a]` to `0xAARRGGBB`.
#[inline(always)]
fn argb(c: [u32; 4]) -> u32 {
    c[3] << 24 | c[0] << 16 | c[1] << 8 | c[2]
}

/// How the texel columns of a quad's row ([`Columns::fill`]) follow each
/// other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// Consecutive from this one (a texture drawn at its size, not
    /// wrapping in the row): the texels are a slice of the texel row.
    Run(usize),
    /// Consecutive from this one, wrapping to 0 after the last (a tiled
    /// texture drawn at its size): slices of the texel row end to end.
    Tiled(usize),
    /// Any other (a scaled texture): gathered one by one.
    Gather,
}

/// The texel column of each pixel of a quad's row: the same for every
/// row, so computed once per quad (the wrapping of a tiled texture, a
/// division on the Cortex-A9, is then paid once per column instead of once
/// per pixel). Kept by the backend: at most a screen row of `u32`s (two
/// for a `GL_LINEAR` quad, see [`fill_linear`](Self::fill_linear)), plus,
/// for a `GL_LINEAR` quad, a screen row each of weights, of the two texel
/// rows filtered along the row ([`filter_row`](Self::filter_row)) and of
/// scratch texels.
#[derive(Default)]
struct Columns {
    /// The texels of the pixel row being drawn (gathered, tinted).
    texels: Vec<u32>,
    /// The texel column of each pixel column; for a `GL_LINEAR` quad, its
    /// two taps.
    cols: Vec<u32>,
    /// `GL_LINEAR`: the 8-bit weight of each pixel column's second tap,
    /// once per channel (the byte-wise interpolation of [`lerp_bytes`]).
    weights: Vec<[u8; 4]>,
    /// `GL_LINEAR`: the quad's two texel rows filtered along the row.
    rows: [Vec<[u8; 4]>; 2],
    /// `GL_LINEAR`: the second taps of the texel row being filtered, then
    /// the texels of the pixel row being drawn.
    scratch: Vec<[u8; 4]>,
    /// `GL_LINEAR`: the quad's flat color as `modulate` factors in the
    /// texels' byte order, once per pixel column (see [`lerp_tint_bytes`]).
    tint: Vec<[u8; 4]>,
    /// `GL_LINEAR` of an alpha texture: the weight of each pixel column's
    /// second tap, once (the alpha rows are the first bytes of `rows` and
    /// `scratch`).
    alpha_weights: Vec<u8>,
    /// The pixel spans of a texel row's alpha runs ([`run_spans`]).
    spans: Vec<(u32, u32, u32)>,
    /// `GL_LINEAR` RGBA quads with NEON ([`linear`]).
    linear: linear::Linear,
    /// The stacked flat layers drawn row by row ([`flat`]): fixed-size,
    /// no allocation.
    flat: flat::Scratch,
}

impl Columns {
    /// Fills the columns of the quad's pixels `px0..px1`, and tells how
    /// they follow each other ([`Layout`]).
    fn fill(&mut self, sm: &Sampler<'_>, quad: &Quad) -> Layout {
        let n = (quad.px1 - quad.px0) as usize;
        self.cols.clear();
        let mut u = quad.u_start;
        if sm.repeat {
            // `wrap`'s `rem_euclid` (a division) once, then stepped: `x`
            // stays the texel row's `raw` wrapped, without dividing again
            // unless a step crosses the texture more than once
            let w = i64::from(sm.w);
            let mut raw = (u >> 16) as i32;
            let mut x = i64::from(raw.rem_euclid(sm.w));
            for _ in 0..n {
                debug_assert_eq!(x as i32, sm.wrap(u, sm.w));
                self.cols.push(x as u32);
                u += quad.u_step;
                let next = (u >> 16) as i32;
                x += i64::from(next) - i64::from(raw);
                raw = next;
                if x >= w {
                    x -= w;
                } else if x < 0 {
                    x += w;
                }
                if !(0..w).contains(&x) {
                    x = i64::from(raw.rem_euclid(sm.w));
                }
            }
        } else {
            for _ in 0..n {
                self.cols.push(sm.wrap(u, sm.w) as u32);
                u += quad.u_step;
            }
        }
        let first = self.cols[0] as usize;
        if quad.u_step != 0x1_0000 {
            Layout::Gather
        } else if self.cols.windows(2).all(|p| p[1] == p[0].wrapping_add(1)) {
            Layout::Run(first)
        } else if self
            .cols
            .windows(2)
            .all(|p| p[1] == p[0] + 1 || (p[1] == 0 && p[0] as i32 == sm.w - 1))
        {
            Layout::Tiled(first)
        } else {
            Layout::Gather
        }
    }

    /// Fills the `GL_LINEAR` taps of the quad's pixels `px0..px1` (see
    /// [`Sampler::taps`]): two texel columns per pixel column, and the
    /// 8-bit weight of the second; sizes the row buffers to the quad's
    /// width. Returns false when every weight is 0 (each pixel column on a
    /// texel center): the row filter is then the first texel as it is.
    fn fill_linear(&mut self, sm: &Sampler<'_>, quad: &Quad) -> bool {
        self.cols.clear();
        self.weights.clear();
        let mut weighted = false;
        for px in quad.px0..quad.px1 {
            let (a, b, w) = sm.taps(quad.u_linear(px), sm.w);
            self.cols.extend([a, b]);
            self.weights.push([w as u8; 4]);
            weighted |= w != 0;
        }
        // overwritten before they are read: no clearing
        let n = self.weights.len();
        let [h0, h1] = &mut self.rows;
        for buf in [h0, h1, &mut self.scratch] {
            buf.resize(n, [0; 4]);
        }
        weighted
    }

    /// `GL_LINEAR`'s first step on the texel row `row`: the two texels of
    /// each pixel column ([`fill_linear`](Self::fill_linear)'s taps)
    /// interpolated along the row ([`lerp_texel`], byte-wise), into `out`.
    /// The texels are gathered first (`out` and `right`), then interpolated
    /// in one pass over contiguous bytes that the compiler vectorizes (16
    /// channels per NEON or SSE2 operation).
    fn filter_row(
        taps: CheckedCols<'_>,
        weights: Option<&[[u8; 4]]>,
        row: &[u32],
        out: &mut [[u8; 4]],
        right: &mut [[u8; 4]],
    ) {
        let texels = taps.gather::<2, _>(row);
        let Some(weights) = weights else {
            // lerp_texel(a, b, 0) is a
            for (l, [a, _]) in out.iter_mut().zip(texels) {
                *l = a.to_ne_bytes();
            }
            return;
        };
        for ((l, r), [a, b]) in out.iter_mut().zip(right.iter_mut()).zip(texels) {
            *l = a.to_ne_bytes();
            *r = b.to_ne_bytes();
        }
        lerp_bytes(
            out.as_flattened_mut(),
            right.as_flattened(),
            weights.as_flattened(),
        );
    }
}

/// [`Columns::filter_row`] of an alpha texel row (`row`, one byte per
/// texel) into `out`, `right` holding the second taps.
fn filter_alpha_row(
    taps: CheckedCols<'_>,
    weights: Option<&[u8]>,
    row: &[u8],
    out: &mut [u8],
    right: &mut [u8],
) {
    let texels = taps.gather::<2, _>(row);
    let Some(weights) = weights else {
        // lerp_channel(a, b, 0) is a
        for (l, [a, _]) in out.iter_mut().zip(texels) {
            *l = a;
        }
        return;
    };
    for ((l, r), [a, b]) in out.iter_mut().zip(right.iter_mut()).zip(texels) {
        *l = a;
        *r = b;
    }
    lerp_bytes(out, right, weights);
}

/// [`lerp_texel`] of one 8-bit channel: `a + floor((b - a) * w / 256)`,
/// computed as `(a * 256 + (b - a) * w) >> 8` in wrapping 16-bit
/// arithmetic. The exact sum is `a * (256 - w) + b * w`, between 0 and
/// 65,280, so the wrapping (modulo 65,536) result is that sum: the same
/// value as [`lerp_texel`]'s lanes, in 16-bit lanes that NEON and SSE2
/// multiply eight at a time.
#[inline(always)]
fn lerp_channel(a: u8, b: u8, w: u8) -> u8 {
    let a = u16::from(a);
    ((a << 8).wrapping_add(u16::from(b).wrapping_sub(a).wrapping_mul(u16::from(w))) >> 8) as u8
}

/// [`lerp_channel`] of each channel of `a` towards `b` by its own weight,
/// in place.
#[inline(always)]
fn lerp_bytes(a: &mut [u8], b: &[u8], w: &[u8]) {
    for ((a, &b), &w) in a.iter_mut().zip(b).zip(w) {
        *a = lerp_channel(*a, b, w);
    }
}

/// [`mul255`] of one 8-bit channel by `k` in 16-bit arithmetic: `x * k +
/// 128` is at most 65,153 and adding its high byte at most 65,407, so
/// nothing overflows 16 bits and NEON and SSE2 compute it eight lanes at a
/// time.
#[inline(always)]
fn mul255_channel(x: u8, k: u8) -> u8 {
    let t = u16::from(x) * u16::from(k) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

/// The texels between the filtered rows `a` and `b` ([`lerp_channel`] by
/// `w`), then modulated by `tint` ([`mul255_channel`] of each channel by
/// the same byte of `tint`: the flat color repeated per texel), into
/// `out`: [`simd::tint`]'s tints over a row computed as contiguous bytes,
/// which the compiler vectorizes (the factors are a row of bytes rather
/// than one color so that no lane needs shuffling).
#[inline(always)]
fn lerp_tint_bytes(out: &mut [u8], a: &[u8], b: &[u8], w: u8, tint: Option<&[u8]>) {
    match tint {
        None => {
            for ((o, &a), &b) in out.iter_mut().zip(a).zip(b) {
                *o = lerp_channel(a, b, w);
            }
        }
        Some(k) => {
            for (((o, &a), &b), &k) in out.iter_mut().zip(a).zip(b).zip(k) {
                *o = mul255_channel(lerp_channel(a, b, w), k);
            }
        }
    }
}

/// The pixel spans the alpha runs of texel row `ty` cover, into `spans`:
/// `(first, end, kind)` in the quad's pixels (`cols`: each pixel's texel
/// column, clamped, so in the order of `u_step`'s sign). An opaque run
/// stays opaque through an opaque color (`opaque_color`), else it is
/// blended; a transparent one stays transparent whatever the color.
fn run_spans(
    runs: &AlphaRuns,
    ty: usize,
    tw: usize,
    cols: &[u32],
    u_step: i64,
    opaque_color: bool,
    spans: &mut Vec<(u32, u32, u32)>,
) {
    spans.clear();
    let mut row = runs.row(ty).peekable();
    while let Some((start, kind)) = row.next() {
        let end = row.peek().map_or(tw as u32, |&(next, _)| next);
        // the pixels whose column is in `start..end`
        let (lo, hi) = if u_step >= 0 {
            (
                cols.partition_point(|&x| x < start),
                cols.partition_point(|&x| x < end),
            )
        } else {
            (
                cols.partition_point(|&x| x >= end),
                cols.partition_point(|&x| x >= start),
            )
        };
        if lo >= hi {
            continue;
        }
        let kind = match kind {
            AlphaRuns::OPAQUE if !opaque_color => AlphaRuns::MIXED,
            k => k,
        };
        spans.push((lo as u32, hi as u32, kind));
    }
}

/// Texels a quad may sample for [`uniform_texel`] to look at them: a
/// nine-patch's middle, a gradient's flat part, a 1x1 texture stretched.
const UNIFORM_TEXELS: usize = 4096;

/// The texel every pixel of `quad` samples from `p` (the sampler's RGBA
/// texels), when the texels it reads are all the same and few
/// ([`UNIFORM_TEXELS`]): each pixel is then that texel, nearest or
/// filtered (`GL_LINEAR` between equal texels gives that texel:
/// `lerp_channel(a, a, w)` is `a`). A clamped texture's texel coordinates
/// follow the pixels' in order: the texels read lie between those of the
/// quad's first and last pixels. A tiled one (`GL_REPEAT`, ES's
/// `<tile>`: art-book-next's `space.png`, a 16x16 white tile tinted to
/// its background color over the whole screen) may wrap to any texel:
/// all of the sampled level's are looked at.
fn uniform_texel(sm: &Sampler<'_>, p: &[u32], quad: &Quad) -> Option<u32> {
    if quad.px1 <= quad.px0 || quad.py1 <= quad.py0 {
        return None;
    }
    if sm.repeat {
        let first = *p.first()?;
        return (p.len() <= UNIFORM_TEXELS && p.iter().all(|&t| t == first)).then_some(first);
    }
    let (cols, rows) = if quad.linear {
        let (a0, b0, _) = sm.taps(quad.u_linear(quad.px0), sm.w);
        let (a1, b1, _) = sm.taps(quad.u_linear(quad.px1 - 1), sm.w);
        let (c0, d0, _) = sm.taps(quad.v_linear(quad.py0), sm.h);
        let (c1, d1, _) = sm.taps(quad.v_linear(quad.py1 - 1), sm.h);
        (
            (a0.min(b0).min(a1).min(b1), a0.max(b0).max(a1).max(b1)),
            (c0.min(d0).min(c1).min(d1), c0.max(d0).max(c1).max(d1)),
        )
    } else {
        let last = quad.u_start + i64::from(quad.px1 - 1 - quad.px0) * quad.u_step;
        let (x0, x1) = (sm.wrap(quad.u_start, sm.w), sm.wrap(last, sm.w));
        let (y0, y1) = (
            sm.wrap(quad.v(quad.py0), sm.h),
            sm.wrap(quad.v(quad.py1 - 1), sm.h),
        );
        (
            (x0.min(x1) as u32, x0.max(x1) as u32),
            (y0.min(y1) as u32, y0.max(y1) as u32),
        )
    };
    let (w, h) = (
        (cols.1 - cols.0 + 1) as usize,
        (rows.1 - rows.0 + 1) as usize,
    );
    if w * h > UNIFORM_TEXELS {
        return None;
    }
    let tw = sm.w as usize;
    let first = p[rows.0 as usize * tw + cols.0 as usize];
    (rows.0..=rows.1)
        .all(|y| {
            let start = y as usize * tw + cols.0 as usize;
            p[start..start + w].iter().all(|&t| t == first)
        })
        .then_some(first)
}

/// The alpha runs of `cmd`'s texture (`AlphaRuns`: built by the prepare
/// pass, of a clamped texture's base level) when `sm` samples that level,
/// or those of the level `sm` samples ([`level_runs`]).
/// Inlined into each caller: called out of line from [`rect_spans`] and
/// [`moving_quad`], it moved the span loops' code (2.6 % more ARMv7
/// instructions on the insn guard's `spans/game list`).
// the alpha runs read during a frame (see the unsafe policy,
// docs/ARCHITECTURE.md)
#[allow(unsafe_code)]
#[allow(
    clippy::inline_always,
    reason = "out of line, it moved the span loops' code (see above)"
)]
#[inline(always)]
fn alpha_runs<'a>(cmd: &'a ListCmd, sm: &Sampler<'_>) -> Option<&'a AlphaRuns> {
    if sm.repeat {
        return None;
    }
    cmd.texture.as_ref().and_then(|t| {
        let base = t.width() as i32 == sm.w && t.height() as i32 == sm.h;
        // SAFETY: as the texels and mip levels in `with_sampler`: the
        // runs and levels are built by the prepare pass and only dropped
        // between frames (texture updates, the end of a motion), on the
        // main thread, drawing now.
        let (runs, mips) = unsafe { (&*t.alpha_runs.as_ptr(), &*t.mips.as_ptr()) };
        if base {
            runs.as_ref()
        } else {
            level_runs(mips, sm)
        }
    })
}

/// The alpha runs of the level of `mips` that `sm` samples, if it has
/// them (a motion's half-size copy, see `motion_mips`). Out of line:
/// [`alpha_runs`] is inlined into the span loops.
#[cold]
#[inline(never)]
fn level_runs<'a>(
    mips: &'a [std::rc::Rc<super::MipLevel>],
    sm: &Sampler<'_>,
) -> Option<&'a AlphaRuns> {
    mips.iter()
        .find(|m| m.width == sm.w.unsigned_abs() && m.height == sm.h.unsigned_abs())
        .and_then(|m| m.runs.as_ref())
}

/// The specialized pixel loops of [`rect`]: flat-colored quads blended
/// with `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, and solid rectangles of at least
/// [`SolidBlend::TABLE_PIXELS`] pixels with any blend factors. Returns
/// false (nothing drawn) for any other quad, which takes
/// [`rect_general`].
fn rect_spans<const K: bool>(
    t: &mut Target<'_>,
    cmd: &ListCmd,
    quad: &Quad,
    sampler: Option<&Sampler<'_>>,
    cols: &mut Columns,
) -> bool {
    if !quad.flat {
        return gradient_spans::<K>(t, cmd, quad, sampler, cols);
    }
    let c = quad.colors[0];
    let (x0, x1) = (quad.px0 as usize, quad.px1 as usize);
    let (frame, stride, top) = (&mut *t.px, t.stride, t.top);
    let row = |py: i32| {
        let start = ((py - top) * stride) as usize;
        start + x0..start + x1
    };
    let over_blend = (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
    let pixels = (x1 - x0) * (quad.py1 - quad.py0) as usize;
    match (sampler, over_blend) {
        (Some(_), true) => {}
        // a solid rectangle
        (None, true) => {
            #[cfg(feature = "perf-stats")]
            note_path(Timer::Solid);
            let s = argb(c);
            match c[3] {
                0 => {}
                255 => {
                    for py in quad.py0..quad.py1 {
                        frame[row(py)].fill(s);
                    }
                }
                a => {
                    for py in quad.py0..quad.py1 {
                        simd::over_const::<K>(&mut frame[row(py)], s, a);
                    }
                }
            }
            return true;
        }
        // a solid rectangle with other blend factors (the selected row
        // of a menu: `ONE_MINUS_DST_COLOR, ZERO` then `ONE, ONE`)
        (None, false) if pixels >= SolidBlend::TABLE_PIXELS => {
            #[cfg(feature = "perf-stats")]
            note_path(Timer::SolidBlend);
            let table = SolidBlend::new(c, cmd.src, cmd.dst);
            for py in quad.py0..quad.py1 {
                for d in &mut frame[row(py)] {
                    *d = table.apply(*d);
                }
            }
            return true;
        }
        _ => return false,
    }
    let Some(sm) = sampler else {
        return false;
    };
    #[cfg(feature = "perf-stats")]
    note_path(match (&sm.texels, quad.linear) {
        (Texels::Alpha(_), _) => Timer::Glyph,
        (Texels::Rgba(_), true) => Timer::ImageLinear,
        (Texels::Rgba(_), false) => Timer::Image,
    });
    if let Texels::Rgba(p) = sm.texels
        && let Some(texel) = uniform_texel(sm, p, quad)
    {
        // every pixel samples the same texel: the tinted texel over each
        // pixel, as a solid rectangle (`mix` by its alpha, as `over`)
        let mut s = [texel];
        if c != [255; 4] {
            simd::tint_scalar(&mut s, argb(c));
        }
        let s = s[0];
        match s >> 24 {
            0 => {}
            255 => {
                for py in quad.py0..quad.py1 {
                    frame[row(py)].fill(s);
                }
            }
            a => {
                for py in quad.py0..quad.py1 {
                    simd::over_const::<K>(&mut frame[row(py)], s & 0x00FF_FFFF, a);
                }
            }
        }
        return true;
    }
    if quad.linear {
        let p = match sm.texels {
            Texels::Rgba(p) => p,
            Texels::Alpha(p) => {
                // a font atlas filtered by Batocera's rendering (glyphs at
                // sub-pixel positions or scaled): `bilinear` of the alpha
                // bytes, the same steps as the general loop, structured
                // like the RGBA rows below: the texel rows filtered along
                // the row (gathered, then interpolated over contiguous
                // bytes), held from one pixel row to the next, then
                // interpolated between them
                let weighted = cols.fill_linear(sm, quad);
                let n = cols.weights.len();
                let Columns {
                    cols: taps,
                    weights,
                    rows: [h0, h1],
                    scratch,
                    alpha_weights,
                    ..
                } = cols;
                alpha_weights.clear();
                alpha_weights.extend(weights.iter().map(|w| w[0]));
                let weights = weighted.then_some(&alpha_weights[..]);
                let mut h0 = &mut h0.as_flattened_mut()[..n];
                let mut h1 = &mut h1.as_flattened_mut()[..n];
                let scratch = &mut scratch.as_flattened_mut()[..n];
                let tw = sm.w as usize;
                let taps = CheckedCols::new(taps, tw);
                let texel_row = |y: u32| &p[y as usize * tw..][..tw];
                let mut held = None;
                for py in quad.py0..quad.py1 {
                    let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
                    match held {
                        Some(rows) if rows == (y0, y1) => {}
                        Some((_, below)) if below == y0 => {
                            std::mem::swap(&mut h0, &mut h1);
                            filter_alpha_row(taps, weights, texel_row(y1), h1, scratch);
                        }
                        Some((above, _)) if above == y1 => {
                            std::mem::swap(&mut h0, &mut h1);
                            filter_alpha_row(taps, weights, texel_row(y0), h0, scratch);
                        }
                        _ => {
                            filter_alpha_row(taps, weights, texel_row(y0), h0, scratch);
                            filter_alpha_row(taps, weights, texel_row(y1), h1, scratch);
                        }
                    }
                    held = Some((y0, y1));
                    let texels: &[u8] = if wy == 0 {
                        // lerp_channel(a, b, 0) is a
                        h0
                    } else {
                        for ((o, &a), &b) in scratch.iter_mut().zip(h0.iter()).zip(h1.iter()) {
                            *o = lerp_channel(a, b, wy as u8);
                        }
                        scratch
                    };
                    alpha_span::<K>(&mut frame[row(py)], texels.iter().copied(), c);
                }
                return true;
            }
        };
        // (a half-size frame's images at two texels per pixel took
        // `half_frame_box` before)
        if linear::enabled() {
            cols.linear.draw::<K>(frame, row, sm, p, quad, c);
            return true;
        }
        let weighted = cols.fill_linear(sm, quad);
        // the flat color as `modulate` factors in the texels' byte order
        // (`mul255(x, 255)` is x: a white color changes nothing)
        let tinted = c != [255; 4];
        if tinted {
            cols.tint.clear();
            cols.tint.resize(cols.weights.len(), argb(c).to_ne_bytes());
        }
        let tw = sm.w as usize;
        let texel_row = |y: u32| &p[y as usize * tw..][..tw];
        let Columns {
            cols: taps,
            weights,
            rows: [h0, h1],
            scratch,
            tint,
            ..
        } = cols;
        let tint = tinted.then_some(tint.as_flattened());
        let weights = weighted.then_some(&weights[..]);
        let taps = CheckedCols::new(taps, tw);
        // The texel rows filtered along the row in `h0` and `h1`: kept
        // from one pixel row to the next when the next one blends the same
        // rows, or starts at the lower one, or ends at the upper one (an
        // image drawn upside down) (a footprint below 2 steps one texel
        // row or less on most pixel rows). The same arithmetic as
        // `bilinear`, in the same order: bit for bit the general loop.
        let mut held = None;
        for py in quad.py0..quad.py1 {
            let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
            match held {
                Some(rows) if rows == (y0, y1) => {}
                Some((_, below)) if below == y0 => {
                    std::mem::swap(h0, h1);
                    Columns::filter_row(taps, weights, texel_row(y1), h1, scratch);
                }
                // (upside down, as ES draws images: the lower row is held)
                Some((above, _)) if above == y1 => {
                    std::mem::swap(h0, h1);
                    Columns::filter_row(taps, weights, texel_row(y0), h0, scratch);
                }
                _ => {
                    Columns::filter_row(taps, weights, texel_row(y0), h0, scratch);
                    Columns::filter_row(taps, weights, texel_row(y1), h1, scratch);
                }
            }
            held = Some((y0, y1));
            // between the rows, then `modulate` by the color: one pass over
            // contiguous bytes (see `lerp_tint_bytes`)
            let texels = match tint {
                // lerp_texel(a, b, 0) is a
                None if wy == 0 => &h0[..],
                _ => {
                    lerp_tint_bytes(
                        scratch.as_flattened_mut(),
                        h0.as_flattened(),
                        h1.as_flattened(),
                        wy as u8,
                        tint,
                    );
                    &scratch[..]
                }
            };
            let px = &mut cols.texels;
            px.clear();
            px.extend(texels.iter().map(|t| u32::from_ne_bytes(*t)));
            simd::over::<K>(&mut frame[row(py)], px);
        }
        return true;
    }
    let layout = cols.fill(sm, quad);
    let (tw, n) = (sm.w as usize, x1 - x0);
    let p = match sm.texels {
        Texels::Rgba(p) => p,
        Texels::Alpha(p) => {
            let mut checked = None;
            for py in quad.py0..quad.py1 {
                let ty = sm.wrap(quad.v(py), sm.h) as usize;
                let dst = &mut frame[row(py)];
                match layout {
                    Layout::Run(f) => {
                        let texels = &p[ty * tw + f..ty * tw + f + n];
                        alpha_span::<K>(dst, texels.iter().copied(), c);
                    }
                    Layout::Tiled(_) | Layout::Gather => {
                        let texels = &p[ty * tw..(ty + 1) * tw];
                        let cols = *checked.get_or_insert_with(|| CheckedCols::new(&cols.cols, tw));
                        alpha_span::<K>(dst, cols.gather::<1, _>(texels).map(|[t]| t), c);
                    }
                }
            }
            return true;
        }
    };
    // `modulate` by the flat color, as texels: `mul255(x, 255)` is x, a
    // white color changes nothing
    let tinted = c != [255; 4];
    let k = argb(c);
    // opaque texels (an opaque texture's mip levels are opaque too) stay
    // opaque through an opaque color: `over` is then the texel itself
    let opaque = c[3] == 255 && cmd.texture.as_ref().is_some_and(|t| t.is_opaque());
    // the texture's alpha runs: what they say transparent is not gathered
    // nor touched, what they say opaque is copied
    let runs = if opaque { None } else { alpha_runs(cmd, sm) };
    if let Some(runs) = runs {
        let Columns {
            texels,
            cols,
            spans,
            ..
        } = cols;
        // a texture drawn at its size, untinted: the spans blended from
        // the texel row itself, not gathered first
        let run = match layout {
            Layout::Run(f) if !tinted => Some(f),
            _ => None,
        };
        texels.resize(n, 0);
        let checked = CheckedCols::new(cols, tw);
        // the texel row whose spans and texels are held
        let mut held = None;
        for py in quad.py0..quad.py1 {
            let ty = sm.wrap(quad.v(py), sm.h) as usize;
            let texel_row = &p[ty * tw..(ty + 1) * tw];
            if held != Some(ty) {
                run_spans(runs, ty, tw, cols, quad.u_step, c[3] == 255, spans);
                for &(a, b, kind) in spans.iter() {
                    if kind == AlphaRuns::CLEAR || run.is_some() {
                        continue;
                    }
                    let (a, b) = (a as usize, b as usize);
                    gather_into(checked.slice(a..b), texel_row, &mut texels[a..b]);
                    if tinted {
                        simd::tint(&mut texels[a..b], k);
                    }
                }
                held = Some(ty);
            }
            let src: &[u32] = match run {
                Some(f) => &texel_row[f..f + n],
                None => texels,
            };
            let dst = &mut frame[row(py)];
            for &(a, b, kind) in spans.iter() {
                let (a, b) = (a as usize, b as usize);
                match kind {
                    AlphaRuns::CLEAR => {}
                    AlphaRuns::OPAQUE => dst[a..b].copy_from_slice(&src[a..b]),
                    _ => simd::over::<K>(&mut dst[a..b], &src[a..b]),
                }
            }
        }
        return true;
    }
    let put = |dst: &mut [u32], src: &[u32]| {
        if opaque {
            dst.copy_from_slice(src);
        } else {
            simd::over::<K>(dst, src);
        }
    };
    // the texel row whose texels `cols.texels` holds (gathered, tinted):
    // the next pixel rows of a magnified texture sample it again
    let mut held = None;
    let mut checked = None;
    for py in quad.py0..quad.py1 {
        let ty = sm.wrap(quad.v(py), sm.h) as usize;
        let dst = &mut frame[row(py)];
        let texel_row = &p[ty * tw..(ty + 1) * tw];
        match layout {
            Layout::Run(f) if !tinted => put(dst, &texel_row[f..f + n]),
            Layout::Tiled(f) if !tinted => {
                // the texel row's slices end to end
                let (mut x, mut from) = (0, f);
                while x < n {
                    let len = (tw - from).min(n - x);
                    put(&mut dst[x..x + len], &texel_row[from..from + len]);
                    x += len;
                    from = 0;
                }
            }
            _ => {
                if held != Some(ty) {
                    let px = &mut cols.texels;
                    px.clear();
                    match layout {
                        Layout::Run(f) => px.extend_from_slice(&texel_row[f..f + n]),
                        Layout::Tiled(_) | Layout::Gather => {
                            let cols =
                                *checked.get_or_insert_with(|| CheckedCols::new(&cols.cols, tw));
                            px.resize(n, 0);
                            gather_into(cols, texel_row, px);
                        }
                    }
                    if tinted {
                        simd::tint(px, k);
                    }
                    held = Some(ty);
                }
                put(dst, &cols.texels);
            }
        }
    }
    true
}

/// The color [`rect_general`] gives the left edge of pixel row `py`.
#[inline]
fn left_color(quad: &Quad, py: i32) -> [u32; 4] {
    let ty = (py as f32 + 0.5 - quad.y0) / (quad.y1 - quad.y0);
    lerp_col(quad.colors[0], quad.colors[1], ty)
}

/// [`rect_spans`] of a quad whose corners differ (`gradientType`): when
/// the colors only change along one axis, what [`rect_general`] computes
/// per pixel is constant along the other.
///
/// * **Vertical** (top corners alike, bottom corners alike): each row's
///   left and right colors are equal, and `lerp_col(c, c, t)` is `c`
///   (`(c * (256 - t) + c * t) >> 8`): every row is flat. The rows are
///   drawn as flat quads, a band per run of rows of the same color
///   (knulli's full-screen color masks: a band of 1 to 3 rows at 720p).
/// * **Horizontal** (left corners alike, right corners alike), blended
///   source-over, untextured or sampling one texel ([`uniform_texel`]):
///   each row's edge colors are the corners', so every row has the same
///   pixels to blend: computed once, then blended over each row. Over
///   any other RGBA texture, each pixel column has its own tint: the
///   nearest and `GL_LINEAR` loops of [`gradient::columns`].
///
/// Anything else (four different corners, a horizontal gradient over an
/// alpha texture) stays on the general loop.
fn gradient_spans<const K: bool>(
    t: &mut Target<'_>,
    cmd: &ListCmd,
    quad: &Quad,
    sampler: Option<&Sampler<'_>>,
    cols: &mut Columns,
) -> bool {
    let c = quad.colors;
    if c[0] == c[2] && c[1] == c[3] {
        let mut py = quad.py0;
        while py < quad.py1 {
            let color = left_color(quad, py);
            let mut end = py + 1;
            while end < quad.py1 && left_color(quad, end) == color {
                end += 1;
            }
            let band = Quad {
                py0: py,
                py1: end,
                colors: [color; 4],
                flat: true,
                ..*quad
            };
            if !flat_spans::<K>(t, cmd, &band, sampler, cols) {
                rect_general::<K>(t, cmd, &band, sampler);
            }
            py = end;
        }
        return true;
    }
    if c[0] != c[1]
        || c[2] != c[3]
        || (cmd.src, cmd.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
    {
        return false;
    }
    let texel = match sampler {
        None => None,
        Some(sm) => match sm.texels {
            Texels::Rgba(p) => match uniform_texel(sm, p, quad) {
                Some(texel) => Some(texel),
                // a tint per pixel column over any texture
                None => return gradient::columns::<K>(t, quad, sm, cols),
            },
            Texels::Alpha(_) => return false,
        },
    };
    #[cfg(feature = "perf-stats")]
    note_path(if texel.is_some() {
        Timer::Image
    } else {
        Timer::Solid
    });
    let src = &mut cols.texels;
    src.clear();
    src.extend((quad.px0..quad.px1).map(|px| {
        let col = lerp_col(
            c[0],
            c[2],
            (px as f32 + 0.5 - quad.x0) / (quad.x1 - quad.x0),
        );
        match texel {
            None => argb(col),
            Some(texel) => {
                let mut s = [texel];
                simd::tint_scalar(&mut s, argb(col));
                s[0]
            }
        }
    }));
    for py in quad.py0..quad.py1 {
        simd::over::<K>(&mut t.row(py)[quad.px0 as usize..quad.px1 as usize], src);
    }
    true
}

/// [`blend`] of a flat color by any blend factors, as a table per
/// channel: with a constant source, each output channel only depends on
/// the same channel of the destination (the destination alpha reads as
/// 1). Filled with 256 [`blend`]s, for rectangles of at least
/// [`SolidBlend::TABLE_PIXELS`] pixels.
struct SolidBlend([[u8; 256]; 3]);

impl SolidBlend {
    const TABLE_PIXELS: usize = 1024;

    fn new(c: [u32; 4], src: Blend, dst: Blend) -> Self {
        let mut table = [[0u8; 256]; 3];
        for v in 0..256u32 {
            let mut d = 0xFF00_0000 | v << 16 | v << 8 | v;
            blend(&mut d, c, src, dst);
            table[0][v as usize] = (d >> 16) as u8;
            table[1][v as usize] = (d >> 8) as u8;
            table[2][v as usize] = d as u8;
        }
        SolidBlend(table)
    }

    #[inline(always)]
    fn apply(&self, d: u32) -> u32 {
        let [r, g, b] = &self.0;
        0xFF00_0000
            | u32::from(r[((d >> 16) & 0xFF) as usize]) << 16
            | u32::from(g[((d >> 8) & 0xFF) as usize]) << 8
            | u32::from(b[(d & 0xFF) as usize])
    }
}

/// Alpha texels (font glyphs: white with that alpha) modulated by the flat
/// color `c`, over `dst`. Per pixel, not by [`over_span`]'s chunks: glyph
/// texels are mostly 0 or 255 in runs shorter than a chunk, where the
/// chunks cost more (measured: +11 % ARM instructions on a game list
/// frame, +30 % on x86).
#[inline(always)]
fn alpha_span<const K: bool>(dst: &mut [u32], texels: impl Iterator<Item = u8>, c: [u32; 4]) {
    let rgb = argb(c) & 0x00FF_FFFF;
    let pixels = dst.iter_mut().zip(texels);
    if c[3] == 255 {
        for (d, t) in pixels {
            over_k::<K>(d, rgb | u32::from(t) << 24);
        }
    } else {
        for (d, t) in pixels {
            over_k::<K>(d, rgb | mul255(u32::from(t), c[3]) << 24);
        }
    }
}

fn line<const K: bool>(t: &mut Target<'_>, clip: Rect, cmd: &ListCmd, a: &Vertex, b: &Vertex) {
    #[cfg(feature = "perf-stats")]
    note_path(Timer::Triangle);
    let (mut x, mut y) = (a.pos.x as i32, a.pos.y as i32);
    let (x1, y1) = (b.pos.x as i32, b.pos.y as i32);
    let dx = (x1 - x).abs();
    let dy = -(y1 - y).abs();
    let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    let c = rgba(a.col);
    loop {
        if x >= clip.x && x < clip.x + clip.w && y >= clip.y && y < clip.y + clip.h {
            blend_k::<K>(&mut t.row(y)[x as usize], c, cmd.src, cmd.dst);
        }
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::math::Vec2i;
    use crate::core::renderer::{self, Geometry, Texture, TextureRef};

    /// [`repaint`] of the whole list.
    fn repaint_all(
        t: &mut Target<'_>,
        list: &DisplayList,
        dirty: Rect,
        cols: &mut Columns,
        base: Base,
        cache: &mut [u32],
    ) -> Painted {
        repaint(t, list, dirty, cols, base, cache, list.cmds().len())
    }

    /// Surface keeping a copy of the frame and the dirty rectangles.
    #[derive(Default, Clone)]
    struct Probe {
        frame: Rc<RefCell<Vec<u32>>>,
        dirty: Rc<RefCell<Vec<Rect>>>,
        width: i32,
        /// Presents as if after a wait for the vertical blank.
        synced: bool,
    }

    impl Surface for Probe {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, dirty: Rect) {
            *self.frame.borrow_mut() = frame.to_vec();
            self.dirty.borrow_mut().push(dirty);
        }

        fn synced(&self) -> bool {
            self.synced
        }
    }

    impl Probe {
        fn px(&self, x: i32, y: i32) -> u32 {
            self.frame.borrow()[(y * self.width + x) as usize] & 0x00FF_FFFF
        }
    }

    fn setup(w: i32, h: i32) -> Probe {
        let probe = Probe {
            width: w,
            ..Probe::default()
        };
        let geometry = Geometry {
            window_width: w,
            window_height: h,
            screen_width: w,
            screen_height: h,
            ..Geometry::default()
        };
        renderer::init(
            geometry,
            Box::new(SoftwareBackend::new(w, h, Box::new(probe.clone()))),
        );
        probe
    }

    fn fill(x: f32, y: f32, w: f32, h: f32, c: u32) {
        renderer::draw_rect(x, y, w, h, c, c);
    }

    /// A video key over `x, y, w, h` in `col` (`0xRRGGBBAA`).
    fn key(x: f32, y: f32, w: f32, h: f32, col: u32) {
        let v = |px: f32, py: f32| Vertex::new(Vec2::new(px, py), Vec2::ZERO, col);
        renderer::draw_video_key(&[v(x, y), v(x, y + h), v(x + w, y), v(x + w, y + h)], None);
    }

    #[test]
    fn a_video_key_leaves_premultiplied_alpha_where_the_video_shows() {
        let probe = setup(32, 16);
        let raw = |x: i32, y: i32| probe.frame.borrow()[(y * 32 + x) as usize];
        // a background, the key, half a translucent red over it, and a
        // text-like opaque bar
        fill(0.0, 0.0, 32.0, 16.0, 0x204060FF);
        key(4.0, 2.0, 20.0, 12.0, 0xFFFFFFFF);
        fill(14.0, 2.0, 10.0, 12.0, 0xFF000080);
        fill(4.0, 12.0, 20.0, 2.0, 0x00FF00FF);
        renderer::swap_buffers();
        // outside: opaque, as without a key
        assert_eq!(raw(1, 1), 0xFF20_4060);
        // the video alone: fully transparent, black
        assert_eq!(raw(6, 4), 0x0000_0000);
        // under the translucent red: alpha 128, red premultiplied
        assert_eq!(raw(16, 4), 0x8080_0000);
        // under the opaque bar: opaque
        assert_eq!(raw(6, 13), 0xFF00_FF00);

        // the same frame: nothing repainted
        fill(0.0, 0.0, 32.0, 16.0, 0x204060FF);
        key(4.0, 2.0, 20.0, 12.0, 0xFFFFFFFF);
        fill(14.0, 2.0, 10.0, 12.0, 0xFF000080);
        fill(4.0, 12.0, 20.0, 2.0, 0x00FF00FF);
        let presents = probe.dirty.borrow().len();
        renderer::swap_buffers();
        assert_eq!(probe.dirty.borrow().len(), presents);

        // ES's fade from black: the key's color alone changed; the video
        // shows through by the fade
        fill(0.0, 0.0, 32.0, 16.0, 0x204060FF);
        key(4.0, 2.0, 20.0, 12.0, 0x404040FF);
        fill(14.0, 2.0, 10.0, 12.0, 0xFF000080);
        fill(4.0, 12.0, 20.0, 2.0, 0x00FF00FF);
        renderer::swap_buffers();
        assert_eq!(raw(6, 4), 0xBF00_0000);
        // the video gone: opaque again where it was
        fill(0.0, 0.0, 32.0, 16.0, 0x204060FF);
        renderer::swap_buffers();
        assert_eq!(raw(6, 4), 0xFF20_4060);
        assert_eq!(raw(16, 4), 0xFF20_4060);
    }

    /// A key drawn through an alpha mask (a video's rounded corners): the
    /// video shows by the mask's alpha, as the picture with that alpha
    /// would be blended; where the mask is 0 the frame stays opaque.
    #[test]
    fn a_video_key_through_a_mask_shows_the_video_by_its_alpha() {
        let probe = setup(32, 16);
        let raw = |x: usize, y: usize| probe.frame.borrow()[y * 32 + x];
        // a 4x4 mask: 0 in the top-left texel, 128 in the top-right one
        let mut alpha = [255u8; 16];
        alpha[0] = 0;
        alpha[3] = 128;
        let mask = renderer::create_texture(TextureType::Alpha, false, false, 4, 4, Some(&alpha));
        fill(0.0, 0.0, 32.0, 16.0, 0x2040_60FF);
        let v = |px: f32, py: f32, tx: f32, ty: f32| {
            Vertex::new(Vec2::new(px, py), Vec2::new(tx, ty), 0xEFEF_EFFF)
        };
        renderer::draw_video_key(
            &[
                v(0.0, 0.0, 0.0, 0.0),
                v(0.0, 16.0, 0.0, 1.0),
                v(32.0, 0.0, 1.0, 0.0),
                v(32.0, 16.0, 1.0, 1.0),
            ],
            Some((&mask, false)),
        );
        renderer::swap_buffers();
        // the masked corner: the background, opaque
        assert_eq!(raw(1, 1), 0xFF20_4060);
        // inside: the video by the grey (0xEF), the background by nothing
        assert_eq!(raw(16, 8), 0x1000_0000);
        // the half-covered corner: half the background, half the video
        let half = raw(30, 1);
        assert_eq!(half & 0x00FF_FFFF, 0x0010_2030, "{half:08x}");
        // (0xEF x 128 / 255: 120 levels of the video)
        assert_eq!(half >> 24, 255 - 120, "{half:08x}");
    }

    #[test]
    fn a_video_key_under_scaled_images_keeps_them_opaque() {
        // the key's white pass draws what the frame draws, bit for bit: an
        // opaque image scaled over the key (fractional edges outside the
        // key's area) hides the video in every pixel (a texel sampled
        // differently by the two passes would let it show through)
        let (w, h) = (1024, 4);
        let mut rng = Rng(0x5EED_0002);
        let texels: Vec<u8> = (0..800 * 2)
            .flat_map(|_| {
                let c = rng.next().to_le_bytes();
                [c[0], c[1], c[2], 255]
            })
            .collect();
        let frac = |rng: &mut Rng| (rng.next() % 1_000_000) as f32 / 1_000_000.0;
        // (each over the whole key, its edges outside it)
        let mut quads = vec![(236.897_93, 992.920_7)];
        for _ in 0..300 {
            let x0 = 100.0 + 500.0 * frac(&mut rng);
            quads.push((x0, 850.0 + 170.0 * frac(&mut rng)));
        }
        for (linear, (x0, x1)) in quads.into_iter().enumerate() {
            let probe = setup(w, h);
            let tex = Texture::new(
                TextureType::Rgba,
                linear % 2 == 1,
                false,
                800,
                2,
                Some(&texels),
            );
            fill(0.0, 0.0, w as f32, h as f32, 0x204060FF);
            key(640.0, 0.0, 200.0, h as f32, 0xFFFFFFFF);
            renderer::bind_texture(Some(&tex));
            let col = 0xFFFF_FFFF;
            renderer::draw_triangle_strips(&[
                Vertex::new(Vec2::new(x0, 0.0), Vec2::new(0.0, 0.0), col),
                Vertex::new(Vec2::new(x0, h as f32), Vec2::new(0.0, 1.0), col),
                Vertex::new(Vec2::new(x1, 0.0), Vec2::new(1.0, 0.0), col),
                Vertex::new(Vec2::new(x1, h as f32), Vec2::new(1.0, 1.0), col),
            ]);
            renderer::bind_texture(None);
            renderer::swap_buffers();
            let frame = probe.frame.borrow();
            for y in 0..h {
                for x in 640..840 {
                    let px = frame[(y * w + x) as usize];
                    assert_eq!(px >> 24, 0xFF, "{x0} {x1}: ({x}, {y}) {px:#010x}");
                }
            }
        }
    }

    #[test]
    fn driver_information_names_the_software_renderer() {
        setup(4, 4);
        assert_eq!(
            renderer::get_driver_information(),
            [("GRAPHICS API".to_owned(), "SOFTWARE".to_owned())]
        );
    }

    #[test]
    fn opaque_rect_fills_exact_pixels() {
        let p = setup(8, 8);
        fill(2.0, 2.0, 3.0, 2.0, 0xFF0000FF);
        renderer::swap_buffers();
        assert_eq!(p.px(2, 2), 0xFF0000);
        assert_eq!(p.px(4, 3), 0xFF0000);
        assert_eq!(p.px(5, 3), 0);
        assert_eq!(p.px(2, 4), 0);
    }

    #[test]
    fn half_alpha_blends_over_black() {
        let p = setup(4, 4);
        fill(0.0, 0.0, 4.0, 4.0, 0xFFFFFF80);
        renderer::swap_buffers();
        assert_eq!(p.px(1, 1), 0x808080);
    }

    #[test]
    fn clip_rect_limits_drawing() {
        let p = setup(8, 8);
        renderer::push_clip_rect(Vec2i::new(0, 0), Vec2i::new(4, 8));
        fill(0.0, 0.0, 8.0, 8.0, 0x00FF00FF);
        renderer::pop_clip_rect();
        renderer::swap_buffers();
        assert_eq!(p.px(3, 0), 0x00FF00);
        assert_eq!(p.px(4, 0), 0);
    }

    #[test]
    fn unchanged_frame_is_not_presented() {
        let p = setup(8, 8);
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Presented);
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        // nothing presented, nothing waited: the main loop paces itself
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
        assert_eq!(p.dirty.borrow().len(), 1);
        fill(1.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Presented);
        let dirty = *p.dirty.borrow().last().unwrap();
        assert!(dirty.x <= 0 && dirty.x + dirty.w >= 3 && dirty.w < 8);
        assert_eq!(p.px(0, 0), 0);
        assert_eq!(p.px(2, 0), 0xFFFFFF);
    }

    #[test]
    fn swap_reports_a_present_after_the_vertical_blank() {
        let probe = Probe {
            width: 4,
            synced: true,
            ..Probe::default()
        };
        renderer::init(
            Geometry {
                window_width: 4,
                window_height: 4,
                screen_width: 4,
                screen_height: 4,
                ..Geometry::default()
            },
            Box::new(SoftwareBackend::new(4, 4, Box::new(probe.clone()))),
        );
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Synced);
        // an unchanged frame does not reach the surface, so it waits for
        // nothing
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
        assert_eq!(probe.dirty.borrow().len(), 1);
        drop(renderer::deinit());
        // no backend: nothing shown
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
    }

    #[test]
    fn textured_quad_samples_nearest() {
        let p = setup(4, 4);
        let tex = Texture::new(
            TextureType::Rgba,
            false,
            false,
            2,
            1,
            Some(&[255, 0, 0, 255, 0, 0, 255, 255]),
        );
        renderer::bind_texture(Some(&tex));
        let v = [
            Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(0.0, 4.0), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 0.0), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 4.0), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        assert_eq!(p.px(0, 0), 0xFF0000);
        assert_eq!(p.px(1, 3), 0xFF0000);
        assert_eq!(p.px(2, 0), 0x0000FF);
        assert_eq!(p.px(3, 3), 0x0000FF);
    }

    /// Draws a `tw` x `th` opaque random texture (linear, clamped) over a
    /// `w` x `h` quad of a black screen; returns the texels and the frame.
    fn draw_scaled(tw: u32, th: u32, w: i32, h: i32) -> (Vec<[u8; 4]>, Probe) {
        let p = setup(w, h);
        let mut rng = Rng(0x5EED_0001 ^ u64::from(tw * 131 + th));
        let texels: Vec<[u8; 4]> = (0..tw * th)
            .map(|_| {
                let c = rng.next().to_le_bytes();
                [c[0], c[1], c[2], 255]
            })
            .collect();
        let tex = Texture::new(
            TextureType::Rgba,
            true,
            false,
            tw,
            th,
            Some(texels.as_flattened()),
        );
        renderer::bind_texture(Some(&tex));
        let (w, h) = (w as f32, h as f32);
        let v = [
            Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(0.0, h), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(w, 0.0), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(w, h), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        (texels, p)
    }

    /// Q-10: a 1x1 texture drawn under half a pixel wide is minified, but
    /// has no level below its base: it is sampled at its base (a debug
    /// assertion fired there).
    #[test]
    fn a_minified_1x1_texture_samples_its_base() {
        let p = setup(4, 4);
        let tex = Texture::new(
            TextureType::Rgba,
            true,
            false,
            1,
            1,
            Some(&[0x12, 0x34, 0x56, 0xFF]),
        );
        renderer::bind_texture(Some(&tex));
        // 0.4 pixels wide over the first column's centers
        let (x0, x1) = (0.3, 0.7);
        let v = [
            Vertex::new(Vec2::new(x0, 0.0), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x0, 4.0), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x1, 0.0), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x1, 4.0), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
        ];
        assert!(tex.mip_wanted(1.0 / (x1 - x0)) > 0, "minified");
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        assert_eq!(p.px(0, 1), 0x123456);
        assert_eq!(p.px(1, 1), 0);
    }

    /// `GL_LINEAR` with exact weights, clamped to the edges, as `0xRRGGBB`
    /// channels.
    fn gl_linear(texels: &[[u8; 4]], tw: u32, th: u32, u: f64, v: f64) -> [f64; 3] {
        let (x, y) = (u * f64::from(tw) - 0.5, v * f64::from(th) - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (ax, ay) = (x - x0, y - y0);
        let at = |x: f64, y: f64, c: usize| {
            let x = (x as i64).clamp(0, i64::from(tw) - 1) as usize;
            let y = (y as i64).clamp(0, i64::from(th) - 1) as usize;
            f64::from(texels[y * tw as usize + x][c])
        };
        std::array::from_fn(|c| {
            let top = at(x0, y0, c) * (1.0 - ax) + at(x0 + 1.0, y0, c) * ax;
            let bottom = at(x0, y0 + 1.0, c) * (1.0 - ax) + at(x0 + 1.0, y0 + 1.0, c) * ax;
            top * (1.0 - ay) + bottom * ay
        })
    }

    #[test]
    fn minified_quads_filter_like_gl_linear() {
        // 7x5 texels over 5x4 pixels: a footprint of 1.4, the base level
        // sampled with GL_LINEAR (8-bit weights: within 2 of exact ones)
        let (texels, p) = draw_scaled(7, 5, 5, 4);
        for y in 0..4 {
            for x in 0..5 {
                let (u, v) = ((f64::from(x) + 0.5) / 5.0, (f64::from(y) + 0.5) / 4.0);
                let want = gl_linear(&texels, 7, 5, u, v);
                let got = p.px(x, y);
                let got = [(got >> 16) & 0xFF, (got >> 8) & 0xFF, got & 0xFF];
                for c in 0..3 {
                    assert!(
                        (f64::from(got[c]) - want[c]).abs() <= 2.0,
                        "pixel {x},{y} channel {c}: {} vs {:.2}",
                        got[c],
                        want[c]
                    );
                }
            }
        }
        // magnified (7 texels over 9 pixels in x, one per pixel in y):
        // GL_NEAREST, every pixel one of the texels
        let (texels, p) = draw_scaled(7, 3, 9, 3);
        for y in 0..3 {
            for x in 0..9 {
                let tx = ((x as u32) * 2 + 1) * 7 / 18;
                let t = texels[(y as u32 * 7 + tx) as usize];
                let want = u32::from(t[0]) << 16 | u32::from(t[1]) << 8 | u32::from(t[2]);
                assert_eq!(p.px(x, y), want, "pixel {x},{y}");
            }
        }
    }

    /// Draws `texels` (`tw` x `th`, RGBA or, with `alpha`, their first
    /// channel as an alpha texture in white) over black at `x, y`, `w` x `h`
    /// pixels, with Batocera's rendering and the texture bound linear.
    fn draw_smooth(
        texels: &[[u8; 4]],
        (tw, th): (u32, u32),
        alpha: bool,
        [x, y, w, h]: [f32; 4],
    ) -> Probe {
        let p = setup(24, 12);
        renderer::set_batocera_rendering(true);
        let tex = if alpha {
            let a: Vec<u8> = texels.iter().map(|t| t[0]).collect();
            Texture::new(TextureType::Alpha, false, false, tw, th, Some(&a))
        } else {
            Texture::new(
                TextureType::Rgba,
                true,
                false,
                tw,
                th,
                Some(texels.as_flattened()),
            )
        };
        renderer::bind_texture(Some(&tex));
        renderer::set_texture_linear(true);
        let v = [
            Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x, y + h), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x + w, y), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(x + w, y + h), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        renderer::set_batocera_rendering(false);
        p
    }

    /// Batocera's rendering: textures bound linear are magnified with
    /// `GL_LINEAR` at sub-pixel positions (RGBA and alpha), and drawn at
    /// their size on whole pixels they draw their texels exactly.
    #[test]
    fn smooth_quads_magnify_like_gl_linear() {
        let mut rng = Rng(0x5EED_0B70);
        let texels: Vec<[u8; 4]> = (0..7 * 3)
            .map(|_| {
                let c = rng.next().to_le_bytes();
                [c[0], c[1], c[2], 255]
            })
            .collect();
        let (x0, y0, w, h) = (0.5f32, 0.25f32, 17.0f32, 7.0f32);
        for alpha in [false, true] {
            let p = draw_smooth(&texels, (7, 3), alpha, [x0, y0, w, h]);
            for py in 0..8 {
                for px in 0..18 {
                    let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                    if cx < x0 || cx >= x0 + w || cy < y0 || cy >= y0 + h {
                        continue;
                    }
                    let u = f64::from((cx - x0) / w);
                    let v = f64::from((cy - y0) / h);
                    let want = gl_linear(&texels, 7, 3, u, v);
                    let got = p.px(px, py);
                    let got = [(got >> 16) & 0xFF, (got >> 8) & 0xFF, got & 0xFF];
                    for c in 0..3 {
                        // an alpha texture in white over black: its alpha;
                        // 8-bit weights and two truncating steps (llvmpipe's
                        // arithmetic): within 4 of exact weights
                        let want = if alpha { want[0] } else { want[c] };
                        assert!(
                            (f64::from(got[c]) - want).abs() <= 4.0,
                            "alpha {alpha} pixel {px},{py} channel {c}: {} vs {want:.2}",
                            got[c],
                        );
                    }
                }
            }
        }
        // at its size on whole pixels: the texels themselves
        let p = draw_smooth(&texels, (7, 3), false, [2.0, 1.0, 7.0, 3.0]);
        for y in 0..3 {
            for x in 0..7 {
                let t = texels[(y * 7 + x) as usize];
                let want = u32::from(t[0]) << 16 | u32::from(t[1]) << 8 | u32::from(t[2]);
                assert_eq!(p.px(x + 2, y + 1), want, "texel {x},{y}");
            }
        }
    }

    /// Random RGBA quads magnified or minified up to two texels per pixel,
    /// and alpha ones (font atlases) at any scale, at sub-pixel positions,
    /// filtered as Batocera's rendering does, drawn by the spans (both
    /// `GL_LINEAR` loops of RGBA quads, as above) and by the general loop.
    #[test]
    fn smooth_spans_draw_what_the_general_loop_draws() {
        let (w, h) = (83, 59);
        let mut rng = Rng(0x0B0C_E7A0_5EED_0001);
        let mut fast = Columns::default();
        for i in 0..2000 {
            let (tw, th) = (1 + rng.below(60), 1 + rng.below(40));
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|_| {
                    let c = rng.next().to_le_bytes();
                    [c[0], c[1], c[2], rng.pick(&[255, c[3]])]
                })
                .collect();
            // a third of them font atlases (alpha), filtered at any
            // footprint
            let alpha = i % 3 == 0;
            let tex = if alpha {
                let a: Vec<u8> = data.iter().step_by(4).copied().collect();
                Texture::new(TextureType::Alpha, false, false, tw, th, Some(&a))
            } else {
                Texture::new(
                    TextureType::Rgba,
                    true,
                    rng.below(2) == 0,
                    tw,
                    th,
                    Some(&data),
                )
            };
            let low = if alpha { 0.3 } else { 0.6 };
            let (pw, ph) = (
                tw as f32 * rng.coord(low, 4.0),
                th as f32 * rng.coord(low, 4.0),
            );
            let (x0, y0) = (rng.coord(-20.0, w as f32), rng.coord(-20.0, h as f32));
            let col = match rng.below(3) {
                0 => 0xFFFF_FFFF,
                1 => 0xFFFF_FF00 | rng.below(256),
                _ => rng.next(),
            };
            let mut cmd = quad(
                Some(&tex),
                [x0, y0, x0 + pw, y0 + ph],
                [0.0, 1.0, 1.0, 0.0],
                col,
                w,
                h,
            );
            cmd.smooth = true;
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let mut b = base.clone();
            prepare(cmd, verts, cmd.clip);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            // the interleaved loop and the NEON one (`linear`)
            for planar in [false, true] {
                linear::force(Some(planar));
                let mut a = base.clone();
                draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
                assert!(a == b, "quad {i} ({planar}): {tw}x{th} {verts:?}");
            }
            linear::force(None);
        }
    }

    #[test]
    fn lerp_texel_is_llvmpipe_lerp_per_channel() {
        for w in 0..256u32 {
            // a + floor((b - a) * w / 256), per channel
            let lane = |a: u32, b: u32| {
                (a as i32 + ((b as i32 - a as i32) * w as i32).div_euclid(256)) as u32
            };
            for a in (0..256u32).step_by(3) {
                for b in (0..256u32).step_by(5) {
                    let pa = a | (255 - a) << 8 | (a ^ 0x5A) << 16 | (255 - a) << 24;
                    let pb = b | (255 - b) << 8 | (b ^ 0xA5) << 16 | b << 24;
                    let got = lerp_texel(pa, pb, w);
                    assert_eq!(got & 0xFF, lane(a, b));
                    assert_eq!((got >> 8) & 0xFF, lane(255 - a, 255 - b));
                    assert_eq!((got >> 16) & 0xFF, lane(a ^ 0x5A, b ^ 0xA5));
                    assert_eq!(got >> 24, lane(255 - a, b));
                }
            }
        }
    }

    #[test]
    fn lerp_channel_is_lerp_texel_per_channel() {
        // every channel pair, weights 0, 5, ..., 255
        for w in (0..256u32).step_by(5) {
            for a in 0..256u32 {
                for b in 0..256u32 {
                    let got = lerp_texel(
                        a | b << 8 | (255 - a) << 16 | b << 24,
                        b | a << 8 | (255 - b) << 16 | (255 - a) << 24,
                        w,
                    );
                    let want = [
                        lerp_channel(a as u8, b as u8, w as u8),
                        lerp_channel(b as u8, a as u8, w as u8),
                        lerp_channel(255 - a as u8, 255 - b as u8, w as u8),
                        lerp_channel(b as u8, 255 - a as u8, w as u8),
                    ];
                    assert_eq!(got.to_le_bytes(), want, "{a} {b} {w}");
                }
            }
        }
        // the byte-wise rows, packed as the texels are
        let mut rng = Rng(0x1E4F_0001);
        let a: Vec<u32> = (0..67).map(|_| rng.next()).collect();
        let b: Vec<u32> = (0..67).map(|_| rng.next()).collect();
        let w: Vec<u32> = (0..67).map(|_| rng.below(256)).collect();
        let bytes = |v: &[u32]| -> Vec<[u8; 4]> { v.iter().map(|t| t.to_ne_bytes()).collect() };
        let mut row = bytes(&a);
        let weights: Vec<[u8; 4]> = w.iter().map(|&w| [w as u8; 4]).collect();
        lerp_bytes(
            row.as_flattened_mut(),
            bytes(&b).as_flattened(),
            weights.as_flattened(),
        );
        for i in 0..a.len() {
            assert_eq!(u32::from_ne_bytes(row[i]), lerp_texel(a[i], b[i], w[i]));
        }
        // between the rows, then modulated by the flat color
        let mut out = vec![[0; 4]; a.len()];
        for c in [
            [255; 4],
            [255, 255, 255, 77],
            [12, 200, 255, 255],
            [3, 0, 99, 140],
        ] {
            let tint = vec![argb(c).to_ne_bytes(); a.len()];
            let tint = (c != [255; 4]).then_some(tint.as_flattened());
            for wy in [0, 1, 77, 128, 255] {
                lerp_tint_bytes(
                    out.as_flattened_mut(),
                    bytes(&a).as_flattened(),
                    bytes(&b).as_flattened(),
                    wy,
                    tint,
                );
                for i in 0..a.len() {
                    let t = lerp_texel(a[i], b[i], u32::from(wy));
                    let t = [(t >> 16) & 0xFF, (t >> 8) & 0xFF, t & 0xFF, t >> 24];
                    let want = argb(modulate(t, c));
                    assert_eq!(u32::from_ne_bytes(out[i]), want, "{c:?} {wy} {i}");
                }
            }
        }
    }

    #[test]
    fn mul255_channel_is_mul255() {
        for x in 0..256u32 {
            for k in 0..256u32 {
                assert_eq!(u32::from(mul255_channel(x as u8, k as u8)), mul255(x, k));
            }
        }
    }

    #[test]
    fn rotated_quad_uses_triangle_path() {
        let p = setup(8, 8);
        let v = [
            Vertex::new(Vec2::new(4.0, 0.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(0.0, 4.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(8.0, 4.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 8.0), Vec2::ZERO, 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        assert_eq!(p.px(4, 4), 0xFFFFFF);
        assert_eq!(p.px(0, 0), 0);
        assert_eq!(p.px(7, 7), 0);
    }

    /// The diff before the display list had a vertex arena and dirty
    /// rectangles: over owned commands, compared with `DrawCmd`'s `==`,
    /// the bounds of every command between the common prefix and suffix.
    fn diff_area_owned(prev: &[DrawCmd], cur: &[DrawCmd]) -> Rect {
        let prefix = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
        let suffix = prev[prefix..]
            .iter()
            .rev()
            .zip(cur[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        prev[prefix..prev.len() - suffix]
            .iter()
            .chain(&cur[prefix..cur.len() - suffix])
            .fold(Rect::default(), |acc, c| acc.union(&c.bounds))
    }

    /// [`diff_rects`] as one rectangle (their bounding box).
    fn diff_area(prev: &DisplayList, cur: &DisplayList) -> Rect {
        let mut dirty = DirtyRects::default();
        let all = Rect::new(i32::MIN / 4, i32::MIN / 4, i32::MAX / 2, i32::MAX / 2);
        diff_rects(prev, cur, all, &mut dirty);
        dirty.bounds()
    }

    /// The commands' changes over owned commands: past the common prefix
    /// and suffix, the bounds of each pair (by position) that differs, and
    /// of the commands one list has beyond the other's end.
    fn changed_owned(prev: &[DrawCmd], cur: &[DrawCmd]) -> Vec<Rect> {
        let prefix = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
        let suffix = prev[prefix..]
            .iter()
            .rev()
            .zip(cur[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (prev, cur) = (
            &prev[prefix..prev.len() - suffix],
            &cur[prefix..cur.len() - suffix],
        );
        (0..prev.len().max(cur.len()))
            .filter_map(|i| match (prev.get(i), cur.get(i)) {
                (Some(a), Some(b)) if a == b => None,
                (a, b) => Some(
                    a.map_or(Rect::default(), |a| a.bounds)
                        .union(&b.map_or(Rect::default(), |b| b.bounds)),
                ),
            })
            .collect()
    }

    /// The pixels of `r` covered by none of `rects`.
    fn uncovered(r: Rect, rects: &[Rect]) -> usize {
        let mut n = 0;
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let p = Rect::new(x, y, 1, 1);
                n += usize::from(rects.iter().all(|d| d.intersect(&p).is_empty()));
            }
        }
        n
    }

    #[test]
    fn diff_rects_cover_the_changed_commands_inside_the_old_diff() {
        let tex = Texture::new(TextureType::Alpha, false, false, 2, 2, None);
        let cmd = |i: usize, x: f32, textured: bool| {
            let y = i as f32 * 3.0;
            let v = |px: f32, py: f32| Vertex::new(Vec2::new(px, py), Vec2::ZERO, 0xFFFF_FFFF);
            DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: vec![
                    v(x, y),
                    v(x, y + 2.0),
                    v(x + 2.0 + i as f32, y),
                    v(x + 2.0 + i as f32, y + 2.0),
                ],
                texture: textured.then(|| tex.clone()),
                tex_version: 0,
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: Rect::new(0, 0, 64, 64),
                bounds: Rect::new(x as i32 - 1, y as i32 - 1, 5 + i as i32, 4),
                smooth: false,
            }
        };
        let base: Vec<DrawCmd> = (0..8).map(|i| cmd(i, 1.0, i % 3 == 0)).collect();
        let mut frames = vec![base.clone(), Vec::new(), base[..1].to_vec()];
        for i in 0..base.len() {
            let mut moved = base.clone();
            moved[i] = cmd(i, 2.0, i % 3 == 0);
            frames.push(moved);
            let mut retextured = base.clone();
            retextured[i].texture = None;
            frames.push(retextured);
            let mut removed = base.clone();
            removed.remove(i);
            frames.push(removed);
            let mut inserted = base.clone();
            inserted.insert(i, cmd(9, 0.0, false));
            frames.push(inserted);
            let mut swapped = base.clone();
            swapped.swap(i, (i + 3) % base.len());
            frames.push(swapped);
        }
        let screen = Rect::new(0, 0, 64, 64);
        for p in &frames {
            for c in &frames {
                let (lp, lc) = (DisplayList::from_cmds(p), DisplayList::from_cmds(c));
                let mut dirty = DirtyRects::default();
                diff_rects(&lp, &lc, screen, &mut dirty);
                let rects = dirty.rects();
                assert!(rects.len() <= DirtyRects::MAX);
                for (i, a) in rects.iter().enumerate() {
                    assert!(!a.is_empty());
                    for b in &rects[i + 1..] {
                        assert!(a.intersect(b).is_empty(), "{rects:?}");
                    }
                }
                // every change is repainted
                for r in changed_owned(p, c) {
                    assert_eq!(uncovered(r.intersect(&screen), rects), 0, "{r:?} {rects:?}");
                }
                // never more than the old prefix / suffix diff
                let old = diff_area_owned(p, c);
                assert_eq!(dirty.bounds().union(&old), old);
                assert_eq!(diff_area(&lp, &lc).union(&old), old);
            }
        }
    }

    #[test]
    fn dirty_rects_stay_disjoint_and_bounded() {
        let mut rng = Rng(0xD1E7_7EC7);
        for _ in 0..2000 {
            let mut dirty = DirtyRects::default();
            let mut added = Vec::new();
            for _ in 0..rng.below(20) {
                let r = Rect::new(
                    rng.below(60) as i32,
                    rng.below(60) as i32,
                    rng.below(12) as i32,
                    rng.below(12) as i32,
                );
                dirty.add(r);
                added.push(r);
                let rects = dirty.rects();
                assert!(rects.len() <= DirtyRects::MAX);
                for (i, a) in rects.iter().enumerate() {
                    for b in &rects[i + 1..] {
                        assert!(a.intersect(b).is_empty(), "{rects:?}");
                    }
                }
                for r in &added {
                    assert_eq!(uncovered(*r, rects), 0, "{r:?} {rects:?}");
                }
            }
            assert_eq!(dirty.is_empty(), added.iter().all(Rect::is_empty));
        }
        // far apart changes stay apart
        let mut dirty = DirtyRects::default();
        dirty.add(Rect::new(975, 211, 16, 27));
        dirty.add(Rect::new(14, 684, 27, 27));
        assert_eq!(dirty.rects().len(), 2);
        // adjacent ones of a row are merged
        dirty.add(Rect::new(41, 684, 10, 27));
        assert_eq!(
            dirty.rects(),
            [Rect::new(975, 211, 16, 27), Rect::new(14, 684, 37, 27)]
        );
    }

    /// Repainting any area over garbage gives there the pixels of the
    /// whole list drawn over black: a command draws the same pixels
    /// whatever part of it is clipped away.
    #[test]
    fn repainting_an_area_gives_the_whole_frame_there() {
        let (w, h) = (61, 47);
        let mut rng = Rng(0xA4EA_0001);
        let mut cols = Columns::default();
        for i in 0..3000 {
            let mut cmds = Vec::new();
            if rng.below(2) == 0 {
                let mut bg = random_background(&mut rng, w, h);
                bg.bounds = random_bounds(&bg);
                cmds.push(bg);
            }
            for _ in 0..1 + rng.below(4) {
                cmds.push(random_bounded_quad(&mut rng, w, h));
            }
            let list = DisplayList::from_cmds(&cmds);
            let expected = rasterize(&list, w, h);
            let (x, y) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
            let area = Rect::new(
                x,
                y,
                1 + rng.below((w - x) as u32) as i32,
                1 + rng.below((h - y) as u32) as i32,
            );
            let mut frame: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
            prepare_list(&list, area);
            repaint_all(
                &mut Target::new(&mut frame, w),
                &list,
                area,
                &mut cols,
                Base::Draw,
                &mut [],
            );
            for py in area.y..area.y + area.h {
                for px in area.x..area.x + area.w {
                    let k = (py * w + px) as usize;
                    assert_eq!(
                        frame[k],
                        expected[k],
                        "list {i}, pixel ({px}, {py}) of {area:?}: {:#?}",
                        cmds.iter()
                            .map(|c| (c.bounds, c.clip, c.src, c.dst, &c.verts))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }

    /// Frames following each other with a few commands changed, added or
    /// removed, rendered over the previous frame's pixels through the
    /// dirty rectangles, give the pixels of the whole list drawn over
    /// black.
    #[test]
    fn repainting_the_dirty_rectangles_gives_the_whole_frame() {
        let (w, h) = (61, 47);
        let mut rng = Rng(0xF1AD_E1A5);
        let probe = Probe {
            width: w,
            ..Probe::default()
        };
        let mut backend = SoftwareBackend::new(w, h, Box::new(probe.clone()));
        let mut cmds: Vec<DrawCmd> = Vec::new();
        let mut prev = DisplayList::new();
        let (mut split, mut presented) = (0, 0);
        // flat runs and parts drawn over the frame whatever their size
        flat::TEST_MIN_PIXELS.set(Some(1));
        appended::TEST_MIN_PIXELS.set(Some(1));
        for i in 0..3000 {
            if i % 200 == 0 {
                // a new screen
                let mut bg = random_background(&mut rng, w, h);
                bg.bounds = random_bounds(&bg);
                cmds = vec![bg];
                for _ in 0..rng.below(12) {
                    cmds.push(random_bounded_quad(&mut rng, w, h));
                }
            } else {
                for _ in 0..1 + rng.below(3) {
                    let n = cmds.len();
                    match rng.below(6) {
                        // an image fading: its color changes
                        0 | 1 if n > 0 => {
                            let k = rng.below(n as u32) as usize;
                            let alpha = rng.below(256);
                            for v in &mut cmds[k].verts {
                                v.col = (v.col & !0xFF) | alpha;
                            }
                        }
                        // moved
                        2 if n > 0 => {
                            let k = rng.below(n as u32) as usize;
                            let d = rng.coord(-3.0, 3.0);
                            for v in &mut cmds[k].verts {
                                v.pos.x += d;
                            }
                            cmds[k].bounds = random_bounds(&cmds[k]);
                        }
                        3 if n > 1 => {
                            cmds.remove(rng.below(n as u32) as usize);
                        }
                        _ => {
                            let k = rng.below(n as u32 + 1) as usize;
                            cmds.insert(k, random_bounded_quad(&mut rng, w, h));
                        }
                    }
                }
            }
            let list = DisplayList::from_cmds(&cmds);
            let mut dirty = DirtyRects::default();
            diff_rects(&prev, &list, Rect::new(0, 0, w, h), &mut dirty);
            split += usize::from(dirty.rects().len() > 1);
            backend.render_list(&list, &prev, false);
            presented += probe.dirty.borrow_mut().drain(..).count();
            let expected = rasterize(&list, w, h);
            assert!(
                backend.frame() == expected.as_slice(),
                "frame {i}, {:?}",
                dirty.rects()
            );
            prev = list;
        }
        flat::TEST_MIN_PIXELS.set(None);
        appended::TEST_MIN_PIXELS.set(None);
        // (the cases under test are common)
        assert!(split > 200, "{split}");
        assert!(presented > 2000, "{presented}");
    }

    #[test]
    fn invert_blend_like_component_list_selector() {
        let p = setup(2, 1);
        fill(0.0, 0.0, 2.0, 1.0, 0x204060FF);
        renderer::draw_rect_ex(
            0.0,
            0.0,
            2.0,
            1.0,
            0xFFFFFFFF,
            0xFFFFFFFF,
            false,
            Blend::OneMinusDstColor,
            Blend::Zero,
        );
        renderer::swap_buffers();
        assert_eq!(p.px(0, 0), 0xDFBF9F);
    }

    #[test]
    fn mul255_keeps_a_channel_by_255() {
        for x in 0..256 {
            assert_eq!(mul255(x, 255), x);
            assert_eq!(mul255(255, x), x);
            assert_eq!(mul255(x, 0), 0);
        }
    }

    #[test]
    fn mul255x2_is_mul255_per_lane() {
        for a in 0..256 {
            for x in 0..256 {
                let y = 255 - x;
                assert_eq!(
                    mul255x2(x << 16 | y, a),
                    mul255(x, a) << 16 | mul255(y, a),
                    "{x} {a}"
                );
            }
        }
    }

    #[test]
    fn over_is_the_source_over_blend() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for a in 0..256 {
            for _ in 0..256 {
                let d = 0xFF00_0000 | rng.next() & 0x00FF_FFFF;
                let s = a << 24 | rng.next() & 0x00FF_FFFF;
                let mut expected = d;
                let sc = [(s >> 16) & 0xFF, (s >> 8) & 0xFF, s & 0xFF, a];
                blend(&mut expected, sc, Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
                let mut got = d;
                over(&mut got, s);
                assert_eq!(got, expected, "{d:08x} {s:08x}");
                assert_eq!(mix(d, s, a), expected, "{d:08x} {s:08x}");
            }
        }
    }

    #[test]
    fn over_span_is_over_per_pixel() {
        let mut rng = Rng(11);
        for n in 0..40 {
            // chunks all transparent, all opaque, mixed; and remainders
            let kind = rng.below(4);
            let src: Vec<u32> = (0..n)
                .map(|_| {
                    let a = match kind {
                        0 => 0,
                        1 => 255,
                        2 => [0, 255][rng.below(2) as usize],
                        _ => rng.below(256),
                    };
                    a << 24 | rng.next() & 0x00FF_FFFF
                })
                .collect();
            let dst: Vec<u32> = (0..n).map(|_| 0xFF00_0000 | rng.next()).collect();
            let mut expected = dst.clone();
            for (d, &s) in expected.iter_mut().zip(&src) {
                over(d, s);
            }
            let mut got = dst.clone();
            over_span(&mut got, Run(&src));
            assert_eq!(got, expected, "{n} {kind}");
            // the same sources gathered by column
            let cols: Vec<u32> = (0..n as u32).rev().collect();
            let reversed: Vec<u32> = src.iter().rev().copied().collect();
            let gathered: Vec<u32> = CheckedCols::new(&cols, n)
                .gather::<1, _>(&reversed)
                .map(|[t]| t)
                .collect();
            let mut got = dst.clone();
            over_span(&mut got, Run(&gathered));
            assert_eq!(got, expected, "{n} {kind} gathered");
        }
    }

    #[test]
    fn tints_modulate_like_the_general_loop() {
        let mut rng = Rng(7);
        for i in 0..64 {
            let c = match i % 4 {
                0 => [255; 4],
                1 => [255, 255, 255, rng.below(256)],
                _ => rgba(rng.next()),
            };
            // whole chunks and a rest
            let n = [1024, 1021, 7, 13][(i / 4) % 4];
            let texels: Vec<u32> = (0..n).map(|_| rng.next()).collect();
            let base: Vec<u32> = (0..n).map(|_| 0xFF00_0000 | rng.next()).collect();
            let mut expected = base.clone();
            for (d, &t) in expected.iter_mut().zip(&texels) {
                let t = [(t >> 16) & 0xFF, (t >> 8) & 0xFF, t & 0xFF, t >> 24];
                blend(d, modulate(t, c), Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
            }
            let mut got = base.clone();
            let mut tinted = texels.clone();
            simd::tint(&mut tinted, argb(c));
            simd::over::<false>(&mut got, &tinted);
            assert!(got == expected, "{c:?} {n}");
        }
    }

    #[test]
    fn solid_blend_tables_are_the_blend() {
        let blends = [
            Blend::Zero,
            Blend::One,
            Blend::SrcColor,
            Blend::OneMinusSrcColor,
            Blend::SrcAlpha,
            Blend::OneMinusSrcAlpha,
            Blend::DstColor,
            Blend::OneMinusDstColor,
            Blend::DstAlpha,
            Blend::OneMinusDstAlpha,
        ];
        let mut rng = Rng(11);
        for &src in &blends {
            for &dst in &blends {
                for _ in 0..8 {
                    let c = rgba(rng.next());
                    let table = SolidBlend::new(c, src, dst);
                    for _ in 0..256 {
                        let d = 0xFF00_0000 | rng.next() & 0x00FF_FFFF;
                        let mut expected = d;
                        blend(&mut expected, c, src, dst);
                        assert_eq!(table.apply(d), expected, "{src:?} {dst:?} {c:?} {d:08x}");
                    }
                }
            }
        }
    }

    /// xorshift64*: reproducible random quads.
    pub(super) struct Rng(pub(super) u64);

    impl Rng {
        pub(super) fn next(&mut self) -> u32 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
        }

        pub(super) fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }

        /// A coordinate in `[lo, hi)`, integral half of the time, in
        /// quarters a quarter of the time.
        pub(super) fn coord(&mut self, lo: f32, hi: f32) -> f32 {
            let x = lo + (hi - lo) * (self.next() as f32 / u32::MAX as f32);
            match self.below(4) {
                0 | 1 => x.floor(),
                2 => (x * 4.0).floor() / 4.0,
                _ => x,
            }
        }

        fn pick<T: Copy>(&mut self, items: &[T]) -> T {
            items[self.below(items.len() as u32) as usize]
        }
    }

    /// A random texture: RGBA (opaque, binary alpha or any alpha) or
    /// alpha, clamped or tiled, nearest or linear (mip-mapped when
    /// minified).
    fn random_texture(rng: &mut Rng) -> TextureRef {
        let (w, h) = (1 + rng.below(40), 1 + rng.below(40));
        let kind = if rng.below(3) == 0 {
            TextureType::Alpha
        } else {
            TextureType::Rgba
        };
        let alpha_mode = rng.below(3);
        let alpha = |rng: &mut Rng| match alpha_mode {
            0 => 255,
            1 => rng.pick(&[0, 255]),
            _ => {
                let any = rng.below(256);
                rng.pick(&[0, 255, any]) as u8
            }
        };
        let data: Vec<u8> = match kind {
            TextureType::Rgba => (0..w * h)
                .flat_map(|_| {
                    let c = rng.next().to_le_bytes();
                    [c[0], c[1], c[2], alpha(rng)]
                })
                .collect(),
            TextureType::Alpha => (0..w * h).map(|_| alpha(rng)).collect(),
        };
        Texture::new(
            kind,
            rng.below(2) == 0,
            rng.below(2) == 0,
            w,
            h,
            Some(&data),
        )
    }

    /// A random axis-aligned quad command in ES's vertex order.
    fn random_quad(rng: &mut Rng, w: i32, h: i32) -> DrawCmd {
        let texture = (rng.below(4) != 0).then(|| random_texture(rng));
        let (tw, th) = texture
            .as_ref()
            .map_or((1.0, 1.0), |t| (t.width() as f32, t.height() as f32));
        let (x0, y0) = (rng.coord(-10.0, w as f32), rng.coord(-10.0, h as f32));
        let (x1, y1) = match rng.below(4) {
            // drawn at the texture's size: one texel per pixel
            0 => (x0 + tw, y0 + th),
            1 => (
                rng.coord(-10.0, w as f32 + 10.0),
                rng.coord(-10.0, h as f32 + 10.0),
            ),
            _ => (
                x0 + rng.coord(1.0, 3.0 * w as f32),
                y0 + rng.coord(1.0, 3.0 * h as f32),
            ),
        };
        let (u0, v0, u1, v1) = match rng.below(3) {
            0 => (0.0, 0.0, 1.0, 1.0),
            // ES's images: textures stored bottom-up
            1 => (0.0, 1.0, (x1 - x0) / tw, 0.0),
            _ => (
                rng.coord(-2.0, 2.0),
                rng.coord(-2.0, 2.0),
                rng.coord(-3.0, 3.0),
                rng.coord(-3.0, 3.0),
            ),
        };
        let color = |rng: &mut Rng| match rng.below(6) {
            0 => 0xFFFF_FFFF,
            1 => 0xFFFF_FF00 | rng.below(256),
            2 => rng.next() | 0xFF,
            3 => rng.next() & !0xFF,
            _ => rng.next(),
        };
        let c0 = color(rng);
        let cols = if rng.below(4) == 0 {
            [c0, color(rng), color(rng), color(rng)]
        } else {
            [c0; 4]
        };
        let blends = [
            Blend::Zero,
            Blend::One,
            Blend::SrcColor,
            Blend::OneMinusSrcColor,
            Blend::SrcAlpha,
            Blend::OneMinusSrcAlpha,
            Blend::DstColor,
            Blend::OneMinusDstColor,
            Blend::DstAlpha,
            Blend::OneMinusDstAlpha,
        ];
        let (src, dst) = if rng.below(4) == 0 {
            (rng.pick(&blends), rng.pick(&blends))
        } else {
            (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        };
        let clip = if rng.below(2) == 0 {
            Rect::new(0, 0, w, h)
        } else {
            let (cx, cy) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
            Rect::new(
                cx,
                cy,
                1 + rng.below((w - cx) as u32) as i32,
                1 + rng.below((h - cy) as u32) as i32,
            )
        };
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                Vertex::new(Vec2::new(x0, y0), Vec2::new(u0, v0), cols[0]),
                Vertex::new(Vec2::new(x0, y1), Vec2::new(u0, v1), cols[1]),
                Vertex::new(Vec2::new(x1, y0), Vec2::new(u1, v0), cols[2]),
                Vertex::new(Vec2::new(x1, y1), Vec2::new(u1, v1), cols[3]),
            ],
            tex_version: texture.as_ref().map_or(0, |t| t.version()),
            texture,
            src,
            dst,
            clip,
            bounds: Rect::new(0, 0, w, h),
            // Batocera's rendering filtering the texture both ways
            smooth: rng.below(4) == 0,
        }
    }

    /// The bounds the renderer records for `cmd` (`renderer::record`): its
    /// vertices' box grown by a pixel, clipped.
    pub(super) fn random_bounds(cmd: &DrawCmd) -> Rect {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for v in &cmd.verts {
            x0 = x0.min(v.pos.x);
            y0 = y0.min(v.pos.y);
            x1 = x1.max(v.pos.x);
            y1 = y1.max(v.pos.y);
        }
        let (bx, by) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
        Rect::new(bx, by, x1.ceil() as i32 + 1 - bx, y1.ceil() as i32 + 1 - by).intersect(&cmd.clip)
    }

    /// [`random_quad`] with the bounds the renderer would record.
    pub(super) fn random_bounded_quad(rng: &mut Rng, w: i32, h: i32) -> DrawCmd {
        let mut cmd = random_quad(rng, w, h);
        cmd.bounds = random_bounds(&cmd);
        cmd
    }

    #[test]
    fn specialized_spans_draw_what_the_general_loop_draws() {
        let (w, h) = (61, 47);
        let mut rng = Rng(0x0123_4567_89AB_CDEF);
        let mut fast = Columns::default();
        for i in 0..4000 {
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let list = DisplayList::from_cmds(&[random_quad(&mut rng, w, h)]);
            let (cmd, verts) = list.iter().next().unwrap();
            let (mut a, mut b) = (base.clone(), base);
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            assert!(a == b, "quad {i}: {verts:?} {:?}", (cmd.src, cmd.dst));
        }
    }

    /// Vertical and horizontal gradients (`gradientType`: the top corners
    /// alike and the bottom ones, or the left and the right ones) drawn by
    /// `gradient_spans` give the general loop's pixels: untextured, over
    /// a texture of one color (knulli's `white.png` color masks) or any
    /// texture, nearest and `GL_LINEAR`, with any alphas and blend
    /// factors.
    #[test]
    fn gradients_draw_what_the_general_loop_draws() {
        let (w, h) = (67, 53);
        let mut rng = Rng(0x00C0_10E5_4A5C);
        let mut fast = Columns::default();
        gradient::COUNTS.set([0; 2]);
        for i in 0..4000 {
            let mut cmd = random_quad(&mut rng, w, h);
            if rng.below(2) == 0 {
                // one color: a uniform texture (white.png)
                let (tw, th) = (1 + rng.below(30), 1 + rng.below(30));
                let flat = rng.next() | rng.pick(&[0xFFu32 << 24, 0]);
                let data: Vec<u8> = (0..tw * th)
                    .flat_map(|_| {
                        let [b, g, r, a] = flat.to_le_bytes();
                        [r, g, b, a]
                    })
                    .collect();
                let tex = Texture::new(
                    TextureType::Rgba,
                    rng.below(2) == 0,
                    false,
                    tw,
                    th,
                    Some(&data),
                );
                cmd.tex_version = tex.version();
                cmd.texture = (rng.below(5) != 0).then_some(tex);
            }
            let color = |rng: &mut Rng| match rng.below(4) {
                0 => rng.next() & !0xFF,
                1 => rng.next() | 0xFF,
                _ => rng.next(),
            };
            let (a, b) = (color(&mut rng), color(&mut rng));
            let cols = match rng.below(3) {
                // vertical: top, bottom
                0 | 1 => [a, b, a, b],
                // horizontal: left, right
                _ => [a, a, b, b],
            };
            for (v, c) in cmd.verts.iter_mut().zip(cols) {
                v.col = c;
            }
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let (mut x, mut y) = (base.clone(), base);
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut x, w), cmd.clip, cmd, verts, &mut fast);
            draw_quads(&mut Target::new(&mut y, w), cmd.clip, cmd, verts, None);
            assert!(x == y, "quad {i}: {verts:?} {:?}", (cmd.src, cmd.dst));
        }
        // (the column tints are taken, nearest and `GL_LINEAR`)
        let [nearest, linear] = gradient::COUNTS.get();
        assert!(nearest > 50, "{nearest}");
        assert!(linear > 15, "{linear}");
    }

    /// Whether the exact (`f64`) texture coordinate of the pixel center
    /// `(x, y)` in either triangle of the strip `verts` is within a
    /// thousandth of a texel of a texel's edge, on any of the first five
    /// mip levels (the stepped triangles and the reference round such a
    /// pixel to either neighbor).
    fn on_texel_edge(verts: &[Vertex], tex: &TextureRef, x: f64, y: f64) -> bool {
        verts.windows(3).any(|tri| {
            let [p0, p1, p2] =
                [0, 1, 2].map(|i| (f64::from(tri[i].pos.x), f64::from(tri[i].pos.y)));
            let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
            if area == 0.0 {
                return false;
            }
            let w0 = ((p2.0 - p1.0) * (y - p1.1) - (p2.1 - p1.1) * (x - p1.0)) / area;
            let w1 = ((p0.0 - p2.0) * (y - p2.1) - (p0.1 - p2.1) * (x - p2.0)) / area;
            let weights = [w0, w1, 1.0 - w0 - w1];
            if weights.iter().any(|&w| w < -1e-3) {
                return false;
            }
            let at = |axis: fn(&Vertex) -> f32| -> f64 {
                tri.iter()
                    .zip(weights)
                    .map(|(vert, w)| f64::from(axis(vert)) * w)
                    .sum()
            };
            let (tu, tv) = (at(|vert| vert.tex.x), at(|vert| vert.tex.y));
            (0..5).any(|level| {
                let near = |coord: f64, size: u32| {
                    let coord = coord * f64::from((size >> level).max(1));
                    (coord - coord.round()).abs() < 1e-3
                };
                near(tu, tex.width()) || near(tv, tex.height())
            })
        })
    }

    /// [`on_texel_edge`] for the pixel `k` of a frame `width` pixels wide.
    fn pixel_on_texel_edge(cmd: &ListCmd, verts: &[Vertex], k: usize, width: usize) -> bool {
        let center = |n: usize| f64::from(u32::try_from(n).unwrap()) + 0.5;
        cmd.texture
            .as_ref()
            .is_some_and(|tex| on_texel_edge(verts, tex, center(k % width), center(k / width)))
    }

    /// The largest difference of a channel between two pixels.
    fn worst_channel_difference(got: u32, want: u32) -> u32 {
        (0..4)
            .map(|c| ((got >> (8 * c)) & 0xFF).abs_diff((want >> (8 * c)) & 0xFF))
            .max()
            .unwrap()
    }

    /// Rotated quads and triangles: `triangle::draw` (row spans, flat
    /// colors, packed texels, `over`) draws what the reference loop
    /// (`triangle::general`) draws, bit for bit (the textured triangles of
    /// one flat color, which step their texel coordinates, to within the
    /// three levels `triangle::affine` documents): images rotated by any
    /// angle (Hypermax-Plus-PixN's characters and carousel wheel), at
    /// their size, magnified and minified (mip levels, `GL_LINEAR`),
    /// clipped, tinted, transparent, with gradients and every blend pair;
    /// sheared quads, thin and nearly flat triangles, coordinates far off
    /// the screen and on pixel centers.
    #[test]
    fn rotated_quads_draw_what_the_general_loop_draws() {
        let (w, h) = (73, 59);
        let mut rng = Rng(0x7A1A_96E5_0F0F_1234);
        let mut fast = Columns::default();
        let (mut drawn, mut stepped, mut differing, mut most, mut on_edge) =
            (0usize, 0usize, 0usize, 0u32, 0usize);
        for i in 0..6000 {
            let mut cmd = random_quad(&mut rng, w, h);
            let center = Vec2::new(
                rng.coord(-20.0, w as f32 + 20.0),
                rng.coord(-20.0, h as f32 + 20.0),
            );
            match rng.below(8) {
                // a free triangle strip of four vertices
                0 => {
                    for v in &mut cmd.verts {
                        v.pos = Vec2::new(
                            rng.coord(-30.0, w as f32 + 30.0),
                            rng.coord(-30.0, h as f32 + 30.0),
                        );
                    }
                }
                // a sliver: two vertices nearly on the same line
                1 => {
                    let d = rng.pick(&[1e-3, 0.02, 0.3, 1.0]);
                    cmd.verts[1].pos = cmd.verts[0].pos + Vec2::new(rng.coord(1.0, 80.0), d);
                    cmd.verts[3].pos = cmd.verts[2].pos + Vec2::new(d, rng.coord(1.0, 80.0));
                }
                // far off the screen, partly on it
                2 => {
                    let far = rng.pick(&[1e3, 1e4, 3e5]);
                    cmd.verts[0].pos = Vec2::new(-far, rng.coord(0.0, h as f32));
                    cmd.verts[3].pos = Vec2::new(far, rng.coord(0.0, h as f32));
                }
                // rotated about a point (ES's transform: the angle in
                // degrees, then sine and cosine in f32)
                _ => {
                    let deg = match rng.below(4) {
                        0 => rng.pick(&[-5.5f32, 2.5, 90.0, 45.0, 180.0, -0.25]),
                        _ => rng.coord(-360.0, 360.0),
                    };
                    let (sin, cos) = deg.to_radians().sin_cos();
                    let scale = rng.pick(&[1.0f32, 1.08, 0.5, 2.0, 1.0 / 3.0]);
                    for v in &mut cmd.verts {
                        let d = (v.pos - center) * scale;
                        v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
                    }
                }
            }
            if rng.below(8) == 0 {
                // transparent vertices
                for v in &mut cmd.verts {
                    v.col &= !0xFF;
                }
            }
            if is_rect(&cmd.verts) {
                continue;
            }
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let (mut a, mut b) = (base.clone(), base.clone());
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            // the triangles of flat color and texture step their texel
            // coordinates (`triangle::affine`): the reference's pixels to
            // within the rounding it documents (three levels of a channel);
            // the others are the same bit for bit
            let exact = verts
                .windows(3)
                .all(|t| triangle::draws_exactly(cmd.clip, cmd, [&t[0], &t[1], &t[2]], false));
            if exact {
                assert!(a == b, "quad {i}: {verts:?} {:?}", (cmd.src, cmd.dst));
            } else {
                stepped += 1;
                let width = usize::try_from(w).unwrap();
                for (k, (got, want)) in a.iter().zip(&b).enumerate() {
                    let worst = worst_channel_difference(*got, *want);
                    // (another blend multiplies the difference of the
                    // sources by its factors: at most twice)
                    let src_over = (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
                    if worst > if src_over { 3 } else { 6 } {
                        // (a pixel on a texel's edge, nearest: the reference's
                        // rounding picks either neighbor, as it does in the
                        // other direction elsewhere)
                        assert!(
                            pixel_on_texel_edge(cmd, verts, k, width),
                            "quad {i} pixel {k}: {got:08x} {want:08x} {verts:?} {:?}",
                            (cmd.src, cmd.dst)
                        );
                        on_edge += 1;
                        continue;
                    }
                    if src_over {
                        most = most.max(worst);
                    }
                    differing += usize::from(worst > 0);
                }
            }
            drawn += usize::from(a != base);
        }
        assert!(drawn > 2000, "{drawn}");
        assert!(stepped > 500, "{stepped}");
        // (the rounding is rare: a pixel in thirty at most)
        assert!(differing < stepped * 73 * 59 / 10, "{differing}");
        println!(
            "stepped quads: {stepped}, pixels differing: {differing}, by {most} at most, \
             on a texel's edge: {on_edge}"
        );
    }

    /// `triangle::raster_rows` tests only the pixels of a row's span
    /// outside the interval its row bounds give as inside for sure: the
    /// same rows, refusals and starts as testing every pixel of the span,
    /// for turned images of every kind (the replay test below checks the
    /// rows against `draw`).
    #[test]
    fn the_rows_tested_near_their_ends_are_the_rows_tested_whole() {
        use crate::core::renderer::raster::RasterRow;
        let (w, h) = (97, 61);
        let mut rng = Rng(0x5EED_A44F_1E00_0005);
        let (mut fast, mut slow): (Vec<RasterRow>, Vec<RasterRow>) = (Vec::new(), Vec::new());
        let mut compared = 0;
        for _ in 0..3000 {
            let mut cmd = random_quad(&mut rng, w, h);
            let center = Vec2::new(rng.coord(0.0, 97.0), rng.coord(0.0, 61.0));
            let (sin, cos) = rng.coord(-360.0, 360.0).to_radians().sin_cos();
            for v in &mut cmd.verts {
                let d = v.pos - center;
                v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
            }
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            prepare(cmd, verts, cmd.clip);
            for t in verts.windows(3) {
                let rows = |out: &mut Vec<RasterRow>, slow: bool| {
                    triangle::SLOW_ROWS.set(slow);
                    out.clear();
                    let r = triangle::raster_rows(
                        cmd.clip,
                        cmd,
                        [&t[0], &t[1], &t[2]],
                        out,
                        &mut |_| {
                            Ok(crate::core::renderer::raster::RasterTexture {
                                base: 0,
                                stride: 0,
                                width: 0,
                                height: 0,
                            })
                        },
                    );
                    triangle::SLOW_ROWS.set(false);
                    r.is_ok()
                };
                let a = rows(&mut fast, false);
                let b = rows(&mut slow, true);
                assert_eq!(a, b, "{verts:?}");
                assert_eq!(fast, slow, "{verts:?}");
                compared += usize::from(a && !fast.is_empty());
            }
        }
        assert!(compared > 500, "{compared}");
    }

    /// The pixels inside for sure by multiply-adds without padding
    /// (`RowBounds::inside`) give the rows, refusals, starts and pixels of
    /// the padded divisions, for turned images of every kind, magnified,
    /// minified, clipped and nearly flat.
    #[test]
    fn the_sure_crossings_multiplied_are_the_padded_divisions() {
        use crate::core::renderer::raster::RasterRow;
        let (w, h) = (97, 61);
        let mut rng = Rng(0x5EED_A44F_1E00_0007);
        let (mut fast, mut slow): (Vec<RasterRow>, Vec<RasterRow>) = (Vec::new(), Vec::new());
        let mut compared = 0;
        for k in 0..4000 {
            let mut cmd = random_quad(&mut rng, w, h);
            let center = Vec2::new(rng.coord(0.0, 97.0), rng.coord(0.0, 61.0));
            // (one in four nearly axis-aligned: crossings far away)
            let deg = if k % 4 == 0 {
                rng.coord(-0.01, 0.01)
            } else {
                rng.coord(-360.0, 360.0)
            };
            let (sin, cos) = deg.to_radians().sin_cos();
            let scale = rng.pick(&[1.0f32, 3.0, 0.25, 40.0]);
            for v in &mut cmd.verts {
                let d = (v.pos - center) * scale;
                v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
            }
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            prepare(cmd, verts, cmd.clip);
            for t in verts.windows(3) {
                let rows = |out: &mut Vec<RasterRow>, divided: bool| {
                    triangle::PADDED_INSIDE.set(divided);
                    out.clear();
                    let r = triangle::raster_rows(
                        cmd.clip,
                        cmd,
                        [&t[0], &t[1], &t[2]],
                        out,
                        &mut |_| {
                            Ok(crate::core::renderer::raster::RasterTexture {
                                base: 0,
                                stride: 0,
                                width: 0,
                                height: 0,
                            })
                        },
                    );
                    triangle::PADDED_INSIDE.set(false);
                    r.is_ok()
                };
                let a = rows(&mut fast, false);
                let b = rows(&mut slow, true);
                assert_eq!(a, b, "{verts:?}");
                assert_eq!(fast, slow, "{verts:?}");
                compared += usize::from(a && !fast.is_empty());
            }
            // the CPU's pixels too
            let base: Vec<u32> = (0..w * h)
                .map(|i| 0xFF00_0000 | i.cast_unsigned().wrapping_mul(0x9E37_79B9) >> 8)
                .collect();
            let (mut tight, mut padded) = (base.clone(), base);
            let mut columns = Columns::default();
            triangle::PADDED_INSIDE.set(true);
            draw_quads(
                &mut Target::new(&mut padded, w),
                cmd.clip,
                cmd,
                verts,
                Some(&mut columns),
            );
            triangle::PADDED_INSIDE.set(false);
            draw_quads(
                &mut Target::new(&mut tight, w),
                cmd.clip,
                cmd,
                verts,
                Some(&mut columns),
            );
            assert!(tight == padded, "{verts:?}");
        }
        assert!(compared > 500, "{compared}");
    }

    /// MiSTer's rasterizer (its AFFINE op, phase P3): the rows
    /// `triangle::raster_rows` gives a turned triangle, replayed with the
    /// core's arithmetic (an independent transcription of its model's
    /// `mst_raster_sample_affine` and `mst_r_blend`: the taps clamped, the
    /// two 8-bit lerps along the row first, `mul255` by the color, the
    /// blend), are the pixels `draw` draws, bit for bit: images rotated by
    /// any angle, at their size, magnified and minified, clipped, tinted,
    /// transparent, nearest and `GL_LINEAR`, source-over and copied.
    #[test]
    #[allow(
        clippy::too_many_lines,
        clippy::many_single_char_names,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a transcription of the core's model, in its own names, on test sizes"
    )]
    fn the_rasterizers_rows_of_turned_triangles_are_the_drawn_pixels() {
        use crate::core::renderer::raster::RasterRow;
        let (w, h) = (73, 59);
        let mut rng = Rng(0x5EED_A44F_1E00_0003);
        let mut fast = Columns::default();
        let (mut cases, mut px) = (0usize, 0usize);
        let mut rows: Vec<RasterRow> = Vec::new();
        for i in 0..4000 {
            let mut cmd = random_quad(&mut rng, w, h);
            if !matches!(
                (cmd.src, cmd.dst),
                (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) | (Blend::One, Blend::Zero)
            ) {
                continue;
            }
            let center = Vec2::new(
                rng.coord(-20.0, w as f32 + 20.0),
                rng.coord(-20.0, h as f32 + 20.0),
            );
            let deg = rng.coord(-360.0, 360.0);
            let (sin, cos) = deg.to_radians().sin_cos();
            let scale = rng.pick(&[1.0f32, 1.08, 0.5, 2.0, 1.0 / 3.0]);
            for v in &mut cmd.verts {
                let d = (v.pos - center) * scale;
                v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
            }
            if is_rect(&cmd.verts) {
                continue;
            }
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            // (opaque pixels, as a frame without the kept alpha has them)
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let (mut a, mut b) = (base.clone(), base);
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
            // the rows, then the core's pixels, triangle by triangle
            let mut taken = true;
            for t in verts.windows(3) {
                rows.clear();
                let mut texels: Option<(Vec<u32>, i32, i32)> = None;
                let found = triangle::raster_rows(
                    cmd.clip,
                    cmd,
                    [&t[0], &t[1], &t[2]],
                    &mut rows,
                    &mut |s| {
                        let words = match s.texels {
                            Texels::Rgba(p) => p.to_vec(),
                            Texels::Alpha(p) => p
                                .iter()
                                .map(|&a| u32::from(a) << 24 | 0x00FF_FFFF)
                                .collect(),
                        };
                        texels = Some((words, s.w, s.h));
                        Ok(crate::core::renderer::raster::RasterTexture {
                            base: 0,
                            stride: 0,
                            width: 0,
                            height: 0,
                        })
                    },
                );
                let (y0, step, linear) = match found {
                    Ok(triangle::RasterTriangle::Nothing) => continue,
                    Ok(triangle::RasterTriangle::Affine {
                        y0, step, linear, ..
                    }) => (y0, step, linear),
                    Err(_) => {
                        taken = false;
                        break;
                    }
                };
                let (tex, tw, th) = texels.take().unwrap();
                let texel = |c: i32, r: i32| {
                    let p = tex[(r.clamp(0, th - 1) * tw + c.clamp(0, tw - 1)) as usize];
                    [(p >> 16) & 255, (p >> 8) & 255, p & 255, p >> 24]
                };
                let lerp = |a: u32, b: u32, w: u32| (a * (256 - w) + b * w) >> 8;
                let c = t[0].col;
                let col = [c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255];
                for (k, r) in rows.iter().enumerate() {
                    let y = y0 + k as i32;
                    let (mut u, mut v) = (r.u, r.v);
                    for x in r.x0..r.x1 {
                        let s = if linear {
                            let iu = ((u >> 24) as i32).wrapping_sub(128);
                            let iv = ((v >> 24) as i32).wrapping_sub(128);
                            let (ci, ri) = (iu >> 8, iv >> 8);
                            let (wx, wy) = ((iu & 255) as u32, (iv & 255) as u32);
                            let (t00, t01) = (texel(ci, ri), texel(ci + 1, ri));
                            let (t10, t11) = (texel(ci, ri + 1), texel(ci + 1, ri + 1));
                            [0, 1, 2, 3].map(|n| {
                                lerp(lerp(t00[n], t01[n], wx), lerp(t10[n], t11[n], wx), wy)
                            })
                        } else {
                            texel((u >> 32) as i32, (v >> 32) as i32)
                        };
                        let s = [0, 1, 2, 3].map(|n| mul255(s[n], col[n]));
                        let d = &mut b[(y * w + x) as usize];
                        if (cmd.src, cmd.dst) == (Blend::One, Blend::Zero) {
                            *d = 0xFF00_0000 | s[0] << 16 | s[1] << 8 | s[2];
                        } else if s[3] != 0 {
                            let (a, ia) = (s[3], 255 - s[3]);
                            let ch =
                                |sh: u32, sv: u32| mul255(sv, a) + mul255((*d >> sh) & 255, ia);
                            *d = 0xFF00_0000 | ch(16, s[0]) << 16 | ch(8, s[1]) << 8 | ch(0, s[2]);
                        }
                        u = u.wrapping_add(step[0]);
                        v = v.wrapping_add(step[1]);
                        px += 1;
                    }
                }
            }
            if !taken {
                continue;
            }
            cases += 1;
            if let Some(k) = (0..a.len()).find(|&k| a[k] != b[k]) {
                panic!(
                    "quad {i}, pixel {k}: {:08x}, the core's {:08x}; {verts:?} {:?}",
                    a[k],
                    b[k],
                    (cmd.src, cmd.dst)
                );
            }
        }
        // (most quads are drawn by the affine stepping)
        assert!(cases > 1500 && px > 100_000, "{cases} quads, {px} pixels");
    }

    /// Quads sampling texels that are all the same (a nine-patch's middle,
    /// a stretched 1x1 texture, a flat part of an image, a tile of one
    /// color repeated) are drawn as a solid color: the spans and the
    /// general loop give the same pixels, nearest and `GL_LINEAR`, tinted
    /// or not, with any alpha, clamped or tiled.
    #[test]
    fn uniform_texels_draw_what_the_general_loop_draws() {
        let (w, h) = (61, 47);
        let mut rng = Rng(0x0001_F0A3_7E11);
        let mut fast = Columns::default();
        let (mut uniform, mut tiled) = (0, 0);
        for i in 0..6000 {
            let mut cmd = random_quad(&mut rng, w, h);
            // a texture with a border of other texels around a flat middle
            let (tw, th) = (1 + rng.below(24), 1 + rng.below(24));
            let border = rng.below(3).min((tw.min(th) - 1) / 2);
            let flat = rng.next() & 0x00FF_FFFF | rng.pick(&[0u32, 255, 128, 1, 254]) << 24;
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|k| {
                    let (x, y) = (k % tw, k / tw);
                    let inside = x >= border && y >= border && x + border < tw && y + border < th;
                    let t = if inside { flat } else { rng.next() };
                    let [b, g, r, a] = t.to_le_bytes();
                    [r, g, b, a]
                })
                .collect();
            // tiled (`GL_REPEAT`): `random_quad`'s texture coordinates
            // span up to six tiles
            let repeat = rng.below(3) == 0;
            let tex = Texture::new(
                TextureType::Rgba,
                rng.below(2) == 0,
                repeat,
                tw,
                th,
                Some(&data),
            );
            if !repeat && rng.below(2) == 0 {
                // texture coordinates inside the middle
                let (fw, fh) = (tw as f32, th as f32);
                let (m0, m1) = (border as f32 + 0.5, (tw - border) as f32 - 0.5);
                let (n0, n1) = (border as f32 + 0.5, (th - border) as f32 - 0.5);
                let (u0, u1) = (
                    rng.coord(m0, m1.max(m0)) / fw,
                    rng.coord(m0, m1.max(m0)) / fw,
                );
                let (v0, v1) = (
                    rng.coord(n0, n1.max(n0)) / fh,
                    rng.coord(n0, n1.max(n0)) / fh,
                );
                cmd.verts[0].tex = Vec2::new(u0, v0);
                cmd.verts[1].tex = Vec2::new(u0, v1);
                cmd.verts[2].tex = Vec2::new(u1, v0);
                cmd.verts[3].tex = Vec2::new(u1, v1);
            }
            cmd.tex_version = tex.version();
            cmd.texture = Some(tex);
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let (mut a, mut b) = (base.clone(), base);
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            assert!(a == b, "quad {i}: {verts:?} {:?}", (cmd.src, cmd.dst));
            // (how often the solid path is taken)
            if is_rect(verts) && (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) {
                with_sampler(cmd, 1.0, false, (false, 0), |sm| {
                    let Some(sm) = sm else { return };
                    if let Texels::Rgba(p) = sm.texels
                        && p.iter().all(|&t| t == p[0])
                    {
                        uniform += 1;
                        tiled += u32::from(sm.repeat);
                    }
                });
            }
        }
        assert!(uniform > 100 && tiled > 50, "{uniform} {tiled}");
    }

    /// Images whose texture has alpha runs (built by a second frame
    /// drawing it unchanged) skip what is transparent and copy what is
    /// opaque: the same pixels as the general loop, for textures of runs
    /// of transparent, opaque and translucent texels drawn at their size,
    /// magnified, minified, flipped, clipped, tinted, with an opacity.
    #[test]
    fn alpha_runs_draw_what_the_general_loop_draws() {
        let (w, h) = (97, 61);
        let mut rng = Rng(0x00A1_FA5E_7E57);
        let mut fast = Columns::default();
        let mut with_runs = 0;
        for i in 0..3000 {
            let mut cmd = random_quad(&mut rng, w, h);
            let (tw, th) = (1 + rng.below(60), 1 + rng.below(30));
            let mut data = Vec::with_capacity((tw * th * 4) as usize);
            for _ in 0..th {
                let mut x = 0;
                while x < tw {
                    let len = 1 + rng.below(48);
                    let kind = rng.below(3);
                    for _ in 0..len.min(tw - x) {
                        let c = rng.next().to_le_bytes();
                        let a = match kind {
                            0 => 0,
                            1 => 255,
                            _ => rng.below(256) as u8,
                        };
                        data.extend_from_slice(&[c[0], c[1], c[2], a]);
                    }
                    x += len;
                }
            }
            let tex = Texture::new(
                TextureType::Rgba,
                rng.below(2) == 0,
                false,
                tw,
                th,
                Some(&data),
            );
            tex.prepare_alpha_runs(1);
            tex.prepare_alpha_runs(2);
            with_runs += usize::from(tex.alpha_runs.borrow().is_some());
            cmd.tex_version = tex.version();
            cmd.texture = Some(tex);
            cmd.smooth = false;
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let (mut a, mut b) = (base.clone(), base);
            prepare(cmd, verts, cmd.clip);
            draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            assert!(a == b, "quad {i}: {verts:?} {:?}", (cmd.src, cmd.dst));
        }
        assert!(with_runs > 1500, "{with_runs}");
    }

    /// A moving image drawn with the nearest texel (a motion frame's,
    /// `moving_rows`) whose rows start and end with transparent texels
    /// (art-book-next's system art) skips them with the alpha runs: the
    /// same pixels as the same texels without runs, at the image's size,
    /// magnified, minified, flipped either way, tinted.
    #[test]
    fn moving_rows_skip_transparent_row_ends_as_without_runs() {
        let (w, h) = (197, 83);
        let mut rng = Rng(0x00A1_FA5E_7E58);
        let mut fast = Columns::default();
        let float = |n: u32| f32::from(u16::try_from(n).expect("a small size"));
        let mut with_runs = 0;
        for round in 0..200 {
            let (tw, th) = (96 + rng.below(60), 2 + rng.below(50));
            let (left, right) = (rng.below(tw / 2), rng.below(tw / 3));
            let mut data = Vec::with_capacity((tw * th * 4) as usize);
            for ty in 0..th {
                let (lead, trail) = (left * (th - ty) / th, right * ty / th);
                for tx in 0..tw {
                    let texel = rng.next().to_le_bytes();
                    let alpha = if tx < lead || tx >= tw - trail {
                        0
                    } else {
                        255
                    };
                    data.extend_from_slice(&[texel[0], texel[1], texel[2], alpha]);
                }
            }
            let (runs, plain) = (
                Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data)),
                Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data)),
            );
            runs.prepare_alpha_runs(1);
            runs.prepare_alpha_runs(2);
            with_runs += usize::from(runs.alpha_runs.borrow().is_some());
            let scale = [1.0, rng.coord(0.55, 1.0), rng.coord(1.0, 3.0)][rng.below(3) as usize];
            let (x0, y0) = (rng.coord(-20.0, 197.0), rng.coord(-20.0, 83.0));
            let (x1, y1) = (x0 + float(tw) * scale, y0 + float(th) * scale);
            let (u0, u1) = [(0.0, 1.0), (1.0, 0.0)][rng.below(2) as usize];
            let (v0, v1) = [(0.0, 1.0), (1.0, 0.0)][rng.below(2) as usize];
            let col = [0xFFFF_FFFF, 0xFFFF_FF6E, rng.next()][rng.below(3) as usize];
            let screen = Rect::new(0, 0, w, h);
            let cmd = |tex: &TextureRef| DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: vec![
                    Vertex::new(Vec2::new(x0, y0), Vec2::new(u0, v0), col),
                    Vertex::new(Vec2::new(x0, y1), Vec2::new(u0, v1), col),
                    Vertex::new(Vec2::new(x1, y0), Vec2::new(u1, v0), col),
                    Vertex::new(Vec2::new(x1, y1), Vec2::new(u1, v1), col),
                ],
                tex_version: tex.version(),
                texture: Some(tex.clone()),
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: screen,
                bounds: screen,
                smooth: true,
            };
            let base: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
            let mut frames = [base.clone(), base];
            for (frame, tex) in frames.iter_mut().zip([&runs, &plain]) {
                let list = DisplayList::from_cmds(&[cmd(tex)]);
                let (first, verts) = list.iter().next().unwrap();
                prepare(first, verts, screen);
                draw_moving(&mut Target::new(frame, w), screen, first, verts, &mut fast);
            }
            assert!(frames[0] == frames[1], "round {round}");
        }
        assert!(with_runs > 150, "{with_runs}");
    }

    /// Alpha runs are built by the second frame preparing the same texels,
    /// dropped when they change, and not built for opaque textures.
    #[test]
    fn alpha_runs_wait_for_a_second_frame() {
        let data: Vec<u8> = [[1u8, 2, 3, 0], [4, 5, 6, 255]].repeat(32).concat();
        let tex = Texture::new(TextureType::Rgba, false, false, 16, 4, Some(&data));
        tex.prepare_alpha_runs(1);
        tex.prepare_alpha_runs(1);
        assert!(tex.alpha_runs.borrow().is_none(), "the same frame");
        // a rasterization outside a frame (the video key's second pass, a
        // glow baking) neither builds them nor counts as a frame
        tex.prepare_alpha_runs(0);
        assert!(tex.alpha_runs.borrow().is_none(), "off-frame");
        tex.prepare_alpha_runs(2);
        let runs = tex.alpha_runs.borrow();
        let row: Vec<(u32, u32)> = runs.as_ref().unwrap().row(0).collect();
        // texels alternate: every group of 8 is mixed
        assert_eq!(row, [(0, AlphaRuns::MIXED)]);
        drop(runs);
        tex.update(0, 0, 16, 4, &[[0u8, 0, 0, 0]; 64].concat());
        assert!(tex.alpha_runs.borrow().is_none(), "dropped by the update");
        tex.prepare_alpha_runs(3);
        tex.prepare_alpha_runs(4);
        let runs = tex.alpha_runs.borrow();
        assert_eq!(
            runs.as_ref().unwrap().row(3).collect::<Vec<_>>(),
            [(0, AlphaRuns::CLEAR)]
        );
        drop(runs);
        let opaque = Texture::new(TextureType::Rgba, false, false, 2, 1, Some(&[255u8; 8]));
        opaque.prepare_alpha_runs(1);
        opaque.prepare_alpha_runs(2);
        assert!(opaque.alpha_runs.borrow().is_none());
    }

    /// Texels with too many runs are scanned once, not on every frame
    /// drawing them (each scan allocated), until they change.
    #[test]
    fn alpha_runs_that_do_not_qualify_are_not_built_again() {
        // two runs per 16-texel row (8 clear, 8 opaque): 8 runs for a
        // limit of 4
        let row: Vec<u8> = [[0u8, 0, 0, 0]; 8]
            .into_iter()
            .chain([[9u8, 9, 9, 255]; 8])
            .flatten()
            .collect();
        let tex = Texture::new(TextureType::Rgba, false, false, 16, 4, Some(&row.repeat(4)));
        let version = tex.version.get();
        tex.prepare_alpha_runs(1);
        tex.prepare_alpha_runs(2);
        assert!(tex.alpha_runs.borrow().is_none());
        assert_eq!(tex.runs_seen.get(), (version, u64::MAX), "remembered");
        tex.prepare_alpha_runs(3);
        assert_eq!(
            tex.runs_seen.get(),
            (version, u64::MAX),
            "not scanned again"
        );
        // new texels are tried again (the second frame drawing them)
        tex.update(0, 0, 16, 4, &[[0u8, 0, 0, 0]; 64].concat());
        tex.prepare_alpha_runs(4);
        assert_ne!(tex.runs_seen.get().1, u64::MAX);
        tex.prepare_alpha_runs(5);
        assert!(tex.alpha_runs.borrow().is_some());
    }

    /// Random RGBA quads minified between one and two texels per pixel
    /// (the `GL_LINEAR` spans) drawn by the spans (the interleaved loop
    /// and the NEON one of `linear`, its kernels' scalar twins off ARM) and
    /// by the general loop: clamped and tiled textures, flipped and offset
    /// coordinates, one axis at one texel per pixel (texel centers: zero
    /// weights), clipped, white, with an opacity or tinted, over random
    /// frames.
    #[test]
    fn linear_spans_draw_what_the_general_loop_draws() {
        let (w, h) = (97, 61);
        let mut rng = Rng(0x0BAD_F00D_1234_5678);
        let mut fast = Columns::default();
        let mut linear = 0;
        for i in 0..3000 {
            let (tw, th) = (1 + rng.below(120), 1 + rng.below(90));
            let alpha_mode = rng.below(3);
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|_| {
                    let c = rng.next().to_le_bytes();
                    let a = match alpha_mode {
                        0 => 255,
                        1 => rng.pick(&[0, 255]),
                        _ => rng.below(256) as u8,
                    };
                    [c[0], c[1], c[2], a]
                })
                .collect();
            let tex = Texture::new(
                TextureType::Rgba,
                true,
                rng.below(2) == 0,
                tw,
                th,
                Some(&data),
            );
            // footprints between 1 and 2 on at least one axis, either
            // axis possibly drawn at one texel per pixel
            let scale = |rng: &mut Rng, n: u32| match rng.below(4) {
                0 => n as f32,
                1 => n as f32 / rng.coord(0.5, 2.0),
                _ => n as f32 / rng.coord(1.0, 2.0),
            };
            let (pw, ph) = (scale(&mut rng, tw), scale(&mut rng, th));
            let (x0, y0) = if rng.below(2) == 0 {
                (
                    rng.below(w as u32) as f32 - 10.0,
                    rng.below(h as u32) as f32 - 10.0,
                )
            } else {
                (rng.coord(-20.0, w as f32), rng.coord(-20.0, h as f32))
            };
            let (u0, u1) = match rng.below(3) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                _ => {
                    let u = rng.coord(-2.0, 2.0);
                    (u, u + 1.0)
                }
            };
            let (v0, v1) = match rng.below(3) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                _ => {
                    let v = rng.coord(-2.0, 2.0);
                    (v, v + 1.0)
                }
            };
            let col = match rng.below(4) {
                0 => 0xFFFF_FFFF,
                1 => 0xFFFF_FF00 | rng.below(256),
                _ => rng.next(),
            };
            let mut cmd = quad(
                Some(&tex),
                [x0, y0, x0 + pw, y0 + ph],
                [u0, v0, u1, v1],
                col,
                w,
                h,
            );
            if rng.below(3) == 0 {
                let (cx, cy) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
                cmd.clip = Rect::new(
                    cx,
                    cy,
                    1 + rng.below((w - cx) as u32) as i32,
                    1 + rng.below((h - cy) as u32) as i32,
                );
            }
            let footprint = (tw as f32 / pw).max(th as f32 / ph);
            linear += usize::from(footprint > 1.0 && footprint < 2.0);
            let base: Vec<u32> = (0..w * h)
                .map(|_| 0xFF00_0000 | rng.next() & 0x00FF_FFFF)
                .collect();
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let mut b = base.clone();
            prepare(cmd, verts, cmd.clip);
            draw_quads(&mut Target::new(&mut b, w), cmd.clip, cmd, verts, None);
            // the interleaved loop and the NEON one (`linear`)
            for planar in [false, true] {
                linear::force(Some(planar));
                let mut a = base.clone();
                draw(&mut Target::new(&mut a, w), cmd.clip, cmd, verts, &mut fast);
                assert!(a == b, "quad {i} ({planar}): {tw}x{th} {verts:?}");
            }
            linear::force(None);
        }
        assert!(linear > 1000, "{linear} linear quads");
    }

    /// A random layer under the others: often a quad covering the
    /// screen (or the clip) with an opaque color or texture, the case
    /// where the clear is skipped.
    pub(super) fn random_background(rng: &mut Rng, w: i32, h: i32) -> DrawCmd {
        let mut cmd = random_quad(rng, w, h);
        if rng.below(4) != 0 {
            let (x0, y0) = (-rng.coord(0.0, 0.6), -rng.coord(0.0, 0.6));
            let (x1, y1) = (
                w as f32 + rng.coord(-0.6, 3.0),
                h as f32 + rng.coord(-0.6, 3.0),
            );
            for (v, (x, y)) in cmd
                .verts
                .iter_mut()
                .zip([(x0, y0), (x0, y1), (x1, y0), (x1, y1)])
            {
                v.pos = Vec2::new(x, y);
            }
            if rng.below(3) != 0 {
                for v in &mut cmd.verts {
                    v.col |= 0xFF;
                }
            }
            if rng.below(4) != 0 {
                cmd.src = Blend::SrcAlpha;
                cmd.dst = Blend::OneMinusSrcAlpha;
                cmd.clip = Rect::new(0, 0, w, h);
            }
        }
        cmd
    }

    /// Rendering a frame over whatever the previous one left, the clear
    /// skipped or not, gives the pixels of the same list drawn over black.
    #[test]
    fn skipping_the_clear_under_an_opaque_layer_changes_no_pixel() {
        let (w, h) = (53, 41);
        let mut rng = Rng(0x5EED_C1EA);
        let probe = Probe {
            width: w,
            ..Probe::default()
        };
        let mut backend = SoftwareBackend::new(w, h, Box::new(probe.clone()));
        let mut prev = DisplayList::new();
        let mut skipped = 0;
        for i in 0..3000 {
            let mut cmds = Vec::new();
            // layers drawing nothing first (off screen, outside their
            // clip), sometimes
            if rng.below(3) == 0 {
                let mut off = random_quad(&mut rng, w, h);
                for v in &mut off.verts {
                    v.pos.x -= 3.0 * w as f32;
                }
                cmds.push(off);
            }
            cmds.push(random_background(&mut rng, w, h));
            for _ in 0..rng.below(3) {
                cmds.push(random_quad(&mut rng, w, h));
            }
            let list = DisplayList::from_cmds(&cmds);
            let screen = Rect::new(0, 0, w, h);
            let dirty = if i % 2 == 0 {
                screen
            } else {
                diff_area(&prev, &list).intersect(&screen)
            };
            let first = list
                .iter()
                .map(|(c, v)| layer(c, v, dirty))
                .find(|l| *l != Layer::Empty);
            if first == Some(Layer::Opaque(dirty)) {
                skipped += 1;
            }
            // what the previous frame left is not black
            backend.render_list(&list, &prev, i % 2 == 0);
            let expected = rasterize(&list, w, h);
            assert!(backend.frame() == expected.as_slice(), "frame {i}");
            prev = list;
        }
        // (the case under test is common)
        assert!(skipped > 300, "{skipped}");
    }

    #[test]
    fn opaque_layers_cover_their_area() {
        let (w, h) = (16, 8);
        let screen = Rect::new(0, 0, w, h);
        let covers = |cmd: &DrawCmd, area: Rect| {
            let list = DisplayList::from_cmds(std::slice::from_ref(cmd));
            let (c, v) = list.iter().next().unwrap();
            layer(c, v, area) == Layer::Opaque(area)
        };
        let full = [0.0, 0.0, w as f32, h as f32];
        let uv = [0.0, 0.0, 1.0, 1.0];
        assert!(covers(&quad(None, full, uv, 0x123456FF, w, h), screen));
        // pixel centers: 0.4 to 15.6 still covers every pixel
        assert!(covers(
            &quad(None, [0.4, 0.4, 15.6, 7.6], uv, 0xFF, w, h),
            screen
        ));
        assert!(!covers(
            &quad(None, [0.6, 0.0, 16.0, 8.0], uv, 0xFF, w, h),
            screen
        ));
        assert!(covers(
            &quad(None, [0.6, 0.0, 16.0, 8.0], uv, 0xFF, w, h),
            Rect::new(1, 0, 15, 8)
        ));
        // translucent color
        assert!(!covers(&quad(None, full, uv, 0x123456FE, w, h), screen));
        // clipped
        let mut clipped = quad(None, full, uv, 0xFF, w, h);
        clipped.clip = Rect::new(0, 0, 8, 8);
        assert!(!covers(&clipped, screen));
        assert!(covers(&clipped, Rect::new(2, 2, 6, 6)));
        // other blend factors
        let mut add = quad(None, full, uv, 0xFF, w, h);
        add.dst = Blend::One;
        assert!(!covers(&add, screen));
        // textures: opaque or not
        let opaque = Texture::new(
            TextureType::Rgba,
            true,
            true,
            1,
            2,
            Some(&[9, 9, 9, 255, 1, 2, 3, 255]),
        );
        let holed = Texture::new(
            TextureType::Rgba,
            true,
            true,
            1,
            2,
            Some(&[9, 9, 9, 255, 1, 2, 3, 254]),
        );
        let short = Texture::new(TextureType::Rgba, true, true, 1, 2, Some(&[9, 9, 9, 255]));
        let glyphs = Texture::from_alpha(1, 1, vec![255], true);
        assert!(opaque.is_opaque());
        assert!(!holed.is_opaque() && !short.is_opaque() && !glyphs.is_opaque());
        assert!(covers(
            &quad(Some(&opaque), full, uv, 0xFFFFFFFF, w, h),
            screen
        ));
        for t in [&holed, &short, &glyphs] {
            assert!(!covers(&quad(Some(t), full, uv, 0xFFFFFFFF, w, h), screen));
        }
        // an update keeps the flag only while the texels stay opaque
        opaque.update(0, 0, 1, 1, &[0, 0, 0, 255]);
        assert!(opaque.is_opaque());
        opaque.update(0, 1, 1, 1, &[0, 0, 0, 0]);
        assert!(!opaque.is_opaque());
        // several quads in one command, a rotated quad
        let mut two = quad(None, full, uv, 0xFF, w, h);
        let extra = two.verts.clone();
        two.verts.extend(extra);
        assert!(!covers(&two, screen));
        let mut rotated = quad(None, full, uv, 0xFF, w, h);
        rotated.verts[1].pos.x += 1.0;
        assert!(!covers(&rotated, screen));

        // quads drawing no pixel of the area, whatever they are
        let layer_of = |cmd: &DrawCmd, area: Rect| {
            let list = DisplayList::from_cmds(std::slice::from_ref(cmd));
            let (c, v) = list.iter().next().unwrap();
            layer(c, v, area)
        };
        let left = [-16.0, 0.0, 0.0, 8.0];
        assert_eq!(
            layer_of(&quad(None, left, uv, 0xFF, w, h), screen),
            Layer::Empty
        );
        assert_eq!(
            layer_of(&quad(Some(&holed), left, uv, 0x80, w, h), screen),
            Layer::Empty
        );
        // pixel centers: up to 0.5 covers no pixel
        let sliver = [-16.0, 0.0, 0.5, 8.0];
        assert_eq!(
            layer_of(&quad(None, sliver, uv, 0xFF, w, h), screen),
            Layer::Empty
        );
        let column = [-16.0, 0.0, 0.6, 8.0];
        assert_eq!(
            layer_of(&quad(None, column, uv, 0xFF, w, h), screen),
            Layer::Opaque(Rect::new(0, 0, 1, 8))
        );
        assert_eq!(
            layer_of(&quad(None, column, uv, 0xFE, w, h), screen),
            Layer::Other
        );
        assert_eq!(layer_of(&clipped, Rect::new(8, 0, 8, 8)), Layer::Empty);
        assert_eq!(
            layer_of(&clipped, screen),
            Layer::Opaque(Rect::new(0, 0, 8, 8))
        );
        assert_eq!(
            layer_of(&quad(None, full, uv, 0xFF, w, h), screen),
            Layer::Opaque(screen)
        );
        assert_eq!(layer_of(&two, screen), Layer::Other);
    }

    /// Makes a quad a rotated one (drawn by `triangle`): its third vertex
    /// moved off the axis.
    pub(super) fn tilt(cmd: &mut DrawCmd, d: f32) {
        cmd.verts[2].pos.y += d;
        cmd.bounds = random_bounds(cmd);
    }

    /// Animations over still layers (layers moving, fading, appearing,
    /// rotated, clipped; the layers under them sometimes changing, their
    /// texture updated, a forced repaint), drawn with the layer cache in
    /// bands of many heights on one and two threads: every frame is the
    /// whole list drawn over black.
    fn check_layer_cache(seed: u64, bands: &[(i32, u64)], force: bool) -> (u64, u64) {
        let (w, h) = (97, 61);
        let screen = Rect::new(0, 0, w, h);
        let mut rng = Rng(seed);
        let (mut copies, mut saves) = (0, 0);
        // flat runs (on this thread) and parts drawn over the frame
        // whatever their size, with the cache
        flat::TEST_MIN_PIXELS.set(Some(1));
        appended::TEST_MIN_PIXELS.set(Some(1));
        for &(rows, parallel) in bands {
            let probe = Probe {
                width: w,
                ..Probe::default()
            };
            let mut backend = SoftwareBackend::new(w, h, Box::new(probe.clone()));
            backend.test_bands = Some((rows, parallel));
            backend.layers.force = force;
            let mut base: Vec<DrawCmd> = Vec::new();
            let mut movers: Vec<DrawCmd> = Vec::new();
            let mut prev = DisplayList::new();
            for i in 0..400 {
                if i % 80 == 0 {
                    // a new screen: a background and still layers, some
                    // scaled, filtered, rotated or clipped
                    let mut bg = random_background(&mut rng, w, h);
                    bg.bounds = random_bounds(&bg);
                    base = vec![bg];
                    for _ in 0..rng.below(6) {
                        let mut q = random_bounded_quad(&mut rng, w, h);
                        if rng.below(5) == 0 {
                            tilt(&mut q, rng.coord(-9.0, 9.0));
                        }
                        base.push(q);
                    }
                    movers = (0..1 + rng.below(3))
                        .map(|_| random_bounded_quad(&mut rng, w, h))
                        .collect();
                } else if rng.below(40) == 0 && !base.is_empty() {
                    // a still layer changes (its color, or its texture's
                    // texels)
                    let k = rng.below(base.len() as u32) as usize;
                    match &base[k].texture {
                        Some(tex) if rng.below(2) == 0 => {
                            let (tw, th) = (tex.width(), tex.height());
                            let data: Vec<u8> =
                                (0..tw * th * 4).map(|_| rng.next() as u8).collect();
                            if tex.kind() == TextureType::Rgba {
                                tex.update(0, 0, tw, th, &data);
                                base[k].tex_version = tex.version();
                            }
                        }
                        _ => {
                            for v in &mut base[k].verts {
                                v.col ^= 0x0101_0100;
                            }
                        }
                    }
                } else if rng.below(8) != 0 {
                    for m in &mut movers {
                        match rng.below(5) {
                            // fading
                            0 => {
                                let alpha = rng.below(256);
                                for v in &mut m.verts {
                                    v.col = (v.col & !0xFF) | alpha;
                                }
                            }
                            // rotating
                            1 => tilt(m, rng.coord(-2.0, 2.0)),
                            // moving
                            _ => {
                                let (dx, dy) = (rng.coord(-4.0, 4.0), rng.coord(-2.0, 2.0));
                                for v in &mut m.verts {
                                    v.pos.x += dx;
                                    v.pos.y += dy;
                                }
                                m.bounds = random_bounds(m);
                            }
                        }
                    }
                    if rng.below(10) == 0 {
                        movers.push(random_bounded_quad(&mut rng, w, h));
                    }
                }
                // (else: a still frame)
                let cmds: Vec<DrawCmd> = base.iter().chain(&movers).cloned().collect();
                let list = DisplayList::from_cmds(&cmds);
                let forced = rng.below(50) == 0;
                backend.render_list(&list, &prev, forced);
                let expected = rasterize(&list, w, h);
                assert!(
                    backend.frame() == expected.as_slice(),
                    "seed {seed:x}, bands of {rows} rows, two threads from {parallel} pixels, \
                     frame {i}"
                );
                assert!(backend.layers.bytes() <= (w * h * 4) as usize);
                prev = list;
                let _ = screen;
            }
            copies += backend.layers.copies;
            saves += backend.layers.saves;
        }
        flat::TEST_MIN_PIXELS.set(None);
        appended::TEST_MIN_PIXELS.set(None);
        (copies, saves)
    }

    #[test]
    fn layer_cache_draws_the_whole_frame() {
        let bands = [
            (1, u64::MAX),
            (3, 0),
            (7, u64::MAX),
            (7, 0),
            (16, 0),
            (band_rows(97), 1000),
            (61, 0),
        ];
        let (copies, saves) = check_layer_cache(0xCAC4_E5EE, &bands, true);
        // (the cache is used: saved, then copied from, many times)
        assert!(saves > 300, "{saves}");
        assert!(copies > 1000, "{copies}");
    }

    /// The cache's own choice (area and cost rules, timing) changes no
    /// pixel either.
    #[test]
    fn layer_cache_choices_change_no_pixel() {
        check_layer_cache(0x05EE_D0FC_AC4E, &[(16, 0), (61, u64::MAX)], false);
    }

    /// The buffer is freed once the frames no longer use it, and when the
    /// layers under the animation change.
    #[test]
    fn layer_cache_is_freed_when_idle() {
        let (w, h) = (64, 32);
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        backend.layers.force = true;
        // (no time to keep the buffer: the frames alone decide)
        backend.layers.keep = Some(std::time::Duration::ZERO);
        let bg = quad(None, [0.0, 0.0, 64.0, 32.0], [0.0; 4], 0x2040_60FF, w, h);
        let mover = |x: f32| {
            let mut q = quad(None, [x, 4.0, x + 8.0, 12.0], [0.0; 4], 0xFFFF_FF80, w, h);
            q.bounds = random_bounds(&q);
            q
        };
        let mut prev = DisplayList::new();
        let mut frame = |backend: &mut SoftwareBackend, cmds: &[DrawCmd]| {
            let list = DisplayList::from_cmds(cmds);
            backend.render_list(&list, &prev, false);
            assert!(backend.frame() == rasterize(&list, w, h).as_slice());
            prev = list;
        };
        for x in 0..4 {
            frame(&mut backend, &[bg.clone(), mover(x as f32)]);
        }
        assert!(backend.layers.copies > 0);
        assert_eq!(backend.layers.bytes(), (w * h * 4) as usize);
        // the animation stops: still frames
        for _ in 0..layer_cache::IDLE_FRAMES {
            frame(&mut backend, &[bg.clone(), mover(3.0)]);
        }
        assert_eq!(backend.layers.bytes(), 0);
        // it moves again, then the background changes under it
        for x in 4..8 {
            frame(&mut backend, &[bg.clone(), mover(x as f32)]);
        }
        assert!(backend.layers.bytes() > 0);
        let mut bg2 = bg.clone();
        bg2.verts[0].col = 0x2040_61FF;
        let copies = backend.layers.copies;
        frame(&mut backend, &[bg2.clone(), mover(9.0)]);
        assert_eq!(backend.layers.copies, copies);
    }

    /// A list scrolling at ES's slow tiers stops drawing for more than
    /// [`layer_cache::IDLE_FRAMES`] frames between two steps: the buffer
    /// (8 MB at 1920x1080, whose first touch cost 40-65 ms of the main
    /// thread on the board) and the layers it holds are kept for
    /// [`layer_cache::KEEP`], and the next step copies them instead of
    /// saving them again; the pixels are those of a full repaint.
    #[test]
    fn layer_cache_is_kept_between_two_steps() {
        let (width, height) = (64, 32);
        let mut backend = SoftwareBackend::new(width, height, Box::new(Probe::default()));
        backend.layers.force = true;
        backend.layers.keep = Some(std::time::Duration::from_hours(1));
        let bg = quad(
            None,
            [0.0, 0.0, 64.0, 32.0],
            [0.0; 4],
            0x2040_60FF,
            width,
            height,
        );
        let mover = |left: f32| {
            let mut moved = quad(
                None,
                [left, 4.0, left + 8.0, 12.0],
                [0.0; 4],
                0xFFFF_FF80,
                width,
                height,
            );
            moved.bounds = random_bounds(&moved);
            moved
        };
        let mut prev = DisplayList::new();
        let mut frame = |backend: &mut SoftwareBackend, cmds: &[DrawCmd]| {
            let list = DisplayList::from_cmds(cmds);
            backend.render_list(&list, &prev, false);
            assert!(
                backend
                    .frame()
                    .eq(rasterize(&list, width, height).as_slice())
            );
            prev = list;
        };
        for step in 0..4 {
            frame(&mut backend, &[bg.clone(), mover(small(step))]);
        }
        assert!(backend.layers.copies > 0);
        // a pause of many frames (a step every 500 ms)
        for _ in 0..4 * layer_cache::IDLE_FRAMES {
            frame(&mut backend, &[bg.clone(), mover(3.0)]);
        }
        assert_eq!(
            backend.layers.bytes(),
            usize::try_from(width * height * 4).unwrap()
        );
        // the next step copies the layers: nothing is saved again
        let (copies, saves) = (backend.layers.copies, backend.layers.saves);
        // (inside the rectangles it holds: the mover went there)
        frame(&mut backend, &[bg.clone(), mover(2.0)]);
        assert!(backend.layers.copies > copies);
        assert_eq!(backend.layers.saves, saves);
        // once the time is up, the idle frames free it
        backend.layers.keep = Some(std::time::Duration::ZERO);
        for _ in 0..layer_cache::IDLE_FRAMES {
            frame(&mut backend, &[bg.clone(), mover(2.0)]);
        }
        assert_eq!(backend.layers.bytes(), 0);
        // changing layers under it still drops what it holds
        backend.layers.keep = Some(std::time::Duration::from_hours(1));
        for step in 5..9 {
            frame(&mut backend, &[bg.clone(), mover(small(step))]);
        }
        assert!(backend.layers.bytes() > 0);
        let mut bg2 = bg.clone();
        bg2.verts[0].col = 0x2040_61FF;
        let copies = backend.layers.copies;
        frame(&mut backend, &[bg2, mover(9.0)]);
        assert_eq!(backend.layers.copies, copies);
    }

    /// The video key's buffers are freed after as many rendered frames
    /// without a key as the layer cache waits, and kept while it shows.
    #[test]
    fn video_key_buffers_are_freed_when_the_key_goes() {
        let (w, h) = (32, 16);
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        let bg = quad(None, [0.0, 0.0, 32.0, 16.0], [0.0; 4], 0x2040_60FF, w, h);
        let hole = quad(None, [4.0, 2.0, 24.0, 14.0], [0.0; 4], 0x0000_00FF, w, h);
        let mut keyed = DisplayList::from_cmds(&[bg.clone(), hole]);
        keyed.video_key = Some(VideoKey {
            cmd: 1,
            white: 0xFFFF_FFFF,
        });
        let plain = DisplayList::from_cmds(&[bg]);
        backend.render_list(&keyed, &DisplayList::new(), false);
        assert!(backend.key_scratch.capacity() > 0);
        // the key stays (nothing repainted): the buffers too
        for _ in 0..layer_cache::IDLE_FRAMES {
            backend.render_list(&keyed, &keyed, false);
        }
        assert!(backend.key_scratch.capacity() > 0);
        backend.render_list(&plain, &keyed, false);
        for _ in 1..layer_cache::IDLE_FRAMES {
            assert!(backend.key_scratch.capacity() > 0);
            backend.render_list(&plain, &plain, false);
        }
        assert_eq!(backend.key_scratch.capacity(), 0);
        assert_eq!(backend.key_verts.capacity(), 0);
    }

    /// An element pulsing over two filtered full-screen pictures
    /// (Alekfull-ARTFLIX's system view: its logo's 16,000 pixels under
    /// four layers' worth) is smaller than the layer cache took before
    /// (32K pixels): the layers under it are now copied from the cache. A
    /// smaller element (a cursor's few thousand pixels) is still drawn.
    /// Every frame is the whole list drawn over black.
    #[test]
    fn layer_cache_takes_small_areas_under_filtered_layers() {
        let (w, h) = (320, 240);
        let mut rng = Rng(7);
        let mut picture = |alpha: u8| {
            let data: Vec<u8> = (0..64 * 48)
                .flat_map(|_| {
                    let c = rng.next().to_le_bytes();
                    [c[0], c[1], c[2], alpha]
                })
                .collect();
            Texture::new(TextureType::Rgba, true, false, 64, 48, Some(&data))
        };
        let (under, over) = (picture(255), picture(160));
        let screen = [0.0, 0.0, 320.0, 240.0];
        let layers = [
            quad(
                Some(&under),
                screen,
                [0.0, 0.0, 1.0, 1.0],
                0xFFFF_FFFF,
                w,
                h,
            ),
            quad(Some(&over), screen, [0.0, 0.0, 1.0, 1.0], 0xFFFF_FFFF, w, h),
        ];
        for (side, cached) in [(110.0, true), (50.0, false)] {
            let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
            let mut prev = DisplayList::new();
            for i in 0..8 {
                let col = 0xFF60_6000 | (0x40 + i * 0x10);
                let mut logo = quad(
                    None,
                    [20.0, 20.0, 20.0 + side, 20.0 + side],
                    [0.0; 4],
                    col,
                    w,
                    h,
                );
                logo.bounds = random_bounds(&logo);
                let cmds: Vec<DrawCmd> = layers.iter().cloned().chain([logo]).collect();
                let list = DisplayList::from_cmds(&cmds);
                backend.render_list(&list, &prev, false);
                assert!(
                    backend.frame() == rasterize(&list, w, h).as_slice(),
                    "{side} frame {i}"
                );
                prev = list;
            }
            assert_eq!(backend.layers.copies > 0, cached, "{side}");
        }
    }

    /// A quad command of ES's layout (`tex` = left, top, right, bottom).
    fn quad(
        texture: Option<&TextureRef>,
        pos: [f32; 4],
        tex: [f32; 4],
        col: u32,
        w: i32,
        h: i32,
    ) -> DrawCmd {
        let [x0, y0, x1, y1] = pos;
        let [u0, v0, u1, v1] = tex;
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                Vertex::new(Vec2::new(x0, y0), Vec2::new(u0, v0), col),
                Vertex::new(Vec2::new(x0, y1), Vec2::new(u0, v1), col),
                Vertex::new(Vec2::new(x1, y0), Vec2::new(u1, v0), col),
                Vertex::new(Vec2::new(x1, y1), Vec2::new(u1, v1), col),
            ],
            tex_version: 0,
            texture: texture.cloned(),
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, w, h),
            bounds: Rect::new(0, 0, w, h),
            smooth: false,
        }
    }

    /// The layers of carbon's system view at 1280x720 (tiled background,
    /// tinted center fade, carousel band, three logos, a line of text,
    /// the bottom bar and the help prompts), of a game list (the list's
    /// rows of text and the selector bar over the background) and of a
    /// grid of minified game images.
    pub(super) fn bench_scenes() -> Vec<(&'static str, DisplayList)> {
        let (w, h) = (1280, 720);
        let mut rng = Rng(42);
        let rgba = |w: u32, h: u32, rng: &mut Rng, alpha: &dyn Fn(u32, u32, &mut Rng) -> u8| {
            let data: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let c = rng.next().to_le_bytes();
                    [c[0], c[1], c[2], alpha(i % w, i / w, rng)]
                })
                .collect();
            Texture::new(TextureType::Rgba, true, false, w, h, Some(&data))
        };
        let fiber = {
            let data: Vec<u8> = (0..24 * 24 * 4).map(|_| rng.next() as u8 | 3).collect();
            let data: Vec<u8> = data
                .chunks(4)
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect();
            Texture::new(TextureType::Rgba, true, true, 24, 24, Some(&data))
        };
        let fade = rgba(64, 64, &mut rng, &|x, _, _| {
            (255 - (x as i32 - 32).abs() * 8) as u8
        });
        let logo = rgba(512, 256, &mut rng, &|x, y, rng| {
            if (x / 32 + y / 32) % 3 == 0 {
                0
            } else if (x % 32 == 0) || (y % 32 == 0) {
                rng.below(256) as u8
            } else {
                255
            }
        });
        let bar = rgba(8, 47, &mut rng, &|_, _, _| 255);
        let atlas_data: Vec<u8> = (0..256 * 256)
            .map(|i| match (i % 7, i % 13) {
                (0, _) | (_, 0) => rng.below(256) as u8,
                (1..=3, _) => 255,
                _ => 0,
            })
            .collect();
        let atlas = Texture::new(
            TextureType::Alpha,
            false,
            false,
            256,
            256,
            Some(&atlas_data),
        );
        // a line of `n` glyphs of the atlas (17x30 texels), each drawn
        // `gw` pixels wide
        let text_at = |x: f32, y: f32, n: usize, col: u32, gw: f32| {
            let verts = (0..n)
                .flat_map(|i| {
                    let x0 = x + i as f32 * (gw + 1.0);
                    let (u0, v0) = ((i % 14) as f32 * 18.0 / 256.0, 0.25);
                    let (u1, v1) = (u0 + 17.0 / 256.0, 0.25 + 30.0 / 256.0);
                    quad(
                        Some(&atlas),
                        [x0, y, x0 + gw, y + 30.0],
                        [u0, v0, u1, v1],
                        col,
                        w,
                        h,
                    )
                    .verts
                })
                .collect();
            let mut cmd = quad(Some(&atlas), [0.0; 4], [0.0; 4], col, w, h);
            cmd.verts = verts;
            cmd
        };
        let text = |cmds: &mut Vec<DrawCmd>, x: f32, y: f32, n: usize, col: u32| {
            cmds.push(text_at(x, y, n, col, 17.0));
        };
        let mut system = vec![
            quad(
                Some(&fiber),
                [0.0, 0.0, 1280.0, 720.0],
                [0.0, 30.0, 1280.0 / 24.0, 0.0],
                0xFFFF_FFFF,
                w,
                h,
            ),
            quad(
                Some(&fade),
                [0.0, 180.0, 1280.0, 540.0],
                [0.0, 1.0, 1.0, 0.0],
                0x8B00_0050,
                w,
                h,
            ),
            quad(
                None,
                [0.0, 216.0, 1280.0, 504.0],
                [0.0; 4],
                0xFFFF_FFD8,
                w,
                h,
            ),
        ];
        for i in 0..3 {
            let x = 40.0 + i as f32 * 420.0;
            let col = if i == 1 { 0xFFFF_FFFF } else { 0xFFFF_FF80 };
            system.push(quad(
                Some(&logo),
                [x, 260.0, x + 400.0, 460.0],
                [0.0, 1.0, 1.0, 0.0],
                col,
                w,
                h,
            ));
        }
        text(&mut system, 500.0, 520.0, 20, 0x7D7D_7DFF);
        system.push(quad(
            Some(&bar),
            [0.0, 673.0, 1280.0, 720.0],
            [0.0, 1.0, 1.0, 0.0],
            0x8B00_00C0,
            w,
            h,
        ));
        text(&mut system, 20.0, 683.0, 40, 0x7D7D_7DFF);
        let mut list = vec![quad(
            Some(&fiber),
            [0.0, 0.0, 1280.0, 720.0],
            [0.0, 30.0, 1280.0 / 24.0, 0.0],
            0xFFFF_FFFF,
            w,
            h,
        )];
        list[0].clip = Rect::new(40, 100, 600, 560);
        list.push(quad(
            None,
            [40.0, 300.0, 640.0, 330.0],
            [0.0; 4],
            0x9696_96FF,
            w,
            h,
        ));
        for row in 0..18 {
            text(&mut list, 40.0, 100.0 + row as f32 * 31.0, 30, 0xFFFF_FFFF);
            list.last_mut().unwrap().clip = Rect::new(40, 100, 600, 560);
        }
        // the game list of a Batocera theme: its glyphs filtered
        // (`GL_LINEAR`) at sub-pixel positions, some scaled
        let mut batocera = list[..2].to_vec();
        for row in 0..18 {
            let y = 100.0 + row as f32 * 31.0 + 0.4;
            let gw = if row % 3 == 0 { 16.5 } else { 17.0 };
            let mut cmd = text_at(40.3, y, 30, 0xFFFF_FFFF, gw);
            cmd.clip = Rect::new(40, 100, 600, 560);
            cmd.smooth = true;
            batocera.push(cmd);
        }
        // a grid of 4x3 game images, 320x240 drawn at 192x144 (a
        // footprint of 1.67: GL_LINEAR), with partial alpha on the edges
        let image = rgba(320, 240, &mut rng, &|x, y, rng| {
            if x == 0 || y == 0 || x == 319 || y == 239 {
                rng.below(256) as u8
            } else {
                255
            }
        });
        let mut grid = vec![list[0].clone()];
        grid[0].clip = Rect::new(0, 0, w, h);
        for i in 0..12 {
            let (x, y) = (60.0 + (i % 4) as f32 * 300.0, 80.0 + (i / 4) as f32 * 200.0);
            grid.push(quad(
                Some(&image),
                [x, y, x + 192.0, y + 144.0],
                [0.0, 1.0, 1.0, 0.0],
                if i == 5 { 0xFFFF_FFFF } else { 0xCCCC_CCFF },
                w,
                h,
            ));
        }
        vec![
            ("system view", DisplayList::from_cmds(&system)),
            ("game list", DisplayList::from_cmds(&list)),
            ("batocera game list", DisplayList::from_cmds(&batocera)),
            ("game grid", DisplayList::from_cmds(&grid)),
        ]
    }

    #[test]
    fn rasterize_area_is_the_full_rasterization_cropped() {
        let (w, h) = (1280, 720);
        // a rotated quad and lines on top of the scenes
        let mut extra = DisplayList::new();
        extra.push(&DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                Vertex::new(Vec2::new(600.5, 300.0), Vec2::ZERO, 0xFF00_80C0),
                Vertex::new(Vec2::new(500.0, 400.25), Vec2::ZERO, 0x00FF_00FF),
                Vertex::new(Vec2::new(700.0, 400.0), Vec2::ZERO, 0x0000_FF80),
                Vertex::new(Vec2::new(600.0, 500.75), Vec2::ZERO, 0xFFFF_FFFF),
            ],
            tex_version: 0,
            texture: None,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, w, h),
            bounds: Rect::new(499, 299, 203, 203),
            smooth: false,
        });
        extra.push(&DrawCmd {
            kind: Primitive::Lines,
            verts: vec![
                Vertex::new(Vec2::new(10.0, 10.0), Vec2::ZERO, 0xFFFF_00FF),
                Vertex::new(Vec2::new(900.0, 650.0), Vec2::ZERO, 0xFFFF_00FF),
            ],
            tex_version: 0,
            texture: None,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, w, h),
            bounds: Rect::new(9, 9, 893, 643),
            smooth: false,
        });
        let mut scenes = bench_scenes();
        scenes.push(("extra", extra));
        for (name, list) in scenes {
            let full = rasterize(&list, w, h);
            for area in [
                Rect::new(0, 0, w, h),
                Rect::new(37, 91, 801, 533),
                Rect::new(1200, 650, 80, 70),
            ] {
                let part = rasterize_area(&list, area);
                assert_eq!(part.len(), (area.w * area.h) as usize);
                for y in 0..area.h {
                    let row = ((area.y + y) * w + area.x) as usize;
                    let got = &part[(y * area.w) as usize..((y + 1) * area.w) as usize];
                    assert!(
                        got == &full[row..row + area.w as usize],
                        "{name} {area:?} row {y}"
                    );
                }
            }
        }
        assert!(rasterize_area(&DisplayList::new(), Rect::new(0, 0, 0, 5)).is_empty());
    }

    #[test]
    fn bands_and_the_helper_thread_draw_the_whole_repaint() {
        let (w, h) = (1280, 720);
        // disjoint, as `DirtyRects` gives them
        let rects = [
            Rect::new(0, 0, w, 300),
            Rect::new(37, 300, 801, 333),
            Rect::new(1200, 650, 80, 70),
        ];
        let bounds = rects[1..].iter().fold(rects[0], |b, r| b.union(r));
        let inside = |x: i32, y: i32| {
            rects
                .iter()
                .any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
        };
        const UNTOUCHED: u32 = 0x1234_5678;
        let mut helper = Helper::spawn().expect("the helper thread");
        let mut cols = Columns::default();
        let mut scenes = bench_scenes();
        scenes.push(("rotated", bench_rotated_scene()));
        for (name, list) in scenes {
            let full = rasterize(&list, w, h);
            for rows in [1, 7, band_rows(w), h] {
                for threads in [1, 2] {
                    // three frames: the turned images' sources are seen,
                    // kept, then blended from the cache
                    let mut sources = SourceCache::default();
                    for frame_number in 0..3 {
                        sources.frame();
                        let mut frame = vec![UNTOUCHED; usize::try_from(w * h).expect("a size")];
                        for &r in &rects {
                            prepare_list(&list, r);
                        }
                        let bases = [Base::Draw; 3];
                        let job = RenderJob::new(
                            &list,
                            &rects,
                            &bases,
                            Bands::new(&mut frame, &mut [], w, bounds, rows, (&sources, None)),
                        );
                        if threads == 2 {
                            helper.run(&job, &mut cols);
                        } else {
                            job.run(&mut cols);
                        }
                        for y in 0..h {
                            for x in 0..w {
                                let i = usize::try_from(y * w + x).expect("an index");
                                let want = if inside(x, y) { full[i] } else { UNTOUCHED };
                                assert!(
                                    frame[i] == want,
                                    "{name}: {rows} rows, {threads} threads, frame {frame_number}, ({x}, {y})"
                                );
                            }
                        }
                    }
                    if name == "rotated" {
                        let (_, hits, fills) = sources.stats();
                        assert!(hits > 0 && fills > 0, "{rows} rows: no source kept");
                    }
                }
            }
        }
    }

    #[test]
    fn rasterize_recorded_sees_what_was_drawn_so_far() {
        setup(8, 8);
        fill(0.0, 0.0, 8.0, 8.0, 0x102030FF);
        fill(2.0, 2.0, 2.0, 2.0, 0xFF0000FF);
        let under = renderer::rasterize_recorded(Rect::new(1, 1, 4, 20)).expect("drawn");
        // clipped to the screen: 4 x 7
        assert_eq!(under.len(), 28);
        assert_eq!(under[0] & 0x00FF_FFFF, 0x102030);
        assert_eq!(under[4 + 1] & 0x00FF_FFFF, 0xFF0000);
        // later commands are not in it, the frame goes on
        fill(0.0, 0.0, 8.0, 8.0, 0x00FF00FF);
        assert_eq!(
            renderer::rasterize_recorded(Rect::new(0, 0, 1, 1)).expect("drawn")[0] & 0x00FF_FFFF,
            0x00FF00
        );
        assert_eq!(renderer::rasterize_recorded(Rect::new(9, 9, 4, 4)), None);
        // not offscreen
        let offscreen = renderer::record_offscreen(|| {
            assert_eq!(renderer::rasterize_recorded(Rect::new(0, 0, 1, 1)), None);
        });
        assert!(offscreen.is_empty());
        renderer::swap_buffers();
    }

    #[test]
    fn record_offscreen_into_reuses_the_list() {
        setup(8, 8);
        let mut list = DisplayList::new();
        for _ in 0..2 {
            renderer::record_offscreen_into(&mut list, || fill(1.0, 1.0, 2.0, 2.0, 0xFFFFFFFF));
            assert_eq!(list.len(), 1);
            assert_eq!(list.verts(&list.cmds()[0])[0].pos, Vec2::new(1.0, 1.0));
        }
        // nothing reached the frame
        assert_eq!(
            renderer::rasterize_recorded(Rect::new(1, 1, 1, 1)).unwrap()[0],
            0xFF00_0000
        );
        renderer::swap_buffers();
    }

    /// The NeoGeo theme's system view at 1920x1080 as the DE10-Nano draws
    /// it while the system's video plays: the video (640x480, magnified
    /// into a 914x674 box), then the view's foreground (1080x608 drawn over
    /// the whole screen, a transparent window where the video shows), then
    /// the text under the video. `opaque_video`: the video texture known
    /// opaque (updated whole with opaque texels).
    fn neogeo_home(opaque_video: bool) -> (DisplayList, Rect) {
        let (w, h) = (1920, 1080);
        let mut rng = Rng(7);
        let video_data: Vec<u8> = (0..640 * 480)
            .flat_map(|_| {
                let c = rng.next().to_le_bytes();
                [c[0], c[1], c[2], 255]
            })
            .collect();
        let video = Texture::new(TextureType::Rgba, true, false, 640, 480, None);
        if opaque_video {
            video.update(0, 0, 640, 480, &video_data);
        } else {
            // the same texels in two halves: opacity unknown
            video.update(0, 0, 640, 240, &video_data[..640 * 240 * 4]);
            video.update(0, 240, 640, 240, &video_data[640 * 240 * 4..]);
        }
        // the window over the video, in the foreground's texels
        let (sx, sy) = (1080.0 / 1920.0, 608.0 / 1080.0);
        let (wx0, wy0) = ((958.0 * sx) as u32, (188.0 * sy) as u32);
        let (wx1, wy1) = ((1871.0 * sx) as u32, (861.0 * sy) as u32);
        let fg_data: Vec<u8> = (0..1080 * 608)
            .flat_map(|i| {
                let (x, y) = (i % 1080, i / 1080);
                let c = rng.next().to_le_bytes();
                let inside = x > wx0 && x < wx1 && y > wy0 && y < wy1;
                let edge = x >= wx0 && x <= wx1 && y >= wy0 && y <= wy1;
                let a = if inside {
                    0
                } else if edge {
                    128
                } else {
                    255
                };
                [c[0], c[1], c[2], a]
            })
            .collect();
        let fg = Texture::new(TextureType::Rgba, true, false, 1080, 608, Some(&fg_data));
        let atlas = Texture::new(
            TextureType::Alpha,
            false,
            false,
            256,
            64,
            Some(
                &(0..256 * 64)
                    .map(|i| (i % 3 * 127) as u8)
                    .collect::<Vec<_>>(),
            ),
        );
        let mut cmds = vec![
            quad(
                Some(&video),
                [958.0, 188.0, 1872.0, 862.0],
                [0.0, 0.0, 1.0, 1.0],
                0xFFFF_FFFF,
                w,
                h,
            ),
            quad(
                Some(&fg),
                [0.0, 0.0, 1920.0, 1080.0],
                [0.0, 1.0, 1.0, 0.0],
                0xFFFF_FFFF,
                w,
                h,
            ),
            quad(
                None,
                [958.0, 742.0, 1870.0, 829.0],
                [0.0; 4],
                0xFFFF_FFFF,
                w,
                h,
            ),
        ];
        let mut text = quad(
            Some(&atlas),
            [1024.0, 765.0, 1800.0, 805.0],
            [0.0, 0.0, 1.0, 0.6],
            0x0000_00FF,
            w,
            h,
        );
        text.smooth = true;
        cmds.push(text);
        for c in &mut cmds {
            c.bounds = random_bounds(c);
        }
        (DisplayList::from_cmds(&cmds), Rect::new(957, 187, 914, 674))
    }

    /// Times the repaint of the NeoGeo system view's video box
    /// ([`neogeo_home`]) per frame, on one and two threads, with the video
    /// texture's opacity known or not (`cargo test --release
    /// bench_neogeo_home -- --ignored --nocapture`; on the DE10-Nano for
    /// the real figures). `BENCH_N` frames (60 by default).
    #[test]
    #[ignore]
    fn bench_neogeo_home() {
        let (w, h) = (1920, 1080);
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let mut helper = Helper::spawn().expect("the helper thread");
        let mut cols = Columns::default();
        let sources = SourceCache::default();
        let mut frame = vec![0xFF00_0000; (w * h) as usize];
        // the earlier path (video opacity unknown, no alpha runs), then
        // the opaque video, then with the foreground's alpha runs
        for (opaque_video, runs) in [(false, false), (true, false), (true, true)] {
            let (list, dirty) = neogeo_home(opaque_video);
            prepare_list(&list, dirty);
            if runs {
                // two frames: the foreground's alpha runs are built
                prepare_frame(&list, dirty, 1);
                prepare_frame(&list, dirty, 2);
            }
            for threads in [1, 2] {
                let start = std::time::Instant::now();
                for _ in 0..n {
                    let rects = [dirty];
                    let bases = [Base::Draw];
                    let job = RenderJob::new(
                        &list,
                        &rects,
                        &bases,
                        Bands::new(
                            &mut frame,
                            &mut [],
                            w,
                            dirty,
                            band_rows(w),
                            (&sources, None),
                        ),
                    );
                    if threads == 2 {
                        helper.run(&job, &mut cols);
                    } else {
                        job.run(&mut cols);
                    }
                }
                let hash = frame.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &p| {
                    (h ^ u64::from(p)).wrapping_mul(0x0100_0000_01B3)
                });
                println!(
                    "neogeo home, video opaque {opaque_video}, alpha runs {runs}, {threads} thread(s): {:.2} ms per frame, frame {hash:016x}",
                    start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
                );
            }
            // each layer alone over the whole box, one thread
            for (i, (cmd, verts)) in list.iter().enumerate() {
                let clip = cmd.clip.intersect(&dirty);
                let start = std::time::Instant::now();
                for _ in 0..n {
                    draw(&mut Target::new(&mut frame, w), clip, cmd, verts, &mut cols);
                }
                println!(
                    "  layer {i}: {:.2} ms",
                    start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
                );
            }
        }
        // the box's rows copied, for comparison
        let copy = frame.clone();
        let start = std::time::Instant::now();
        for _ in 0..n {
            for y in 187..187 + 674 {
                let row = (y * w + 957) as usize..(y * w + 957 + 914) as usize;
                frame[row.clone()].copy_from_slice(&copy[row]);
            }
        }
        println!(
            "  copy of the box: {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
        );
    }

    /// Times the first draw of a `menuShader` layer (rasterization of what
    /// is under a menu frame, blur, texture) over carbon's menu background
    /// (the `fadeShader` frame and the fade overlay) at 1280x720 and
    /// 640x360, and over the game list scene at 1280x720 (`cargo test
    /// --release bench_menu_shader -- --ignored --nocapture`; under
    /// callgrind with `--toggle-collect='*MenuShaderLayer*render*'` for
    /// instruction counts, `MENU_SHADER_BENCH=<text>` selecting the cases).
    #[test]
    #[ignore]
    fn bench_menu_shader() {
        use super::super::effects::MenuShaderLayer;
        let carbon = |w: i32, h: i32| {
            let pixels: Vec<u32> = (0..w * h)
                .map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(2_654_435_761) >> 8)
                .collect();
            let frozen = Texture::from_argb(w as u32, h as u32, pixels, false, false);
            let mut list = DisplayList::new();
            list.push(&quad(
                Some(&frozen),
                [0.0, 0.0, w as f32, h as f32],
                [0.0, 0.0, 1.0, 1.0],
                0xFFFF_FFFF,
                w,
                h,
            ));
            list.push(&quad(
                None,
                [0.0, 0.0, w as f32, h as f32],
                [0.0; 4],
                0x0000_00AA,
                w,
                h,
            ));
            list
        };
        let game_list = bench_scenes().pop().expect("game list").1;
        for (name, w, h, list) in [
            ("carbon fadeShader 1280x720", 1280, 720, carbon(1280, 720)),
            ("carbon fadeShader 640x360", 640, 360, carbon(640, 360)),
            ("game list 1280x720", 1280, 720, game_list),
        ] {
            setup(w, h);
            for (cmd, verts) in list.iter() {
                renderer::push_clip_rect(
                    Vec2i::new(cmd.clip.x, cmd.clip.y),
                    Vec2i::new(cmd.clip.w, cmd.clip.h),
                );
                renderer::bind_texture(cmd.texture.as_ref());
                renderer::draw_triangle_strips_ex(verts, cmd.src, cmd.dst);
                renderer::pop_clip_rect();
            }
            // ES's menu: the screen's height wide, 3/4 of it high, centered
            let size = Vec2::new(h as f32, h as f32 * 0.75);
            let pos = Vec2::new((w as f32 - size.x) / 2.0, (h as f32 - size.y) / 2.0);
            for (shader, params) in [
                ("/carbon/subsets/gaussianblur.glsl", vec![]),
                (
                    ":/shaders/blur.glsl",
                    vec![("blur".to_owned(), "4".to_owned())],
                ),
            ] {
                // `MENU_SHADER_BENCH=<text>`: only the cases naming it
                let case = format!("{name}, {shader}");
                if std::env::var("MENU_SHADER_BENCH").is_ok_and(|f| !case.contains(&f)) {
                    continue;
                }
                let mut layer = MenuShaderLayer::from_shader(shader, &params).unwrap();
                let start = std::time::Instant::now();
                layer.render(pos, size, Vec2::new(16.0, 16.0), 255);
                println!(
                    "{name}, {shader}: {:.2} ms, {} KB",
                    start.elapsed().as_secs_f64() * 1000.0,
                    layer.mem_usage() / 1024
                );
            }
            renderer::swap_buffers();
        }
    }

    /// The static frame of [`bench_scenes`] (all four, one over the
    /// other, recorded through the renderer with a translation): drawn
    /// once, then recorded and compared again `BENCH_N` times (10 by
    /// default) with nothing to repaint, what every frame of a static
    /// screen costs (`cargo test --release bench_static_frame -- --ignored
    /// --nocapture`; under callgrind or qemu-arm with `BENCH_N=0` and
    /// `BENCH_N=1` for the instructions of one frame).
    #[test]
    #[ignore]
    fn bench_static_frame() {
        let (w, h) = (1280, 720);
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let scenes = bench_scenes();
        let probe = setup(w, h);
        let mut trans = crate::core::math::Transform::IDENTITY;
        trans.translate(crate::core::math::Vec3::new(10.0, 0.0, 0.0));
        let frame = || {
            renderer::set_matrix(&trans);
            for (_, list) in &scenes {
                for (cmd, verts) in list.iter() {
                    renderer::push_clip_rect(
                        Vec2i::new(cmd.clip.x, cmd.clip.y),
                        Vec2i::new(cmd.clip.w, cmd.clip.h),
                    );
                    renderer::bind_texture(cmd.texture.as_ref());
                    renderer::draw_triangle_strips_ex(verts, cmd.src, cmd.dst);
                    renderer::pop_clip_rect();
                }
            }
            renderer::swap_buffers()
        };
        frame();
        let presented = probe.dirty.borrow().len();
        let start = std::time::Instant::now();
        for _ in 0..n {
            assert_eq!(frame(), renderer::Swap::Unchanged);
        }
        assert_eq!(probe.dirty.borrow().len(), presented);
        println!(
            "static frame: {:.3} ms",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n.max(1))
        );
    }

    /// The rotated layers of Hypermax-Plus-PixN's system view at 1280x720
    /// (one frame of the theme sweep's dump): a 416x720 character rotated
    /// by -5.5 degrees and scaled by 1.08, the carousel wheel's ten
    /// translucent logos (238x119, `GL_LINEAR`, each turned a little more),
    /// a transparent rotated rectangle and a rotated line of text.
    fn bench_rotated_scene() -> DisplayList {
        let (w, h) = (1280, 720);
        let mut rng = Rng(0x0005_EED5);
        let image = |w: u32, h: u32, rng: &mut Rng| {
            let data: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let c = rng.next().to_le_bytes();
                    let (x, y) = (i % w, i / w);
                    // an opaque figure in a transparent box, antialiased edges
                    let a = match (x * 7 / w, y * 9 / h) {
                        (0, _) | (6, _) | (_, 0) => 0,
                        (1, _) | (5, _) => c[3],
                        _ => 255,
                    };
                    [c[0], c[1], c[2], a]
                })
                .collect();
            Texture::new(TextureType::Rgba, true, false, w, h, Some(&data))
        };
        let rotated = |tex: &TextureRef, center: Vec2, size: Vec2, deg: f32, col: u32| {
            let mut cmd = quad(
                Some(tex),
                [0.0, 0.0, size.x, size.y],
                [0.0, 1.0, 1.0, 0.0],
                col,
                w,
                h,
            );
            let (sin, cos) = deg.to_radians().sin_cos();
            for v in &mut cmd.verts {
                let d = v.pos - size * 0.5;
                v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
            }
            cmd.bounds = random_bounds(&cmd);
            cmd
        };
        let character = image(416, 720, &mut rng);
        let logo = image(238, 119, &mut rng);
        let mut cmds = vec![rotated(
            &character,
            Vec2::new(150.0, 380.0),
            Vec2::new(416.0, 720.0) * 1.08,
            -5.5,
            0xFFFF_FFFF,
        )];
        for i in 0..10 {
            let t = i as f32 - 4.5;
            let mut cmd = rotated(
                &logo,
                Vec2::new(1100.0 + t * t * 6.0, 360.0 + t * 62.0),
                Vec2::new(238.0, 119.0),
                t * 9.0,
                0xFFFF_FF80,
            );
            cmd.smooth = true;
            cmds.push(cmd);
        }
        cmds.push(rotated(
            &logo,
            Vec2::new(450.0, 620.0),
            Vec2::new(1280.0, 136.0),
            -4.0,
            0x0000_0000,
        ));
        cmds.last_mut().unwrap().texture = None;
        DisplayList::from_cmds(&cmds)
    }

    /// Times [`bench_rotated_scene`] drawn by the reference triangle loop
    /// and by `triangle::draw` (`cargo test --release bench_triangles --
    /// --ignored --nocapture`), and prints a hash of the frame.
    /// `BENCH_SOURCE_CACHE=1`: `triangle::draw` keeps the sources of the
    /// turned images from a frame to the next (`source_cache`; from the
    /// third frame on, every turned image is blended from the cache).
    #[test]
    #[ignore]
    fn bench_triangles() {
        let (w, h) = (1280, 720);
        let list = bench_rotated_scene();
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let only = std::env::var_os("BENCH_SPANS_ONLY").is_some();
        triangle::NO_AFFINE.set(std::env::var_os("BENCH_NO_AFFINE").is_some());
        let cached = std::env::var_os("BENCH_SOURCE_CACHE").is_some();
        let mut sources = SourceCache::default();
        let mut cols = Columns::default();
        let mut frames = [
            vec![0xFF20_4060; (w * h) as usize],
            vec![0xFF20_4060; (w * h) as usize],
        ];
        let mut times = [0.0; 2];
        for (k, frame) in frames.iter_mut().enumerate() {
            if only && k == 0 {
                continue;
            }
            for _ in 0..n {
                frame.fill(0xFF20_4060);
                sources.frame();
                let start = std::time::Instant::now();
                for (cmd, verts) in list.iter() {
                    prepare(cmd, verts, cmd.clip);
                    let cols = (k == 1).then_some(&mut cols);
                    let mut t = Target::new(frame, w);
                    t.sources = (cached && k == 1).then_some(&sources);
                    draw_quads(&mut t, cmd.clip, cmd, verts, cols);
                }
                times[k] += start.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
            }
        }
        // (the stepped triangles' samples differ by one 1/256 texel at times:
        // a level or three where the image is filtered; where it is sampled
        // nearest (the character, magnified, `smooth` off), the texel beside
        // at a pixel whose coordinate falls within that step of a texel's
        // edge, which the scene's random texels make any difference: a few
        // pixels, 8 of the frame's 921,600 since the stepping came,
        // `acb92794`)
        let far = frames[0]
            .iter()
            .zip(&frames[1])
            .filter(|&(&got, &want)| worst_channel_difference(got, want) > 3)
            .count();
        assert!(
            only || far * 10_000 <= frames[0].len(),
            "the reference loop and the stepped triangles differ by more than three levels at \
             {far} pixels"
        );
        let hash = frames[1].iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &p| {
            (h ^ u64::from(p)).wrapping_mul(0x0100_0000_01B3)
        });
        println!(
            "rotated: general {:.2} ms, draw {:.2} ms ({:.1}x), frame {hash:016x}",
            times[0],
            times[1],
            times[0] / times[1]
        );
    }

    /// The turned triangles' rows MiSTer's rasterizer takes
    /// (`triangle::raster_rows`) of [`bench_rotated_scene`] (Hypermax's
    /// turned layers), `BENCH_N` frames (10 by default; 0 measures the
    /// scene's construction alone): its rows a frame and the time a row
    /// (`cargo test --release bench_raster_rows -- --ignored --nocapture`;
    /// `tools/guard/guard.py insn`, key `raster/rows`).
    #[test]
    #[ignore = "benchmark"]
    fn bench_raster_rows() {
        use crate::core::renderer::raster::{RasterRow, RasterTexture};
        let list = bench_rotated_scene();
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        for (cmd, verts) in list.iter() {
            prepare(cmd, verts, cmd.clip);
        }
        // `BENCH_PADDED=1`: the sure pixels by padded divisions
        triangle::PADDED_INSIDE.set(std::env::var_os("BENCH_PADDED").is_some());
        let mut rows: Vec<RasterRow> = Vec::with_capacity(8192);
        let mut taken = 0;
        let start = std::time::Instant::now();
        for _ in 0..n {
            rows.clear();
            for (cmd, verts) in list.iter() {
                for t in verts.windows(3) {
                    let found = triangle::raster_rows(
                        cmd.clip,
                        cmd,
                        [&t[0], &t[1], &t[2]],
                        &mut rows,
                        &mut |s| {
                            Ok(RasterTexture {
                                base: 0,
                                stride: 0,
                                width: s.w.unsigned_abs(),
                                height: s.h.unsigned_abs(),
                            })
                        },
                    );
                    taken += usize::from(found.is_ok());
                }
            }
        }
        let spent = start.elapsed().as_secs_f64();
        let hash = rows.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, r| {
            [i64::from(r.x0), i64::from(r.x1), r.u, r.v]
                .iter()
                .fold(h, |h, &v| {
                    (h ^ v.cast_unsigned()).wrapping_mul(0x0100_0000_01B3)
                })
        });
        println!(
            "raster rows: {} rows a frame ({taken} triangles taken), {:.1} ns a row, rows {hash:016x}",
            rows.len(),
            spent * 1e9
                / f64::from(n.max(1))
                / f64::from(u32::try_from(rows.len()).unwrap_or(u32::MAX).max(1))
        );
    }

    /// [`bench_rotated_scene`] (Hypermax's turned layers) drawn from the
    /// source cache is the frame drawn without it, over a background that
    /// changes from a frame to the next: the frame the cache saw, the one
    /// it filled and the ones blended from it.
    #[test]
    fn turned_layers_from_kept_sources_are_the_frame_drawn_without() {
        let (w, h) = (1280, 720);
        let list = bench_rotated_scene();
        let mut cols = Columns::default();
        let mut sources = SourceCache::default();
        for f in 0..4u32 {
            let mut frames = [0, 1].map(|_| {
                (0..w * h)
                    .map(|i| {
                        0xFF00_0000
                            | u32::try_from(i)
                                .expect("an index")
                                .wrapping_mul(0x9E37_79B9 ^ f)
                                >> 8
                    })
                    .collect::<Vec<u32>>()
            });
            sources.frame();
            for (k, frame) in frames.iter_mut().enumerate() {
                for (cmd, verts) in list.iter() {
                    prepare(cmd, verts, cmd.clip);
                    let mut t = Target::new(frame, w);
                    t.sources = (k == 1).then_some(&sources);
                    draw_quads(&mut t, cmd.clip, cmd, verts, Some(&mut cols));
                }
            }
            assert!(frames[0] == frames[1], "frame {f}");
        }
        let (bytes, hits, fills) = sources.stats();
        assert!(
            bytes > 0 && fills > 0 && hits >= fills,
            "{hits} hits, {fills} fills"
        );
    }

    /// Times the general pixel loop and the specialized spans on
    /// [`bench_scenes`] (`cargo test --release bench_spans -- --ignored
    /// --nocapture`; under qemu-arm for an ARM estimate), and prints a
    /// hash of each scene's frame (the same before and after a change of
    /// the spans: the same pixels). For instruction counts (callgrind,
    /// qemu): `BENCH_SCENE=<name>` draws that scene only,
    /// `BENCH_SPANS_ONLY=1` skips the general loop, `BENCH_N=<frames>`
    /// (10 by default; 0 measures the scenes' construction alone).
    #[test]
    #[ignore]
    fn bench_spans() {
        let (w, h) = (1280, 720);
        let mut cols = Columns::default();
        let only = std::env::var_os("BENCH_SPANS_ONLY").is_some();
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let scene = std::env::var("BENCH_SCENE").ok();
        for (name, list) in bench_scenes() {
            if scene.as_ref().is_some_and(|s| s != name) {
                continue;
            }
            let mut frames = [
                vec![0xFF00_0000; (w * h) as usize],
                vec![0xFF00_0000; (w * h) as usize],
            ];
            let mut times = [0.0; 2];
            let mut layers = vec![[0.0; 2]; list.len()];
            for (k, frame) in frames.iter_mut().enumerate() {
                if only && k == 0 {
                    continue;
                }
                for _ in 0..n {
                    frame.fill(0xFF00_0000);
                    for (i, (cmd, verts)) in list.iter().enumerate() {
                        let cols = (k == 1).then_some(&mut cols);
                        let start = std::time::Instant::now();
                        prepare(cmd, verts, cmd.clip);
                        draw_quads(&mut Target::new(frame, w), cmd.clip, cmd, verts, cols);
                        let t = start.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
                        layers[i][k] += t;
                        times[k] += t;
                    }
                }
            }
            assert!(only || frames[0] == frames[1], "{name}");
            // FNV-1a of the frame drawn by the spans
            let hash = frames[1].iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &p| {
                (h ^ u64::from(p)).wrapping_mul(0x0100_0000_01B3)
            });
            println!(
                "{name}: general {:.2} ms, spans {:.2} ms ({:.1}x), frame {hash:016x}",
                times[0],
                times[1],
                times[0] / times[1]
            );
            for (i, t) in layers.iter().enumerate() {
                println!("  layer {i}: {:.3} -> {:.3} ms", t[0], t[1]);
            }
        }
    }

    /// A texture of one color (`white.png` and the like), clamped or not.
    fn uniform_texture(rng: &mut Rng) -> TextureRef {
        let (tw, th) = (1 + rng.below(8), 1 + rng.below(8));
        let any = rng.below(256);
        let alpha = rng.pick(&[255u32, 255, 0, any]);
        let [b, g, r, _] = rng.next().to_le_bytes();
        let data: Vec<u8> = (0..tw * th).flat_map(|_| [r, g, b, alpha as u8]).collect();
        Texture::new(
            TextureType::Rgba,
            rng.below(2) == 0,
            rng.below(4) == 0,
            tw,
            th,
            Some(&data),
        )
    }

    /// A layer flat over its rows, most of the time: a solid color or a
    /// vertical gradient (the top corners alike, the bottom ones alike),
    /// untextured or over a texture of one color, often covering most of
    /// the screen, with opaque, transparent and translucent colors and
    /// any blend factors; sometimes a texture of several colors or four
    /// different corners (not flat).
    fn random_flat(rng: &mut Rng, w: i32, h: i32) -> DrawCmd {
        let mut cmd = random_quad(rng, w, h);
        if rng.below(2) == 0 {
            // most of the screen, or a band of it
            let (x0, x1) = match rng.below(3) {
                0 => (
                    rng.coord(-3.0, 4.0),
                    rng.coord(w as f32 - 4.0, w as f32 + 3.0),
                ),
                _ => (rng.coord(-3.0, w as f32), rng.coord(0.0, w as f32 + 3.0)),
            };
            let (y0, y1) = (rng.coord(-3.0, h as f32), rng.coord(0.0, h as f32 + 3.0));
            for (v, (x, y)) in cmd
                .verts
                .iter_mut()
                .zip([(x0, y0), (x0, y1), (x1, y0), (x1, y1)])
            {
                v.pos = Vec2::new(x, y);
            }
        }
        match rng.below(8) {
            0..=3 => cmd.texture = None,
            4..=6 => cmd.texture = Some(uniform_texture(rng)),
            // (several colors: not flat)
            _ => {}
        }
        cmd.tex_version = cmd.texture.as_ref().map_or(0, |t| t.version());
        let color = |rng: &mut Rng| match rng.below(5) {
            0 => rng.next() | 0xFF,
            1 => rng.next() & !0xFF,
            2 => 0xFFFF_FFFF,
            _ => rng.next(),
        };
        let (a, b) = (color(rng), color(rng));
        let cols = match rng.below(8) {
            0..=3 => [a; 4],
            4..=6 => [a, b, a, b],
            _ => [a, b, color(rng), color(rng)],
        };
        for (v, c) in cmd.verts.iter_mut().zip(cols) {
            v.col = c;
        }
        if rng.below(3) != 0 {
            (cmd.src, cmd.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        }
        cmd.bounds = random_bounds(&cmd);
        cmd
    }

    /// A random stack of flat layers (see [`random_flat`]), with other
    /// layers between them sometimes.
    fn random_stack(rng: &mut Rng, w: i32, h: i32) -> Vec<DrawCmd> {
        let mut cmds = Vec::new();
        if rng.below(3) == 0 {
            cmds.push(random_bounded_quad(rng, w, h));
        }
        for _ in 0..1 + rng.below(2 * flat::MAX_LAYERS as u32) {
            if rng.below(10) == 0 {
                cmds.push(random_bounded_quad(rng, w, h));
            } else {
                cmds.push(random_flat(rng, w, h));
            }
        }
        cmds
    }

    /// A random area of a `w` x `h` screen: the whole screen half the time.
    fn random_area(rng: &mut Rng, w: i32, h: i32) -> Rect {
        if rng.below(2) == 0 {
            return Rect::new(0, 0, w, h);
        }
        let (x, y) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
        Rect::new(
            x,
            y,
            1 + rng.below((w - x) as u32) as i32,
            1 + rng.below((h - y) as u32) as i32,
        )
    }

    /// Repaints random stacks of flat layers over random areas of a `w` x
    /// `h` screen with the runs' pixel threshold `min` (`None`: the
    /// production one), against the layers drawn one after the other;
    /// returns `flat::COUNTS`.
    fn check_flat_runs(seed: u64, (w, h): (i32, i32), lists: u32, min: Option<u64>) -> [u64; 5] {
        let mut rng = Rng(seed);
        let mut cols = Columns::default();
        flat::COUNTS.set([0; 5]);
        flat::TEST_MIN_PIXELS.set(min);
        for i in 0..lists {
            let cmds = random_stack(&mut rng, w, h);
            let list = DisplayList::from_cmds(&cmds);
            let expected = rasterize(&list, w, h);
            let area = random_area(&mut rng, w, h);
            let mut frame: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
            prepare_list(&list, area);
            repaint_all(
                &mut Target::new(&mut frame, w),
                &list,
                area,
                &mut cols,
                Base::Draw,
                &mut [],
            );
            for py in area.y..area.y + area.h {
                for px in area.x..area.x + area.w {
                    let k = (py * w + px) as usize;
                    assert_eq!(
                        frame[k],
                        expected[k],
                        "list {i}, pixel ({px}, {py}) of {area:?}: {:#?}",
                        cmds.iter()
                            .map(|c| (c.bounds, c.clip, c.src, c.dst, &c.verts))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
        flat::TEST_MIN_PIXELS.set(None);
        flat::COUNTS.get()
    }

    /// Stacks of flat layers (solid colors, vertical gradients, textures
    /// of one color; opaque, translucent and transparent; any blend
    /// factors; clipped; other layers between them) repainted over any
    /// area, a row at a time (`flat`), give the pixels of the layers drawn
    /// one after the other.
    #[test]
    fn flat_runs_draw_what_the_layers_draw() {
        let [runs, fills, tables, in_turn, _] =
            check_flat_runs(0xF1A7_1A7E, (61, 47), 4000, Some(1));
        // (runs are drawn, with opaque bottoms, tables and layers in turn)
        assert!(runs > 1500, "{runs}");
        assert!(fills > 10_000, "{fills}");
        assert!(tables > 200, "{tables}");
        assert!(in_turn > 1000, "{in_turn}");
    }

    /// The same with the production threshold on a larger screen: runs
    /// too small are drawn layer by layer, the others as runs.
    #[test]
    fn flat_runs_under_the_threshold_are_drawn_layer_by_layer() {
        let [runs, .., small] = check_flat_runs(0x5A11_F1A7, (192, 108), 600, None);
        assert!(runs > 50, "{runs}");
        assert!(small > 50, "{small}");
    }

    /// Runs drawn over the frame's pixels as they are (a part drawn over
    /// the frame, `Base::Over`), whatever their alpha byte (the video
    /// key's), give the pixels the layers drawn one after the other give
    /// over them without clearing, alpha byte included: a transparent
    /// source-over layer leaves it, any other writes 255.
    #[test]
    fn flat_runs_over_the_frame_keep_what_the_layers_keep() {
        let (w, h) = (61, 47);
        let mut rng = Rng(0x0A1F_A0F1);
        let mut cols = Columns::default();
        flat::COUNTS.set([0; 5]);
        flat::TEST_MIN_PIXELS.set(Some(1));
        for i in 0..4000 {
            let cmds = random_stack(&mut rng, w, h);
            let list = DisplayList::from_cmds(&cmds);
            let area = random_area(&mut rng, w, h);
            let base: Vec<u32> = (0..w * h).map(|_| rng.next()).collect();
            let (mut a, mut b) = (base.clone(), base);
            prepare_list(&list, area);
            repaint_all(
                &mut Target::new(&mut a, w),
                &list,
                area,
                &mut cols,
                Base::Over(0),
                &mut [],
            );
            for (cmd, verts) in list.iter() {
                let clip = cmd.clip.intersect(&area);
                if !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty() {
                    draw(&mut Target::new(&mut b, w), clip, cmd, verts, &mut cols);
                }
            }
            assert!(a == b, "list {i}, {area:?}");
        }
        flat::TEST_MIN_PIXELS.set(None);
        let [runs, ..] = flat::COUNTS.get();
        assert!(runs > 1500, "{runs}");
    }

    /// The screen a frame shows in [`check_appended`]: a view, the popups
    /// open over it (each one possibly dimming the screen) and the help bar
    /// over them all, then a clock at the top.
    struct Screen {
        view: Vec<DrawCmd>,
        popups: Vec<Vec<DrawCmd>>,
        help: Vec<DrawCmd>,
        clock: Vec<DrawCmd>,
    }

    impl Screen {
        fn cmds(&self) -> Vec<DrawCmd> {
            let popups = self.popups.iter().flatten();
            let rest = popups.chain(&self.help).chain(&self.clock);
            self.view.iter().chain(rest).cloned().collect()
        }
    }

    /// Quads inside `area` (random ones moved and scaled into it), as many
    /// as a number picked in `n`; clipped to the screen, to the area or to
    /// a random part of it.
    fn quads_in(
        rng: &mut Rng,
        area: [f32; 4],
        n: std::ops::Range<u32>,
        w: i32,
        h: i32,
    ) -> Vec<DrawCmd> {
        let [ax, ay, aw, ah] = area;
        let n = n.start + rng.below(n.end - n.start);
        (0..n)
            .map(|_| {
                let mut q = random_flat(rng, w, h);
                if rng.below(2) == 0 {
                    q = random_quad(rng, w, h);
                }
                let (x0, y0) = (ax + rng.coord(0.0, aw), ay + rng.coord(0.0, ah));
                let (x1, y1) = (x0 + rng.coord(1.0, aw), y0 + rng.coord(1.0, ah));
                let (x1, y1) = (x1.min(ax + aw), y1.min(ay + ah));
                for (v, (x, y)) in q
                    .verts
                    .iter_mut()
                    .zip([(x0, y0), (x0, y1), (x1, y0), (x1, y1)])
                {
                    v.pos = Vec2::new(x, y);
                }
                let screen = Rect::new(0, 0, w, h);
                let boxed = Rect::new(ax as i32, ay as i32, aw as i32, ah as i32);
                q.clip = match rng.below(3) {
                    0 => screen,
                    1 => boxed.intersect(&screen),
                    _ => {
                        let (cx, cy) = (rng.coord(ax, ax + aw), rng.coord(ay, ay + ah));
                        let r = Rect::new(
                            cx as i32,
                            cy as i32,
                            1 + rng.below(w as u32) as i32,
                            1 + rng.below(h as u32) as i32,
                        );
                        r.intersect(&screen)
                    }
                };
                q.bounds = random_bounds(&q);
                q
            })
            .collect()
    }

    /// Popups, menus and keyboards opening over a view (commands appended
    /// past the view's), closing (commands removed), moving and fading,
    /// the help bar and a clock above them changing or not, the view under
    /// them changing, forced repaints, with the layer cache and the bands
    /// on one and two threads, on a `w` x `h` screen with the split's pixel
    /// threshold `min` (`None`: the production one): every frame is the
    /// whole list drawn over black. Returns the parts drawn over the frame
    /// and the frames too small to split.
    fn check_appended(seed: u64, (w, h): (i32, i32), min: Option<u64>) -> (u64, u64) {
        let (fw, fh) = (w as f32, h as f32);
        let mut rng = Rng(seed);
        let (mut over, mut small) = (0, 0);
        appended::TEST_MIN_PIXELS.set(min);
        for &(rows, parallel, force) in &[(h, u64::MAX, false), (7, 0, true), (16, 0, false)] {
            let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
            backend.test_bands = Some((rows, parallel));
            backend.layers.force = force;
            let mut prev = DisplayList::new();
            let mut screen = Screen {
                view: Vec::new(),
                popups: Vec::new(),
                help: Vec::new(),
                clock: Vec::new(),
            };
            for i in 0..600 {
                let help = |rng: &mut Rng| quads_in(rng, [0.0, fh - 6.0, fw, 6.0], 1..4, w, h);
                if i % 100 == 0 {
                    let mut bg = random_background(&mut rng, w, h);
                    bg.bounds = random_bounds(&bg);
                    screen.view = vec![bg];
                    screen
                        .view
                        .extend(quads_in(&mut rng, [0.0, 0.0, fw, fh], 0..6, w, h));
                    screen.popups.clear();
                    screen.help = help(&mut rng);
                    screen.clock = if rng.below(2) == 0 {
                        quads_in(&mut rng, [fw - 12.0, 0.0, 12.0, 5.0], 1..2, w, h)
                    } else {
                        Vec::new()
                    };
                } else {
                    match rng.below(8) {
                        // a popup opens: a box of layers, over the dimmed
                        // screen sometimes
                        0 | 1 => {
                            let (x, y) = (rng.coord(-5.0, fw - 10.0), rng.coord(-5.0, fh - 10.0));
                            let area = [x, y, rng.coord(5.0, fw), rng.coord(5.0, fh)];
                            let mut popup = Vec::new();
                            if rng.below(2) == 0 {
                                let mut dim = quad(None, [0.0, 0.0, fw, fh], [0.0; 4], 0, w, h);
                                for v in &mut dim.verts {
                                    v.col = rng.next() & !0xFF | rng.below(200);
                                }
                                dim.bounds = random_bounds(&dim);
                                popup.push(dim);
                            }
                            popup.extend(quads_in(&mut rng, area, 1..6, w, h));
                            screen.popups.push(popup);
                            if rng.below(2) == 0 {
                                screen.help = help(&mut rng);
                            }
                        }
                        // the top one closes
                        2 => {
                            screen.popups.pop();
                            if rng.below(2) == 0 {
                                screen.help = help(&mut rng);
                            }
                        }
                        // the top one moves or fades
                        3 if !screen.popups.is_empty() => {
                            let top = screen.popups.last_mut().unwrap();
                            let k = rng.below(top.len() as u32) as usize;
                            let (dx, alpha) = (rng.coord(-3.0, 3.0), rng.below(256));
                            for v in &mut top[k].verts {
                                v.pos.x += dx;
                                v.col = v.col & !0xFF | alpha;
                            }
                            top[k].bounds = random_bounds(&top[k]);
                        }
                        // the view changes under them
                        4 if screen.view.len() > 1 => {
                            let k = 1 + rng.below(screen.view.len() as u32 - 1) as usize;
                            for v in &mut screen.view[k].verts {
                                v.col ^= 0x0101_0100;
                            }
                        }
                        // the clock ticks
                        5 if !screen.clock.is_empty() => {
                            screen.clock =
                                quads_in(&mut rng, [fw - 12.0, 0.0, 12.0, 5.0], 1..2, w, h);
                        }
                        // a still frame
                        _ => {}
                    }
                }
                let list = DisplayList::from_cmds(&screen.cmds());
                backend.render_list(&list, &prev, rng.below(60) == 0);
                assert!(
                    backend.frame() == rasterize(&list, w, h).as_slice(),
                    "bands of {rows} rows, two threads from {parallel} pixels, frame {i}"
                );
                prev = list;
            }
            over += backend.test_over;
            small += backend.test_small;
        }
        appended::TEST_MIN_PIXELS.set(None);
        (over, small)
    }

    /// The parts of the dirty rectangles where only the appended commands
    /// draw are drawn over the frame, with the same pixels.
    #[test]
    fn appended_commands_are_drawn_over_the_frame() {
        let (over, _) = check_appended(0xA99E_DDED, (97, 61), Some(1));
        // (the case under test is common)
        assert!(over > 300, "{over}");
    }

    /// The same with the production threshold on a larger screen: small
    /// repaints are replayed whole, large ones split.
    #[test]
    fn small_repaints_are_not_split() {
        let (over, small) = check_appended(0x5A11_A99E, (160, 100), None);
        assert!(over > 50, "{over}");
        assert!(small > 50, "{small}");
    }

    /// A command of `t` over `[x, y, w, h]` (whole pixels) of a 1920x1080
    /// screen in `col`, clipped to `clip`, its bounds one pixel wider, as
    /// the renderer records them ([`carbon_menu`]).
    fn carbon_cmd(
        t: Option<&TextureRef>,
        r: [i16; 4],
        uv: [f32; 4],
        col: u32,
        clip: Rect,
    ) -> DrawCmd {
        let [x, y, rw, rh] = r;
        let pos = [x, y, x + rw, y + rh].map(f32::from);
        let mut cmd = quad(t, pos, uv, col, 1920, 1080);
        let [x, y, rw, rh] = r.map(i32::from);
        cmd.clip = clip;
        cmd.bounds = Rect::new(x - 1, y - 1, rw + 2, rh + 2).intersect(&clip);
        cmd
    }

    /// The whole of a texture.
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// [`carbon_menu`]'s game list: the tiled background (twice), the
    /// bars, the logo, the list's rows of text (a solid rectangle each:
    /// only where they draw matters here) and the system's logo.
    fn carbon_game_list(textures: [&TextureRef; 5]) -> Vec<DrawCmd> {
        let [tile, top, bottom, logo, system] = textures.map(Some);
        let screen = Rect::new(0, 0, 1920, 1080);
        let list_clip = Rect::new(20, 184, 1880, 816);
        let tiled = [0.0, 33.75, 60.0, 0.0];
        let mut view = vec![
            carbon_cmd(tile, [0, 0, 1920, 1080], tiled, 0xFFFF_FFFF, screen),
            carbon_cmd(tile, [0, 0, 1920, 1080], tiled, 0xFFFF_FFFF, screen),
            carbon_cmd(top, [0, 0, 1920, 174], WHOLE, 0x8B00_00FF, screen),
            carbon_cmd(bottom, [0, 1010, 1920, 70], WHOLE, 0x8B00_00FF, screen),
            carbon_cmd(logo, [1326, 20, 229, 134], WHOLE, 0x8B00_00FF, screen),
            carbon_cmd(None, [20, 184, 1880, 48], WHOLE, 0x1C1C_1CFF, screen),
        ];
        let rows = [
            (860, 201),
            (833, 254),
            (851, 219),
            (846, 230),
            (828, 265),
            (857, 207),
            (869, 185),
            (851, 218),
            (868, 185),
            (453, 1012),
            (855, 209),
            (851, 218),
        ];
        for (i, (x, rw)) in (0..).zip(rows) {
            let y = 196 + 48 * i;
            view.push(carbon_cmd(
                None,
                [x, y, rw, 23],
                WHOLE,
                0x9696_96FF,
                list_clip,
            ));
        }
        view.push(carbon_cmd(
            system,
            [253, 20, 454, 134],
            WHOLE,
            0xFFFF_FFFF,
            screen,
        ));
        view
    }

    /// [`carbon_menu`]'s help bar: an icon and a label for each `(x,
    /// label's width)`, in `col`.
    fn carbon_help(icon: &TextureRef, labels: &[(i16, i16)], col: u32) -> Vec<DrawCmd> {
        let screen = Rect::new(0, 0, 1920, 1080);
        labels
            .iter()
            .flat_map(|&(x, label)| {
                [
                    carbon_cmd(Some(icon), [x, 1028, 35, 35], WHOLE, col, screen),
                    carbon_cmd(None, [x + 44, 1032, label, 28], WHOLE, col, screen),
                ]
            })
            .collect()
    }

    /// [`carbon_menu`]'s main menu: the dimming image stretched over the
    /// screen, the menu's box and title, its rows, the selected row's two
    /// blends, the separators and the version line.
    fn carbon_main_menu(textures: [&TextureRef; 3]) -> Vec<DrawCmd> {
        let [dim, frame9, sel] = textures.map(Some);
        let screen = Rect::new(0, 0, 1920, 1080);
        let menu_clip = Rect::new(420, 297, 1080, 516);
        let mut menu = vec![
            carbon_cmd(dim, [0, 0, 1920, 1080], WHOLE, 0xFFFF_FFFF, screen),
            carbon_cmd(frame9, [420, 162, 1080, 756], WHOLE, 0xFFFF_FFFF, screen),
            carbon_cmd(None, [769, 198, 383, 66], WHOLE, 0x5555_55FF, screen),
        ];
        for i in 0..7 {
            let y = 317 + 73 * i;
            menu.push(carbon_cmd(
                None,
                [431, y, 280, 36],
                WHOLE,
                0x7777_77FF,
                menu_clip,
            ));
            menu.push(carbon_cmd(
                sel,
                [1470, y, 20, 36],
                WHOLE,
                0xFFFF_FF00,
                menu_clip,
            ));
        }
        let mut selected = carbon_cmd(None, [420, 297, 1080, 76], WHOLE, 0xFFFF_FFFF, menu_clip);
        (selected.src, selected.dst) = (Blend::OneMinusDstColor, Blend::Zero);
        menu.push(selected.clone());
        (selected.src, selected.dst) = (Blend::One, Blend::One);
        selected.verts.iter_mut().for_each(|v| v.col = 0x7777_77FF);
        menu.push(selected);
        for i in 0..8 {
            let y = 297 + 73 * i + i / 2;
            menu.push(carbon_cmd(
                None,
                [420, y, 1080, 3],
                WHOLE,
                0xC6C7_C6FF,
                menu_clip,
            ));
        }
        menu.push(carbon_cmd(
            None,
            [755, 876, 412, 28],
            WHOLE,
            0x5E5E_5EFF,
            screen,
        ));
        menu
    }

    /// ES's main menu opening over carbon-2021's game list at 1920x1080,
    /// with the commands' rectangles of the real frames (the theme sweep's
    /// run, `prev=35 cur=55`): the game list (tiled background, bars,
    /// logo, list rows), its help bar of 16 icons and labels, then the
    /// dimming image stretched over the screen, the menu (box, rows, the
    /// selected row's two blends, separators, the version line) and the
    /// menu's help bar. Returns the screen's size, the game list and the
    /// list with the menu.
    fn carbon_menu() -> ((i32, i32), DisplayList, DisplayList) {
        let mut rng = Rng(0xCA4B_0A20_2100_0001);
        let mut tex = |tw: u32, th: u32, repeat: bool| {
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|_| {
                    let mut texel = rng.next().to_le_bytes();
                    texel[3] |= 0x80;
                    texel
                })
                .collect();
            Texture::new(TextureType::Rgba, true, repeat, tw, th, Some(&data))
        };
        let (tile, top, bottom, logo, system, icon, dim, frame9, sel) = (
            tex(32, 32, true),
            tex(2, 174, false),
            tex(2, 70, false),
            tex(229, 134, false),
            tex(454, 134, false),
            tex(35, 35, false),
            tex(576, 324, false),
            tex(48, 48, false),
            tex(5, 5, false),
        );
        let view = carbon_game_list([&tile, &top, &bottom, &logo, &system]);
        let game_list_help = carbon_help(
            &icon,
            &[
                (23, 113),
                (197, 77),
                (337, 228),
                (627, 118),
                (807, 64),
                (931, 300),
                (1292, 96),
                (1450, 103),
            ],
            0x7777_77FF,
        );
        let menu = carbon_main_menu([&dim, &frame9, &sel]);
        let menu_help = carbon_help(
            &icon,
            &[(23, 78), (162, 88), (310, 103), (470, 140), (650, 96)],
            0x7D7D_7DFF,
        );
        let prev = DisplayList::from_cmds(&[view.clone(), game_list_help].concat());
        let next = DisplayList::from_cmds(&[view, menu, menu_help].concat());
        ((1920, 1080), prev, next)
    }

    /// [`carbon_menu`]: the old help bar's commands merge into 8
    /// rectangles side by side, which cut the screen into more parts than
    /// `MAX_OVER`: the split then goes around their bounding box, and the
    /// rest of the screen is drawn over the frame (it was all replayed).
    #[test]
    fn the_main_menu_opening_over_carbon_is_drawn_over_the_frame() {
        let ((w, h), prev, next) = carbon_menu();
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        backend.render_list(&prev, &DisplayList::new(), false);
        let over = backend.test_over;
        backend.render_list(&next, &prev, false);
        assert!(
            backend.frame() == rasterize(&next, w, h).as_slice(),
            "the frame with the menu"
        );
        assert!(backend.test_over > over, "the menu drawn over the frame");
    }

    /// [`carbon_menu`]'s opening frame, on one thread. For instruction
    /// counts under qemu (`tools/guard/guard.py insn`, key
    /// `menu/carbon`): `BENCH_N=<frames>` (10 by default, each opening
    /// after a closing; 0 measures the scene and the game list's frame
    /// alone).
    #[test]
    #[ignore = "benchmark"]
    fn bench_carbon_menu() {
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let ((w, h), prev, next) = carbon_menu();
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        backend.test_bands = Some((band_rows(w), u64::MAX));
        backend.render_list(&prev, &DisplayList::new(), false);
        let mut opening = std::time::Duration::ZERO;
        for i in 0..n {
            if i > 0 {
                backend.render_list(&prev, &next, false);
            }
            let start = std::time::Instant::now();
            backend.render_list(&next, &prev, false);
            opening += start.elapsed();
        }
        if n > 0 {
            println!(
                "carbon menu: {:.2} ms per opening, {} parts drawn over the frame",
                opening.as_secs_f64() * 1000.0 / f64::from(n),
                backend.test_over
            );
        }
    }

    /// A small integer (below 2^16) as a float, exactly.
    fn small(v: usize) -> f32 {
        f32::from(u16::try_from(v).expect("a small integer"))
    }

    /// knulli's background over the 1920x1080 screen, scaled by `scale`:
    /// an opaque color, two gradient masks, a translucent color, a pattern
    /// scaled 3x, the two panels' frames and fills, a shine stretched 2x
    /// and its reflection ([`knulli_details`]).
    fn knulli_background(
        [white, pattern, shine]: [&TextureRef; 3],
        (w, h): (i32, i32),
        scale: f32,
    ) -> Vec<DrawCmd> {
        let q = |t: &TextureRef, r: [f32; 4], uv: [f32; 4], col: u32| {
            quad(Some(t), r.map(|x| x * scale), uv, col, w, h)
        };
        let gradient = |r: [f32; 4], top: u32, bottom: u32| {
            let mut cmd = q(white, r, WHOLE, top);
            cmd.verts[1].col = bottom;
            cmd.verts[3].col = bottom;
            cmd
        };
        let screen = [0.0, 0.0, 1920.0, 1080.0];
        vec![
            q(white, screen, WHOLE, 0x1212_12FF),
            gradient([0.0, 0.0, 1920.0, 540.0], 0x4E97_D100, 0x4E97_D113),
            gradient([0.0, 540.0, 1920.0, 1080.0], 0x4E97_D113, 0x4E97_D100),
            q(white, screen, [0.0, 0.78125, 1.0, 0.21875], 0x1212_127F),
            q(pattern, screen, WHOLE, 0x0000_0026),
            q(white, [47.0, 80.0, 797.8, 1000.0], WHOLE, 0x4E97_D133),
            q(white, [834.2, 80.0, 1873.0, 1000.0], WHOLE, 0x4E97_D133),
            q(white, [48.0, 81.0, 796.8, 999.0], WHOLE, 0x1616_1680),
            q(white, [835.2, 81.0, 1872.0, 999.0], WHOLE, 0x1616_1680),
            q(shine, [48.0, 177.2, 1872.0, 902.8], WHOLE, 0xCACA_6E15),
            q(
                shine,
                [48.0, 902.8, 1872.0, 1628.4],
                [0.0, 1.0, 1.0, 0.0],
                0xCACA_6E01,
            ),
        ]
    }

    /// knulli's detailed game list at `quarters` quarters of 1920x1080
    /// (the screen's size returned with it), from the theme sweep's
    /// frames: frame `(game, fade)` draws the game's details (17 labels
    /// and rating stars) before the opaque full-screen background, which
    /// hides them, then the background's other layers
    /// ([`knulli_background`]), the list's selection bar and rows, and the
    /// game's image fading in (`fade`: its alpha).
    fn knulli_details(quarters: u8) -> ((i32, i32), impl Fn(usize, u32) -> DisplayList) {
        let units = i32::from(quarters);
        let size = (480 * units, 270 * units);
        let scale = f32::from(quarters) / 4.0;
        let mut rng = Rng(0x4B0E_1100_0000_0001);
        let mut tex = |tw: u32, th: u32, alpha: Option<u8>| {
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|_| {
                    let mut texel = rng.next().to_le_bytes();
                    texel[3] = alpha.unwrap_or(texel[3]);
                    texel
                })
                .collect();
            Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data))
        };
        let white = Texture::new(
            TextureType::Rgba,
            true,
            false,
            24,
            24,
            Some(&[255; 24 * 24 * 4]),
        );
        let (pattern, shine, bar) = (
            tex(640, 360, None),
            tex(905, 360, None),
            tex(750, 75, Some(255)),
        );
        let (label, image) = (tex(256, 38, None), tex(450, 300, Some(255)));
        // (the list's clip at 1080p, `[48, 81, 749, 918]`, scaled)
        let list_clip = Rect::new(
            48 * units / 4,
            81 * units / 4,
            749 * units / 4,
            918 * units / 4,
        );
        let frame = move |game: usize, fade: u32| {
            // `[x0, y0, x1, y1]` at 1080p, scaled
            let q = |t: &TextureRef, r: [f32; 4], col: u32| {
                quad(Some(t), r.map(|x| x * scale), WHOLE, col, size.0, size.1)
            };
            let mut cmds = Vec::new();
            // the details under the background: their sizes change
            for i in 0..17 {
                let (x, y) = (20.0 + 460.0 * small(i % 4), 690.0 + 68.0 * small(i / 4));
                let rw = 80.0 + small((game * 7 + i * 13) % 120);
                cmds.push(q(&label, [x, y, x + rw, y + 30.0], 0x0000_00FF));
            }
            cmds.extend(knulli_background([&white, &pattern, &shine], size, scale));
            let y = 81.0 + 57.0 * small(game % 15);
            let mut sel = q(&bar, [48.0, y, 798.0, y + 75.0], 0x5261_1BFF);
            sel.clip = list_clip;
            cmds.push(sel);
            for row in 0..15 {
                let y = 92.0 + 57.0 * small(row);
                let rw = 190.0 + small((row * 37) % 120);
                let col = if row == game % 15 {
                    0x0000_00FF
                } else {
                    0xFFFF_FFFF
                };
                let mut text = q(&label, [69.0, y, 69.0 + rw, y + 38.0], col);
                text.clip = list_clip;
                cmds.push(text);
            }
            cmds.push(q(&image, [900.0, 150.0, 1800.0, 750.0], 0xFFFF_FF00 | fade));
            for cmd in &mut cmds {
                cmd.bounds = random_bounds(cmd);
            }
            DisplayList::from_cmds(&cmds)
        };
        (size, frame)
    }

    /// The image's fade in knulli's detailed view ([`knulli_details`]).
    const FADE: [u32; 8] = [0, 40, 80, 120, 160, 200, 240, 255];

    /// [`knulli_details`]: the game's details change with the game, so
    /// without dropping what the background hides
    /// ([`Backend::hidden_head`], as `swap_buffers` does) the frames
    /// shared no prefix past them and the layer cache never held the
    /// background's layers. Each frame is the list as recorded drawn
    /// whole.
    #[test]
    fn layers_hidden_under_an_opaque_background_leave_the_cache_its_prefix() {
        let ((w, h), frame) = knulli_details(2);
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        let mut prev = DisplayList::new();
        for game in 0..4 {
            for fade in FADE {
                let recorded = frame(game, fade);
                let mut list = frame(game, fade);
                list.drop_head(backend.hidden_head(&list));
                assert_eq!(list.cmds().len(), recorded.cmds().len() - 17);
                backend.render_list(&list, &prev, false);
                let want = rasterize(&recorded, w, h);
                assert!(
                    backend.frame() == want.as_slice(),
                    "game {game} fade {fade}"
                );
                prev = list;
            }
        }
        assert!(
            backend.layers.copies > 10,
            "{} copies",
            backend.layers.copies
        );
    }

    /// knulli's detailed view at 1920x1080 ([`knulli_details`]): the
    /// frames of a row change (the next game, its image fading in) after
    /// the first game's, through `swap_buffers`' [`Backend::hidden_head`],
    /// on one thread. For instruction counts under qemu
    /// (`tools/guard/guard.py insn`, key `knulli/row`): `BENCH_N=<frames>`
    /// (8 by default; 0 measures the scene and the first game's frames
    /// alone).
    #[test]
    #[ignore = "benchmark"]
    fn bench_knulli_row() {
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8);
        let ((w, h), frame) = knulli_details(4);
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        backend.test_bands = Some((band_rows(w), u64::MAX));
        let mut prev = DisplayList::new();
        let mut show = |backend: &mut SoftwareBackend, game: usize, fade: u32| {
            let mut list = frame(game, fade);
            list.drop_head(backend.hidden_head(&list));
            backend.render_list(&list, &prev, false);
            prev = list;
        };
        for fade in FADE {
            show(&mut backend, 0, fade);
        }
        let start = std::time::Instant::now();
        for i in 0..n as usize {
            show(&mut backend, 1 + i / FADE.len(), FADE[i % FADE.len()]);
        }
        if n > 0 {
            println!(
                "knulli row: {:.2} ms per frame, {} copies from the layer cache",
                start.elapsed().as_secs_f64() * 1000.0 / f64::from(n),
                backend.layers.copies
            );
        }
    }

    /// Rendered frames of the pause between two steps in
    /// [`knulli_steps_after_pauses_make_the_cache_buffer_once`]: more than
    /// the layer cache's idle frames (ES's slow scroll tiers put 500 then
    /// 114 ms between two steps, which the main loop fills with the still
    /// frames its frame elision keeps).
    const PAUSE_FRAMES: u32 = 8;

    /// knulli's game list stepped at ES's slow scroll tiers
    /// ([`knulli_details`]): each step is a burst of frames (the game's
    /// image fading in), a pause of still frames follows. The cache of
    /// the burst's layers is made once: the buffer (8.3 MB at 1920x1080,
    /// whose zeroed first touch took 40-65 ms of the main thread on the
    /// DE10-Nano each time, see [`layer_cache::KEEP`]) is the same block
    /// through the pauses and the bursts, and the frames are those of a
    /// full repaint.
    #[test]
    fn knulli_steps_after_pauses_make_the_cache_buffer_once() {
        let ((width, height), frame) = knulli_details(2);
        let mut backend = SoftwareBackend::new(width, height, Box::new(Probe::default()));
        // (a slow test machine must not outlast the time kept)
        backend.layers.keep = Some(std::time::Duration::from_hours(1));
        let mut prev = DisplayList::new();
        let mut show = |backend: &mut SoftwareBackend, game: usize, fade: u32| {
            let recorded = frame(game, fade);
            let mut list = frame(game, fade);
            list.drop_head(backend.hidden_head(&list));
            backend.render_list(&list, &prev, false);
            let want = rasterize(&recorded, width, height);
            assert!(
                backend.frame().eq(want.as_slice()),
                "game {game} fade {fade}"
            );
            prev = list;
        };
        for fade in FADE {
            show(&mut backend, 0, fade);
        }
        assert!(backend.layers.copies > 0);
        let buffer = backend.layers.ptr();
        let bytes = usize::try_from(width * height * 4).unwrap();
        assert_eq!(backend.layers.bytes(), bytes);
        for game in 1..6 {
            for _ in 0..PAUSE_FRAMES {
                show(&mut backend, game - 1, 255);
            }
            assert_eq!(backend.layers.bytes(), bytes);
            for fade in FADE {
                show(&mut backend, game, fade);
            }
            assert_eq!(backend.layers.ptr(), buffer, "step {game}");
        }
    }

    /// A frame the backend did not draw was shown (a half-size motion
    /// frame): the next frame, a popup appended to a list the frame does
    /// not hold, is repainted whole, not drawn over the stale pixels.
    #[test]
    fn a_frame_drawn_elsewhere_is_not_drawn_over() {
        let (w, h) = (48, 32);
        appended::TEST_MIN_PIXELS.set(Some(1));
        let bg = |c: u32| quad(None, [0.0, 0.0, 48.0, 32.0], [0.0; 4], c, w, h);
        let mut popup = quad(None, [10.0, 10.0, 40.0, 30.0], [0.0; 4], 0xFFFF_FF80, w, h);
        popup.bounds = random_bounds(&popup);
        let shown = DisplayList::from_cmds(&[bg(0x2040_60FF)]);
        let elsewhere = DisplayList::from_cmds(&[bg(0x6040_20FF)]);
        let next = DisplayList::from_cmds(&[bg(0x6040_20FF), popup]);
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        backend.render_list(&shown, &DisplayList::new(), false);
        // `elsewhere` shown without the backend drawing it
        backend.frame_is_prev = false;
        let over = backend.test_over;
        backend.render_list(&next, &elsewhere, false);
        assert!(backend.frame() == rasterize(&next, w, h).as_slice());
        assert_eq!(backend.test_over, over);
        assert!(backend.frame_is_prev);
        appended::TEST_MIN_PIXELS.set(None);
    }

    /// With MiSTer's video key in the view (its alpha in the frame's top
    /// byte), a popup opening and closing over it gives the frame (alpha
    /// included) a full repaint gives; a key changing its area repaints.
    #[test]
    fn appended_commands_keep_the_video_key_alpha() {
        let (w, h) = (48, 32);
        appended::TEST_MIN_PIXELS.set(Some(1));
        let bg = quad(None, [0.0, 0.0, 48.0, 32.0], [0.0; 4], 0x2040_60FF, w, h);
        let hole = |x: f32| {
            let mut q = quad(None, [x, 4.0, x + 20.0, 24.0], [0.0; 4], 0x0000_00FF, w, h);
            q.bounds = random_bounds(&q);
            q
        };
        let mut popup = quad(None, [10.0, 10.0, 40.0, 30.0], [0.0; 4], 0xFFFF_FF80, w, h);
        popup.bounds = random_bounds(&popup);
        let mut dim = quad(None, [0.0, 0.0, 48.0, 32.0], [0.0; 4], 0x0000_0060, w, h);
        dim.bounds = random_bounds(&dim);
        let keyed = |cmds: Vec<DrawCmd>| {
            let mut list = DisplayList::from_cmds(&cmds);
            list.video_key = Some(VideoKey {
                cmd: 1,
                white: 0xFFFF_FFFF,
            });
            list
        };
        let frames = [
            keyed(vec![bg.clone(), hole(4.0)]),
            keyed(vec![bg.clone(), hole(4.0), popup.clone()]),
            keyed(vec![bg.clone(), hole(4.0), popup.clone(), dim.clone()]),
            keyed(vec![bg.clone(), hole(4.0)]),
            keyed(vec![bg.clone(), hole(8.0), dim.clone()]),
            keyed(vec![bg.clone(), hole(8.0), dim.clone(), popup.clone()]),
            DisplayList::from_cmds(&[bg.clone(), hole(8.0), dim.clone(), popup.clone()]),
            keyed(vec![bg.clone(), hole(8.0), dim, popup]),
        ];
        let mut backend = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        let mut full = SoftwareBackend::new(w, h, Box::new(Probe::default()));
        let mut prev = DisplayList::new();
        for (i, list) in frames.into_iter().enumerate() {
            backend.render_list(&list, &prev, false);
            full.render_list(&list, &prev, true);
            assert!(backend.frame() == full.frame(), "frame {i}");
            prev = list;
        }
        assert!(backend.test_over > 0);
        appended::TEST_MIN_PIXELS.set(None);
    }

    /// Flat layers at 1920x1080, drawn one after the other and as runs
    /// (`flat`): knulli's system view (an opaque fill, a gradient color
    /// mask over the top half, a translucent color and a transparent one
    /// over the whole screen), and two translucent colors then four over
    /// an image (no opaque bottom). Then a menu opening over carbon's
    /// system view (scaled to 1920x1080): the dirty rectangle replayed
    /// against the menu drawn over the frame (`appended`).
    /// `BENCH_MODE=0` draws the layers one after the other only, `1` the
    /// runs only (for qemu-arm's instruction counts), unset both, timed;
    /// `BENCH_SCENE` (`knulli`, `two`, `four`, `columns`, `menu`) one scene
    /// only.
    #[test]
    #[ignore = "benchmark"]
    fn bench_flat_and_appended() {
        let (w, h) = (1920, 1080);
        let (fw, fh) = (w as f32, h as f32);
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let mode: Option<u32> = std::env::var("BENCH_MODE")
            .ok()
            .and_then(|v| v.parse().ok());
        let scene = std::env::var("BENCH_SCENE").ok();
        let wanted = |name: &str| scene.as_deref().is_none_or(|s| s == name);
        let white = Texture::new(TextureType::Rgba, true, false, 2, 2, Some(&[255; 16]));
        let full = [0.0, 0.0, fw, fh];
        let uv = [0.0, 0.0, 1.0, 1.0];
        let mut mask = quad(
            Some(&white),
            [0.0, 0.0, fw, fh / 2.0],
            uv,
            0x1020_40FF,
            w,
            h,
        );
        mask.verts[1].col = 0x1020_4000;
        mask.verts[3].col = 0x1020_4000;
        // a tiled background (32x32, opaque)
        let mut rng = Rng(7);
        let tile: Vec<u8> = (0..32 * 32)
            .flat_map(|_| {
                let [r, g, b, _] = rng.next().to_le_bytes();
                [r, g, b, 255]
            })
            .collect();
        let image = Texture::new(TextureType::Rgba, false, true, 32, 32, Some(&tile));
        let knulli = vec![
            quad(None, full, uv, 0x2233_44FF, w, h),
            mask,
            quad(None, full, uv, 0x0000_0060, w, h),
            quad(None, full, uv, 0xFFFF_FF00, w, h),
        ];
        let image_bg = quad(
            Some(&image),
            full,
            [0.0, 0.0, 60.0, 33.75],
            0xFFFF_FFFF,
            w,
            h,
        );
        let two = vec![
            image_bg.clone(),
            quad(None, full, uv, 0x0000_0060, w, h),
            quad(None, full, uv, 0x4080_C030, w, h),
        ];
        let four = vec![
            image_bg,
            quad(None, full, uv, 0x0000_0060, w, h),
            quad(None, full, uv, 0x4080_C030, w, h),
            quad(None, full, uv, 0x8080_8020, w, h),
            quad(None, full, uv, 0x1010_1050, w, h),
        ];
        let mut cols = Columns::default();
        let screen = Rect::new(0, 0, w, h);
        for (name, cmds) in [("knulli", knulli), ("two", two), ("four", four)] {
            if !wanted(name) {
                continue;
            }
            let list = DisplayList::from_cmds(&cmds);
            prepare_list(&list, screen);
            let mut frames = [
                vec![0xFF00_0000; (w * h) as usize],
                vec![0xFF00_0000; (w * h) as usize],
            ];
            let mut times = [0.0; 2];
            for (k, frame) in frames.iter_mut().enumerate() {
                if mode.is_some_and(|m| m != k as u32) {
                    continue;
                }
                let start = std::time::Instant::now();
                for _ in 0..n {
                    let t = &mut Target::new(frame, w);
                    if k == 0 {
                        // (the image's tiles are opaque: nothing to clear)
                        for (cmd, verts) in list.iter() {
                            draw(t, cmd.clip, cmd, verts, &mut cols);
                        }
                    } else {
                        repaint_all(t, &list, screen, &mut cols, Base::Draw, &mut []);
                    }
                }
                times[k] = start.elapsed().as_secs_f64() * 1000.0 / f64::from(n.max(1));
            }
            assert!(mode.is_some() || frames[0] == frames[1], "{name}");
            println!("{name}: layers {:.2} ms, runs {:.2} ms", times[0], times[1]);
        }
        // carbon-batocera's top bar: a 1280x720 image under a gradient from
        // left to right over 1920x174, `GL_LINEAR`, then nearest: the
        // general loop against the column tints (`gradient`)
        if wanted("columns") {
            let mut rng = Rng(11);
            let texels: Vec<u8> = (0..1280 * 720)
                .flat_map(|_| {
                    let [r, g, b, a] = rng.next().to_le_bytes();
                    [r, g, b, a | 0x80]
                })
                .collect();
            let image = Texture::new(TextureType::Rgba, true, false, 1280, 720, Some(&texels));
            for smooth in [true, false] {
                // (the top of the image, as the bar crops the background)
                let top = [0.0, 0.0, 1.0, 174.0 / 1080.0];
                let mut bar = quad(Some(&image), [0.0, 0.0, fw, 174.0], top, 0x0000_0020, w, h);
                bar.verts[2].col = 0x0000_00C0;
                bar.verts[3].col = 0x0000_00C0;
                bar.smooth = smooth;
                let list = DisplayList::from_cmds(&[bar]);
                prepare_list(&list, screen);
                let (cmd, verts) = list.iter().next().unwrap();
                let mut frames = [
                    vec![0xFF10_2030; (w * h) as usize],
                    vec![0xFF10_2030; (w * h) as usize],
                ];
                let mut times = [0.0; 2];
                for (k, frame) in frames.iter_mut().enumerate() {
                    if mode.is_some_and(|m| m != k as u32) {
                        continue;
                    }
                    let start = std::time::Instant::now();
                    for _ in 0..n {
                        let t = &mut Target::new(frame, w);
                        let cols = (k == 1).then_some(&mut cols);
                        draw_quads(t, cmd.clip, cmd, verts, cols);
                    }
                    times[k] = start.elapsed().as_secs_f64() * 1000.0 / f64::from(n.max(1));
                }
                assert!(mode.is_some() || frames[0] == frames[1]);
                println!(
                    "columns (smooth {smooth}): general {:.2} ms, column tints {:.2} ms",
                    times[0], times[1]
                );
            }
        }
        // the menu opening: carbon's system view, then a menu over it
        let scale = |cmds: &mut Vec<DrawCmd>| {
            for c in cmds.iter_mut() {
                for v in &mut c.verts {
                    v.pos *= 1.5;
                }
                c.clip = screen;
                c.bounds = random_bounds(c);
            }
        };
        let mut view: Vec<DrawCmd> = bench_scenes()[0]
            .1
            .iter()
            .map(|(c, v)| DrawCmd {
                kind: c.kind,
                verts: v.to_vec(),
                texture: c.texture.clone(),
                tex_version: c.tex_version,
                src: c.src,
                dst: c.dst,
                clip: c.clip,
                bounds: c.bounds,
                smooth: c.smooth,
            })
            .collect();
        scale(&mut view);
        let mut menu = view.clone();
        let mut boxed = quad(None, [420.0, 160.0, 1500.0, 920.0], uv, 0xEEEE_EEFF, w, h);
        boxed.bounds = random_bounds(&boxed);
        menu.push(boxed);
        for row in 0..8 {
            let y = 200.0 + 80.0 * row as f32;
            let mut r = quad(None, [460.0, y, 1460.0, y + 60.0], uv, 0x8080_8040, w, h);
            r.bounds = random_bounds(&r);
            menu.push(r);
        }
        let (view, menu) = (DisplayList::from_cmds(&view), DisplayList::from_cmds(&menu));
        let mut times = [0.0; 2];
        for (k, time) in times.iter_mut().enumerate() {
            if mode.is_some_and(|m| m != k as u32) || !wanted("menu") {
                continue;
            }
            struct Null;
            impl Surface for Null {
                fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
            }
            let mut backend = SoftwareBackend::new(w, h, Box::new(Null));
            backend.test_bands = Some((band_rows(w), u64::MAX));
            backend.render_list(&view, &DisplayList::new(), true);
            let saved = backend.frame.clone();
            let mut elapsed = std::time::Duration::ZERO;
            for _ in 0..n {
                backend.frame.copy_from_slice(&saved);
                let start = std::time::Instant::now();
                if k == 0 {
                    // the dirty rectangle replayed: the frame before
                    // `appended`
                    let mut dirty = DirtyRects::default();
                    diff_rects(&view, &menu, screen, &mut dirty);
                    for &r in dirty.rects() {
                        prepare_list(&menu, r);
                        repaint_all(
                            &mut Target::new(&mut backend.frame, w),
                            &menu,
                            r,
                            &mut backend.cols,
                            Base::Draw,
                            &mut [],
                        );
                    }
                } else {
                    backend.render_list(&menu, &view, false);
                }
                elapsed += start.elapsed();
            }
            *time = elapsed.as_secs_f64() * 1000.0 / f64::from(n.max(1));
        }
        println!(
            "menu opening: replayed {:.2} ms, drawn over the frame {:.2} ms",
            times[0], times[1]
        );
    }
}

/// The draw path allocates nothing per frame. The `perf-stats` feature's
/// allocator counts every thread's allocations: run alone, as `cargo test
/// --lib --features perf-stats -- --ignored --exact
/// core::renderer::software::allocations::animated_frames_allocate_nothing`.
#[cfg(all(test, feature = "perf-stats"))]
mod allocations {
    use super::*;
    use crate::core::math::{Transform, Vec2i, Vec3};
    use crate::core::renderer::{self, Geometry};

    struct Null;
    impl Surface for Null {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
    }

    /// Frames of the benchmark scenes recorded through the renderer and
    /// drawn by the software backend, the game grid on top moving (the
    /// scenes under its opaque background are hidden, the head dropped
    /// when it covers the screen) and a box appended over them every
    /// third frame: no allocation once warm.
    #[test]
    #[ignore = "process-wide counters: run alone"]
    fn animated_frames_allocate_nothing() {
        let (w, h) = (1280, 720);
        let geometry = Geometry {
            window_width: w,
            window_height: h,
            screen_width: w,
            screen_height: h,
            ..Geometry::default()
        };
        renderer::init(
            geometry,
            Box::new(SoftwareBackend::new(w, h, Box::new(Null))),
        );
        let scenes = super::tests::bench_scenes();
        let frame = |i: u32| {
            for (k, (_, list)) in scenes.iter().enumerate() {
                let mut trans = Transform::IDENTITY;
                if k == scenes.len() - 1 {
                    trans.translate(Vec3::new((i % 7) as f32, 0.0, 0.0));
                }
                renderer::set_matrix(&trans);
                for (cmd, verts) in list.iter() {
                    renderer::push_clip_rect(
                        Vec2i::new(cmd.clip.x, cmd.clip.y),
                        Vec2i::new(cmd.clip.w, cmd.clip.h),
                    );
                    renderer::bind_texture(cmd.texture.as_ref());
                    renderer::draw_triangle_strips_ex(verts, cmd.src, cmd.dst);
                    renderer::pop_clip_rect();
                }
            }
            if i.is_multiple_of(3) {
                renderer::draw_rect(100.0, 100.0, 400.0, 300.0, 0x2040_60C0, 0x2040_60C0);
            }
            renderer::swap_buffers();
        };
        for i in 0..20 {
            frame(i);
        }
        wait_helpers_started();
        let before = crate::core::perf_stats::heap().0;
        for i in 20..80 {
            frame(i);
        }
        assert_eq!(crate::core::perf_stats::heap().0, before);
    }

    /// Half-size motion frames (MiSTer's menu core) of two still
    /// full-screen overlays and an image over a moving background, their
    /// half-size copies (`motion_mips`) read: no allocation once warm.
    #[test]
    #[ignore = "process-wide counters: run alone"]
    fn half_size_frames_allocate_nothing() {
        use crate::core::renderer::{Texture, TextureRef};
        struct Half;
        impl Surface for Half {
            fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
            fn half_frames(&self) -> bool {
                true
            }
            fn present_half(
                &mut self,
                _: &[u32],
                _: i32,
                _: i32,
                _: &[Rect],
                _: HalfPlace,
            ) -> bool {
                true
            }
        }
        let _lock = crate::core::test_lock::lock();
        let (w, h) = (640, 360);
        let texture = |seed: u32, tw: u32, th: u32| {
            let data: Vec<u8> = (0..tw * th * 4)
                .map(|i| (i.wrapping_mul(seed) >> 3) as u8)
                .collect();
            Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data))
        };
        let (a, b, c) = (
            texture(7, 640, 360),
            texture(13, 640, 360),
            texture(5, 300, 200),
        );
        let screen = Rect::new(0, 0, w, h);
        let image = |t: &TextureRef, x: f32, y: f32| {
            let (x1, y1) = (x + t.width() as f32, y + t.height() as f32);
            let v = |px: f32, py: f32, u: f32, tv: f32| {
                Vertex::new(Vec2::new(px, py), Vec2::new(u, tv), 0xFFFF_FFFF)
            };
            DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: vec![
                    v(x, y, 0.0, 1.0),
                    v(x, y1, 0.0, 0.0),
                    v(x1, y, 1.0, 1.0),
                    v(x1, y1, 1.0, 0.0),
                ],
                tex_version: t.version(),
                texture: Some(t.clone()),
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: screen,
                bounds: screen,
                smooth: false,
            }
        };
        let lists: Vec<DisplayList> = (0..8u32)
            .map(|i| {
                let mut back = image(&c, 0.0, 0.0);
                for v in &mut back.verts {
                    v.pos = Vec2::new(v.pos.x * 640.0 / 300.0, v.pos.y * 360.0 / 200.0);
                    v.col = 0xFFFF_FF00 | (0x80 + i * 9);
                }
                DisplayList::from_cmds(&[
                    back,
                    image(&a, 0.0, 0.0),
                    image(&b, 0.0, 0.0),
                    image(&c, 171.0, 64.0),
                ])
            })
            .collect();
        let mut backend = SoftwareBackend::new(w, h, Box::new(Half));
        let frame = |backend: &mut SoftwareBackend, i: usize| {
            backend.render_list(&lists[i % 8], &lists[(i + 7) % 8], false);
        };
        for i in 0..10 {
            frame(&mut backend, i);
        }
        wait_helpers_started();
        let before = crate::core::perf_stats::heap().0;
        for i in 10..40 {
            frame(&mut backend, i);
        }
        assert_eq!(crate::core::perf_stats::heap().0, before);
        assert_eq!(backend.half_frames_shown(), (39, true));
        // the images take the motion's half-size copies (`motion_mips`):
        // built by the first frames, read by the next ones
        assert!(super::motion_mips::held() > 0);
        // the quality ladder's rungs (Q2 at the full size, Q1 halved along
        // the columns), an image moving: its flags and the larger buffer
        // made by the first frames, nothing after
        let moving: Vec<DisplayList> = (0..8u16)
            .map(|i| {
                let mut cmds = lists[usize::from(i)].to_draw_cmds();
                for v in &mut cmds[3].verts {
                    v.pos.x += f32::from(i) * 3.0;
                }
                DisplayList::from_cmds(&cmds)
            })
            .collect();
        let frame = |backend: &mut SoftwareBackend, i: usize| {
            backend.render_list(&moving[i % 8], &moving[(i + 7) % 8], false);
        };
        for rung in [ladder::Rung::Nearest, ladder::Rung::Axis] {
            backend.motion.quality.ladder.force(Some(rung));
            for i in 0..10 {
                frame(&mut backend, i);
            }
            wait_helpers_started();
            let before = crate::core::perf_stats::heap().0;
            for i in 10..40 {
                frame(&mut backend, i);
            }
            assert_eq!(crate::core::perf_stats::heap().0, before, "{rung:?}");
            assert!(backend.motion.quality.moving.contains(&true));
        }
    }
}
