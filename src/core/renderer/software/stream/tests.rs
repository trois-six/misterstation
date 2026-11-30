use std::cell::RefCell;
use std::rc::Rc;

use super::super::tests::{Rng, random_background, random_bounded_quad, random_bounds, tilt};
use super::super::{
    Backend, DisplayList, Rect, SoftwareBackend, Surface, Swap, layer_cache, rasterize,
};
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
    /// Gives the page to the bands (false: today's copy after the frame).
    bands: bool,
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
            bands: true,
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
        let copy = self.flip.plan(page, rects, Rect::new(0, 0, width, height));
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
        if !self.bands {
            return None;
        }
        self.blank();
        let page = self.flip.ready(&mut self.core)?;
        let copy = self.flip.plan(page, rects, Rect::new(0, 0, width, height));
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
/// captures, a whole-screen fade now and then and runs of a fading view
/// (whole-screen frames, streamed); a refresh passes before two frames in
/// three.
fn check_pages(seed: u64, bands: &[(i32, u64)], frames: u32) -> Counts {
    let (w, h) = (83, 57);
    let mut rng = Rng(seed);
    let mut counts = Counts::default();
    for (k, &(rows, parallel)) in bands.iter().enumerate() {
        let (pages, shared) = Pages::new(w, h);
        let mut backend = SoftwareBackend::new(w, h, Box::new(pages));
        backend.test_bands = Some((rows, parallel));
        // the layer cache on every frame half of the time (the screen is
        // too small for its rules)
        backend.layers.force = k % 2 == 0;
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
            } else if rng.below(8) != 0 && !(25..40).contains(&(i % 60)) {
                // (a still view under the fade's end: the layer cache
                // holds it)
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
            // a view fade running (whole-screen frames in a row, streamed),
            // its alpha now and then the same (a still frame), or a fade
            // now and then
            let fading = (20..40).contains(&(i % 60));
            if fading || rng.below(6) == 0 {
                // a view fade: a translucent black rectangle over the screen
                let mut fade = random_bounded_quad(&mut rng, w, h);
                let alpha = if fading && rng.below(5) != 0 {
                    (i % 60 - 20) * 13
                } else {
                    rng.below(256)
                };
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
            // a capture reads the frame on display, whole
            if rng.below(30) == 0 {
                let mut got = Vec::new();
                assert!(backend.capture_shown(&list, &mut |px, _, _| got = px.to_vec()));
                assert!(got == shared.borrow().expected, "capture, frame {i}");
            }
            prev = list;
        }
        let s = shared.borrow();
        counts.shown += s.shown;
        counts.banded += s.banded;
        counts.streamed += backend.stream.streamed;
        counts.fused += backend.stream.fused;
        counts.from_cache += backend.stream.from_cache;
    }
    counts
}

/// What [`check_pages`] saw: frames shown, copied band by band, streamed;
/// bands whose last layer was applied while copying, from the layer cache.
#[derive(Debug, Default)]
struct Counts {
    shown: u32,
    banded: u32,
    streamed: u32,
    fused: u64,
    from_cache: u64,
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
    let c = check_pages(0x5EED_BA4D, &bands, 300);
    assert!(c.banded > 500, "{c:?}");
    assert!(c.shown - c.banded > 200, "{c:?}");
    assert!(c.streamed > 100, "{c:?}");
    // a fade's bands, from the band buffers and from the layer cache
    assert!(c.fused > 200, "{c:?}");
    assert!(c.from_cache > 20, "{c:?}");
}

/// M9 of the performance study: under ES's view fade (a still view, a
/// black rectangle over the screen whose alpha changes every frame), the
/// layer cache holds the view, by its own rules, from the fade's second
/// frame: carbon's system view at 1280x720 (the benchmark scene). Its
/// streamed bands then go from the cache through the fade to the page,
/// and the page holds the frame.
#[test]
fn the_layer_cache_holds_the_view_under_a_fade() {
    let _lock = crate::core::test_lock::lock();
    let (w, h) = (1280, 720);
    let (_, view) = super::super::tests::bench_scenes()
        .into_iter()
        .find(|(name, _)| *name == "system view")
        .expect("carbon's system view");
    let cmds = view.to_draw_cmds();
    let (pages, shared) = Pages::new(w, h);
    let mut backend = SoftwareBackend::new(w, h, Box::new(pages));
    let mut prev = DisplayList::new();
    for step in 0..12u32 {
        let mut frame = cmds.clone();
        let mut fade = cmds[0].clone();
        for (v, (x, y)) in fade.verts.iter_mut().zip([
            (0.0, 0.0),
            (0.0, h as f32),
            (w as f32, 0.0),
            (w as f32, h as f32),
        ]) {
            v.pos.x = x;
            v.pos.y = y;
            v.col = 20 * step + 10;
        }
        fade.texture = None;
        fade.tex_version = 0;
        (fade.src, fade.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        fade.clip = Rect::new(0, 0, w, h);
        fade.bounds = Rect::new(0, 0, w, h);
        frame.push(fade);
        let list = DisplayList::from_cmds(&frame);
        {
            let mut s = shared.borrow_mut();
            s.expected = rasterize(&list, w, h);
            s.refresh = true;
        }
        backend.render_list(&list, &prev, false);
        assert!(
            shared.borrow().errors.is_empty(),
            "{:?}",
            shared.borrow().errors
        );
        prev = list;
    }
    assert!(backend.layers.saves > 0, "the view is not cached");
    assert!(backend.layers.copies > 0, "the view is not copied");
    assert!(backend.stream.streamed >= 10, "{}", backend.stream.streamed);
    assert!(
        backend.stream.from_cache > 0,
        "{}",
        backend.stream.from_cache
    );
}

/// Streamed frames: whole-screen frames in a row go to the page alone
/// (the frame is stale, then repainted whole by the first frame that is
/// not whole), through the band buffers, which are freed once unused.
#[test]
fn whole_frames_in_a_row_are_streamed() {
    let (w, h) = (64, 40);
    let (pages, shared) = Pages::new(w, h);
    let mut backend = SoftwareBackend::new(w, h, Box::new(pages));
    backend.test_bands = Some((6, 0));
    let mut rng = Rng(7);
    let mut bg = random_background(&mut rng, w, h);
    bg.bounds = Rect::new(0, 0, w, h);
    let mover = |x: f32| {
        let mut q = random_bounded_quad(&mut Rng(3), w, h);
        for (v, (px, py)) in
            q.verts
                .iter_mut()
                .zip([(x, 2.0), (x, 9.0), (x + 5.0, 2.0), (x + 5.0, 9.0)])
        {
            v.pos.x = px;
            v.pos.y = py;
            v.col = 0x4080_C0FF;
        }
        q.texture = None;
        q.tex_version = 0;
        (q.src, q.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        q.clip = Rect::new(0, 0, w, h);
        q.bounds = random_bounds(&q);
        q
    };
    let fade = |alpha: u32| {
        let mut f = mover(0.0);
        for (v, (x, y)) in f.verts.iter_mut().zip([
            (0.0, 0.0),
            (0.0, h as f32),
            (w as f32, 0.0),
            (w as f32, h as f32),
        ]) {
            v.pos.x = x;
            v.pos.y = y;
            v.col = alpha;
        }
        f.texture = None;
        f.tex_version = 0;
        (f.src, f.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        f.bounds = Rect::new(0, 0, w, h);
        f
    };
    let mut prev = DisplayList::new();
    let mut frame = |backend: &mut SoftwareBackend, cmds: Vec<DrawCmd>| {
        let list = DisplayList::from_cmds(&cmds);
        {
            let mut s = shared.borrow_mut();
            s.expected = rasterize(&list, w, h);
            s.refresh = true;
        }
        backend.render_list(&list, &prev, false);
        assert!(
            shared.borrow().errors.is_empty(),
            "{:?}",
            shared.borrow().errors
        );
        prev = list;
    };
    for a in 0..6 {
        frame(&mut backend, vec![bg.clone(), mover(4.0), fade(a * 40)]);
    }
    // the first whole frame goes into the frame, the next ones streamed
    assert_eq!(backend.stream.streamed, 5);
    assert!(!backend.frame_is_prev && backend.stream.stale);
    assert_eq!(backend.stream.bufs.len(), 2 * 6 * w as usize);
    // a still frame: nothing drawn, the frame stays stale
    frame(&mut backend, vec![bg.clone(), mover(4.0), fade(200)]);
    assert!(!backend.frame_is_prev);
    // a small change: the frame repainted whole, then frames as before
    frame(&mut backend, vec![bg.clone(), mover(6.0), fade(200)]);
    assert!(backend.frame_is_prev && !backend.stream.stale);
    assert!(backend.frame() == shared.borrow().expected.as_slice());
    for x in 0..layer_cache::IDLE_FRAMES {
        frame(
            &mut backend,
            vec![bg.clone(), mover(7.0 + x as f32), fade(200)],
        );
    }
    assert_eq!(backend.stream.streamed, 5);
    assert!(backend.stream.bufs.is_empty());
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

/// The PC's time per frame of ES's view fade over carbon's system view at
/// 1280x720 (`cargo test --release -- --ignored bench_fade_frames
/// --nocapture`): the copy after the frame, the bands copied as drawn,
/// and the minor page faults of the frames that make the layer cache.
#[test]
#[ignore = "benchmark"]
fn bench_fade_frames() {
    let _lock = crate::core::test_lock::lock();
    let (w, h) = (1280, 720);
    let (_, view) = super::super::tests::bench_scenes()
        .into_iter()
        .find(|(name, _)| *name == "system view")
        .expect("carbon's system view");
    let cmds = view.to_draw_cmds();
    let fade = |step: u32| {
        let mut frame = cmds.clone();
        let mut f = cmds[0].clone();
        for (v, (x, y)) in f.verts.iter_mut().zip([
            (0.0, 0.0),
            (0.0, h as f32),
            (w as f32, 0.0),
            (w as f32, h as f32),
        ]) {
            v.pos.x = x;
            v.pos.y = y;
            v.col = step % 250 + 3;
        }
        f.texture = None;
        f.tex_version = 0;
        (f.src, f.dst) = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        f.clip = Rect::new(0, 0, w, h);
        f.bounds = Rect::new(0, 0, w, h);
        frame.push(f);
        DisplayList::from_cmds(&frame)
    };
    for bands in [false, true] {
        super::super::blocks::clear();
        let (mut pages, shared) = Pages::new(w, h);
        pages.bands = bands;
        let mut backend = SoftwareBackend::new(w, h, Box::new(pages));
        let mut prev = DisplayList::new();
        let mut times = Vec::new();
        let mut faults = Vec::new();
        for step in 0..60 {
            let list = fade(step);
            {
                let mut s = shared.borrow_mut();
                s.refresh = true;
                s.expected = rasterize(&list, w, h);
            }
            let f0 = crate::core::sys::minor_page_faults();
            let start = std::time::Instant::now();
            backend.render_list(&list, &prev, false);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            faults.push(crate::core::sys::minor_page_faults() - f0);
            prev = list;
            // (the helper populates the block between two frames)
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut steady = times[10..].to_vec();
        steady.sort_by(f64::total_cmp);
        println!(
            "bands {bands}: median {:.2} ms; first frames {:.2?} ms, faults {:?}; \
             streamed {}, fused bands {} ({} from the cache)",
            steady[steady.len() / 2],
            &times[..5],
            &faults[..5],
            backend.stream.streamed,
            backend.stream.fused,
            backend.stream.from_cache
        );
    }
    super::super::blocks::clear();
}
