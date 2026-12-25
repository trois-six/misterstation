//! The kept 2x2 box averages of a half-size frame's still images
//! (MiSTerStation, not in ES; the half-size motion frames, see
//! [`super::half`]).
//!
//! A half-size frame draws an image shown at its 1080p size on whole
//! pixels with the 2x2 box filter ([`super::box_filter`]): every half-size
//! pixel reads four texels and averages them, then is tinted and blended.
//! Hypermax-Plus-PixN's system view moves forever (its wallpaper scales)
//! and has two still full-screen overlays of 1920x1080 texels with alpha:
//! every half-size frame reads their 8 MB each again for the same averages.
//! This cache keeps them: for each texture drawn so in two half-size frames
//! in a row, the averages of the texel pairs it samples, a quarter of its
//! texels (2 MB for a 1920x1080 image); later frames read them in place of
//! the texels, a quarter of the reads and none of the filter's arithmetic.
//!
//! **Same pixels.** The averages are in texture space: average (`i`, `j`)
//! of a texture is the box filter's value of the texel columns `ox + 2i`,
//! `ox + 2i + 1` and rows `oy + 2j`, `oy + 2j + 1` (the expression of the
//! box filter's runs at the weight 128, `average(average(a, b),
//! average(c, d))`), where
//! `ox` and `oy` are the parity of the pairs the image samples (odd behind
//! a Sinden border, whose inside starts at an odd pixel). They depend only
//! on the texels: the texture (by `Texture::id`, which no other texture
//! of the process has, an address being reused once a texture is dropped),
//! its version, and the level sampled (its size). The box filter reads
//! them for the runs of a pixel row whose texels they cover (a row at the
//! weight 128 whose pair of texel rows has the parity, a run of pairs of
//! the parity inside the kept window) and filters the rest from the
//! texels, then tints and blends the row as without the cache: the same
//! pixels bit for bit, wherever the image is drawn, clipped or cut by a
//! band or a dirty rectangle.
//!
//! **Only still images, only what repeats.** Before a half-size frame's
//! bands, [`BoxCache::frame`] walks its list: each quad the box filter
//! takes that draws at least [`MIN_PIXELS`] gives the texels it samples
//! there (the window, its parity). A texture with the same window as in
//! the previous half-size frame is kept: its averages are computed then
//! (on the main thread, before the bands: the bands and the helper thread
//! only read them, without a lock), and read by that frame and the next
//! ones. An image that moves or changes samples another window, a texture
//! updated has another version: nothing kept, drawn from the texels. One
//! window per texture (the first quad's, when one texture is drawn twice).
//!
//! **Bounded and free when unused.** At most [`CAP_BYTES`] of averages
//! and [`MAX_KEPT`] textures, a fixed cap (not counted under `MaxVRAM`:
//! like the half-size buffer, it lives only while the screen moves; the
//! texture manager would unload textures for it). A texture's averages
//! not used for [`KEEP_FRAMES`] half-size frames are freed, and all of
//! them with the half-size buffer, after `layer_cache::IDLE_FRAMES`
//! frames at the full size. Nothing is allocated before a texture repeats,
//! and nothing on the frames after it is kept.

use super::box_filter::{NEAR_HALF, average};
use super::{
    Blend, DisplayList, Primitive, Quad, Rect, Sampler, TextureType, box_texels, is_rect, with_quad,
};

/// Bytes of averages kept at most: three full-screen images of a 1080p
/// screen (each 960x540 averages, 2 MB). Hypermax-Plus-PixN's system view
/// keeps its two overlays and its console picture: 4.27 MB.
pub(super) const CAP_BYTES: usize = 3 * 1920 * 1080;

/// Textures kept at most.
const MAX_KEPT: usize = 16;

/// Quads drawing fewer half-size pixels are not kept (64x64: a 128x128
/// image at 1080p): their box filter costs less than 25 K instructions a
/// frame, near what looking them up costs.
pub(super) const MIN_PIXELS: i64 = 64 * 64;

/// [`MIN_PIXELS`] as the area of a quad's vertices: a quad of a smaller
/// area is not set up (at most a row and a column more of pixels than
/// its area: such a quad near the minimum is simply not kept).
#[allow(clippy::cast_precision_loss, reason = "a small integer")]
const MIN_AREA: f32 = MIN_PIXELS as f32 - 0.5;

/// Half-size frames a texture's averages may go unused before they are
/// freed.
const KEEP_FRAMES: u64 = 4;

/// Windows remembered per frame.
const SEEN: usize = 64;

/// The texels of a texture a quad samples by pairs (see the module
/// documentation): averages `[i0, i1)` x `[j0, j1)` of the parity `ox`,
/// `oy`, of the texture `tex` (its id and version) at the level of
/// `level` texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    tex: (u64, u32),
    level: [i32; 2],
    ox: u32,
    oy: u32,
    i0: u32,
    i1: u32,
    j0: u32,
    j1: u32,
}

impl Window {
    /// The window of the quad `quad`, drawn by the box filter from `sm`
    /// (the texture `tex`), when it draws at least [`MIN_PIXELS`] and its
    /// first and last columns and rows sample pairs of texels on texel
    /// corners: the parity of its first pair of columns and of rows, the
    /// averages the pairs of that parity between its ends cover (the
    /// whole texture's when it is tiled). Taken from the quad's ends, not
    /// from every column: a window that does not cover a run only leaves
    /// it to the texels (the box filter checks each run and row).
    fn of(quad: &Quad, sm: &Sampler<'_>, tex: (u64, u32)) -> Option<Self> {
        let pixels = i64::from(quad.px1 - quad.px0) * i64::from(quad.py1 - quad.py0);
        if pixels < MIN_PIXELS {
            return None;
        }
        let column = |px: i32| sm.taps(quad.u_linear(px), sm.w);
        let row = |py: i32| sm.taps(quad.v_linear(py), sm.h);
        let (ox, i0, i1) = pairs(quad.px0, quad.px1 - 1, column, sm.w, sm.repeat)?;
        let (oy, j0, j1) = pairs(quad.py0, quad.py1 - 1, row, sm.h, sm.repeat)?;
        Some(Self {
            tex,
            level: [sm.w, sm.h],
            ox,
            oy,
            i0,
            i1,
            j0,
            j1,
        })
    }

    fn width(&self) -> usize {
        (self.i1 - self.i0) as usize
    }

    fn bytes(&self) -> usize {
        self.width() * (self.j1 - self.j0) as usize * 4
    }

    fn hash(&self) -> u64 {
        let words = [
            self.tex.0,
            u64::from(self.tex.1),
            u64::from(self.level[0].cast_unsigned()),
            u64::from(self.level[1].cast_unsigned()),
            u64::from(self.ox | self.oy << 1),
            u64::from(self.i0) | u64::from(self.i1) << 32,
            u64::from(self.j0) | u64::from(self.j1) << 32,
        ];
        words.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &w| {
            (h ^ w).wrapping_mul(0x0100_0000_01B3)
        })
    }
}

/// The pairs of texels the columns (or rows) `first..=last` of a quad
/// sample (`taps`: each one's taps, of a level `n` texels wide, `repeat`:
/// tiled): the parity of the pair at the `first` end and the averages
/// `[i0, i1)` of that parity between the two ends (all of the level's,
/// tiled), when both ends are on texel corners. An end clamped to the
/// texture's edge (one texel twice) takes the column next to it.
fn pairs(
    first: i32,
    last: i32,
    taps: impl Fn(i32) -> (u32, u32, u32),
    n: i32,
    repeat: bool,
) -> Option<(u32, u32, u32)> {
    let end = |p: i32, step: i32| {
        [p, p + step]
            .into_iter()
            .filter(|q| (first..=last).contains(q))
            .map(&taps)
            .find(|&(a, b, _)| b == a + 1)
            .filter(|&(_, _, weight)| NEAR_HALF.contains(&weight))
            .map(|(a, _, _)| a)
    };
    let (lo, hi) = (end(first, 1)?, end(last, -1)?);
    let parity = lo & 1;
    let (mut a, mut b) = if repeat {
        (0, n.cast_unsigned().checked_sub(2)?)
    } else {
        (lo.min(hi), lo.max(hi))
    };
    // (the first and last pair of the parity)
    if a & 1 != parity {
        a += 1;
    }
    if b & 1 != parity {
        b = b.checked_sub(1)?;
    }
    (a <= b).then_some((parity, a >> 1, (b >> 1) + 1))
}

/// Averages in a row that are looked at together for [`Averages::clear`]:
/// a transparent span shorter than this is blended as the rest (the NEON
/// loops take eight pixels at a time).
const CLEAR_GROUP: usize = 8;

/// The kept averages of a texture (see the module documentation).
pub(super) struct Averages {
    window: Window,
    /// The last half-size frame that drew it.
    last: u64,
    /// Average (`i`, `j`) at `(j - j0) * width + i - i0`, `0xAARRGGBB`.
    px: Vec<u32>,
    /// The spans of whole [`CLEAR_GROUP`]s of transparent averages (alpha
    /// 0) of each row, `[start, end)` from the row's first average: those
    /// of row `j` are `clear[clear_rows[j - j0]..clear_rows[j - j0 + 1]]`.
    /// A transparent source blended source-over leaves the pixel as it is
    /// (`over_span` skips it), whatever the tint (`mul255(0, k)` is 0): the
    /// box filter does not read nor blend them (`backfade.png`'s
    /// transparent middle under carbon-batocera's carousel). At most one
    /// span per two groups and a row index: an eighth of the averages'
    /// bytes, beside [`CAP_BYTES`].
    clear: Vec<[u32; 2]>,
    clear_rows: Vec<u32>,
    /// Tests: the pixel rows of the box filter that read them.
    #[cfg(test)]
    reads: std::sync::atomic::AtomicU64,
}

impl Averages {
    /// The averages of the texel rows `y0` and `y0 + 1`, if kept.
    #[inline]
    pub(super) fn row(&self, y0: u32) -> Option<AveragesRow<'_>> {
        let w = &self.window;
        let j = y0 >> 1;
        if y0 & 1 != w.oy || j < w.j0 || j >= w.j1 {
            return None;
        }
        #[cfg(test)]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let width = w.width();
        let r = (j - w.j0) as usize;
        let clear = &self.clear[self.clear_rows[r] as usize..self.clear_rows[r + 1] as usize];
        Some(AveragesRow {
            px: &self.px[r * width..][..width],
            clear,
            ox: w.ox,
            i0: w.i0,
        })
    }
}

/// The averages of a pair of texel rows ([`Averages::row`]).
#[derive(Clone, Copy)]
pub(super) struct AveragesRow<'a> {
    px: &'a [u32],
    /// The row's transparent spans ([`Averages::clear`]).
    clear: &'a [[u32; 2]],
    ox: u32,
    i0: u32,
}

impl<'a> AveragesRow<'a> {
    /// The averages of the `n` pairs of texels from the texel column `a`
    /// on (`a`, `a + 1`, then `a + 2`, `a + 3`...), if kept.
    #[inline]
    pub(super) fn get(&self, a: u32, n: usize) -> Option<&'a [u32]> {
        let i = a >> 1;
        if a & 1 != self.ox || i < self.i0 {
            return None;
        }
        self.px
            .get((i - self.i0) as usize..)
            .and_then(|px| px.get(..n))
    }

    /// The parts of [`get`](Self::get)`(a, n)` (positions in it, in order)
    /// that are not transparent ([`Averages::clear`]): what a source-over
    /// blend of them changes.
    pub(super) fn drawn(&self, a: u32, n: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        let first = ((a >> 1) - self.i0) as usize;
        let end = first + n;
        let mut at = first;
        let mut clear = self
            .clear
            .iter()
            .map(|&[from, to]| (from as usize, to as usize))
            .skip_while(move |&(_, to)| to <= first)
            .take_while(move |&(from, _)| from < end)
            .fuse();
        std::iter::from_fn(move || {
            while at < end {
                let (start, stop) = clear.next().unwrap_or((end, end));
                let (from, to) = (at, start.clamp(at, end));
                at = stop.clamp(at, end).max(to);
                if to > from {
                    return Some(from - first..to - first);
                }
            }
            None
        })
    }
}

/// Window hashes of a frame (on the stack: nothing allocated before a
/// texture repeats).
struct Seen {
    hashes: [u64; SEEN],
    len: usize,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            hashes: [0; SEEN],
            len: 0,
        }
    }
}

impl Seen {
    fn contains(&self, h: u64) -> bool {
        self.hashes[..self.len].contains(&h)
    }

    fn insert(&mut self, h: u64) {
        if self.len < SEEN && !self.contains(h) {
            self.hashes[self.len] = h;
            self.len += 1;
        }
    }
}

/// The kept averages of the half-size frames; see the module
/// documentation.
#[derive(Default)]
pub(super) struct BoxCache {
    kept: Vec<Averages>,
    /// Bytes of `kept`'s averages.
    bytes: usize,
    /// Half-size frames drawn ([`frame`](Self::frame)).
    frame: u64,
    /// The windows this frame drew without finding them kept, and the
    /// frame before's.
    seen: Seen,
    seen_before: Seen,
    /// Tests: averages computed; every image drawn from the texels.
    #[cfg(test)]
    fills: u64,
    /// Tests: the pixel rows read from averages since freed.
    #[cfg(test)]
    retired: u64,
    #[cfg(test)]
    off: bool,
}

impl BoxCache {
    /// A half-size frame is drawn: the list `list` (halved) over the
    /// rectangles `rects` of the half-size `screen`. Called after the
    /// prepare pass and before the bands, on the main thread: keeps the
    /// averages of the textures whose window repeats (computed here), and
    /// frees those no longer used.
    pub(super) fn frame(&mut self, list: &DisplayList, rects: &[Rect], screen: Rect) {
        self.frame += 1;
        std::mem::swap(&mut self.seen, &mut self.seen_before);
        self.seen.len = 0;
        #[cfg(test)]
        if self.off {
            return;
        }
        for (cmd, v) in list.iter() {
            let Some(tex) = &cmd.texture else {
                continue;
            };
            // (what the box filter never takes, before any set-up: font
            // atlases' glyphs, other blends)
            if cmd.kind != Primitive::TriangleStrip
                || tex.kind() != TextureType::Rgba
                || (cmd.src, cmd.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
                || !rects.iter().any(|r| !r.intersect(&cmd.bounds).is_empty())
            {
                continue;
            }
            let clip = cmd.clip.intersect(&screen);
            if clip.is_empty() {
                continue;
            }
            let id = (tex.id(), tex.version());
            // the quads of the strip, as `draw_quads` takes them
            let mut i = 0;
            while i + 3 < v.len() {
                let q = &v[i..i + 4];
                if !is_rect(q) {
                    i += 1;
                    continue;
                }
                i += 2;
                // (one color, and at least `MIN_PIXELS` before the clip)
                let size = (q[2].pos.x - q[0].pos.x) * (q[1].pos.y - q[0].pos.y);
                if q.iter().any(|c| c.col != q[0].col) || size.abs() < MIN_AREA {
                    continue;
                }
                with_quad(clip, cmd, q, false, true, |quad, sm| {
                    let Some(sm) = sm else {
                        return;
                    };
                    let Some(texels) = box_texels(cmd, quad, sm, false) else {
                        return;
                    };
                    if let Some(window) = Window::of(quad, sm, id) {
                        self.consider(window, sm, texels);
                    }
                });
            }
        }
        // (averages unused for a while are freed)
        let frame = self.frame;
        let before = self.kept.len();
        self.retain(|k| k.last + KEEP_FRAMES >= frame);
        if self.kept.len() != before && self.kept.is_empty() {
            self.kept = Vec::new();
        }
    }

    /// A quad of this frame samples `window` of the texels `texels` (the
    /// level `sm`).
    fn consider(&mut self, window: Window, sm: &Sampler<'_>, texels: &[u32]) {
        let frame = self.frame;
        if let Some(k) = self.kept.iter_mut().find(|k| k.window == window) {
            k.last = frame;
            return;
        }
        // one window per texture and frame (and the next image drawn from
        // a texture kept by an earlier one reads what it covers)
        if self
            .kept
            .iter()
            .any(|k| k.window.tex == window.tex && k.last == frame)
        {
            return;
        }
        let hash = window.hash();
        if !self.seen_before.contains(hash) {
            self.seen.insert(hash);
            return;
        }
        // drawn the frame before: kept from now on, in the place of the
        // texture's other window, if there is room
        if let Some(i) = self
            .kept
            .iter()
            .position(|k| k.window.tex.0 == window.tex.0)
        {
            let tex = self.kept[i].window.tex.0;
            self.retain(|k| k.window.tex.0 != tex);
        }
        let need = window.bytes();
        if self.bytes + need > CAP_BYTES || self.kept.len() >= MAX_KEPT {
            // (the averages not drawn this frame or the one before go first)
            self.retain(|k| k.last + 1 >= frame);
            if self.bytes + need > CAP_BYTES || self.kept.len() >= MAX_KEPT {
                self.seen.insert(hash);
                return;
            }
        }
        let mut px = Vec::with_capacity(need / 4);
        fill(&mut px, &window, sm, texels);
        let (clear, clear_rows) = clear_spans(&px, window.width());
        self.bytes += px.len() * 4;
        #[cfg(test)]
        {
            self.fills += 1;
        }
        self.kept.push(Averages {
            window,
            last: frame,
            px,
            clear,
            clear_rows,
            #[cfg(test)]
            reads: std::sync::atomic::AtomicU64::new(0),
        });
    }

    /// Keeps the averages `keep` says (the others freed).
    fn retain(&mut self, mut keep: impl FnMut(&Averages) -> bool) {
        #[cfg(test)]
        let mut retired = 0;
        self.kept.retain(|k| {
            let kept = keep(k);
            #[cfg(test)]
            if !kept {
                retired += k.reads.load(std::sync::atomic::Ordering::Relaxed);
            }
            kept
        });
        #[cfg(test)]
        {
            self.retired += retired;
        }
        self.bytes = self.kept.iter().map(|k| k.px.len() * 4).sum();
    }

    /// The averages kept of the texture `tex` (its id and version) at the
    /// level of `level` texels.
    #[inline]
    pub(super) fn find(&self, tex: (u64, u32), level: [i32; 2]) -> Option<&Averages> {
        self.kept
            .iter()
            .find(|k| k.window.tex == tex && k.window.level == level)
    }

    /// Frees every average kept (the motion ended).
    pub(super) fn free(&mut self) {
        self.retain(|_| false);
        self.kept = Vec::new();
        self.seen.len = 0;
        self.seen_before.len = 0;
    }

    /// Tests: bytes kept, textures kept, averages computed, pixel rows
    /// read from them.
    #[cfg(test)]
    pub(super) fn stats(&self) -> (usize, usize, u64, u64) {
        let reads = self
            .kept
            .iter()
            .map(|k| k.reads.load(std::sync::atomic::Ordering::Relaxed))
            .sum::<u64>();
        (
            self.bytes,
            self.kept.len(),
            self.fills,
            reads + self.retired,
        )
    }

    /// Tests: every image drawn from the texels.
    #[cfg(test)]
    pub(super) fn switch_off(&mut self) {
        self.off = true;
    }
}

/// The averages of `window` from the texels `texels` of the level `sm`,
/// row after row, into `px` (empty, with the room for them).
fn fill(px: &mut Vec<u32>, window: &Window, sm: &Sampler<'_>, texels: &[u32]) {
    let tw = sm.w.unsigned_abs() as usize;
    let (first, len) = ((window.ox + 2 * window.i0) as usize, 2 * window.width());
    for j in window.j0..window.j1 {
        let y = (window.oy + 2 * j) as usize;
        let r0 = texels[y * tw..][first..first + len].as_chunks::<2>().0;
        let r1 = texels[(y + 1) * tw..][first..first + len]
            .as_chunks::<2>()
            .0;
        px.extend(
            r0.iter()
                .zip(r1)
                .map(|(&[a, b], &[c, d])| average(average(a, b), average(c, d))),
        );
    }
}

/// The transparent spans of the rows of `width` averages `px`
/// ([`Averages::clear`]): whole [`CLEAR_GROUP`]s from each row's start
/// (and the row's last, shorter group), merged; with each row's first
/// span's index.
fn clear_spans(px: &[u32], width: usize) -> (Vec<[u32; 2]>, Vec<u32>) {
    // (a row's averages and its spans: a few thousand at most)
    let index = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut clear = Vec::new();
    let mut rows = Vec::with_capacity(px.len() / width.max(1) + 1);
    for row in px.chunks_exact(width.max(1)) {
        rows.push(index(clear.len()));
        let mut open: Option<u32> = None;
        for (g, group) in row.chunks(CLEAR_GROUP).enumerate() {
            let start = index(g * CLEAR_GROUP);
            if group.iter().all(|&t| t >> 24 == 0) {
                open.get_or_insert(start);
            } else if let Some(s) = open.take() {
                clear.push([s, start]);
            }
        }
        if let Some(s) = open {
            clear.push([s, index(row.len())]);
        }
    }
    rows.push(index(clear.len()));
    clear.shrink_to_fit();
    (clear, rows)
}

#[cfg(test)]
mod tests;
