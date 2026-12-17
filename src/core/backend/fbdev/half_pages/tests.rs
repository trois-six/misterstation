use super::super::{CoreState, FlipCore, NextPage};
use super::*;

const W: i32 = 24;
const H: i32 = 16;
const LINE: usize = W as usize * 4 + 8;

fn placement(w: i32, h: i32, offset: (i32, i32), rotate: i32) -> Placement {
    Placement {
        fb_width: w,
        fb_height: h,
        window_width: w,
        window_height: h,
        screen_offset_x: offset.0,
        screen_offset_y: offset.1,
        screen_rotate: rotate,
        line_pairs: false,
    }
}

#[test]
fn half_size_frames_need_the_screen_to_be_the_framebuffer() {
    let f = PixelFormat::XRGB8888;
    assert!(HalfPages::new(f, LINE, &placement(W, H, (0, 0), 0)).is_some());
    assert!(HalfPages::new(f, LINE, &placement(W, H, (2, 0), 0)).is_none());
    assert!(HalfPages::new(f, LINE, &placement(W, H, (0, 0), 1)).is_none());
    assert!(HalfPages::new(f, LINE, &placement(W - 1, H, (0, 0), 0)).is_none());
    let mut smaller = placement(W, H, (0, 0), 0);
    smaller.window_width = W - 2;
    assert!(HalfPages::new(f, LINE, &smaller).is_none());
}

/// A core that reads one page and moves to the page of the last table
/// at a blank, only when Main shows the framebuffer and the core applies
/// tables (`accepts`).
struct Core {
    reading: usize,
    published: usize,
    shown: bool,
    accepts: bool,
}

impl FlipCore for Core {
    fn state(&mut self) -> CoreState {
        CoreState {
            shown: self.shown,
            applied: self.reading == self.published,
            frame: 0,
        }
    }

    fn wait_vsync(&mut self) {
        if self.shown && self.accepts {
            self.reading = self.published;
        }
    }

    fn settle(&mut self) {}
}

/// The pixel at (`x`, `y`) of a page.
fn px(page: &[u8], x: i32, y: i32) -> u32 {
    let i = y as usize * LINE + x as usize * 4;
    u32::from_ne_bytes(page[i..i + 4].try_into().unwrap())
}

/// Runs of full-size and half-size frames, as the renderer presents them
/// (the first frame of each run whole, the next ones their changes;
/// `HalfPages::eligible` asked first, a declined half-size frame drawn
/// whole at the full size), with blanks between them, Main hiding the
/// framebuffer and the core stalling now and then. After each frame: the
/// page written is never the one the core reads, the table is told that
/// page (`show`), and the page holds the frame at its size, in its corner
/// (page 1 at its own base).
#[test]
fn the_page_shown_holds_the_last_frame_at_its_size() {
    let mut seed = 0x5eed_1234u32;
    let mut rand = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 8) % n
    };
    let format = PixelFormat::XRGB8888;
    let p = placement(W, H, (0, 0), 0);
    let mut full = Blitter::new(format, LINE, p).unwrap();
    let mut half = HalfPages::new(format, LINE, &p).unwrap();
    let size = full.memory_size();
    let mut pages = vec![0u8; 2 * size];
    full.clear(&mut pages[..size]);
    full.clear(&mut pages[size..]);
    // the half-size frames, and those halved along one axis (Q1)
    let shapes = [(W / 2, H / 2), (W / 2, H), (W, H / 2)];
    let (mut hw, mut hh) = shapes[0];
    let mut frame = vec![0xFF00_0000u32; (W * H) as usize];
    let mut small = vec![0xFF00_0000u32; (hw * hh) as usize];
    let mut reshaped = 0;
    let mut flip = PageFlip::default();
    let mut core = Core {
        reading: 0,
        published: 0,
        shown: true,
        accepts: true,
    };
    let mut was_half = false;
    let (mut halves, mut fulls, mut declined, mut not_eligible) = (0, 0, 0, 0);
    let change = |buf: &mut [u32], w: i32, h: i32, rand: &mut dyn FnMut(u32) -> u32| {
        let n = 1 + rand(3);
        (0..n)
            .map(|_| {
                let r = Rect::new(
                    rand(w as u32) as i32,
                    rand(h as u32) as i32,
                    1 + rand(8) as i32,
                    1 + rand(6) as i32,
                )
                .intersect(&Rect::new(0, 0, w, h));
                for y in r.y..r.y + r.h {
                    for x in r.x..r.x + r.w {
                        buf[(y * w + x) as usize] = 0xFF00_0000 | rand(0x100_0000);
                    }
                }
                r
            })
            .collect::<Vec<_>>()
    };
    for step in 0..4000 {
        let want_half = (step / 7) % 3 != 0;
        core.accepts = (step / 23) % 11 != 10;
        core.shown = (step / 31) % 13 != 12;
        for _ in 0..rand(3) {
            core.wait_vsync();
        }
        if want_half {
            if half.eligible(&flip, true) {
                // another shape now and then, even within a run (the pages
                // then start afresh, whatever rectangles are named)
                if !was_half || rand(16) == 0 {
                    let shape = shapes[rand(3) as usize];
                    if shape != (hw, hh) {
                        (hw, hh) = shape;
                        small = vec![0xFF00_0000 | rand(0x100_0000); (hw * hh) as usize];
                        reshaped += 1;
                    }
                }
                let mut rects = change(&mut small, hw, hh, &mut rand);
                if !was_half {
                    rects = vec![Rect::new(0, 0, hw, hh)];
                }
                let mut told = None;
                let shown = half.present(
                    &mut flip,
                    &mut core,
                    &mut pages,
                    (&small, hw, hh, &rects),
                    &mut |page| told = Some(page),
                    &mut std::time::Duration::default(),
                );
                if shown {
                    let page = told.expect("the table is told the page");
                    assert_ne!(page, core.reading, "frame {step} into the page read");
                    core.published = page;
                    let dst = &pages[page * size..(page + 1) * size];
                    for y in 0..hh {
                        for x in 0..hw {
                            assert_eq!(
                                px(dst, x, y),
                                small[(y * hw + x) as usize],
                                "frame {step}: half-size pixel {x}, {y} on page {page}"
                            );
                        }
                    }
                    was_half = true;
                    halves += 1;
                    continue;
                }
                assert_eq!(told, None);
                declined += 1;
            } else {
                not_eligible += 1;
            }
            // declined: the renderer draws the whole frame at full size
        }
        let mut rects = change(&mut frame, W, H, &mut rand);
        if was_half || want_half {
            rects = vec![Rect::new(0, 0, W, H)];
        }
        let page = match flip.next(&mut core) {
            NextPage::Flip { page, .. } => page,
            NextPage::Single => 0,
        };
        let copy = flip.plan(page, &rects, Rect::new(0, 0, W, H));
        let dst = &mut pages[page * size..(page + 1) * size];
        for &r in copy.rects() {
            full.blit(&frame, W, H, r, dst);
        }
        flip.presented(page, &rects);
        core.published = page;
        for y in 0..H {
            for x in 0..W {
                assert_eq!(
                    px(dst, x, y),
                    frame[(y * W + x) as usize],
                    "frame {step}: pixel {x}, {y}"
                );
            }
        }
        was_half = false;
        fulls += 1;
    }
    assert!(
        halves > 1000 && fulls > 800 && declined > 0 && not_eligible > 50 && reshaped > 100,
        "{halves} half-size, {fulls} full-size, {declined} declined, {not_eligible} not eligible, \
         {reshaped} reshaped"
    );
}

/// Half-size frames only while Main shows the framebuffer and the core
/// applies the tables: a frame that found Main's OSD (F12) or a stalled
/// core makes the next ones full-size until a full-size frame finds them
/// back (no half frame drawn only to be declined).
#[test]
fn half_size_frames_wait_for_the_framebuffer_shown_and_the_tables_applied() {
    let format = PixelFormat::XRGB8888;
    let p = placement(W, H, (0, 0), 0);
    let mut half = HalfPages::new(format, LINE, &p).unwrap();
    let mut pages = vec![0u8; 2 * Blitter::new(format, LINE, p).unwrap().memory_size()];
    let small = vec![0xFF12_3456u32; (W * H / 4) as usize];
    let whole = [Rect::new(0, 0, W / 2, H / 2)];
    let mut flip = PageFlip::default();
    let mut core = Core {
        reading: 0,
        published: 0,
        shown: true,
        accepts: true,
    };
    assert!(half.eligible(&flip, true));
    // not without the two pages in use
    assert!(!half.eligible(&flip, false));
    // Main's OSD: declined, then not asked again
    core.shown = false;
    let mut told = None;
    assert!(!half.present(
        &mut flip,
        &mut core,
        &mut pages,
        (&small, W / 2, H / 2, &whole),
        &mut |page| told = Some(page),
        &mut std::time::Duration::default()
    ));
    assert_eq!(told, None);
    assert!(!half.eligible(&flip, true));
    // a full-size frame finds the framebuffer shown again
    core.shown = true;
    assert_eq!(
        flip.next(&mut core),
        NextPage::Flip {
            page: 1,
            waited: false
        }
    );
    flip.presented(1, &whole);
    core.published = 1;
    assert!(half.eligible(&flip, true));
    // a core that applies no table: page 0 after the waits, then not asked
    core.accepts = false;
    assert_eq!(flip.next(&mut core), NextPage::Single);
    assert!(!half.eligible(&flip, true));
}

/// Each size's page state learns what the other size overwrote, whatever
/// rectangles the frames name (the renderer sends a whole frame at each
/// switch of size, so this only guards against a page left stale).
#[test]
fn each_size_knows_what_the_other_overwrote() {
    let format = PixelFormat::XRGB8888;
    let p = placement(W, H, (0, 0), 0);
    let mut full = Blitter::new(format, LINE, p).unwrap();
    let mut half = HalfPages::new(format, LINE, &p).unwrap();
    let size = full.memory_size();
    let mut pages = vec![0u8; 2 * size];
    let (hw, hh) = (W / 2, H / 2);
    let screen = Rect::new(0, 0, W, H);
    let dot = Rect::new(1, 1, 1, 1);
    let mut flip = PageFlip::default();
    let mut present_full = |flip: &mut PageFlip, pages: &mut [u8], page: usize, color: u32| {
        let frame = vec![color; (W * H) as usize];
        let rects = [dot];
        let dst = &mut pages[page * size..(page + 1) * size];
        for &r in flip.plan(page, &rects, screen).rects() {
            full.blit(&frame, W, H, r, dst);
        }
        flip.presented(page, &rects);
        assert_eq!(
            px(dst, W - 1, H - 1),
            color,
            "full-size frame on page {page}"
        );
    };
    let mut present_half = |flip: &mut PageFlip, pages: &mut [u8], page: usize, color: u32| {
        let frame = vec![color; (hw * hh) as usize];
        let dst = &mut pages[page * size..(page + 1) * size];
        half.copy(flip, page, &frame, hw, hh, &[dot], dst);
        assert_eq!(
            px(dst, hw - 1, hh - 1),
            color,
            "half-size frame on page {page}"
        );
    };
    // both pages full-size, then a half-size frame on page 1: a full-size
    // frame naming one pixel still copies all of itself into page 0
    present_full(&mut flip, &mut pages, 1, 0xFF00_0001);
    present_full(&mut flip, &mut pages, 0, 0xFF00_0002);
    present_half(&mut flip, &mut pages, 1, 0xFF00_0003);
    present_full(&mut flip, &mut pages, 0, 0xFF00_0004);
    // half-size frames on both pages, a full-size one on page 1: the next
    // half-size frame on page 0 copies all of itself too
    present_half(&mut flip, &mut pages, 1, 0xFF00_0005);
    present_half(&mut flip, &mut pages, 0, 0xFF00_0006);
    present_full(&mut flip, &mut pages, 1, 0xFF00_0007);
    present_half(&mut flip, &mut pages, 0, 0xFF00_0008);
}

/// The rasterizer's frames drawn in part (`drawn_area`): runs of frames
/// that change a random rectangle, each drawing only the area planned for
/// it into the page `page_for_drawn` gives (the core's frame shown when
/// drawn, as `FbSurface` does), now and then a frame the core does not
/// draw, a frame of the CPU's into a page, or another size: after each
/// frame drawn its page holds the whole frame, pixel for pixel.
#[test]
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::similar_names,
    reason = "test sizes and coordinates"
)]
fn a_frame_drawn_in_part_leaves_its_page_holding_the_whole_frame() {
    let mut seed = 0x0dd5_ee11u32;
    let mut rand = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 8) % n
    };
    let mut half = HalfPages::new(PixelFormat::XRGB8888, LINE, &placement(W, H, (0, 0), 0))
        .expect("half pages");
    let mut flip = PageFlip::default();
    let mut core = Core {
        reading: 0,
        published: 0,
        shown: true,
        accepts: true,
    };
    let place = HalfPlace::default();
    let (mut size, mut frame) = ((W / 2, H / 2), 0u32);
    // the frame's pixels (each one the frame that last changed it) and the
    // two pages'
    let n = (W * H) as usize;
    let mut want = vec![0u32; n];
    let mut pages = [vec![u32::MAX; n], vec![u32::MAX; n]];
    let (mut partial, mut drawn_last) = (0, false);
    for _ in 0..3000 {
        frame += 1;
        match rand(40) {
            // a frame of the CPU's into a page
            0 => {
                half.drawn_lost();
                drawn_last = false;
                pages[rand(2) as usize].fill(u32::MAX - 1);
                continue;
            }
            // another size
            1 => {
                size = if size == (W / 2, H / 2) {
                    (W / 2 - 2, H / 2)
                } else {
                    (W / 2, H / 2)
                };
                drawn_last = false;
            }
            _ => {}
        }
        let screen = Rect::new(0, 0, size.0, size.1);
        let changed = Rect::new(
            rand(size.0 as u32) as i32,
            rand(size.1 as u32) as i32,
            1 + rand(4) as i32,
            1 + rand(3) as i32,
        )
        .intersect(&screen);
        for y in changed.y..changed.y + changed.h {
            for x in changed.x..changed.x + changed.w {
                want[(y * W + x) as usize] = frame;
            }
        }
        let area = half
            .drawn_area(drawn_last.then_some(changed), size, place)
            .unwrap_or(screen);
        let mut wait = std::time::Duration::ZERO;
        let page = HalfPages::page_for_drawn(&mut flip, &mut core, &mut wait).expect("a page");
        if area != screen {
            assert!(half.drawn_planned(page));
            partial += 1;
        }
        half.drawn_started(page, size, place);
        // a frame the core does not draw: its page holds a part of it
        if rand(50) == 0 {
            pages[page][0] = u32::MAX - 2;
            half.drawn_lost();
            drawn_last = false;
            continue;
        }
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                let i = (y * W + x) as usize;
                pages[page][i] = want[i];
            }
        }
        half.shown_drawn(&mut flip, size, page, &mut |p| core.published = p);
        core.wait_vsync();
        for y in 0..size.1 {
            for x in 0..size.0 {
                let i = (y * W + x) as usize;
                assert_eq!(pages[page][i], want[i], "frame {frame}, pixel {x}, {y}");
            }
        }
        drawn_last = true;
    }
    // most frames drew a part
    assert!(partial > 2000, "{partial}");
}
