//! The pages of a document (CBZ, PDF) and the thread rendering them while
//! a viewer is open.
//!
//! Lean: Batocera extracts or renders every page up front, to files in a
//! temporary folder, on a thread pool. Here one thread lives while the
//! viewer is open: it renders the page shown and its two neighbours (the
//! others are skipped when the reader turned the page in the meantime),
//! to the screen's size, in memory; the viewer keeps at most those three
//! textures. The thread ends when the viewer closes.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use super::cbz;
#[cfg(feature = "pdf")]
use super::pdf;
use crate::core::image_io;
use crate::core::window::UiThread;

/// Decoded pixels: straight-alpha RGBA, rows bottom-up (`ImageIO`'s
/// order, what textures take).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

/// The kinds of documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cbz,
    Pdf,
}

impl Kind {
    /// The kind of `path` by its extension (`.cbz`, `.pdf`), when this
    /// build can show it.
    pub fn of(path: &str) -> Option<Self> {
        let lower = path.to_lowercase();
        if lower.ends_with(".cbz") {
            return Some(Self::Cbz);
        }
        if lower.ends_with(".pdf") && cfg!(feature = "pdf") {
            return Some(Self::Pdf);
        }
        None
    }
}

/// An open document.
pub enum Document {
    Cbz(cbz::Archive),
    #[cfg(feature = "pdf")]
    Pdf(pdf::Document),
}

impl Document {
    /// Opens `path`; `None` when it is not a document of this build, or is
    /// empty or invalid.
    pub fn open(path: &str) -> Option<Self> {
        let doc = match Kind::of(path)? {
            Kind::Cbz => Self::Cbz(cbz::Archive::open(path).ok()?),
            #[cfg(feature = "pdf")]
            Kind::Pdf => Self::Pdf(pdf::Document::open(path)?),
            #[cfg(not(feature = "pdf"))]
            Kind::Pdf => return None,
        };
        (doc.page_count() > 0).then_some(doc)
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        match self {
            Self::Cbz(a) => a.page_count(),
            #[cfg(feature = "pdf")]
            Self::Pdf(d) => d.page_count(),
        }
    }

    /// Renders page `index` to fit `max_w` x `max_h`; zoomed, larger (the
    /// image's own size, 300 dpi for a PDF).
    pub fn render(&mut self, index: usize, max_w: u32, max_h: u32, zoom: bool) -> Option<Rgba> {
        match self {
            Self::Cbz(a) => {
                let data = a.read_page(index).ok()?;
                let (max_w, max_h) = if zoom {
                    (ZOOM_MAX_SIDE, ZOOM_MAX_SIDE)
                } else {
                    (max_w, max_h)
                };
                decode_to_fit(&data, max_w, max_h)
            }
            #[cfg(feature = "pdf")]
            Self::Pdf(d) => d.render(index, max_w, max_h, zoom.then_some(pdf::ZOOM_DPI)),
        }
    }
}

/// The longest side of a zoomed page.
const ZOOM_MAX_SIDE: u32 = 4096;

/// Decodes an image held in memory and shrinks it to fit `max_w` x
/// `max_h` (never enlarges): the memory a page takes is the screen's, not
/// the scan's.
pub fn decode_to_fit(data: &[u8], max_w: u32, max_h: u32) -> Option<Rgba> {
    let (pixels, width, height) = image_io::load_from_memory_rgba32(data);
    if pixels.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let image = Rgba {
        pixels,
        width,
        height,
    };
    Some(shrink_to_fit(
        image,
        max_w.max(1) as usize,
        max_h.max(1) as usize,
    ))
}

/// Shrinks `image` to fit `max_w` x `max_h` keeping its proportions (box
/// filter: each output pixel averages the source pixels it covers).
pub fn shrink_to_fit(image: Rgba, max_w: usize, max_h: usize) -> Rgba {
    let (w, h) = (image.width, image.height);
    if w <= max_w && h <= max_h {
        return image;
    }
    let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
    let nw = ((w as f64 * scale).round() as usize).clamp(1, max_w);
    let nh = ((h as f64 * scale).round() as usize).clamp(1, max_h);

    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let sy0 = y * h / nh;
        let sy1 = ((y + 1) * h / nh).max(sy0 + 1).min(h);
        for x in 0..nw {
            let sx0 = x * w / nw;
            let sx1 = ((x + 1) * w / nw).max(sx0 + 1).min(w);
            let mut sum = [0u32; 4];
            for sy in sy0..sy1 {
                let row = &image.pixels[(sy * w + sx0) * 4..(sy * w + sx1) * 4];
                for px in row.as_chunks::<4>().0 {
                    for c in 0..4 {
                        sum[c] += u32::from(px[c]);
                    }
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)) as u32;
            let o = (y * nw + x) * 4;
            for c in 0..4 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    Rgba {
        pixels: out,
        width: nw,
        height: nh,
    }
}

/// A rendered page (`image` is `None` when it could not be rendered).
pub struct Rendered {
    pub index: usize,
    pub image: Option<Rgba>,
}

/// What the viewer and its thread share.
#[derive(Default)]
struct State {
    requests: VecDeque<usize>,
    results: Vec<Rendered>,
    /// The page shown: requests further than one page from it are
    /// dropped.
    shown: usize,
    /// The number of pages (wrapping neighbours).
    count: usize,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// The rendering thread of an open document.
pub struct PageLoader {
    shared: Arc<Shared>,
}

impl PageLoader {
    /// Starts the thread rendering the pages of `doc` to fit `max_w` x
    /// `max_h`; `ui` is woken when a page is ready. `None` when no thread
    /// can be started.
    pub fn start(doc: Document, max_w: u32, max_h: u32, ui: UiThread) -> Option<Self> {
        let count = doc.page_count();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                count,
                ..State::default()
            }),
            wake: Condvar::new(),
        });
        let thread_shared = shared.clone();
        let mut doc = doc;
        std::thread::Builder::new()
            .name("es-pages".to_owned())
            .spawn(move || {
                loop {
                    let request = {
                        let mut state = thread_shared
                            .state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        loop {
                            if state.closed {
                                return;
                            }
                            if let Some(index) = state.requests.pop_front() {
                                if is_near(index, state.shown, state.count) {
                                    break index;
                                }
                                continue;
                            }
                            state = thread_shared
                                .wake
                                .wait(state)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                    };
                    let image = doc.render(request, max_w, max_h, false);
                    let mut state = thread_shared
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if state.closed {
                        return;
                    }
                    state.results.push(Rendered {
                        index: request,
                        image,
                    });
                    drop(state);
                    ui.wake();
                }
            })
            .ok()?;
        Some(Self { shared })
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner))
    }

    /// The page shown changed to `index`.
    pub fn set_shown(&self, index: usize) {
        self.with(|s| s.shown = index);
    }

    /// Asks for page `index`.
    pub fn request(&self, index: usize) {
        self.with(|s| {
            if !s.requests.contains(&index) {
                s.requests.push_back(index);
            }
        });
        self.shared.wake.notify_one();
    }

    /// The pages rendered since the last call.
    pub fn take_results(&self) -> Vec<Rendered> {
        self.with(|s| std::mem::take(&mut s.results))
    }
}

impl Drop for PageLoader {
    /// Ends the thread (after the page it renders, if any); not joined.
    fn drop(&mut self) {
        self.with(|s| {
            s.closed = true;
            s.requests.clear();
            s.results.clear();
        });
        self.shared.wake.notify_one();
    }
}

/// Whether `index` is the page shown or one of its neighbours (the pages
/// wrap around).
pub fn is_near(index: usize, shown: usize, count: usize) -> bool {
    if count == 0 {
        return false;
    }
    let prev = (shown + count - 1) % count;
    let next = (shown + 1) % count;
    index == shown || index == prev || index == next
}
