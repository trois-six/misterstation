//! Two large pictures under the UI, composed by the menu core's background
//! layer and its twin, layer 2 (ABI 1.7; step 2 of
//! `docs/research/mister-fpga-background-layer.md`): a cross-fade (the
//! outgoing picture fading out, the incoming one over it fading or sliding
//! in) or a slide (two pictures side by side), which the software renderer
//! finds in the display list whatever the theme or view (its `background`
//! module), shown while a half-size motion goes on, from pictures uploaded
//! **ahead, while the screen rests**: a motion only changes the table.
//!
//! * **The pictures** lie in the cores' DDR3 (free while the menu core
//!   runs, cleared at its load), [`SLOTS`] slots of [`SLOT_BYTES`] from
//!   [`PICTURES_ADDR`], after the camera pages and the sprites: XRGB8888,
//!   rows top first, tinted as the renderer modulates a texel. A picture is
//!   named by its file ([`crate::core::renderer::picture_source`] of its
//!   path), its decoded size, its row order and its tint: a texture made
//!   from that file's decode unchanged carries the same name
//!   ([`crate::core::renderer::Texture::source`]).
//! * **Which**: a view names, when it settles, the pictures its next steps
//!   would draw where its large picture is ([`name_pictures`]: Batocera's
//!   system view, the systems around the selected one); nothing is
//!   uploaded until a frame at rest draws one of them as its bottom image
//!   ([`picture_at_rest`]): the frames confirm the pattern, the view's name
//!   does not.
//! * **When**: a thread of its own (`picture-upload`, nice 19, gone with
//!   its list) reads and decodes each file as the texture loader does,
//!   and writes it into a slot through a mapping of that slot alone
//!   (uncached `/dev/mem`), one picture at a time. The next list the view
//!   names (an empty one when the cursor moves) cancels it: the picture
//!   being written is dropped, the next rest goes on from what is missing.
//!   No upload starts during a motion.
//! * **Shown** ([`show_pair`]): both pictures in slots, a core of ABI 1.7
//!   whose clear of its DDR3 ended, the video layer's conditions (two UI
//!   pages, no video, a framebuffer keeping the alpha), and the pair under
//!   [`PORT_BUDGET`] bytes a line of the core's second port. The table at
//!   the end of the frame shows the lower picture in the background layer
//!   and the upper one in layer 2, the UI premultiplied.
//!
//! Nothing is mapped, read, decoded or started before a frame at rest
//! confirms a named picture on a core of ABI 1.7; without the core, one
//! thread-local read per call.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use super::abi::{self, Descriptor, RgbFormat, RgbLayer};
use super::video::{PictureInfo, Placement, PlaneLayout, Window, video_layer};
use super::{Compositor, State, current, lock};
use crate::core::renderer::{BackgroundQuad, TextureRef, picture_source};
use crate::core::sys::mmap::DeviceMap;

/// Where the pictures lie: after the camera pages (`0x24000000` -
/// `0x27FFFFFF`) and the sprites (`0x28000000` - `0x2900FFFF`).
pub(super) const PICTURES_ADDR: u32 = 0x2A00_0000;
/// The slots (192 MiB of the cores' 448 MiB, to `0x35FFFFFF`).
pub(super) const SLOTS: usize = 24;
/// A slot: a 1920x1080 XRGB8888 picture fits (8,294,400 bytes).
pub(super) const SLOT_BYTES: u32 = 0x0080_0000;
/// The most pictures a view names: all but one slot (the pair on screen
/// is never overwritten).
pub const MAX_PICTURES: usize = SLOTS - 1;
/// The most bytes a pair may read a 1080p line on average from the core's
/// second port (80 % of its 12,630).
const PORT_BUDGET: f64 = 10_100.0;
/// Frames at rest in a row, drawn after the pictures were named, drawing a
/// named picture as their bottom image before the uploads start (a still
/// screen draws no frame: the one that ends the motion is enough).
const REST_FRAMES: u32 = 1;
/// How long the screen must have been still (no frame of a motion) before
/// the upload thread reads or writes: it waits while the view moves, so
/// that its decodes and writes never take the motion's CPU or memory time.
const QUIET_MS: u64 = 400;
/// How long it waits for a still screen before it gives its list up.
const QUIET_GIVE_UP_MS: u64 = 5_000;
/// While it waits, how often it looks.
const QUIET_STEP: std::time::Duration = std::time::Duration::from_millis(50);

/// The last frame of a motion, in milliseconds from [`epoch`]
/// ([`picture_motion`]).
/// The process's own clock origin for [`Compositor::last_motion_ms`].
fn epoch() -> std::time::Instant {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(std::time::Instant::now)
}

fn now_ms() -> u64 {
    u64::try_from(epoch().elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A frame of a motion was drawn (the renderer, each such frame): the
/// upload thread waits until the screen has been still [`QUIET_MS`]. One
/// atomic store.
pub fn picture_motion() {
    super::with_current(|c| c.last_motion_ms.store(now_ms(), Ordering::Release));
}

/// The upload thread waits until the screen has been still [`QUIET_MS`]
/// (or until `cancel`): false when cancelled.
fn wait_quiet(comp: &Compositor, cancel: &AtomicBool) -> bool {
    let start = now_ms();
    loop {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let now = now_ms();
        if now.saturating_sub(comp.last_motion_ms.load(Ordering::Acquire)) >= QUIET_MS {
            return true;
        }
        // a screen that moves for good (a wallpaper animated forever): the
        // thread ends, as cancelled (the next list the view names tries
        // again)
        if now.saturating_sub(start) >= QUIET_GIVE_UP_MS {
            cancel.store(true, Ordering::Release);
            return false;
        }
        std::thread::sleep(QUIET_STEP);
    }
}

/// The widest picture an RGB layer reads.
const MAX_WIDTH: u32 = 2040;

const _: () = assert!(PICTURES_ADDR as u64 + SLOTS as u64 * SLOT_BYTES as u64 <= 0x4000_0000);

/// A picture a view's next step would draw where its large picture is:
/// its file, the tint its quad modulates it with (`0xRRGGBB`), and whether
/// its texels' rows are stored bottom first (an image's: ES flips them at
/// load).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureHint {
    pub path: String,
    pub tint: u32,
    pub flipped: bool,
}

/// A picture in a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    source: u64,
    width: u32,
    height: u32,
    flipped: bool,
    tint: u32,
}

impl Key {
    /// What a hint names (the size comes with the decode).
    fn names(&self, n: &Named) -> bool {
        (self.source, self.tint, self.flipped) == (n.source, n.tint, n.flipped)
    }
}

/// A hint by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Named {
    source: u64,
    tint: u32,
    flipped: bool,
}

impl Named {
    fn of(h: &PictureHint) -> Self {
        Self {
            source: picture_source(&h.path),
            tint: h.tint & 0xFF_FFFF,
            flipped: h.flipped,
        }
    }
}

/// A picture to upload into a slot.
struct Job {
    path: String,
    named: Named,
    slot: usize,
}

/// What the upload thread reports: each slot written, its picture's name,
/// and the picture made (`None`: not made).
type Reports = Arc<Mutex<Vec<(usize, Named, Option<Key>)>>>;

/// The upload thread: what it reports (each slot written, with its
/// picture, or `None`: not made), and how it is stopped.
struct Worker {
    cancel: Arc<AtomicBool>,
    done: Reports,
    thread: JoinHandle<()>,
    /// The slots it may still write.
    slots: Vec<usize>,
}

/// The pictures' part of the compositor's state.
#[derive(Default)]
pub(super) struct PicState {
    /// The core composes layer 2 (ABI 1.7) and its DDR3 is cleared.
    possible: bool,
    slots: [Option<Key>; SLOTS],
    used: [u64; SLOTS],
    clock: u64,
    /// What the view named last, and whether a frame at rest confirmed it.
    named: Vec<PictureHint>,
    confirmed: bool,
    /// The bottom image of the last frame at rest.
    rest: Option<Named>,
    /// Frames at rest in a row that drew `rest`.
    rest_frames: u32,
    /// The last pair refused for a picture not in a slot (logged once).
    refused: Option<(Key, Key)>,
    /// Pictures that could not be made (not opaque, too large, no file).
    failed: Vec<Named>,
    worker: Option<Worker>,
    /// This frame's pair: each slot, where, and its opacity (cleared at
    /// the end of each frame).
    pub(super) placement: Option<[(usize, Placement, u8); 2]>,
}

impl PicState {
    /// The worker's reports taken in; a finished worker joined.
    fn reap(&mut self) {
        let Some(w) = &mut self.worker else {
            return;
        };
        // whether it ended, before its reports are taken: a report pushed
        // just before the end is then taken too, never dropped with the
        // worker (its slot emptied as if never reported)
        let finished = w.thread.is_finished();
        let done = std::mem::take(&mut *lock(&w.done));
        for (slot, named, key) in done {
            w.slots.retain(|&s| s != slot);
            self.slots[slot] = key;
            if key.is_none() && !w.cancel.load(Ordering::Acquire) {
                log::debug!("MiSTer compositor: a picture named ahead could not be made");
                self.failed.push(named);
            }
        }
        if finished && let Some(w) = self.worker.take() {
            // (finished: the join does not wait)
            let _ = w.thread.join();
            // cancelled, or given up on a screen that never stilled: the
            // next frame at rest confirms the list again
            if w.cancel.load(Ordering::Acquire) {
                self.confirmed = false;
            }
            // a slot it did not report (cancelled before it) holds nothing
            for s in w.slots {
                self.slots[s] = None;
            }
        }
    }

    fn find(&self, k: &Key) -> Option<usize> {
        self.slots.iter().position(|s| *s == Some(*k))
    }

    /// Tests: the pictures in slots.
    #[cfg(test)]
    #[must_use]
    pub(super) fn count(&self) -> usize {
        self.slots.iter().flatten().count()
    }
}

/// Whether a picture's slot is read by a table the core may still apply.
fn shown(st: &State, slot: usize) -> bool {
    let base = slot_base(slot);
    let in_table = |d: &Descriptor| {
        (d.bg.enable && d.bg.base == base)
            || (d.flags & abi::FLAG_LAYER2 != 0 && d.layer2.enable && d.layer2.base == base)
    };
    st.published.as_ref().is_some_and(in_table)
        || st
            .pics
            .placement
            .is_some_and(|p| p.iter().any(|&(s, ..)| s == slot))
}

fn slot_base(slot: usize) -> u32 {
    PICTURES_ADDR + u32::try_from(slot).unwrap_or(0) * SLOT_BYTES
}

/// Whether the core can compose two pictures now: ABI 1.7, its DDR3
/// cleared (checked once, then kept), and the video layer's conditions.
fn possible(c: &Compositor, st: &mut State) -> bool {
    if !st.pics.possible {
        let s = c.mem.status();
        st.pics.possible =
            abi::has_minor(s.version, abi::MINOR_LAYER2) && s.state & abi::ST_DDR3_CLEARED != 0;
        if st.pics.possible {
            log::info!(
                "MiSTer compositor: two picture layers (ABI 1.7), {SLOTS} pictures in the cores' DDR3"
            );
        }
    }
    st.pics.possible
}

/// Whether a view should name the pictures its next steps draw
/// ([`name_pictures`]): the menu core composes two pictures now. False
/// without it: one thread-local read.
#[must_use]
pub fn pictures_possible() -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) || !super::background_possible() {
        return false;
    }
    let mut st = lock(&c.state);
    possible(&c, &mut st)
}

/// The pictures a view's next steps would draw where its large picture is,
/// nearest first (at most [`MAX_PICTURES`] taken): uploaded ahead once a
/// frame at rest draws one of them as its bottom image. Another list (an
/// empty one when the view moves) cancels the uploads of the last one.
pub fn name_pictures(hints: &[PictureHint]) {
    let Some(c) = current() else {
        return;
    };
    let mut st = lock(&c.state);
    let hints = &hints[..hints.len().min(MAX_PICTURES)];
    if st.pics.named == hints {
        return;
    }
    st.pics.named = hints.to_vec();
    // (frames at rest from now on confirm it)
    st.pics.rest = None;
    st.pics.rest_frames = 0;
    st.pics.confirmed = false;
    if let Some(w) = &st.pics.worker {
        w.cancel.store(true, Ordering::Release);
    }
    st.pics.reap();
    confirm(&c, &mut st);
}

/// The bottom image of a frame at rest (`quad`, or `None`): a picture the
/// view named confirms its list, whose uploads then start.
pub fn picture_at_rest(quad: Option<&BackgroundQuad<'_>>) {
    let Some(c) = current() else {
        return;
    };
    let mut st = lock(&c.state);
    let rest = quad.and_then(|q| {
        let source = q.texture.source();
        (source != 0 && q.tile.is_none() && q.stack.is_none()).then_some(Named {
            source,
            tint: q.tint & 0xFF_FFFF,
            flipped: q.flipped,
        })
    });
    st.pics.rest_frames = if rest.is_some() && rest == st.pics.rest {
        st.pics.rest_frames.saturating_add(1)
    } else {
        1
    };
    st.pics.rest = rest;
    st.pics.reap();
    confirm(&c, &mut st);
}

/// Starts the uploads of the named pictures when a frame at rest drew one
/// of them and no worker runs (a cancelled one ends first).
fn confirm(c: &Arc<Compositor>, st: &mut State) {
    if st.pics.named.is_empty() || st.pics.worker.is_some() {
        return;
    }
    if !st.pics.confirmed {
        let Some(rest) = st.pics.rest.filter(|_| st.pics.rest_frames >= REST_FRAMES) else {
            return;
        };
        if !st.pics.named.iter().any(|h| Named::of(h) == rest) {
            return;
        }
        if !c.active.load(Ordering::Acquire) || !possible(c, st) {
            return;
        }
        st.pics.confirmed = true;
    }
    let wanted: Vec<Named> = st.pics.named.iter().map(Named::of).collect();
    let mut jobs = Vec::new();
    for (h, n) in st.pics.named.clone().iter().zip(&wanted) {
        st.pics.clock += 1;
        let clock = st.pics.clock;
        if let Some(s) = st
            .pics
            .slots
            .iter()
            .position(|s| s.is_some_and(|k| k.names(n)))
        {
            st.pics.used[s] = clock;
            continue;
        }
        if st.pics.failed.contains(n) {
            continue;
        }
        // an empty slot, else the one used least recently that holds no
        // named picture, no job's, and no table's
        let taken: Vec<usize> = jobs.iter().map(|j: &Job| j.slot).collect();
        let free = (0..SLOTS)
            .filter(|&s| !taken.contains(&s) && !shown(st, s))
            .filter(|&s| st.pics.slots[s].is_none_or(|k| !wanted.iter().any(|w| k.names(w))))
            .min_by_key(|&s| (st.pics.slots[s].is_some(), st.pics.used[s]));
        let Some(slot) = free else {
            break;
        };
        st.pics.slots[slot] = None;
        st.pics.used[slot] = clock;
        jobs.push(Job {
            path: h.path.clone(),
            named: *n,
            slot,
        });
    }
    if jobs.is_empty() {
        return;
    }
    log::debug!(
        "MiSTer compositor: {} of {} named pictures to upload ahead",
        jobs.len(),
        wanted.len()
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let done: Reports = Arc::new(Mutex::new(Vec::new()));
    let slots = jobs.iter().map(|j| j.slot).collect();
    let (comp, stop, report) = (c.clone(), cancel.clone(), done.clone());
    let n = jobs.len();
    let thread = std::thread::Builder::new()
        .name("picture-upload".into())
        .spawn(move || {
            // the lowest priority: the frames keep both cores
            let _ = rustix::process::setpriority_process(None, 19);
            let start = std::time::Instant::now();
            let mut made = 0;
            for job in jobs {
                if stop.load(Ordering::Acquire) || !comp.active.load(Ordering::Acquire) {
                    break;
                }
                let key = upload(&comp, &job, &stop);
                made += usize::from(key.is_some());
                lock(&report).push((job.slot, job.named, key));
            }
            log::debug!(
                "MiSTer compositor: {made} of {n} pictures uploaded ahead in {} ms",
                start.elapsed().as_millis()
            );
        });
    match thread {
        Ok(thread) => {
            st.pics.worker = Some(Worker {
                cancel,
                done,
                thread,
                slots,
            });
        }
        Err(e) => log::error!("MiSTer compositor: cannot start the picture upload: {e}"),
    }
}

/// `a * b / 255`, rounded: the renderer's `mul255`.
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// A channel of 0 to 255.
fn byte(v: u32) -> u8 {
    u8::try_from(v).unwrap_or(u8::MAX)
}

/// The bytes of a picture's row, rounded to 16 (the uncached copy's
/// aligned stores, `DeviceMap::copy_from`).
fn stride(width: u32) -> u32 {
    (width * 4 + 15) & !15
}

/// The upload thread's work for one picture: the file read and decoded as
/// the texture loader does, opaque only, tinted, its rows top first into
/// the slot. `None` when it cannot be made or `cancel` stopped it.
fn upload(comp: &Compositor, job: &Job, cancel: &AtomicBool) -> Option<Key> {
    if !wait_quiet(comp, cancel) {
        return None;
    }
    let data = crate::core::resources::resource_manager::get_file_data(&job.path);
    let (rgba, w, h) = crate::core::image_io::load_from_memory_rgba32(data.as_slice());
    drop(data);
    let (width, height) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    if width == 0
        || height == 0
        || width > MAX_WIDTH
        || height > 4095
        || u64::from(stride(width)) * u64::from(height) > u64::from(SLOT_BYTES)
        || rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255)
    {
        return None;
    }
    let map = DeviceMap::map(
        &comp.mem.file,
        usize::try_from(SLOT_BYTES).unwrap_or(0),
        u64::from(slot_base(job.slot)),
        true,
    )
    .map_err(|e| log::error!("MiSTer compositor: cannot map a picture's slot: {e}"))
    .ok()?;
    let tint = job.named.tint.to_le_bytes().map(u32::from);
    let row_bytes = usize::try_from(stride(width)).unwrap_or(0);
    #[cfg(feature = "perf-stats")]
    let _write = crate::core::perf_stats::DdrWrite::start("picture", (row_bytes * h) as u64);
    let mut row = vec![0u8; row_bytes];
    for r in 0..h {
        if r % 16 == 0 && !wait_quiet(comp, cancel) {
            return None;
        }
        let src = if job.named.flipped { h - 1 - r } else { r };
        let texels = &rgba[src * w * 4..(src + 1) * w * 4];
        for (out, p) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(texels.as_chunks::<4>().0)
        {
            // little-endian 0xXXRRGGBB, tinted as the renderer modulates
            let [red, green, blue] = [p[0], p[1], p[2]].map(u32::from);
            *out = [
                byte(mul255(blue, tint[0])),
                byte(mul255(green, tint[1])),
                byte(mul255(red, tint[2])),
                255,
            ];
        }
        map.copy_from(r * row_bytes, &row);
    }
    Some(Key {
        source: job.named.source,
        width,
        height,
        flipped: job.named.flipped,
        tint: job.named.tint,
    })
}

/// The key of the picture `quad` shows, when its texture is a file's
/// decode.
fn key_of(quad: &BackgroundQuad<'_>) -> Option<Key> {
    let tex: &TextureRef = quad.texture;
    let source = tex.source();
    (source != 0 && quad.tile.is_none() && quad.stack.is_none()).then_some(Key {
        source,
        width: tex.width(),
        height: tex.height(),
        flipped: quad.flipped,
        tint: quad.tint & 0xFF_FFFF,
    })
}

/// The core's two picture layers show `lower` and `upper` (in that order)
/// under this frame: true when both pictures are in slots and the pair
/// fits (see the module docs); the frame, drawn without them, keeps each
/// pixel's alpha.
#[must_use]
pub fn show_pair(lower: &BackgroundQuad<'_>, upper: &BackgroundQuad<'_>) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let (Some(kl), Some(ku)) = (key_of(lower), key_of(upper)) else {
        return false;
    };
    let mut st = lock(&c.state);
    if !st.pics.possible || st.video.owner.is_some() || st.out.1 == 0 {
        return false;
    }
    st.pics.reap();
    let (Some(sl), Some(su)) = (st.pics.find(&kl), st.pics.find(&ku)) else {
        if st.pics.refused != Some((kl, ku)) {
            st.pics.refused = Some((kl, ku));
            log::debug!(
                "MiSTer compositor: two pictures ({}x{} and {}x{}) not uploaded ahead ({} and {})",
                kl.width,
                kl.height,
                ku.width,
                ku.height,
                if st.pics.find(&kl).is_some() {
                    "in a slot"
                } else {
                    "missing"
                },
                if st.pics.find(&ku).is_some() {
                    "in a slot"
                } else {
                    "missing"
                },
            );
        }
        return false;
    };
    // the second port's bytes a line, on average: each picture's rows
    // read once over the output lines they span (source rows per
    // framebuffer row, the framebuffer scaled to the output)
    let k_out = f64::from(st.out.1) / f64::from(st.fb.1.max(1));
    let line = |k: &Key, q: &BackgroundQuad<'_>| {
        let shown_h = f64::from((q.rect[3] - q.rect[1]).max(1.0)) * k_out.max(1.0);
        let rows = f64::from(k.height) * f64::from(q.tex[3] - q.tex[1]) / shown_h;
        f64::from(stride(k.width)) * rows.max(0.0)
    };
    if line(&kl, lower) + line(&ku, upper) > PORT_BUDGET {
        return false;
    }
    st.pics.clock += 1;
    let clock = st.pics.clock;
    st.pics.used[sl] = clock;
    st.pics.used[su] = clock;
    let place = |q: &BackgroundQuad<'_>| Placement {
        rect: q.rect,
        tex: q.tex,
        clip: q.clip,
        saturation: abi::SATURATION_ONE,
    };
    st.pics.placement = Some([
        (sl, place(lower), lower.alpha),
        (su, place(upper), upper.alpha),
    ]);
    true
}

/// The picture `key` in slot `slot` as an RGB layer at `p` (the video
/// layer's placement: the quad through the screen offset and Main's window,
/// sampled at the pixel centres, clipped), bilinear XRGB8888.
fn layer(st: &State, slot: usize, key: &Key, p: &Placement, alpha: u8) -> Option<RgbLayer> {
    let d = st.video.display?;
    let pic = PictureInfo {
        layout: PlaneLayout::new(key.width, key.height),
        full_range: true,
    };
    let v = video_layer(
        &pic,
        p,
        &d,
        &Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1),
        st.out,
        0,
    )?;
    Some(RgbLayer {
        enable: true,
        follow_lfb: false,
        swap_rb: false,
        bilinear: true,
        fmt: RgbFormat::Xrgb8888,
        opacity: alpha,
        base: slot_base(slot),
        stride: stride(key.width),
        src_w: key.width,
        src_h: key.height,
        dst_x: v.dst_x,
        dst_y: v.dst_y,
        dst_w: v.dst_w,
        dst_h: v.dst_h,
        step_x: v.step_x,
        step_y: v.step_y,
        offs_x: v.offs_x,
        offs_y: v.offs_y,
    })
}

/// The background layer and layer 2 of the table to write when the frame
/// gave a pair (the UI then premultiplied); nothing when a video or a
/// camera page uses those layers.
pub(super) fn table(st: &State, want: &mut Descriptor) {
    let Some([(sl, pl, al), (su, pu, au)]) = st.pics.placement else {
        return;
    };
    if want.video.enable || want.bg.enable {
        return;
    }
    let (Some(kl), Some(ku)) = (st.pics.slots[sl], st.pics.slots[su]) else {
        return;
    };
    let (Some(lower), Some(upper)) = (layer(st, sl, &kl, &pl, al), layer(st, su, &ku, &pu, au))
    else {
        return;
    };
    want.bg = lower;
    want.layer2 = upper;
    want.flags |= abi::FLAG_LAYER2;
    want.ui.fmt = RgbFormat::Pargb8888;
}

#[cfg(test)]
mod tests;
