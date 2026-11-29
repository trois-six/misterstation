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
//! * **The buffer**: the whole free region before Main's framebuffers
//!   (`BUF0`, `0x21801000`, 8,384,512 bytes: a 3840x1080 or 1920x2160
//!   RGB565 page takes 8,294,400), shared with the prototype's pictures
//!   of a moving bottom image (`background`): a page written there
//!   forgets them, and they forget the page. One buffer: a page is
//!   written only while no table the core may still apply reads the
//!   region ([`page_free`]); the frames meanwhile are drawn in software.
//! * **The upload**: a thread of its own (`page-upload`, gone with the
//!   upload) copies the renderer's pixels through the uncached `/dev/mem`
//!   mapping (98 MB/s: about 85 ms for 8.3 MB), whole aligned rows; the
//!   owner's decision: `/dev/mem` first, measured before any kernel
//!   module.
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

/// The page: the whole free region before Main's framebuffers.
const PAGE_ADDR: u32 = abi::BUF0_ADDR;
const PAGE_BYTES: u32 = abi::BUF0_SIZE;

/// An upload's state, shared with its thread.
const UPLOADING: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

/// A page in the buffer (or on its way there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Page {
    id: u64,
    width: u32,
    height: u32,
}

struct Upload {
    page: Page,
    state: Arc<AtomicU8>,
    thread: Option<JoinHandle<()>>,
}

/// The page part of the compositor's state.
#[derive(Default)]
pub(super) struct PageState {
    /// The page the buffer holds.
    ready: Option<Page>,
    upload: Option<Upload>,
    /// This frame's: the page shown and the screen's corner in it
    /// (cleared at the end of each frame).
    pub(super) placement: Option<(Page, u32, u32)>,
}

impl PageState {
    /// The buffer is being written (a page's or a picture's upload).
    pub(super) fn uploading(&self) -> bool {
        self.upload.is_some()
    }

    /// The prototype's pictures were written over the buffer.
    pub(super) fn forget(&mut self) {
        self.ready = None;
    }
}

/// Whether the background layer can show a page now (see the module
/// docs). False without the core: one thread-local read.
#[must_use]
pub fn page_possible() -> bool {
    super::background_possible()
}

/// Whether a new page can be written now: no upload running (a page's or
/// a picture's), and no table the core may still apply reads the buffer.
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
    buffer_free(&c, &st)
}

/// No upload writes the buffer and the last table, which the core
/// applied, reads nothing from it.
fn buffer_free(c: &Compositor, st: &State) -> bool {
    let in_buf0 = |base: u32| (PAGE_ADDR..PAGE_ADDR + PAGE_BYTES).contains(&base);
    let read = st.published.is_some_and(|p| {
        (p.bg.enable && in_buf0(p.bg.base)) || (p.video.enable && in_buf0(p.video.base_y))
    });
    st.page.upload.is_none()
        && !st.bg.uploading()
        && !read
        && abi::seq_reached(c.mem.status().applied_seq, st.seq)
}

/// Starts writing `image` into the buffer (see the module docs); false
/// when it cannot now ([`page_free`]) or at all (larger than the buffer,
/// narrower or shorter than the screen, no mapping).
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
    let page = Page {
        id: image.id,
        width: image.width,
        height: image.height,
    };
    let bytes = u64::from(page.width) * u64::from(page.height) * 2;
    if page.width < st.fb.0
        || page.height < st.fb.1
        || page.width * 2 > 0xFFFF
        || bytes > u64::from(PAGE_BYTES)
        || image.pixels.len() as u64 * 2 != bytes
    {
        log::info!(
            "MiSTer compositor: a {}x{} page does not fit the background layer's buffer",
            page.width,
            page.height
        );
        return false;
    }
    if !buffer_free(&c, &st) || c.mem.buf0().is_none() {
        return false;
    }
    // the buffer is the page's now
    st.page.ready = None;
    st.bg.forget();
    let state = Arc::new(AtomicU8::new(UPLOADING));
    let comp = c.clone();
    let done = state.clone();
    let thread = std::thread::Builder::new()
        .name("page-upload".into())
        .spawn(move || {
            let ok = upload(&comp, &image);
            done.store(if ok { DONE } else { FAILED }, Ordering::Release);
        });
    match thread {
        Ok(thread) => {
            st.page.upload = Some(Upload {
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

/// The background layer shows page `id` under this frame, the screen's
/// corner at (`x`, `y`) of it: false when it is not in the buffer (its
/// upload runs, or another page replaced it).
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
    let Some(page) = st.page.ready.filter(|p| p.id == id) else {
        return false;
    };
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return false;
    };
    if x + st.fb.0 > page.width || y + st.fb.1 > page.height {
        return false;
    }
    st.page.placement = Some((page, x, y));
    true
}

/// An upload that ended: its page is ready (or not).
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
    p.ready = (state == DONE).then_some(u.page);
}

/// The background layer of the table to write when this frame shows a
/// page and no video uses the video layer (the UI then premultiplied).
pub(super) fn table(st: &State, want: &mut Descriptor) {
    if want.video.enable {
        return;
    }
    let Some((page, x, y)) = st.page.placement else {
        return;
    };
    let stride = page.width * 2;
    let window = UiPages {
        base: PAGE_ADDR + y * stride + x * 2,
        page_bytes: 0,
        stride,
    };
    let mut layer = page_layer(&window, 0, st.fb, st.out);
    layer.fmt = RgbFormat::Rgb565;
    want.bg = layer;
    want.ui.fmt = RgbFormat::Pargb8888;
}

/// The upload thread: the page's rows into the buffer, a few at a time
/// (whole rows: the uncached stores stay aligned). False once the
/// compositor was released (the mapping may be a core that is gone) or
/// without the mapping.
fn upload(comp: &Compositor, image: &PageImage) -> bool {
    let Some(map) = comp.mem.buf0() else {
        return false;
    };
    let start = std::time::Instant::now();
    let bytes: &[u8] = bytemuck::cast_slice(&image.pixels);
    let chunk = image.width as usize * 2 * 16;
    for (i, part) in bytes.chunks(chunk.max(16)).enumerate() {
        if !comp.active.load(Ordering::Acquire) {
            return false;
        }
        map.copy_from(i * chunk, part);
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
