//! The page of a camera group in the background layer of
//! `mister::compositor` (stage A of
//! `docs/research/mister-fpga-layered-composition.md`, the owner's
//! decisions "FPGA layered composition" of 2026-11-28): while the
//! carousel's extras or the views of a slide transition move with a
//! camera, the software renderer draws them once into an RGB565 page two
//! screens wide or tall (its `page` module), and the core's background
//! layer shows the screen's part of it, moved by whole pixels from the
//! table, under the UI drawn premultiplied.
//!
//! * **The slots** (the owner's decision 9 of 2026-11-29): on a core of
//!   ABI 1.4 whose clear of the cores' DDR3 ended (status bit 11), four
//!   slots of 8 MiB from `0x24000000`: that DDR3 is free while the menu
//!   core runs (Main maps it for a running core only) and cleared at the
//!   core's load. A page (3840x1080 or 1920x2160 RGB565: 8,294,400
//!   bytes) takes an empty slot, else the one used least recently that
//!   no table the core may still apply reads ([`page_free`]). Before 1.4
//!   (or while the clear runs), one slot: the whole free region before
//!   Main's framebuffers (`BUF0`, `0x21801000`, 8,384,512 bytes), shared
//!   with the prototype's pictures of a moving bottom image
//!   (`background`): a page written there forgets them, and they forget
//!   the page.
//! * **The upload**: a thread of its own (`page-upload`, gone with the
//!   upload) copies the renderer's pixels through the uncached `/dev/mem`
//!   mapping (98 MB/s: about 85 ms for 8.3 MB), whole aligned rows; the
//!   owner's decision: `/dev/mem` first, measured before any kernel
//!   module. A page drawn ahead, while the screen is at rest, is written
//!   a few rows at a time by the renderer's thread instead
//!   ([`write_page_rows`]), and shown once its last rows are.
//! * **The layer** ([`table`]): `RGB565`, opaque, nearest, the screen's
//!   window of the page from `base` (moved by whole pixels: the owner's
//!   decision) with the page's stride, in Main's window as the UI is
//!   (the same steps and offsets: the same pixels at the same place); the
//!   UI premultiplied. Written with the frame's page flip: the page and
//!   the UI change on the same output frame.
//! * **Only where it fits** ([`page_possible`]): two UI pages, no video
//!   playing (a page, the UI and a video together read about 14,400 bytes
//!   a line, over the core's 12,630), a framebuffer keeping the
//!   renderer's alpha, no rotation, no screen effect.
//!
//! Nothing is mapped, allocated or started before a page is made.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::JoinHandle;

use super::abi::{self, Descriptor, RgbFormat};
use super::{Compositor, State, UiPages, current, lock, page_layer};
use crate::core::renderer::software::page::PageImage;
use crate::core::sys::mmap::DeviceMap;

/// One page in the free region before Main's framebuffers (`BUF0`, ABI
/// before 1.4, or before the core's clear of its DDR3 ended).
const BUF0_PAGE: u32 = abi::BUF0_ADDR;
const BUF0_BYTES: u32 = abi::BUF0_SIZE;
/// From ABI 1.4: pages in the cores' DDR3 (`0x24000000` to `0x3FFFFFFF`,
/// free while the menu core runs, cleared by it at its load), [`SLOTS`]
/// of 8 MiB from its start.
pub(super) const DDR3_PAGES: u32 = 0x2400_0000;
const DDR3_SLOT: u32 = 0x0080_0000;
/// The pages the cores' DDR3 holds at once (32 MiB of its 448).
pub(super) const SLOTS: usize = 4;

/// An upload's state, shared with its thread.
const UPLOADING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

/// A page in a slot (or on its way there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Page {
    id: u64,
    width: u32,
    height: u32,
}

struct Upload {
    slot: usize,
    page: Page,
    state: Arc<AtomicU8>,
    thread: Option<JoinHandle<()>>,
}

/// A slot's page.
#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    page: Option<Page>,
    /// Rows written so far by [`write_page_rows`] (a page drawn ahead).
    written: Option<(Page, u32)>,
    /// When it was last shown or written (the slot taken back last).
    used: u64,
}

/// Where the pages lie, decided at the first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Store {
    Buf0,
    Ddr3,
}

/// The page part of the compositor's state.
#[derive(Default)]
pub(super) struct PageState {
    store: Option<Store>,
    slots: [Slot; SLOTS],
    upload: Option<Upload>,
    /// The use counter of the slots.
    clock: u64,
    /// The core may read layers in the cores' DDR3 (ABI 1.4), its clear
    /// not over yet: [`store`] looks again.
    maybe_ddr3: bool,
    /// This frame's: the page shown, its slot and the screen's corner in
    /// it (cleared at the end of each frame).
    pub(super) placement: Option<(Page, usize, u32, u32)>,
}

impl PageState {
    /// `BUF0` is being written with a page (the moving bottom image's
    /// pictures wait).
    pub(super) fn uploading(&self) -> bool {
        self.store == Some(Store::Buf0)
            && (self.upload.is_some() || self.slots[0].written.is_some())
    }

    /// The prototype's pictures were written over `BUF0`.
    pub(super) fn forget(&mut self) {
        if self.store != Some(Store::Ddr3) {
            self.slots[0] = Slot::default();
        }
    }

    fn slot_count(&self) -> usize {
        match self.store {
            Some(Store::Ddr3) => SLOTS,
            _ => 1,
        }
    }

    fn base(&self, slot: usize) -> u32 {
        match self.store {
            Some(Store::Ddr3) => DDR3_PAGES + u32::try_from(slot).unwrap_or(0) * DDR3_SLOT,
            _ => BUF0_PAGE,
        }
    }

    fn slot_bytes(&self) -> u32 {
        match self.store {
            Some(Store::Ddr3) => DDR3_SLOT,
            _ => BUF0_BYTES,
        }
    }

    fn find(&self, id: u64) -> Option<usize> {
        self.slots[..self.slot_count()]
            .iter()
            .position(|s| s.page.is_some_and(|p| p.id == id))
    }
}

/// Where the pages lie: the cores' DDR3 on a core of ABI 1.4 once its
/// clear of it ended, else `BUF0`. A core before 1.4 keeps `BUF0`; on a
/// 1.4 core still clearing, `BUF0` until the clear ends and no page is
/// written or shown there (the pages in `BUF0` are then forgotten).
fn store(c: &Compositor, st: &mut State) -> Store {
    match st.page.store {
        Some(Store::Ddr3) => return Store::Ddr3,
        Some(Store::Buf0) if !st.page.maybe_ddr3 => return Store::Buf0,
        _ => {}
    }
    let s = c.mem.status();
    let p = &mut st.page;
    p.maybe_ddr3 = s.version & 0xFFFF >= abi::MINOR_DDR3_LAYERS;
    let busy = p.upload.is_some() || p.slots[0].written.is_some() || p.placement.is_some();
    if p.maybe_ddr3 && s.state & abi::ST_DDR3_CLEARED != 0 && !busy {
        log::info!("MiSTer compositor: camera pages in the cores' DDR3 ({SLOTS} of them)");
        p.slots = [Slot::default(); SLOTS];
        p.store = Some(Store::Ddr3);
        return Store::Ddr3;
    }
    p.store = Some(Store::Buf0);
    Store::Buf0
}

/// Whether the background layer can show a page now (see the module
/// docs). False without the core: one thread-local read.
#[must_use]
pub fn page_possible() -> bool {
    super::background_possible()
}

/// How many pages the surface holds at once: 4 in the cores' DDR3 (ABI
/// 1.4), else 1 (`BUF0`); 0 without the core.
#[must_use]
pub fn page_slots() -> usize {
    let Some(c) = current() else {
        return 0;
    };
    if !c.active.load(Ordering::Acquire) {
        return 0;
    }
    let mut st = lock(&c.state);
    store(&c, &mut st);
    st.page.slot_count()
}

/// A slot a new page may take now: none being written, no table the core
/// may still apply reads it (in `BUF0`, nor the bottom image's
/// pictures); an empty one first, else the one used least recently.
fn free_slot(c: &Compositor, st: &State) -> Option<usize> {
    let p = &st.page;
    if p.upload.is_some() || !abi::seq_reached(c.mem.status().applied_seq, st.seq) {
        return None;
    }
    let bytes = p.slot_bytes();
    let read = |base: u32| {
        st.published.is_some_and(|d| {
            let inside = |a: u32| (base..base + bytes).contains(&a);
            (d.bg.enable && inside(d.bg.base)) || (d.video.enable && inside(d.video.base_y))
        })
    };
    if p.store == Some(Store::Buf0) && st.bg.uploading() {
        return None;
    }
    // (nor the one this frame shows, its table not written yet)
    let shown = p.placement.map(|(_, slot, ..)| slot);
    (0..p.slot_count())
        .filter(|&i| p.slots[i].written.is_none() && shown != Some(i) && !read(p.base(i)))
        .min_by_key(|&i| (p.slots[i].page.is_some(), p.slots[i].used))
}

/// Whether page `id` is in a slot or on its way there (its upload, its
/// rows being written): false once another page took its slot, or with
/// another compositor (a core loaded since).
#[must_use]
pub fn page_held(id: u64) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    finish_upload(&mut st.page);
    let p = &st.page;
    p.find(id).is_some()
        || p.upload.as_ref().is_some_and(|u| u.page.id == id)
        || p.slots[..p.slot_count()]
            .iter()
            .any(|s| s.written.is_some_and(|(w, _)| w.id == id))
}

/// Whether a new page can be written now ([`free_slot`]).
#[must_use]
pub fn page_free() -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    finish_upload(&mut st.page);
    store(&c, &mut st);
    free_slot(&c, &st).is_some()
}

/// Whether a `width` x `height` page fits a slot and the screen.
fn fits(st: &State, page: Page) -> bool {
    let bytes = u64::from(page.width) * u64::from(page.height) * 2;
    let ok = page.width >= st.fb.0
        && page.height >= st.fb.1
        && page.width * 2 <= 0xFFFF
        && bytes <= u64::from(st.page.slot_bytes());
    if !ok {
        log::info!(
            "MiSTer compositor: a {}x{} page does not fit the background layer's buffer",
            page.width,
            page.height
        );
    }
    ok
}

/// The slots' mapping: `BUF0`'s, or the cores' DDR3's (32 MiB of device
/// memory, mapped at the first page there).
fn mapping(c: &Compositor, store: Store) -> Option<&DeviceMap> {
    match store {
        Store::Buf0 => c.mem.buf0(),
        Store::Ddr3 => c.mem.ddr3(),
    }
}

/// Starts writing `image` into a slot (see the module docs); false when
/// it cannot now ([`page_free`]) or at all (larger than a slot, narrower
/// or shorter than the screen, no mapping).
#[must_use]
pub fn upload_page(image: PageImage) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    finish_upload(&mut st.page);
    let kind = store(&c, &mut st);
    let page = Page {
        id: image.id,
        width: image.width,
        height: image.height,
    };
    if !fits(&st, page)
        || image.pixels.len() as u64 != u64::from(page.width) * u64::from(page.height)
    {
        return false;
    }
    let Some(slot) = free_slot(&c, &st) else {
        return false;
    };
    if mapping(&c, kind).is_none() {
        return false;
    }
    // the slot is the page's now
    st.page.slots[slot] = Slot::default();
    if kind == Store::Buf0 {
        st.bg.forget();
    }
    let offset = (st.page.base(slot) - st.page.base(0)) as usize;
    let state = Arc::new(AtomicU8::new(UPLOADING));
    let comp = c.clone();
    let done = state.clone();
    let thread = std::thread::Builder::new()
        .name("page-upload".into())
        .spawn(move || {
            let ok = upload(&comp, kind, offset, &image);
            done.store(if ok { DONE } else { FAILED }, Ordering::Release);
        });
    match thread {
        Ok(thread) => {
            st.page.upload = Some(Upload {
                slot,
                page,
                state,
                thread: Some(thread),
            });
            true
        }
        Err(e) => {
            log::error!("MiSTer compositor: cannot start the page upload: {e}");
            false
        }
    }
}

/// Writes rows `top..` of page `id` (`width` x `height`, `rows` of whole
/// rows) into its slot, on the calling thread: a page drawn ahead, a few
/// rows at a time ([`crate::core::renderer::software::page`]). The first
/// rows (`top` 0) take a free slot; the page is shown from its last rows
/// on. False when it cannot (no free slot, a slot taken since, the
/// compositor released): the page is dropped.
#[must_use]
pub fn write_page_rows(id: u64, width: u32, height: u32, top: u32, rows: &[u16]) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    finish_upload(&mut st.page);
    let kind = store(&c, &mut st);
    let page = Page { id, width, height };
    let n = u32::try_from(rows.len()).unwrap_or(u32::MAX) / width.max(1);
    if n == 0 || top + n > height || rows.len() as u64 != u64::from(n) * u64::from(width) {
        return false;
    }
    let slot = if top == 0 {
        if !fits(&st, page) {
            return false;
        }
        let Some(slot) = free_slot(&c, &st) else {
            return false;
        };
        if kind == Store::Buf0 {
            st.bg.forget();
        }
        st.page.slots[slot] = Slot {
            page: None,
            written: Some((page, 0)),
            used: 0,
        };
        slot
    } else {
        let Some(slot) =
            (0..st.page.slot_count()).find(|&i| st.page.slots[i].written == Some((page, top)))
        else {
            return false;
        };
        slot
    };
    let Some(map) = mapping(&c, kind) else {
        st.page.slots[slot] = Slot::default();
        return false;
    };
    let offset =
        (st.page.base(slot) - st.page.base(0)) as usize + top as usize * width as usize * 2;
    map.copy_from(offset, bytemuck::cast_slice(rows));
    st.page.clock += 1;
    let clock = st.page.clock;
    let s = &mut st.page.slots[slot];
    s.used = clock;
    if top + n == height {
        s.written = None;
        s.page = Some(page);
    } else {
        s.written = Some((page, top + n));
    }
    true
}

/// Lets page `id` go: its slot (or the rows written so far) is free again.
pub fn drop_page(id: u64) {
    let Some(c) = current() else {
        return;
    };
    let mut st = lock(&c.state);
    let p = &mut st.page;
    for s in &mut p.slots {
        if s.page.is_some_and(|q| q.id == id) || s.written.is_some_and(|(q, _)| q.id == id) {
            *s = Slot::default();
        }
    }
}

/// The background layer shows page `id` under this frame, the screen's
/// corner at (`x`, `y`) of it: false when it is not in a slot (its upload
/// runs, or another page took its slot).
#[must_use]
pub fn show_camera_page(id: u64, x: i32, y: i32) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    finish_upload(&mut st.page);
    let Some(slot) = st.page.find(id) else {
        return false;
    };
    let Some(page) = st.page.slots[slot].page else {
        return false;
    };
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return false;
    };
    if x + st.fb.0 > page.width || y + st.fb.1 > page.height {
        return false;
    }
    st.page.clock += 1;
    st.page.slots[slot].used = st.page.clock;
    st.page.placement = Some((page, slot, x, y));
    true
}

/// An upload that ended: its page is ready in its slot (or not).
fn finish_upload(p: &mut PageState) {
    let Some(u) = &p.upload else {
        return;
    };
    let state = u.state.load(Ordering::Acquire);
    if state == UPLOADING {
        return;
    }
    let Some(mut u) = p.upload.take() else {
        return;
    };
    if let Some(t) = u.thread.take() {
        // (finished: the join does not wait)
        let _ = t.join();
    }
    p.clock += 1;
    p.slots[u.slot] = Slot {
        page: (state == DONE).then_some(u.page),
        written: None,
        used: p.clock,
    };
}

/// The background layer of the table to write when this frame shows a
/// page and no video uses the video layer (the UI then premultiplied).
pub(super) fn table(st: &State, want: &mut Descriptor) {
    if want.video.enable {
        return;
    }
    let Some((page, slot, x, y)) = st.page.placement else {
        return;
    };
    let stride = page.width * 2;
    let window = UiPages {
        base: st.page.base(slot) + y * stride + x * 2,
        page_bytes: 0,
        stride,
    };
    let mut layer = page_layer(&window, 0, st.fb, st.out);
    layer.fmt = RgbFormat::Rgb565;
    want.bg = layer;
    want.ui.fmt = RgbFormat::Pargb8888;
}

/// The upload thread: the page's rows into its slot (`offset` bytes into
/// the mapping of `store`), a few at a time (whole rows: the uncached
/// stores stay aligned). False once the compositor was released (the
/// mapping may be a core that is gone) or without the mapping.
fn upload(comp: &Compositor, store: Store, offset: usize, image: &PageImage) -> bool {
    let Some(map) = mapping(comp, store) else {
        return false;
    };
    let start = std::time::Instant::now();
    let bytes: &[u8] = bytemuck::cast_slice(&image.pixels);
    let chunk = image.width as usize * 2 * 16;
    for (i, part) in bytes.chunks(chunk.max(16)).enumerate() {
        if !comp.active.load(Ordering::Acquire) {
            return false;
        }
        map.copy_from(offset + i * chunk, part);
    }
    log::info!(
        "MiSTer compositor: page {} ({}x{}) uploaded in {} ms",
        image.id,
        image.width,
        image.height,
        start.elapsed().as_millis()
    );
    true
}

#[cfg(test)]
mod tests;
