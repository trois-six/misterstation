//! Bands copied to the display's page as they are drawn (MiSTerStation,
//! not in ES; S1 of the performance study of 2026-11-29).
//!
//! With MiSTer's two UI pages, a frame was drawn into the renderer's frame,
//! then the main thread copied its dirty rectangles into the page the core
//! does not show: 13 ms for a whole 1080p frame (measured on the board),
//! serial while the helper thread sleeps, the frame read back from RAM. The
//! reason not to copy each band as soon as it is drawn (one framebuffer,
//! scanned out while it is written: a frame drawn in more than a refresh
//! would tear) went away with the two pages: the page being written is not
//! the one shown.
//!
//! So when the page is free before the frame is drawn (the core left it:
//! the previous frame was published at least a refresh ago), the surface
//! hands it over ([`Surface::band_page`](super::Surface::band_page)) with
//! the rectangles it needs (this frame's changes and what that page
//! missed), and each band is copied into it by the thread that drew it,
//! right after drawing it, while its rows are still in the L2 cache
//! (`BAND_PIXELS`: the two threads' bands fit in the DE10-Nano's 512 KB):
//! the copy is shared by both threads and reads the cache instead of RAM
//! (measured on the board: 956 against 760 MB/s for one thread). The rows
//! of those rectangles outside the dirty area are bands too, copied from
//! the frame as they are. The page gets the frame's pixels, copied by the
//! same kernel ([`copy_pixels`]); the surface then shows it at the end of
//! the frame, as before ([`Surface::band_page_done`](super::Surface::band_page_done)).
//!
//! A page not yet free (a fast frame, published less than a refresh after
//! the previous one), a frame with a video key (its second pass changes the
//! frame after the bands) or with screen effects (applied by the
//! surface's own copy) keep the copy after the frame.
//!
//! **Free when unused**: a call to the surface per drawn frame (`None`
//! without the menu core's two pages); no memory, no thread.

use super::{DirtyRects, Rect, Target, copy_pixels};

/// A page of the display the bands of a frame are copied into as they are
/// drawn ([`Surface::band_page`](super::Surface::band_page)).
pub struct BandPage<'a> {
    /// The page from the screen's first pixel: screen pixel (`x`, `y`) is
    /// `px[y * stride + x]`.
    px: &'a mut [u32],
    stride: usize,
    /// The screen's rectangles to copy into it.
    copy: DirtyRects,
}

impl<'a> BandPage<'a> {
    /// The page `px` of a `width` x `height` screen, screen pixel (`x`,
    /// `y`) at `px[y * stride + x]`, to get the `copy` rectangles of the
    /// frame (its changes and what the page missed). `None` when `px`
    /// cannot hold the screen that way.
    pub fn new(
        px: &'a mut [u32],
        stride: usize,
        width: i32,
        height: i32,
        copy: &[Rect],
    ) -> Option<Self> {
        let (w, h) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        if w == 0 || h == 0 || stride < w || px.len() < (h - 1) * stride + w {
            return None;
        }
        let screen = Rect::new(0, 0, width, height);
        let mut rects = DirtyRects::default();
        for r in copy {
            rects.add(r.intersect(&screen));
        }
        Some(Self {
            px,
            stride,
            copy: rects,
        })
    }

    /// The page's pixels, its stride and the rectangles to copy.
    pub(super) fn into_parts(self) -> (&'a mut [u32], usize, DirtyRects) {
        (self.px, self.stride, self.copy)
    }
}

/// Copies the parts of `copy` (screen rectangles) inside the rows of band
/// `t` (drawn: all its rows hold the frame's pixels) into `page`, the same
/// rows of the display's page, a row every `stride` pixels.
pub(super) fn copy_band(t: &Target<'_>, page: &mut [u32], stride: usize, copy: &[Rect]) {
    let rows = (t.px.len() / t.stride.max(1) as usize) as i32;
    let band = Rect::new(0, t.top, t.stride, rows);
    for r in copy {
        let r = r.intersect(&band);
        if r.is_empty() {
            continue;
        }
        let (x0, x1) = (r.x as usize, (r.x + r.w) as usize);
        for y in r.y - t.top..r.y - t.top + r.h {
            let src = y as usize * t.stride as usize;
            let dst = y as usize * stride;
            copy_pixels(&mut page[dst + x0..dst + x1], &t.px[src + x0..src + x1]);
        }
    }
}

#[cfg(test)]
mod tests;
