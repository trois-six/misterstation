use std::cell::RefCell;
use std::rc::Rc;

use super::super::tests::{Rng, random_background, random_bounded_quad, random_bounds, tilt};
use super::super::{Backend, DisplayList, Rect, SoftwareBackend, Surface, Swap, rasterize};
use super::BandPage;
use crate::core::backend::fbdev::{CoreState, FlipCore, NextPage, PageFlip};
use crate::core::renderer::{Blend, DrawCmd};

/// Where the screen lies in a test page: rows below its top, pixels right
/// of its left edge, pixels from a page row to the next past the screen.
const TOP: usize = 2;
const LEFT: usize = 3;
const PAD: usize = 5;

/// What the pages' pixels outside the screen hold (never written).
const MARGIN: u32 = 0xDEAD_BEEF;

/// What the test and its surface share.
#[derive(Default)]
struct Shared {
    /// The whole frame the page shown must hold after the next present.
    expected: Vec<u32>,
    /// A refresh passed since the last frame was shown: the core applied
    /// its table and left the other page.
    refresh: bool,
    /// Frames shown, those copied band by band, and what went wrong.
    shown: u32,
    banded: u32,
    errors: Vec<String>,
}

/// MiSTer's core as the pages see it: it applies a table at the next
/// blank.
struct Core {
    applied: bool,
}

impl FlipCore for Core {
    fn state(&mut self) -> CoreState {
        CoreState {
            shown: true,
            applied: self.applied,
            frame: 0,
        }
    }

    fn wait_vsync(&mut self) {
        self.applied = true;
    }

    fn settle(&mut self) {}
}

/// The fbdev surface's two pages, with the same [`PageFlip`]: the frames
/// copied after they are drawn ([`Surface::present_rects`]) or band by
/// band ([`Surface::band_page`]) into the page the core does not read.
struct Pages {
    width: i32,
    height: i32,
    stride: usize,
    pages: [Vec<u32>; 2],
    flip: PageFlip,
    core: Core,
    banded: Option<usize>,
    shared: Rc<RefCell<Shared>>,
}

impl Pages {
    fn new(width: i32, height: i32) -> (Self, Rc<RefCell<Shared>>) {
        let stride = width as usize + PAD;
        let len = (TOP + height as usize + 1) * stride;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let pages = Self {
            width,
            height,
            stride,
            pages: [vec![MARGIN; len], vec![MARGIN; len]],
            flip: PageFlip::default(),
            core: Core { applied: true },
            banded: None,
            shared: Rc::clone(&shared),
        };
        (pages, shared)
    }

    /// A refresh since the last frame: the core left the other page.
    fn blank(&mut self) {
        if std::mem::take(&mut self.shared.borrow_mut().refresh) {
            self.core.applied = true;
        }
    }

    /// The table shows `page` from the next blank on: checks that it holds
    /// the frame, and nothing outside the screen.
    fn show(&mut self, page: usize, banded: bool) {
        self.core.applied = false;
        let mut shared = self.shared.borrow_mut();
        shared.shown += 1;
        shared.banded += u32::from(banded);
        let frame = shared.shown;
        let (w, h) = (self.width as usize, self.height as usize);
        let px = &self.pages[page];
        for y in 0..TOP + h + 1 {
            for x in 0..self.stride {
                let got = px[y * self.stride + x];
                let inside = (TOP..TOP + h).contains(&y) && (LEFT..LEFT + w).contains(&x);
                let want = if inside {
                    shared.expected[(y - TOP) * w + x - LEFT]
                } else {
                    MARGIN
                };
                if got != want && shared.errors.len() < 8 {
                    shared.errors.push(format!(
                        "frame {frame} (banded: {banded}), page {page}, ({x}, {y}): {got:08x} instead of {want:08x}"
                    ));
                }
            }
        }
    }
}

impl Surface for Pages {
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
        self.present_rects(frame, width, height, &[dirty], dirty);
    }

    fn present_rects(&mut self, frame: &[u32], width: i32, height: i32, rects: &[Rect], _: Rect) {
        self.blank();
        let NextPage::Flip { page, .. } = self.flip.next(&mut self.core) else {
            panic!("frames go to page 0");
        };
        let copy = self
            .flip
            .plan(page, rects, Rect::new(0, 0, width, height));
        for r in copy.rects() {
            for y in r.y..r.y + r.h {
                let src = (y * width + r.x) as usize;
                let dst = (TOP + y as usize) * self.stride + LEFT + r.x as usize;
                self.pages[page][dst..dst + r.w as usize]
                    .copy_from_slice(&frame[src..src + r.w as usize]);
            }
        }
        self.flip.presented(page, rects);
        self.show(page, false);
    }

    fn band_page(&mut self, width: i32, height: i32, rects: &[Rect]) -> Option<BandPage<'_>> {
        assert_eq!((width, height), (self.width, self.height));
        self.blank();
        let page = self.flip.ready(&mut self.core)?;
        let copy = self
            .flip
            .plan(page, rects, Rect::new(0, 0, width, height));
        self.banded = Some(page);
        let start = TOP * self.stride + LEFT;
        BandPage::new(
            &mut self.pages[page][start..],
            self.stride,
            width,
            height,
            copy.rects(),
        )
    }

    fn band_page_done(&mut self, rects: &[Rect]) {
        let page = self.banded.take().expect("a band page was given");
        self.flip.presented(page, rects);
        self.show(page, true);
    }

    fn synced(&self) -> bool {
        true
    }
}

/// Random screens (a background and still layers, some turned), layers
/// moving, fading and turning over them, still frames, forced repaints,
/// a whole-screen fade now and then; `refresh` decides whether a refresh
/// passed before each frame.
fn check_pages(seed: u64, bands: &[(i32, u64)], frames: u32) -> (u32, u32) {
    let (w, h) = (83, 57);
    let mut rng = Rng(seed);
    let (mut shown, mut banded) = (0, 0);
    for &(rows, parallel) in bands {
        let (pages, shared) = Pages::new(w, h);
        let mut backend = SoftwareBackend::new(w, h, Box::new(pages));
        backend.test_bands = Some((rows, parallel));
        let mut base: Vec<DrawCmd> = Vec::new();
        let mut movers: Vec<DrawCmd> = Vec::new();
        let mut prev = DisplayList::new();
        for i in 0..frames {
            if i % 60 == 0 {
                let mut bg = random_background(&mut rng, w, h);
                bg.bounds = random_bounds(&bg);
                base = vec![bg];
                for _ in 0..rng.below(5) {
                    let mut q = random_bounded_quad(&mut rng, w, h);
                    if rng.below(5) == 0 {
                        tilt(&mut q, rng.coord(-9.0, 9.0));
                    }
                    base.push(q);
                }
                movers = (0..1 + rng.below(3))
                    .map(|_| random_bounded_quad(&mut rng, w, h))
                    .collect();
            } else if rng.below(8) != 0 {
                for m in &mut movers {
                    match rng.below(4) {
                        0 => {
                            let alpha = rng.below(256);
                            for v in &mut m.verts {
                                v.col = (v.col & !0xFF) | alpha;
                            }
                        }
                        1 => tilt(m, rng.coord(-2.0, 2.0)),
                        _ => {
                            let (dx, dy) = (rng.coord(-5.0, 5.0), rng.coord(-3.0, 3.0));
                            for v in &mut m.verts {
                                v.pos.x += dx;
                                v.pos.y += dy;
                            }
                            m.bounds = random_bounds(m);
                        }
                    }
                }
            }
            let mut cmds: Vec<DrawCmd> = base.iter().chain(&movers).cloned().collect();
            if rng.below(6) == 0 {
                // a view fade: a translucent black rectangle over the screen
                let mut fade = random_bounded_quad(&mut rng, w, h);
                let alpha = rng.below(256);
                for (v, (x, y)) in fade.verts.iter_mut().zip([
                    (0.0, 0.0),
                    (0.0, h as f32),
                    (w as f32, 0.0),
                    (w as f32, h as f32),
                ]) {
                    v.pos.x = x;
                    v.pos.y = y;
                    v.col = alpha;
                }
                fade.texture = None;
                fade.tex_version = 0;
                (fade.src, fade.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
                fade.clip = Rect::new(0, 0, w, h);
                fade.bounds = random_bounds(&fade);
                cmds.push(fade);
            }
            let list = DisplayList::from_cmds(&cmds);
            {
                let mut s = shared.borrow_mut();
                s.expected = rasterize(&list, w, h);
                s.refresh = rng.below(3) != 0;
            }
            let forced = rng.below(40) == 0;
            let before = shared.borrow().shown;
            backend.render_list(&list, &prev, forced);
            let s = shared.borrow();
            assert!(
                s.errors.is_empty(),
                "seed {seed:x}, bands of {rows} rows, two threads from {parallel} pixels: {:?}",
                s.errors
            );
            // a frame drawn is shown, synced
            if s.shown != before {
                assert_eq!(backend.last_swap(), Swap::Synced, "frame {i}");
            }
            drop(s);
            prev = list;
        }
        let s = shared.borrow();
        shown += s.shown;
        banded += s.banded;
    }
    (shown, banded)
}

/// The page shown holds the whole frame after every frame, whether it
/// was copied after the frame (the page not free yet) or band by band
/// (bands of many heights, on one and two threads), and nothing outside
/// the screen is written.
#[test]
fn bands_copied_as_drawn_give_the_frame() {
    let bands = [
        (1, u64::MAX),
        (4, 0),
        (7, u64::MAX),
        (7, 0),
        (16, 0),
        (57, 0),
    ];
    let (shown, banded) = check_pages(0x5EED_BA4D, &bands, 300);
    assert!(banded > 500, "{banded} of {shown} frames copied band by band");
    assert!(shown - banded > 200, "{banded} of {shown} frames copied band by band");
}

/// A page that cannot hold the screen as asked is refused.
#[test]
fn a_band_page_must_hold_the_screen() {
    let mut px = vec![0; 10 * 4 + 6];
    assert!(BandPage::new(&mut px, 10, 6, 5, &[]).is_some());
    assert!(BandPage::new(&mut px, 10, 7, 5, &[]).is_none());
    assert!(BandPage::new(&mut px, 5, 6, 5, &[]).is_none());
    assert!(BandPage::new(&mut px, 10, 0, 5, &[]).is_none());
    assert!(BandPage::new(&mut px[..45], 10, 6, 5, &[]).is_none());
}
