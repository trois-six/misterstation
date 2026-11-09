//! The PDF part of Batocera's image viewer (`loadPdf`, J1), feature
//! `pdf` (PC and Raspberry Pi builds; never the DE10-Nano's).
//!
//! Batocera runs poppler's `pdfinfo` and `pdftoppm`, which write each page
//! as a JPEG to a temporary folder. MiSTerStation renders the pages in
//! memory with `hayro`, a pure-Rust PDF rasterizer (Apache-2.0 / MIT, no C
//! library, no external tool, nothing written to disk): the page shown is
//! rendered at the screen's size, the zoomed page at 300 dpi (Batocera's),
//! bounded. A large file (over 16 MB) is mapped, not read, so a large
//! magazine costs page cache, not memory.

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::pages::Rgba;
use crate::core::sys::mmap::FileBytes;

/// The largest PDF read into memory; a larger one is mapped (its pages
/// cost page cache, read when a page is rendered). A manual or magazine on
/// removable storage or a network share could be truncated or vanish while
/// it is viewed: a read file cannot fault (`SIGBUS`) then, and most
/// manuals are a few MB; reading 16 MB takes well under a second on the
/// Pi's SD card, the memory is freed when the viewer closes.
const PDF_MAP_ABOVE: usize = 16 * 1024 * 1024;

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
        let data = FileBytes::open(std::path::Path::new(path), PDF_MAP_ABOVE)?;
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
