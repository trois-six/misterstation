//! The PDF part of Batocera's image viewer (`loadPdf`, J1), feature
//! `pdf` (PC and Raspberry Pi builds; never the DE10-Nano's).
//!
//! Batocera runs poppler's `pdfinfo` and `pdftoppm`, which write each page
//! as a JPEG to a temporary folder. MiSTerStation renders the pages in
//! memory with `hayro`, a pure-Rust PDF rasterizer (Apache-2.0 / MIT, no C
//! library, no external tool, nothing written to disk): the page shown is
//! rendered at the screen's size, the zoomed page at 300 dpi (Batocera's),
//! bounded. The file is mapped, not read, so a large magazine costs page
//! cache, not memory.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::pages::Rgba;

/// A read-only memory mapping of a file.
struct Mapped {
    ptr: *mut libc::c_void,
    len: usize,
}

// SAFETY: the mapping is read-only and never changes while it lives; the
// pointer is only read through `as_ref`.
unsafe impl Send for Mapped {}
// SAFETY: as above, shared reads only.
unsafe impl Sync for Mapped {}

impl Mapped {
    fn open(path: &str) -> Option<Self> {
        let file = File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 {
            return None;
        }
        // SAFETY: a fresh private read-only mapping of an open file; the
        // result is checked. (A file truncated while it is viewed makes
        // reads past its end fault, as with `pdftoppm`.)
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        (ptr != libc::MAP_FAILED).then_some(Self { ptr, len })
    }
}

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `ptr` maps `len` readable bytes until `drop`.
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: unmaps what `open` mapped.
        unsafe {
            libc::munmap(self.ptr, self.len);
        }
    }
}

/// An open PDF document.
pub struct Document {
    pdf: Pdf,
}

/// The longest side of a rendered page, in pixels (the zoomed page of a
/// large poster would need gigabytes at 300 dpi).
const MAX_SIDE: f32 = 4096.0;

/// Batocera's zoom resolution (`extractPdfImages(..., 300)`).
pub const ZOOM_DPI: f32 = 300.0;

impl Document {
    /// Opens `path` (`getPdfPageCount` > 0).
    pub fn open(path: &str) -> Option<Self> {
        let data = Mapped::open(path)?;
        let pdf = Pdf::new(Arc::new(data)).ok()?;
        (!pdf.pages().is_empty()).then_some(Self { pdf })
    }

    /// `getPdfPageCount`.
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Renders page `index` to fit `max_w` x `max_h` (or at `dpi` when
    /// given), on white; rows bottom-up like `ImageIO`.
    pub fn render(&self, index: usize, max_w: u32, max_h: u32, dpi: Option<f32>) -> Option<Rgba> {
        let pages = self.pdf.pages();
        let page = pages.get(index)?;
        let (w, h) = page.render_dimensions();
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut scale = match dpi {
            // PDF units are points (1/72 inch)
            Some(dpi) => dpi / 72.0,
            None => (max_w as f32 / w).min(max_h as f32 / h),
        };
        scale = scale.min(MAX_SIDE / w.max(h)).max(0.01);

        let cache = RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let width = usize::from(pixmap.width());
        let height = usize::from(pixmap.height());
        if width == 0 || height == 0 {
            return None;
        }
        // opaque on white: premultiplied is straight alpha
        let mut pixels = pixmap.data_as_u8_slice().to_vec();
        crate::core::image_io::flip_pixels_vert(&mut pixels, width, height);
        Some(Rgba {
            pixels,
            width,
            height,
        })
    }
}
