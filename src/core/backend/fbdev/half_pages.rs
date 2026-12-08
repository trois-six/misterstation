//! Half-size frames on the two UI pages (MiSTer's menu core, P1080-6).
//!
//! While a full-screen animation runs, the software renderer draws a frame
//! of half the screen's size (`renderer::software::half`). It goes into
//! the page the core does not show, as the full-size frames do
//! ([`PageFlip::next`], the same wait), in the page's top-left corner with
//! the framebuffer's stride, and the table shows that page as a
//! framebuffer of half the size in the same window (the core's nearest
//! 2x: `compositor::show_half_page`). No third page, no memory. The same
//! goes for the frames halved along one axis only (960x1080 or 1920x540,
//! Q1 of the software renderer's `ladder`): any frame up to the
//! framebuffer's size goes into the page's corner.
//!
//! What each page holds is tracked apart for the two sizes: the
//! full-size frames' [`PageFlip`] learns that the page no longer holds a
//! full-size frame (the next full-size frame into either page copies it
//! whole), and a second [`PageFlip`] of the half-size frames gives each
//! half-size frame the rectangles its page missed (this frame's and the
//! previous one's, the whole frame after a full-size one).

use super::{Blitter, FlipCore, NextPage, PageFlip, PixelFormat, Placement};
use crate::core::renderer::Rect;

/// A half-size frame: its pixels, width, height and the rectangles
/// changed since the last one.
pub(crate) type HalfFrame<'a> = (&'a [u32], i32, i32, &'a [Rect]);

/// The half-size frames' side of the two pages.
#[derive(Debug)]
pub(crate) struct HalfPages {
    /// Copies a half-size frame into a page's top-left corner.
    blitter: Blitter,
    /// What each page holds of the half-size frames.
    pages: PageFlip,
    /// The size of the last half-size frame (a frame of another size
    /// starts afresh: the pages hold another picture).
    size: (i32, i32),
}

impl HalfPages {
    /// For a framebuffer of `format` with lines of `line_length` bytes,
    /// placed as `p`: only when the screen is the whole framebuffer, as
    /// is (no offset, no rotation, an even size), where a frame of half
    /// its size shown 2x covers it (or half along one axis, scaled 2x
    /// along that one).
    pub(crate) fn new(format: PixelFormat, line_length: usize, p: &Placement) -> Option<Self> {
        let whole = p.screen_offset_x == 0
            && p.screen_offset_y == 0
            && p.screen_rotate == 0
            && p.window_width == p.fb_width
            && p.window_height == p.fb_height
            && p.fb_width > 0
            && p.fb_height > 0
            && p.fb_width % 2 == 0
            && p.fb_height % 2 == 0;
        if !whole {
            return None;
        }
        // (the frames are copied as they are, into the page's corner: up
        // to the framebuffer's size)
        let (w, h) = (p.fb_width, p.fb_height);
        let placement = Placement {
            fb_width: w,
            fb_height: h,
            window_width: w,
            window_height: h,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        };
        Some(Self {
            blitter: Blitter::new(format, line_length, placement).ok()?,
            pages: PageFlip::default(),
            size: (0, 0),
        })
    }

    /// Whether a half-size frame can be shown now: the two pages in use
    /// (`pages_in_use`), the core applying the tables, Main showing the
    /// framebuffer (as the last [`PageFlip::next`] of `flip` found).
    pub(crate) fn eligible(&self, flip: &PageFlip, pages_in_use: bool) -> bool {
        pages_in_use && !flip.stalled && !flip.hidden
    }

    /// Shows `frame` ([`HalfFrame`]): into the page the core does not show,
    /// as a full-size frame goes ([`PageFlip::next`] of `flip`, `core`),
    /// in its top-left corner (`pages`: both pages, page `n` at `n` times
    /// half their length), then `show(page)` (the table shows it scaled
    /// 2x at the end of the frame). False, nothing written, when frames go
    /// to page 0 (the core stalled, Main hides the framebuffer). `wait`:
    /// the time spent waiting for the core to leave the page (the frame
    /// pacing's, P1080-5).
    pub(crate) fn present(
        &mut self,
        flip: &mut PageFlip,
        core: &mut dyn FlipCore,
        pages: &mut [u8],
        (frame, width, height, rects): HalfFrame<'_>,
        show: &mut dyn FnMut(usize),
        wait: &mut std::time::Duration,
    ) -> bool {
        let start = std::time::Instant::now();
        let next = flip.next(core);
        *wait = start.elapsed();
        let NextPage::Flip { page, .. } = next else {
            return false;
        };
        let size = pages.len() / 2;
        let dst = &mut pages[page * size..(page + 1) * size];
        self.copy(flip, page, frame, width, height, rects, dst);
        show(page);
        true
    }

    /// The page a half-size frame drawn by another (MiSTer's rasterizer,
    /// the whole frame) goes into: the one the core does not show, as for
    /// [`present`](Self::present) ([`PageFlip::next`] of `flip`, `core`;
    /// `wait`: the time spent waiting for the core to leave it). `None`
    /// when frames go to page 0. The frame is shown later, once drawn
    /// ([`shown_drawn`](Self::shown_drawn)), or left in the page.
    pub(crate) fn page_for_drawn(
        flip: &mut PageFlip,
        core: &mut dyn FlipCore,
        wait: &mut std::time::Duration,
    ) -> Option<usize> {
        let start = std::time::Instant::now();
        let next = flip.next(core);
        *wait = start.elapsed();
        match next {
            NextPage::Flip { page, .. } => Some(page),
            NextPage::Single => None,
        }
    }

    /// `page` ([`page_for_drawn`](Self::page_for_drawn)) holds a drawn
    /// half-size frame of `size`: `flip` and the half-size frames learn
    /// it, and `show(page)` shows it.
    pub(crate) fn shown_drawn(
        &mut self,
        flip: &mut PageFlip,
        size: (i32, i32),
        page: usize,
        show: &mut dyn FnMut(usize),
    ) {
        // (the other page holds no recent half-size frame of the CPU's:
        // the next copied one goes whole into either)
        self.pages = PageFlip::default();
        self.size = size;
        flip.presented_half(page);
        show(page);
    }

    /// Copies the half-size `frame` (`width` x `height`, `rects` changed
    /// since the last half-size frame) into `page` (`dst`: its memory),
    /// which [`PageFlip::next`] of `flip` gave; `flip` learns that the
    /// page holds no full-size frame.
    #[allow(clippy::too_many_arguments)]
    fn copy(
        &mut self,
        flip: &mut PageFlip,
        page: usize,
        frame: &[u32],
        width: i32,
        height: i32,
        rects: &[Rect],
        dst: &mut [u8],
    ) {
        // a full-size frame went to a page since the last half-size one:
        // neither page holds a recent half-size frame
        if flip.valid.iter().any(|&v| v) || self.size != (width, height) {
            self.pages = PageFlip::default();
            self.size = (width, height);
        }
        let copy = self.pages.plan(page, rects, Rect::new(0, 0, width, height));
        for &r in copy.rects() {
            self.blitter.blit(frame, width, height, r, dst);
        }
        self.pages.presented(page, rects);
        flip.presented_half(page);
    }
}

impl PageFlip {
    /// `page` got a half-size frame: it holds no full-size frame, and the
    /// other one is two frames behind (the next full-size frame copies
    /// the whole frame into either).
    fn presented_half(&mut self, page: usize) {
        self.valid = [false; 2];
        self.front = page;
        self.last = Default::default();
    }
}

#[cfg(test)]
mod tests;
