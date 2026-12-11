use std::cell::RefCell;
use std::rc::Rc;

use super::super::effects::{ScreenEffect, ScreenEffectRegion};
use super::*;
use crate::core::renderer::{
    Backend, Blend, DrawCmd, Primitive, Texture, TextureRef, TextureType, VideoKey,
};

/// What the surface was given.
#[derive(Default)]
struct Shown {
    /// The full-size frame on the surface (only the presented areas
    /// copied, as a framebuffer does), and the area of each present.
    full: Vec<u32>,
    full_dirty: Vec<Rect>,
    /// The half-size frame on the surface (only the rectangles given
    /// copied), and the number of them.
    half: Vec<u32>,
    halves: u32,
    /// The last present was a half-size frame.
    half_on_display: bool,
    /// Half-size frames declined.
    declined: u32,
    /// The size, the border and the axes halved of the last half-size
    /// frame.
    half_size: (i32, i32),
    border: Option<FrameBorder>,
    halved: Halved,
    /// The screen margin's window it was scaled into, if any.
    window: Option<Rect>,
}

/// A surface that can show half-size frames (`half`), and takes them
/// (`accept`).
#[derive(Clone)]
struct Screen {
    shown: Rc<RefCell<Shown>>,
    half: bool,
    accept: bool,
    /// Can show a half-size frame inside a border.
    border: bool,
    /// The frame time the pacing measures for every frame (`None`: no
    /// pacing), at 60 Hz.
    busy: Rc<std::cell::Cell<Option<std::time::Duration>>>,
}

impl Screen {
    fn new(half: bool, accept: bool) -> Self {
        Self {
            shown: Rc::default(),
            half,
            accept,
            border: false,
            busy: Rc::default(),
        }
    }

    /// A surface that also shows the border around a half-size frame.
    fn with_border(mut self) -> Self {
        self.border = true;
        self
    }
}

/// Copies `rects` of `frame` (`width` pixels wide) into `buf`.
fn copy_rects(buf: &mut Vec<u32>, frame: &[u32], width: i32, rects: &[Rect]) {
    buf.resize(frame.len(), 0);
    for r in rects {
        for y in r.y..r.y + r.h {
            let row = (y * width) as usize;
            let (a, b) = (row + r.x as usize, row + (r.x + r.w) as usize);
            buf[a..b].copy_from_slice(&frame[a..b]);
        }
    }
}

impl Surface for Screen {
    fn present(&mut self, frame: &[u32], width: i32, _: i32, dirty: Rect) {
        let mut s = self.shown.borrow_mut();
        copy_rects(&mut s.full, frame, width, &[dirty]);
        s.full_dirty.push(dirty);
        s.half_on_display = false;
    }

    fn present_rects(&mut self, frame: &[u32], width: i32, _: i32, rects: &[Rect], bounds: Rect) {
        let mut s = self.shown.borrow_mut();
        copy_rects(&mut s.full, frame, width, rects);
        s.full_dirty.push(bounds);
        s.half_on_display = false;
    }

    fn half_frames(&self) -> bool {
        self.half
    }

    fn half_border(&self) -> bool {
        self.border
    }

    fn frame_time(&mut self) -> Option<(std::time::Duration, std::time::Duration)> {
        self.busy
            .get()
            .map(|busy| (busy, std::time::Duration::from_micros(16_667)))
    }

    fn present_half(
        &mut self,
        frame: &[u32],
        width: i32,
        height: i32,
        rects: &[Rect],
        place: HalfPlace,
    ) -> bool {
        if !self.accept {
            self.shown.borrow_mut().declined += 1;
            return false;
        }
        assert_eq!(frame.len(), (width * height) as usize);
        let mut s = self.shown.borrow_mut();
        copy_rects(&mut s.half, frame, width, rects);
        s.halves += 1;
        s.half_size = (width, height);
        s.border = place.border;
        s.halved = place.halved;
        s.window = place.window;
        s.half_on_display = true;
        true
    }
}

const W: i32 = 64;
const H: i32 = 48;

/// A backend presenting to `screen`. The test lock is taken: a motion
/// asks the main loop for its next frames (`power_saver::wake_in`).
fn backend(screen: &Screen) -> SoftwareBackend {
    let _lock = crate::core::test_lock::lock();
    SoftwareBackend::new(W, H, Box::new(screen.clone()))
}

/// A solid rectangle in `col` (`0xRRGGBBAA`), source-over, clipped to
/// `clip`, its bounds as the renderer records them.
fn solid(x: f32, y: f32, w: f32, h: f32, col: u32, clip: Rect) -> DrawCmd {
    quad(x, y, w, h, col, clip, None)
}

fn quad(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    col: u32,
    clip: Rect,
    texture: Option<&TextureRef>,
) -> DrawCmd {
    let v = |px: f32, py: f32, u: f32, t: f32| Vertex::new(Vec2::new(px, py), Vec2::new(u, t), col);
    let verts = vec![
        v(x, y, 0.0, 0.0),
        v(x, y + h, 0.0, 1.0),
        v(x + w, y, 1.0, 0.0),
        v(x + w, y + h, 1.0, 1.0),
    ];
    bounded(verts, clip, texture)
}

/// A triangle strip with the bounds `record` gives it.
fn bounded(verts: Vec<Vertex>, clip: Rect, texture: Option<&TextureRef>) -> DrawCmd {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for v in &verts {
        x0 = x0.min(v.pos.x);
        y0 = y0.min(v.pos.y);
        x1 = x1.max(v.pos.x);
        y1 = y1.max(v.pos.y);
    }
    let (bx, by) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
    let (bx1, by1) = (x1.ceil() as i32 + 1, y1.ceil() as i32 + 1);
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts,
        texture: texture.cloned(),
        tex_version: texture.map_or(0, |t| t.version()),
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip,
        bounds: Rect::new(bx, by, bx1 - bx, by1 - by).intersect(&clip),
        smooth: false,
    }
}

const SCREEN: Rect = Rect::new(0, 0, W, H);

/// The commands of [`slide`].
fn slide_cmds(x: f32) -> Vec<DrawCmd> {
    vec![
        solid(0.0, 0.0, W as f32, H as f32, 0x2040_60FF, SCREEN),
        solid(x, 0.0, W as f32, H as f32, 0xC080_40FF, SCREEN),
        solid(x + 3.0, 10.0, 20.0, 9.0, 0xFFFF_FF80, SCREEN),
    ]
}

/// A full-screen opaque background and a band at `x` (a slide).
fn slide(x: f32) -> DisplayList {
    DisplayList::from_cmds(&slide_cmds(x))
}

/// The background and a small cursor at row `y` (a list scrolling).
fn list_at(y: f32) -> DisplayList {
    DisplayList::from_cmds(&[
        solid(0.0, 0.0, W as f32, H as f32, 0x2040_60FF, SCREEN),
        solid(4.0, y, 30.0, 4.0, 0xFFFF_FFFF, SCREEN),
    ])
}

/// Renders `lists` in turn, each frame's previous list being the last one.
fn play(
    b: &mut SoftwareBackend,
    prev: &mut DisplayList,
    lists: impl IntoIterator<Item = DisplayList>,
) {
    for list in lists {
        b.render_list(&list, prev, false);
        *prev = list;
    }
}

#[test]
fn the_rule_starts_on_the_second_large_frame_and_stops_after_calm_ones() {
    let screen = 100;
    let mut m = Motion::default();
    // a list scrolling never starts it
    for _ in 0..10 {
        assert_eq!(m.plan(20, screen, true, false), Plan::Full);
    }
    // the first large frame is drawn as before; the second is half-size
    assert_eq!(m.plan(60, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Half);
    // a quarter of the screen keeps it (hysteresis)...
    assert_eq!(m.plan(25, screen, true, false), Plan::Half);
    // ...for less than `SPAN` frames: an animation of a quarter to a half
    // of the screen after a slide ends it
    for _ in 2..SPAN {
        assert_eq!(m.plan(40, screen, true, false), Plan::Half);
    }
    assert_eq!(m.plan(40, screen, true, false), Plan::Leave);
    // (and does not start it again)
    for _ in 0..20 {
        assert_eq!(m.plan(40, screen, true, false), Plan::Full);
    }
    // a large frame now and then keeps it going
    assert_eq!(m.plan(60, screen, true, false), Plan::Full);
    assert_eq!(m.plan(60, screen, true, false), Plan::Half);
    for _ in 0..5 {
        for _ in 1..SPAN {
            assert_eq!(m.plan(30, screen, true, false), Plan::Half);
        }
        assert_eq!(m.plan(70, screen, true, false), Plan::Half);
    }
    // calm frames: the motion may only have skipped a frame
    for _ in 1..CALM {
        assert_eq!(m.plan(0, screen, true, false), Plan::Half);
    }
    assert_eq!(m.plan(0, screen, true, false), Plan::Leave);
    assert_eq!(m.plan(0, screen, true, false), Plan::Full);
    // an animation skipping frames still starts it
    assert_eq!(m.plan(80, screen, true, false), Plan::Full);
    assert_eq!(m.plan(0, screen, true, false), Plan::Full);
    assert_eq!(m.plan(80, screen, true, false), Plan::Half);
    // a surface that can no longer show it ends it at once
    assert_eq!(m.plan(100, screen, false, false), Plan::Leave);
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    // a small change between two large frames: no run
    assert_eq!(m.plan(10, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    assert_eq!(m.plan(10, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
}

#[test]
fn the_pause_between_two_steps_of_a_held_direction_keeps_the_motion() {
    let screen = 100;
    let mut m = Motion::default();
    // a held carousel: each step slides the whole screen, then its
    // animation ends long before the next step (the first repeat comes
    // 500 ms after the press: 30 frames at 60 Hz)
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    for _ in 0..5 {
        assert_eq!(m.plan(100, screen, true, false), Plan::Half);
        for _ in 0..30 {
            assert_eq!(m.plan(0, screen, true, true), Plan::Half);
            assert_eq!(m.plan(10, screen, true, true), Plan::Half);
        }
    }
    // the steps' own frames still count: steps that move less than a
    // quarter of the screen end it as before
    for _ in 1..CALM {
        assert_eq!(m.plan(10, screen, true, false), Plan::Half);
        assert_eq!(m.plan(0, screen, true, true), Plan::Half);
    }
    assert_eq!(m.plan(10, screen, true, false), Plan::Leave);
    // a held direction never starts it, nor keeps a run of large frames
    // going across a small one
    assert_eq!(m.plan(0, screen, true, true), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    assert_eq!(m.plan(10, screen, true, true), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Half);
    // an animation of a quarter to a half of the screen going on while the
    // direction is held ends it after `SPAN` frames, as without the key
    for _ in 1..SPAN {
        assert_eq!(m.plan(40, screen, true, true), Plan::Half);
    }
    assert_eq!(m.plan(40, screen, true, true), Plan::Leave);
    // the key released: the calm frames end it after `CALM` of them
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Half);
    assert_eq!(m.plan(0, screen, true, true), Plan::Half);
    for _ in 1..CALM {
        assert_eq!(m.plan(0, screen, true, false), Plan::Half);
    }
    assert_eq!(m.plan(0, screen, true, false), Plan::Leave);
    // a surface that can no longer show it ends it at once, held or not
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    assert_eq!(m.plan(100, screen, true, false), Plan::Half);
    assert_eq!(m.plan(0, screen, false, true), Plan::Leave);
}

#[test]
fn a_held_list_keeps_the_motion_until_it_is_released() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..4_u8).map(|i| slide(-30.0 + 10.0 * f32::from(i))),
    );
    assert_eq!(b.half_frames_shown(), (3, true));
    // the list waits for its next step: nothing changes, nothing is shown,
    // the motion goes on
    for _ in 0..4 * CALM {
        crate::core::renderer::hold_motion();
        play(&mut b, &mut prev, [slide(0.0)]);
        assert_eq!(b.last_swap(), Swap::Unchanged);
        assert_eq!(b.half_frames_shown(), (3, true));
    }
    // the next step: half-size at once
    play(&mut b, &mut prev, [slide(10.0)]);
    assert_eq!(b.half_frames_shown(), (4, true));
    // released: the whole screen at the full size after `CALM` calm frames
    for _ in 1..CALM {
        play(&mut b, &mut prev, [slide(10.0)]);
        assert!(b.half_frames_shown().1);
    }
    play(&mut b, &mut prev, [slide(10.0)]);
    assert_eq!(b.half_frames_shown(), (4, false));
    let shown = screen.shown.borrow();
    assert_eq!(shown.full_dirty.last(), Some(&SCREEN));
    assert_eq!(
        shown.full,
        crate::core::renderer::software::rasterize(&slide(10.0), W, H)
    );
    // (the flag is taken by the frame it was said for)
    assert!(!crate::core::renderer::take_motion_held());
}

#[test]
fn halved_clips_and_bounds_keep_the_sample_points() {
    // half-size pixel `h` samples the 1080p point `2h + 1`: inside
    // `[a, b)` iff the 1080p pixel `2h + 1` is
    for a in -5..12 {
        for b in a..14 {
            let (h0, h1) = half_range(a, b);
            for h in -4..8 {
                assert_eq!(
                    (h0..h1).contains(&h),
                    (a..b).contains(&(2 * h + 1)),
                    "[{a}, {b}) pixel {h}"
                );
            }
            // the bounds hold every half-size pixel a primitive within
            // `[a, b]` may cover (its center `h + 0.5` there)
            let r = half_bounds(Rect::new(a, 0, b - a, 1), Halved::Both);
            for h in -4..8 {
                let center = 2.0 * (h as f32 + 0.5);
                if b > a && center >= a as f32 && center <= b as f32 {
                    assert!(r.x <= h && h < r.x + r.w, "[{a}, {b}] pixel {h}: {r:?}");
                }
            }
        }
    }
}

/// A random test texture.
fn texture(seed: u32, linear: bool) -> TextureRef {
    let (w, h) = (8 + seed % 9, 5 + seed % 7);
    let mut x = seed.wrapping_mul(0x9E37_79B9) | 1;
    let data: Vec<u8> = (0..w * h * 4)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 4 == 3 && seed.is_multiple_of(2) {
                255
            } else {
                x as u8
            }
        })
        .collect();
    Texture::new(TextureType::Rgba, linear, false, w, h, Some(&data))
}

/// Random frames of a slide: images (nearest and `GL_LINEAR`, scaled),
/// gradients, translucent fills, clips at odd coordinates, a rotated
/// quad, and a video key.
fn random_frames(seed: u64, n: usize) -> Vec<DisplayList> {
    let mut x = seed | 1;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as u32
    };
    let textures: Vec<_> = (0..4).map(|i| texture(next() ^ i, i % 2 == 1)).collect();
    (0..n)
        .map(|f| {
            let shift = f as f32 * 3.5;
            let mut cmds = vec![solid(0.0, 0.0, W as f32, H as f32, 0x1020_30FF, SCREEN)];
            for i in 0..8 {
                let clip = if next() % 3 == 0 {
                    let (cx, cy) = ((next() % 30) as i32, (next() % 20) as i32);
                    Rect::new(cx, cy, 5 + (next() % 40) as i32, 5 + (next() % 30) as i32)
                        .intersect(&SCREEN)
                } else {
                    SCREEN
                };
                let px = (next() % 50) as f32 + shift - 20.0 + (next() % 4) as f32 * 0.25;
                let py = (next() % 40) as f32 - 5.0;
                let (w, h) = (4.0 + (next() % 60) as f32, 3.0 + (next() % 40) as f32);
                let col = next() | 0x40;
                let tex = (i % 3 != 0).then(|| &textures[(next() % 4) as usize]);
                let mut cmd = quad(px, py, w, h, col | 0xFFFF_FF00, clip, tex);
                if i % 4 == 1 {
                    // a vertical gradient
                    cmd.verts[1].col = col;
                    cmd.verts[3].col = col;
                }
                cmds.push(cmd);
            }
            // a rotated quad
            let c = |px: f32, py: f32, u: f32, v: f32| {
                Vertex::new(Vec2::new(px + shift, py), Vec2::new(u, v), 0xFFFF_FFC0)
            };
            cmds.push(bounded(
                vec![
                    c(10.0, 5.0, 0.0, 0.0),
                    c(4.0, 25.0, 0.0, 1.0),
                    c(30.0, 11.0, 1.0, 0.0),
                    c(24.0, 31.0, 1.0, 1.0),
                ],
                SCREEN,
                Some(&textures[0]),
            ));
            // a video key under a translucent bar
            cmds.push(solid(21.0 + shift, 7.0, 26.0, 15.0, 0x0000_00FF, SCREEN));
            cmds.push(solid(15.0, 18.0, 40.0, 7.0, 0xFF00_0080, SCREEN));
            let mut list = DisplayList::from_cmds(&cmds);
            list.video_key = Some(VideoKey {
                cmd: cmds.len() - 2,
                white: 0xFFFF_FFFF,
            });
            list
        })
        .collect()
}

/// The frame a 960x540-style backend draws for `list` halved, with the
/// mip levels built so far (as half-size frames sample them): what the
/// half-size frame repainted by its changes must be, bit for bit (video
/// key alpha included). A consistency check of the repaints; the tests
/// below check the halving against references of their own.
fn halved_frame(list: &DisplayList) -> Vec<u32> {
    let mut halved = DisplayList::new();
    halve(list, &mut halved, None, Halved::Both);
    let mut b = SoftwareBackend::new(W / 2, H / 2, Box::new(NoSurface));
    BUILT_MIPS_ONLY.set(true);
    // (the motion's copies read, none built here)
    motion_mips::hold(true);
    b.render_list(&halved, &DisplayList::new(), true);
    motion_mips::hold(false);
    BUILT_MIPS_ONLY.set(false);
    b.frame().to_vec()
}

#[test]
fn half_frames_are_the_list_drawn_at_half_the_size() {
    for seed in 1..6 {
        let screen = Screen::new(true, true);
        let mut b = backend(&screen);
        let mut prev = DisplayList::new();
        for (i, list) in random_frames(seed, 6).into_iter().enumerate() {
            b.render_list(&list, &prev, false);
            if i >= 1 {
                assert!(b.half_frames_shown().1, "seed {seed} frame {i}");
                let shown = screen.shown.borrow();
                assert!(shown.half_on_display);
                // repainted where it changed, over the previous half frame
                assert_eq!(shown.half, halved_frame(&list), "seed {seed} frame {i}");
                assert_eq!(b.half_frame_pixels(), &shown.half[..]);
            }
            prev = list;
        }
    }
}

#[test]
fn half_frame_pixels_are_where_the_full_frame_has_them() {
    // solid fills on whole pixels, translucent ones over others, odd
    // clips: each half-size pixel is the 1080p pixel (2x + 1, 2y + 1)
    let mut x = 7u32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    for _ in 0..20 {
        let mut cmds = vec![];
        for _ in 0..10 {
            let clip = Rect::new(
                (next() % 40) as i32 - 4,
                (next() % 30) as i32 - 4,
                (next() % 50) as i32,
                (next() % 40) as i32,
            )
            .intersect(&SCREEN);
            let (px, py) = ((next() % 70) as f32 - 6.0, (next() % 50) as f32 - 6.0);
            let (w, h) = ((next() % 40) as f32 + 1.0, (next() % 30) as f32 + 1.0);
            cmds.push(solid(px, py, w, h, next() | 0x10, clip));
        }
        let list = DisplayList::from_cmds(&cmds);
        let full = crate::core::renderer::software::rasterize(&list, W, H);
        let half = halved_frame(&list);
        for hy in 0..H / 2 {
            for hx in 0..W / 2 {
                assert_eq!(
                    half[(hy * W / 2 + hx) as usize] & 0x00FF_FFFF,
                    full[((2 * hy + 1) * W + 2 * hx + 1) as usize] & 0x00FF_FFFF,
                    "pixel {hx}, {hy}"
                );
            }
        }
    }
}

#[test]
fn still_frames_and_lists_stay_full_size_and_identical() {
    // a sequence with scrolling, a slide, a stop: every full-size frame
    // presented is the one a backend without half-size frames presents
    let lists = || {
        let mut lists = vec![list_at(4.0), list_at(4.0), list_at(8.0), list_at(12.0)];
        lists.extend((0..6).map(|i| slide(-40.0 + 8.0 * i as f32)));
        lists.extend((0..5).map(|_| slide(8.0)));
        lists.extend([list_at(16.0), list_at(20.0), list_at(20.0)]);
        lists
    };
    let (half, plain) = (Screen::new(true, true), Screen::new(false, false));
    let (mut a, mut b) = (backend(&half), backend(&plain));
    let (mut pa, mut pb) = (DisplayList::new(), DisplayList::new());
    let mut fulls = 0;
    for (i, (list, twin)) in lists().into_iter().zip(lists()).enumerate() {
        let n = half.shown.borrow().full_dirty.len();
        a.render_list(&list, &pa, false);
        b.render_list(&twin, &pb, false);
        let (sa, sb) = (half.shown.borrow(), plain.shown.borrow());
        if sa.full_dirty.len() > n {
            fulls += 1;
            assert!(!sa.half_on_display);
            assert_eq!(sa.full, sb.full, "frame {i}");
            assert_eq!(
                sa.full,
                crate::core::renderer::software::rasterize(&list, W, H)
            );
        }
        drop((sa, sb));
        if i < 4 {
            // a list scrolling: no half-size frame
            assert_eq!(half.shown.borrow().halves, 0);
        }
        pa = list;
        pb = twin;
    }
    assert!(fulls >= 5);
    // the slide's frames after its first were half-size; the end is not
    let shown = half.shown.borrow();
    assert_eq!(shown.halves, 6);
    assert!(!shown.half_on_display);
    assert_eq!(plain.shown.borrow().halves, 0);
    // a surface that can't show them: nothing allocated
    assert!(b.half_frame_pixels().is_empty());
}

#[test]
fn the_first_frame_after_the_motion_is_a_full_repaint() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..4).map(|i| slide(-30.0 + 10.0 * i as f32)),
    );
    assert_eq!(b.half_frames_shown(), (3, true));
    let presents = screen.shown.borrow().full_dirty.len();
    // the motion stopped: calm frames show nothing new...
    for _ in 1..CALM {
        play(&mut b, &mut prev, [slide(0.0)]);
        assert_eq!(b.last_swap(), Swap::Unchanged);
        assert_eq!(screen.shown.borrow().full_dirty.len(), presents);
    }
    // ...then the whole screen at the full size
    play(&mut b, &mut prev, [slide(0.0)]);
    assert_eq!(b.last_swap(), Swap::Presented);
    assert_eq!(b.half_frames_shown(), (3, false));
    let shown = screen.shown.borrow();
    assert_eq!(shown.full_dirty.last(), Some(&SCREEN));
    assert_eq!(
        shown.full,
        crate::core::renderer::software::rasterize(&slide(0.0), W, H)
    );
    drop(shown);
    // and the next frames are diffs at the full size again
    play(&mut b, &mut prev, [list_at(3.0), list_at(5.0)]);
    let shown = screen.shown.borrow();
    assert_ne!(shown.full_dirty.last(), Some(&SCREEN));
    assert_eq!(
        shown.full,
        crate::core::renderer::software::rasterize(&list_at(5.0), W, H)
    );
    assert_eq!(shown.halves, 3);
}

#[test]
fn a_capture_during_the_motion_is_full_size() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..3).map(|i| slide(-30.0 + 10.0 * i as f32)),
    );
    assert!(b.half_frames_shown().1);
    let presents = screen.shown.borrow().full_dirty.len();
    let mut got = None;
    assert!(b.capture_shown(&prev, &mut |px, w, h| got = Some((px.to_vec(), w, h))));
    let (px, w, h) = got.unwrap();
    assert_eq!((w, h), (W, H));
    assert_eq!(px, crate::core::renderer::software::rasterize(&prev, W, H));
    // nothing presented: the half-size frame stays on display, and the
    // motion goes on
    assert_eq!(screen.shown.borrow().full_dirty.len(), presents);
    assert!(screen.shown.borrow().half_on_display);
    play(&mut b, &mut prev, [slide(0.0)]);
    assert_eq!(b.half_frames_shown(), (3, true));
    assert_eq!(screen.shown.borrow().half, halved_frame(&slide(0.0)));
}

/// The views learn how the last frame was drawn
/// (`renderer::frame_halved`: a video converts its pictures for it): the
/// motion's half-size frames say so, a capture's full-size repaint says
/// nothing, and the frame that ends the motion is a full-size one.
#[test]
fn the_frames_tell_the_views_whether_they_are_halved() {
    use crate::core::renderer::{frame_halved, set_frame_halved};
    set_frame_halved(None);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    // the motion's first frame is drawn at the full size
    play(&mut b, &mut prev, [slide(-30.0)]);
    assert_eq!(frame_halved(), None);
    play(&mut b, &mut prev, [slide(-20.0), slide(-10.0)]);
    assert_eq!(frame_halved(), Some(Halved::Both));
    // a capture repaints at the full size, shows nothing
    assert!(b.capture_shown(&prev, &mut |_, _, _| {}));
    assert_eq!(frame_halved(), Some(Halved::Both));
    // the last step, the calm frames, then the full-size frame that ends
    // the motion
    for _ in 0..=CALM {
        play(&mut b, &mut prev, [slide(0.0)]);
    }
    assert_eq!(b.half_frames_shown(), (3, false));
    assert_eq!(frame_halved(), None);
    // a surface that cannot show half-size frames: never
    let mut b = backend(&Screen::new(false, false));
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..4).map(|i| slide(-30.0 + 10.0 * i as f32)),
    );
    assert_eq!(frame_halved(), None);
}

#[test]
fn frames_stay_full_size_when_the_surface_declines_or_effects_apply() {
    // the surface can't take the frame now: drawn at the full size
    let screen = Screen::new(true, false);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..4 {
        let list = slide(-30.0 + 10.0 * i as f32);
        play(&mut b, &mut prev, [list]);
        assert_eq!(
            screen.shown.borrow().full,
            crate::core::renderer::software::rasterize(&prev, W, H)
        );
    }
    assert_eq!(screen.shown.borrow().halves, 0);
    // (tried on the second large frame, then two frames later)
    assert_eq!(screen.shown.borrow().declined, 2);
    // screen effects are applied in full-size rows
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    b.set_screen_effects(&[ScreenEffectRegion {
        rect: Rect::new(0, 0, 8, 8),
        effect: ScreenEffect::Grayscale { colorize: 0 },
        screen_height: H,
    }]);
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..4).map(|i| slide(-30.0 + 10.0 * i as f32)),
    );
    assert_eq!(screen.shown.borrow().halves, 0);
    assert!(b.half_frame_pixels().is_empty());
}

#[test]
fn the_half_size_buffers_are_freed_when_idle() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..3).map(|i| slide(-30.0 + 10.0 * i as f32)),
    );
    assert_eq!(b.half_frame_pixels().len(), (W * H / 4) as usize);
    // the end of the motion, then rendered frames without one
    play(&mut b, &mut prev, (0..CALM).map(|_| slide(-10.0)));
    assert!(!b.half_frames_shown().1);
    play(
        &mut b,
        &mut prev,
        (0..layer_cache::IDLE_FRAMES).map(|i| list_at(i as f32)),
    );
    assert!(b.half_frame_pixels().is_empty());
    assert_eq!(b.motion.halved.cmds.capacity(), 0);
}

/// The owner's decision: a full-screen animation that never stops stays
/// at half the size for as long as it runs (no time limit).
#[test]
fn a_full_screen_animation_stays_half_size_while_it_runs() {
    let screen = 100;
    let mut m = Motion::default();
    assert_eq!(m.plan(100, screen, true, false), Plan::Full);
    for _ in 0..10_000 {
        assert_eq!(m.plan(100, screen, true, false), Plan::Half);
    }
}

/// The review's F1: with the power saver's `instant` mode, a storyboard
/// holding the power saver while it runs and releasing it with the frame
/// of its final state (drawn at half the size: the motion is active),
/// the main loop would then wait for input until the screensaver is due,
/// leaving the half-size frame on a still screen. The motion asks for its
/// next frames: the calm frames come, then the 1080p repaint, and only
/// then does the loop wait.
#[test]
fn a_motion_ending_in_the_power_saver_s_standby_still_gets_its_1080p_frame() {
    use crate::app::es_main::{MainLoopHooks, main_loop};
    use crate::core::backend::Event;
    use crate::core::{frame_elision, power_saver, settings};

    struct Loop {
        now: i32,
        b: SoftwareBackend,
        prev: DisplayList,
        /// The storyboard's frames (`slide` positions), then the still
        /// final state.
        steps: std::collections::VecDeque<f32>,
        last: f32,
        /// The loop waited for input with the screensaver's timeout.
        waited: bool,
        frames: u32,
    }

    impl MainLoopHooks for Loop {
        fn ticks(&mut self) -> i32 {
            self.now
        }
        fn ps_state(&mut self) -> bool {
            power_saver::get_state()
        }
        fn ps_mode(&mut self) -> i32 {
            power_saver::get_mode().value()
        }
        fn ps_timeout(&mut self) -> i32 {
            power_saver::get_timeout()
        }
        fn poll_event(&mut self) -> Option<Event> {
            // (a safety net: the loop ends)
            (self.frames > 1000).then_some(Event::Quit)
        }
        fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
            if timeout_ms > 1000 {
                // the next input, minutes later
                self.waited = true;
                return Some(Event::Quit);
            }
            self.now += timeout_ms;
            None
        }
        fn parse_event(&mut self, _: &Event) {}
        fn is_sleeping(&mut self) -> bool {
            false
        }
        fn delay(&mut self, ms: u32) {
            self.now += ms as i32;
        }
        fn frame(&mut self, _: i32) -> Swap {
            self.frames += 1;
            let x = match self.steps.pop_front() {
                Some(x) => {
                    if self.steps.is_empty() {
                        // the storyboard's last update
                        power_saver::release();
                    }
                    self.last = x;
                    x
                }
                None => self.last,
            };
            let now = self.now as u32;
            self.now += 4;
            if !frame_elision::should_render(now) {
                return Swap::Unchanged;
            }
            let list = slide(x);
            self.b.render_list(&list, &self.prev, false);
            self.prev = list;
            let swap = self.b.last_swap();
            frame_elision::rendered(now, swap != Swap::Unchanged);
            swap
        }
        fn frame_period(&mut self) -> i32 {
            16
        }
        fn wait_input(&mut self, timeout_ms: i32) -> bool {
            self.now += timeout_ms;
            false
        }
    }

    let screen = Screen::new(true, true);
    let b = backend(&screen);
    settings::set_string("PowerSaverMode", "instant");
    settings::set_int("ScreenSaverTime", 600_000);
    power_saver::init();
    power_saver::clear_wake_for_test();
    frame_elision::reset();
    // the storyboard runs for 0.3 s (longer than the mode's 200 ms)
    power_saver::hold();
    let mut l = Loop {
        now: 1000,
        b,
        prev: DisplayList::new(),
        steps: (0..20).map(|i| -40.0 + 2.0 * i as f32).collect(),
        last: 0.0,
        waited: false,
        frames: 0,
    };
    main_loop(&mut l);
    assert!(l.waited, "the loop ends waiting for input");
    let shown = screen.shown.borrow();
    assert!(shown.halves > 10);
    assert!(
        !shown.half_on_display,
        "a half-size frame left on a still screen"
    );
    assert!(!l.b.half_frames_shown().1);
    assert_eq!(
        shown.full,
        crate::core::renderer::software::rasterize(&slide(l.last), W, H)
    );
}

/// The review's F3: the halved list of a long list (above the lists' kept
/// capacity) is not reallocated from a half-size frame to the next.
#[test]
fn the_halved_list_is_not_reallocated_per_frame() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let list = |shift: f32| {
        let mut cmds = vec![solid(shift, 0.0, W as f32, H as f32, 0x2040_60FF, SCREEN)];
        // 5,000 quads: 20,000 vertices
        for i in 0..5000 {
            let (x, y) = ((i % 60) as f32, ((i / 60) % 44) as f32);
            cmds.push(solid(
                x + shift,
                y,
                2.0,
                2.0,
                0xFF00_00FF | (i << 8),
                SCREEN,
            ));
        }
        DisplayList::from_cmds(&cmds)
    };
    let mut prev = DisplayList::new();
    // (the arena as the first half-size frame sized it: a shrink and a
    // regrowth on the next frames would change its capacity)
    play(&mut b, &mut prev, [list(0.0), list(-4.0)]);
    assert_eq!(screen.shown.borrow().halves, 1);
    let arena = |b: &SoftwareBackend| {
        let h = &b.motion.halved;
        (
            h.verts.as_ptr(),
            h.verts.capacity(),
            h.cmds.as_ptr(),
            h.cmds.capacity(),
        )
    };
    let before = arena(&b);
    assert!(before.1 >= 20_000 && before.3 >= 5000);
    for i in 2..8 {
        play(&mut b, &mut prev, [list(-4.0 * i as f32)]);
        assert_eq!(arena(&b), before, "frame {i}");
    }
    assert_eq!(screen.shown.borrow().halves, 7);
}

/// A random opaque `W` x `H` texture sampled with `GL_LINEAR`.
fn opaque_texture(seed: u32) -> TextureRef {
    let mut x = seed;
    let data: Vec<u8> = (0..W * H * 4)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 4 == 3 { 255 } else { x as u8 }
        })
        .collect();
    Texture::new(
        TextureType::Rgba,
        true,
        false,
        W as u32,
        H as u32,
        Some(&data),
    )
}

/// The owner's decision of 2026-12-05 (`motion_mips`): a half-size frame
/// samples a `GL_LINEAR` image drawn at its size at 1080p (two texels per
/// half-size pixel) from a 2x2-averaged copy of its texture (its mip
/// level 1, built by the motion's second half-size frame, then read: a
/// long motion, the test having no clock),
/// with the nearest texel; the copy goes with the motion, and the frame that ends
/// it is exact. (Before, the review's F4: no level built, the bilinear
/// filter on the base level.)
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn half_size_frames_sample_a_half_size_copy_for_the_motion() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let tex = opaque_texture(0x1234_5678);
    let base = tex.mem_usage();
    let image = |shift: f32| {
        DisplayList::from_cmds(&[
            solid(0.0, 0.0, W as f32, H as f32, 0x0000_00FF, SCREEN),
            quad(
                shift,
                0.0,
                W as f32,
                H as f32,
                0xFFFF_FFFF,
                SCREEN,
                Some(&tex),
            ),
        ])
    };
    let mut prev = DisplayList::new();
    for i in 0..6 {
        let shift = -2.0 * i as f32;
        play(&mut b, &mut prev, [image(shift)]);
        if i < 2 {
            // (a full-size frame, then the motion's first frame, drawn
            // from the texels: no level)
            assert_eq!(tex.mips_built(), 0);
            continue;
        }
        assert_eq!(tex.mips_built(), 1, "frame {i}");
        let copy = tex.mip_for(2.0).expect("level 1");
        assert_eq!(tex.mem_usage(), base + base / 4);
        assert!(screen.shown.borrow().half_on_display);
        // half-size pixel `hx` samples the 1080p point `2hx + 1`: texel
        // `hx - shift / 2` of the copy, at its center
        let half = &screen.shown.borrow().half;
        for hy in 0..H / 2 {
            for hx in 0..W / 2 - i {
                let want = copy.pixels[(hy * W / 2 + hx + i) as usize];
                assert_eq!(half[(hy * W / 2 + hx) as usize], want, "{i}: {hx}, {hy}");
            }
        }
    }
    // the full-size frame the copy was taken by (`mip_for` above, as a
    // full-size frame minifying the image) keeps it; a texture only the
    // motion's frames sampled loses it when the motion ends
    let other = opaque_texture(0x0BAD_CAFE);
    let image = |shift: f32| {
        DisplayList::from_cmds(&[quad(
            shift,
            0.0,
            W as f32,
            H as f32,
            0xFFFF_FFFF,
            SCREEN,
            Some(&other),
        )])
    };
    play(&mut b, &mut prev, (0..3).map(|i| image(-2.0 * i as f32)));
    assert_eq!(other.mips_built(), 1);
    assert_eq!(motion_mips::held(), other.mem_usage() / 5);
    for _ in 0..=CALM {
        play(&mut b, &mut prev, [image(-4.0)]);
    }
    assert!(!b.half_frames_shown().1);
    assert_eq!(other.mips_built(), 0);
    assert_eq!(motion_mips::held(), 0);
    assert_eq!(tex.mips_built(), 1);
    assert_eq!(
        screen.shown.borrow().full,
        crate::core::renderer::software::rasterize(&image(-4.0), W, H)
    );
}

/// An image at its size starting on odd pixels: its half-size pixels
/// cover the pairs of texels `2k - 1`, `2k`, the edges between the
/// copy's texels; every pixel takes the texel after the edge (texels
/// `2k`, `2k + 1`), the same along a whole row and column, whatever the
/// float rounding of each one's coordinate.
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn a_copy_read_on_its_texel_edges_takes_the_texel_after_them() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let tex = opaque_texture(0x0DD0_0DD0);
    let image = |x: f32| {
        DisplayList::from_cmds(&[
            solid(0.0, 0.0, W as f32, H as f32, 0x0000_00FF, SCREEN),
            quad(x, 1.0, W as f32, H as f32, 0xFFFF_FFFF, SCREEN, Some(&tex)),
        ])
    };
    let mut prev = DisplayList::new();
    for i in 0..5 {
        let x0 = 1 - 2 * i;
        play(&mut b, &mut prev, [image(x0 as f32)]);
        if i < 2 {
            continue;
        }
        assert!(screen.shown.borrow().half_on_display);
        let copy = tex.mip_for(2.0).expect("level 1");
        let half = &screen.shown.borrow().half;
        let (copy_w, copy_h) = (W / 2, H / 2);
        for hy in 0..H / 2 - 1 {
            for hx in 0..W / 2 + i - 1 {
                // the 1080p sample point `2h + 1`: texel `2h + 1 - x0` of
                // the image, an edge of the copy's texels
                let (tx, ty) = ((2 * hx + 1 - x0) / 2, (2 * hy + 1 - 1) / 2);
                if tx >= copy_w || ty >= copy_h {
                    continue;
                }
                let want = copy.pixels[(ty * copy_w + tx) as usize];
                assert_eq!(half[(hy * W / 2 + hx) as usize], want, "{i}: {hx}, {hy}");
            }
        }
    }
}

/// Which quads of a half-size frame take a copy: at 1.8 texels per
/// pixel or more along both axes, not below; not in a frame halved along
/// one axis for an image drawn at its size (one texel per pixel along the
/// other); not for a texture sampled with `GL_NEAREST`.
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn half_size_copies_are_for_images_minified_by_1_8_or_more() {
    use super::super::{Columns, Target, draw};
    let mut cols = Columns::default();
    let tex = opaque_texture(0x5EED_0001);
    let nearest = Texture::new(TextureType::Rgba, false, false, 64, 48, None);
    let mut copy_level = |tex: &TextureRef, [x, w, h]: [f32; 3], halved: Halved| {
        let list = DisplayList::from_cmds(&[quad(x, 0.0, w, h, 0xFFFF_FFFF, SCREEN, Some(tex))]);
        let mut halved_list = DisplayList::new();
        halve(&list, &mut halved_list, None, halved);
        BUILT_MIPS_ONLY.set(true);
        prepare_frame(&halved_list, SCREEN, 1);
        let mut px = vec![0u32; (W * H) as usize];
        for (cmd, v) in halved_list.iter() {
            draw(&mut Target::new(&mut px, W), cmd.clip, cmd, v, &mut cols);
        }
        BUILT_MIPS_ONLY.set(false);
        let built = tex.mips_built();
        motion_mips::free();
        built
    };
    // 64 texels on 35.5 half-size pixels: 1.803
    assert_eq!(copy_level(&tex, [0.0, 71.0, 53.0], Halved::Both), 1);
    // 64 on 36: 1.78
    assert_eq!(copy_level(&tex, [0.0, 72.0, 53.0], Halved::Both), 0);
    assert_eq!(copy_level(&tex, [0.0, 71.0, 54.0], Halved::Both), 0);
    // two texels per pixel across, one down
    assert_eq!(copy_level(&tex, [0.0, 64.0, 48.0], Halved::Columns), 0);
    // four per pixel across, two down: level 1, as the smaller picks it
    assert_eq!(copy_level(&tex, [0.0, 32.0, 24.0], Halved::Columns), 1);
    assert_eq!(copy_level(&tex, [0.0, 32.0, 24.0], Halved::Both), 2);
    assert_eq!(copy_level(&nearest, [0.0, 32.0, 24.0], Halved::Both), 0);
    // at its size on an odd pixel (the copy read on its texel edges) and
    // on an even one (at its centers)
    assert_eq!(copy_level(&tex, [1.0, 64.0, 48.0], Halved::Both), 1);
    assert_eq!(copy_level(&tex, [2.0, 64.0, 48.0], Halved::Both), 1);
    // scaled, wherever it is
    assert_eq!(copy_level(&tex, [1.0, 60.0, 44.0], Halved::Both), 1);
}

/// The copies held stay within `motion_mips::MAX_BYTES`: a new one first
/// drops the copies the frame does not sample, the least recently
/// sampled first, and is not built when the frame's own fill the bound.
#[test]
fn half_size_copies_are_bounded() {
    // 1024x1024 texels: 1 MB copies
    let textures: Vec<TextureRef> = (0..12)
        .map(|_| Texture::new(TextureType::Rgba, true, false, 1024, 1024, None))
        .collect();
    let copy = 512 * 512 * 4;
    let per_bound = motion_mips::MAX_BYTES / copy;
    let want = |i: usize, frame: u64| motion_mips::want(&textures[i], 1, frame);
    // one a frame: the oldest go first
    for (i, frame) in (0..textures.len()).zip(1..) {
        want(i, frame);
        assert!(motion_mips::held() <= motion_mips::MAX_BYTES);
    }
    let built: Vec<usize> = textures.iter().map(|t| t.mips_built()).collect();
    let kept = built.iter().filter(|&&n| n == 1).count();
    assert_eq!(kept, per_bound);
    assert!(built[textures.len() - per_bound..].iter().all(|&n| n == 1));
    // all in one frame: built until the bound, the rest drawn from their
    // texels
    motion_mips::free();
    for frame in [100, 101] {
        for t in &textures {
            motion_mips::want(t, 1, frame);
        }
    }
    let kept = textures.iter().filter(|t| t.mips_built() == 1).count();
    assert_eq!(kept, per_bound);
    // (the copies' texels, and their alpha runs: these are transparent)
    let held = motion_mips::held();
    assert!(held >= per_bound * copy && held <= motion_mips::MAX_BYTES);
    assert_eq!(motion_mips::free(), held);
    assert!(textures.iter().all(|t| t.mips_built() == 0));
}

/// Which half-size frames build copies (`motion_mips::builds`): not the
/// motion's first, not before the motion has lasted 0.6 s, not a frame
/// repainting less than most of the screen.
#[test]
fn half_size_copies_are_built_by_long_motions_only() {
    use std::time::Duration;
    let ms = Duration::from_millis;
    assert!(!motion_mips::builds(0, true, ms(10_000)));
    assert!(!motion_mips::builds(1, true, ms(599)));
    assert!(motion_mips::builds(1, true, ms(600)));
    assert!(motion_mips::builds(40, true, ms(20_000)));
    assert!(!motion_mips::builds(40, false, ms(20_000)));
    assert_eq!(motion_mips::BUILD_AFTER, ms(600));
}

/// The half-size frames shown while `lists` are drawn one by one, the
/// motion clock at `step` times the frame's number, and the levels of
/// `tex` built after each frame.
fn clocked_frames(
    lists: Vec<DisplayList>,
    step: std::time::Duration,
    tex: &TextureRef,
) -> (Vec<Vec<u32>>, Vec<usize>) {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let (mut halves, mut built) = (vec![], vec![]);
    for (list, k) in lists.into_iter().zip(0u32..) {
        motion_mips::set_clock(Some(step * k));
        play(&mut b, &mut prev, [list]);
        built.push(tex.mips_built());
        let shown = screen.shown.borrow();
        if shown.half_on_display {
            halves.push(shown.half.clone());
        }
    }
    motion_mips::set_clock(None);
    (halves, built)
}

/// A carousel tapped once: a slide shorter than 0.6 s (eight frames 66
/// ms apart, ES's 500 ms step at 15 frames per second), then still frames.
/// Its half-size frames build no copy and are the frames drawn without
/// the copies, bit for bit; the same slide held on builds the copy on its
/// first frame past 0.6 s, and from then on reads it.
#[test]
#[allow(clippy::cast_precision_loss)]
fn a_tapped_motion_builds_no_copy_and_a_held_one_does() {
    let tex = opaque_texture(0x7A9_0001);
    let image = |shift: f32| {
        DisplayList::from_cmds(&[
            solid(0.0, 0.0, W as f32, H as f32, 0x0000_00FF, SCREEN),
            quad(
                shift,
                0.0,
                W as f32,
                H as f32,
                0xFFFF_FFFF,
                SCREEN,
                Some(&tex),
            ),
        ])
    };
    let step = std::time::Duration::from_millis(66);
    let tap = || -> Vec<DisplayList> {
        (0..8)
            .map(|i| image(-2.0 * i as f32))
            .chain((0..=CALM).map(|_| image(-14.0)))
            .collect()
    };
    motion_mips::set_off(true);
    let (before, _) = clocked_frames(tap(), step, &tex);
    motion_mips::set_off(false);
    let (after, built) = clocked_frames(tap(), step, &tex);
    // (seven moving, two still before the motion ends)
    assert_eq!(before.len(), 9);
    assert!(after == before, "the tap's half-size frames");
    assert!(built.iter().all(|&n| n == 0), "{built:?}");
    // held: the motion starts with the second frame (at 66 ms); its
    // frame at 726 ms (the twelfth, 660 ms on) is the first past 0.6 s
    let held: Vec<DisplayList> = (0..14).map(|i| image(-2.0 * i as f32)).collect();
    let (frames, built) = clocked_frames(held, step, &tex);
    assert_eq!(frames.len(), 13);
    assert_eq!(built, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1]);
    let copy = tex.mip_for(2.0).expect("level 1");
    let last = frames.last().expect("a half-size frame");
    let (hw, hh) = (
        usize::try_from(W / 2).unwrap(),
        usize::try_from(H / 2).unwrap(),
    );
    let i = 13;
    for hy in 0..hh {
        for hx in 0..hw - i {
            let want = copy.pixels[hy * hw + hx + i];
            assert_eq!(last[hy * hw + hx], want, "{hx}, {hy}");
        }
    }
}

/// Past 0.6 s, a frame of the motion that repaints less than half the
/// screen (an ease-out's end, a band moving over still images) builds no
/// copy; the next one moving most of the screen does.
#[test]
#[allow(clippy::cast_precision_loss)]
fn small_frames_of_a_long_motion_build_no_copy() {
    let tex = opaque_texture(0x7A9_0002);
    let frame = |shift: f32, band: f32| {
        DisplayList::from_cmds(&[
            solid(0.0, 0.0, W as f32, H as f32, 0x0000_00FF, SCREEN),
            quad(
                shift,
                0.0,
                W as f32,
                H as f32,
                0xFFFF_FFFF,
                SCREEN,
                Some(&tex),
            ),
            // (moved by two pixels: a quarter to a half of the screen)
            solid(band, 4.0, 40.0, 24.0, 0xFF00_00FF, SCREEN),
        ])
    };
    // two large frames start the motion (at 100 ms); six small ones (a
    // band moving over the still image) up to 0.7 s; then a large one
    let lists: Vec<DisplayList> = [frame(0.0, 0.0), frame(-2.0, 0.0)]
        .into_iter()
        .chain((1..=6).map(|i| frame(-2.0, 2.0 * i as f32)))
        .chain([frame(-4.0, 12.0)])
        .collect();
    let (frames, built) = clocked_frames(lists, std::time::Duration::from_millis(100), &tex);
    assert_eq!(frames.len(), 8);
    assert_eq!(built, [0, 0, 0, 0, 0, 0, 0, 0, 1]);
}

/// The whole half-size frame of `list`, as a fresh backend shows it
/// (the second large frame in a row: forced, drawn whole).
fn whole_half_frame(list: &DisplayList) -> Vec<u32> {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    b.render_list(list, &DisplayList::new(), true);
    b.render_list(list, list, true);
    assert!(b.half_frames_shown().1);
    let half = screen.shown.borrow().half.clone();
    assert_eq!(b.half_frame_pixels(), &half[..]);
    half
}

/// The review's F7, against references of their own (not `halve`): a
/// list with nearest textures (scaled and at their size), gradients, a
/// rotated textured quad, solid triangles and translucent fills on even
/// coordinates, drawn at half the size, is the list built by hand at half
/// the size (each coordinate halved) drawn by a 960x540 backend; and
/// where the images are drawn at their size on whole pixels, each
/// half-size pixel is the 1080p frame's pixel (2x + 1, 2y + 1).
#[test]
fn half_frames_match_a_list_halved_by_hand() {
    let mut x = 0x00C0_FFEEu32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let textures: Vec<_> = (0..3)
        .map(|i| texture((next() & 0xFFFF) * 2 + i, false))
        .collect();
    for round in 0..12 {
        // each command at 1080p, and the same at half the size, by hand
        let (mut full, mut half) = (vec![], vec![]);
        both(
            &mut full,
            &mut half,
            quad(0.0, 0.0, W as f32, H as f32, 0x3050_70FF, SCREEN, None).verts,
            SCREEN,
            None,
        );
        for i in 0..10 {
            let clip = if next() % 3 == 0 {
                Rect::new(
                    2 * (next() % 16) as i32,
                    2 * (next() % 12) as i32,
                    2 + 2 * (next() % 20) as i32,
                    2 + 2 * (next() % 16) as i32,
                )
                .intersect(&SCREEN)
            } else {
                SCREEN
            };
            let tex = (i % 3 != 2).then(|| &textures[(next() % 3) as usize]);
            let (px, py) = (even(next(), 30) - 4.0, even(next(), 22) - 4.0);
            let (w, h) = match tex {
                // at its size, or twice it
                Some(t) if i % 2 == 0 => (t.width() as f32, t.height() as f32),
                Some(t) => (2.0 * t.width() as f32, 2.0 * t.height() as f32),
                None => (2.0 + even(next(), 20), 2.0 + even(next(), 14)),
            };
            let col = next() | 0x30;
            let mut verts = quad(px, py, w, h, col | 0xFFFF_FF00, clip, tex).verts;
            if i % 4 == 1 {
                // a vertical gradient
                verts[1].col = col;
                verts[3].col = col;
            }
            both(&mut full, &mut half, verts, clip, tex);
        }
        // a rotated textured quad and a solid triangle
        let v = |px: f32, py: f32, u: f32, t: f32, col: u32| {
            Vertex::new(Vec2::new(px, py), Vec2::new(u, t), col)
        };
        let s = even(next(), 10);
        both(
            &mut full,
            &mut half,
            vec![
                v(10.0 + s, 4.0, 0.0, 0.0, 0xFFFF_FFFF),
                v(4.0 + s, 26.0, 0.0, 1.0, 0xFFFF_FFFF),
                v(32.0 + s, 12.0, 1.0, 0.0, 0xFFFF_FFFF),
                v(26.0 + s, 34.0, 1.0, 1.0, 0xFFFF_FFFF),
            ],
            SCREEN,
            Some(&textures[0]),
        );
        both(
            &mut full,
            &mut half,
            vec![
                v(40.0, 2.0 + s, 0.0, 0.0, 0xFF80_20C0),
                v(30.0, 40.0, 0.0, 0.0, 0xFF80_20C0),
                v(62.0, 30.0, 0.0, 0.0, 0x20FF_80C0),
            ],
            SCREEN,
            None,
        );
        let list = DisplayList::from_cmds(&full);
        let by_hand = crate::core::renderer::software::rasterize(
            &DisplayList::from_cmds(&half),
            W / 2,
            H / 2,
        );
        let shown = whole_half_frame(&list);
        for hy in 0..H / 2 {
            for hx in 0..W / 2 {
                let i = (hy * W / 2 + hx) as usize;
                assert_eq!(
                    shown[i] & 0x00FF_FFFF,
                    by_hand[i] & 0x00FF_FFFF,
                    "round {round} pixel {hx}, {hy}"
                );
            }
        }
    }
    // images at their size on whole pixels: the 1080p pixel (2x+1, 2y+1)
    for round in 0..8 {
        let mut cmds = vec![solid(0.0, 0.0, W as f32, H as f32, 0x1020_30FF, SCREEN)];
        for _ in 0..6 {
            let t = &textures[(next() % 3) as usize];
            let (px, py) = (even(next(), 28) - 6.0, even(next(), 20) - 6.0);
            cmds.push(quad(
                px,
                py,
                t.width() as f32,
                t.height() as f32,
                0xFFFF_FFFF,
                SCREEN,
                Some(t),
            ));
        }
        let list = DisplayList::from_cmds(&cmds);
        let full = crate::core::renderer::software::rasterize(&list, W, H);
        let shown = whole_half_frame(&list);
        for hy in 0..H / 2 {
            for hx in 0..W / 2 {
                assert_eq!(
                    shown[(hy * W / 2 + hx) as usize] & 0x00FF_FFFF,
                    full[((2 * hy + 1) * W + 2 * hx + 1) as usize] & 0x00FF_FFFF,
                    "round {round} pixel {hx}, {hy}"
                );
            }
        }
    }
}

/// Pushes a command to `full`, and the same with every coordinate halved
/// by hand to `half` (`clip` on even coordinates).
fn both(
    full: &mut Vec<DrawCmd>,
    half: &mut Vec<DrawCmd>,
    verts: Vec<Vertex>,
    clip: Rect,
    tex: Option<&TextureRef>,
) {
    let halved = verts
        .iter()
        .map(|v| Vertex {
            pos: Vec2::new(v.pos.x / 2.0, v.pos.y / 2.0),
            ..*v
        })
        .collect();
    full.push(bounded(verts, clip, tex));
    let hclip = Rect::new(clip.x / 2, clip.y / 2, clip.w / 2, clip.h / 2);
    half.push(bounded(halved, hclip, tex));
}

/// `even(n, m)`: an even coordinate below `2 m`.
fn even(n: u32, m: u32) -> f32 {
    (2 * (n % m)) as f32
}

/// The review's F7: the video key's alpha in a half-size frame is the
/// 1080p frame's at (2x + 1, 2y + 1), with the key and translucent layers
/// over it on even coordinates.
#[test]
fn the_half_size_video_key_is_the_full_frame_s_at_the_sample_points() {
    let mut x = 0xBEEFu32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    for round in 0..10 {
        let mut cmds = vec![solid(0.0, 0.0, W as f32, H as f32, 0x2030_40FF, SCREEN)];
        let (kx, ky) = (even(next(), 16), even(next(), 12));
        let (kw, kh) = (4.0 + even(next(), 14), 4.0 + even(next(), 10));
        cmds.push(solid(kx, ky, kw, kh, 0x0000_00FF, SCREEN));
        let key = cmds.len() - 1;
        for _ in 0..3 {
            let (px, py) = (even(next(), 28) - 4.0, even(next(), 20) - 4.0);
            let (w, h) = (2.0 + even(next(), 16), 2.0 + even(next(), 12));
            cmds.push(solid(px, py, w, h, next() | 0x20, SCREEN));
        }
        let mut list = DisplayList::from_cmds(&cmds);
        list.video_key = Some(VideoKey {
            cmd: key,
            white: 0xFFFF_FFFF,
        });
        let mut b = SoftwareBackend::new(W, H, Box::new(NoSurface));
        b.render_list(&list, &DisplayList::new(), true);
        let full = b.frame().to_vec();
        let shown = whole_half_frame(&list);
        for hy in 0..H / 2 {
            for hx in 0..W / 2 {
                assert_eq!(
                    shown[(hy * W / 2 + hx) as usize],
                    full[((2 * hy + 1) * W + 2 * hx + 1) as usize],
                    "round {round} pixel {hx}, {hy}"
                );
            }
        }
    }
}

/// The review's F7: a half-size frame changing two areas far apart is
/// repainted and presented as both (the surface copies only the
/// rectangles it is given, as the framebuffer does).
#[test]
fn half_frames_present_every_changed_area() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let bands = |i: u32| {
        DisplayList::from_cmds(&[
            solid(0.0, 0.0, W as f32, H as f32, 0x2040_60FF, SCREEN),
            solid(0.0, 0.0, 24.0, H as f32, 0x1000_00FF | (i << 16), SCREEN),
            solid(40.0, 0.0, 24.0, H as f32, 0x0010_00FF | (i << 24), SCREEN),
        ])
    };
    let mut prev = DisplayList::new();
    for i in 0..8 {
        let list = bands(i * 17);
        b.render_list(&list, &prev, false);
        if i >= 1 {
            let shown = screen.shown.borrow();
            assert!(shown.half_on_display, "frame {i}");
            assert_eq!(shown.half, halved_frame(&list), "frame {i}");
        }
        prev = list;
    }
}

/// The full-size frame after a motion is a whole repaint, not the commands
/// appended past the common prefix drawn over the frame (`appended`): the
/// frame still holds the frame from before the motion (`frame_is_prev`
/// cleared by every half-size frame shown). A popup opening on the frame
/// that ends the motion shows over the slide's final state.
#[test]
fn the_full_size_frame_after_a_motion_is_not_drawn_over() {
    use crate::core::renderer::software::appended;

    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    appended::TEST_MIN_PIXELS.set(Some(1));
    let mut prev = DisplayList::new();
    play(
        &mut b,
        &mut prev,
        (0..4_u8).map(|i| slide(-30.0 + 10.0 * f32::from(i))),
    );
    assert_eq!(b.half_frames_shown(), (3, true));
    // the motion stops (calm frames), then a popup is appended
    for _ in 1..CALM {
        play(&mut b, &mut prev, [slide(0.0)]);
    }
    let mut cmds = slide_cmds(0.0);
    cmds.push(solid(10.0, 10.0, 20.0, 12.0, 0xFFFF_FF80, SCREEN));
    let next = DisplayList::from_cmds(&cmds);
    let over = b.test_over;
    play(&mut b, &mut prev, [next]);
    assert!(!b.half_frames_shown().1);
    let want = crate::core::renderer::software::rasterize(&prev, W, H);
    assert!(
        b.frame() == want.as_slice(),
        "the frame drawn over a stale one"
    );
    assert_eq!(b.test_over, over);
    let shown = screen.shown.borrow();
    assert!(!shown.half_on_display);
    assert!(shown.full == want, "the frame presented");
    assert_eq!(shown.full_dirty.last(), Some(&SCREEN));
    drop(shown);
    // and the next frame draws the popup's change over the frame again
    let mut cmds = slide_cmds(0.0);
    cmds.push(solid(10.0, 10.0, 20.0, 12.0, 0xFFFF_FF80, SCREEN));
    cmds.push(solid(14.0, 14.0, 6.0, 4.0, 0x0000_00FF, SCREEN));
    play(&mut b, &mut prev, [DisplayList::from_cmds(&cmds)]);
    assert!(b.test_over > over);
    assert!(b.frame() == crate::core::renderer::software::rasterize(&prev, W, H).as_slice());
    appended::TEST_MIN_PIXELS.set(None);
}

/// A carousel at 1920x1080 (carbon's system view: a full-screen system
/// image, a translucent band, three logos at their size, one cut by the
/// screen's edge, a line of text and the help bar).
fn half_carousel() -> DisplayList {
    let (w, h) = (1920, 1080);
    let mut state = 0x5EED_CA20u32;
    let mut rng = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut image = |tw: u32, th: u32, alpha: &dyn Fn(u32, u32) -> u8| {
        let data: Vec<u8> = (0..tw * th)
            .flat_map(|i| {
                let mut texel = rng().to_le_bytes();
                texel[3] = alpha(i % tw, i / tw);
                texel
            })
            .collect();
        Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data))
    };
    let art = image(1920, 1080, &|_, _| 255);
    // a logo: opaque letters with soft edges over transparent texels
    let logo = image(512, 256, &|x, y| match (x / 24 + y / 24) % 3 {
        0 => 0,
        1 => 255,
        _ => (x * 7 + y * 3).to_le_bytes()[0],
    });
    let atlas_data: Vec<u8> = (0..256 * 256u32)
        .map(|i| {
            if (i % 7) < 3 {
                255
            } else {
                (i * 13).to_le_bytes()[0]
            }
        })
        .collect();
    let atlas = Texture::new(
        TextureType::Alpha,
        false,
        false,
        256,
        256,
        Some(&atlas_data),
    );
    let screen_rect = Rect::new(0, 0, w, h);
    let mut cmds = vec![
        quad(
            0.0,
            0.0,
            1920.0,
            1080.0,
            0xFFFF_FFFF,
            screen_rect,
            Some(&art),
        ),
        solid(0.0, 340.0, 1920.0, 400.0, 0xFFFF_FFC0, screen_rect),
    ];
    for x in [-170.0, 704.0, 1578.0] {
        cmds.push(quad(
            x,
            412.0,
            512.0,
            256.0,
            0xFFFF_FFFF,
            screen_rect,
            Some(&logo),
        ));
    }
    // 40 glyphs of 17x30 texels at their size, and the help bar's 30
    for (i, y) in (0..70u8).map(|i| (i, if i < 40 { 780.0 } else { 1030.0 })) {
        let x = 300.0 + f32::from(i % 40) * 20.0;
        let mut glyph = quad(x, y, 17.0, 30.0, 0xE0E0_E0FF, screen_rect, Some(&atlas));
        let (u0, v0) = (f32::from(i % 14) * 18.0 / 256.0, 0.25);
        let (u1, v1) = (u0 + 17.0 / 256.0, v0 + 30.0 / 256.0);
        for (v, (u, t)) in glyph
            .verts
            .iter_mut()
            .zip([(u0, v0), (u0, v1), (u1, v0), (u1, v1)])
        {
            v.tex = Vec2::new(u, t);
        }
        cmds.push(glyph);
    }
    DisplayList::from_cmds(&cmds)
}

/// The system view of Hypermax-Plus-PixN at 1920x1080 (the theme sweep's
/// dump; the textures are the size they are drawn at, as ES loads them),
/// at [`HYPERMAX_PHASES`] moments of its storyboards: the wallpaper scaled
/// by 1.0 to 1.175 about the screen's center (an opaque image), two
/// full-screen overlays (half of the first one transparent, most of the
/// second one translucent), the boxer turned by -5.5 to -0.6 degrees and
/// scaled (a 624x1080 image, two thirds transparent, `GL_NEAREST`), the
/// carousel wheel's ten translucent logos (357x178, `GL_LINEAR`, each
/// turned a little more: the same at every moment, as the wheel is still),
/// the system's logo turned by -4 degrees (539x181) and a rotated line of
/// text (an alpha image, `GL_LINEAR`), both pulsing, and the console's
/// picture.
///
/// One command per layer, in drawing order, for each moment; the moments
/// share the textures.
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    reason = "a scene of synthetic images and one command per layer"
)]
fn half_hypermax_cmds() -> Vec<Vec<DrawCmd>> {
    let (w, h) = (1920, 1080);
    let mut state = 0x7E57_ED05u32;
    let mut rng = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut image = |tw: u32, th: u32, alpha: &dyn Fn(u32, u32, u32) -> u8| {
        let data: Vec<u8> = (0..tw * th)
            .flat_map(|i| {
                let mut texel = rng().to_le_bytes();
                texel[3] = alpha(i % tw, i / tw, texel[3].into());
                texel
            })
            .collect();
        Texture::new(TextureType::Rgba, true, false, tw, th, Some(&data))
    };
    let wallpaper = image(1920, 1080, &|_, _, _| 255);
    // `player.png`: half of it transparent, the rest translucent
    let player = image(1920, 1080, &|x, y, r| {
        if (x / 64 + y / 64) % 2 == 0 {
            0
        } else {
            (r % 200) as u8 + 20
        }
    });
    // `fondos/batocera.png`: a vignette, translucent but for a few runs
    let fondo = image(1920, 1080, &|x, y, r| {
        let (dx, dy) = (
            (x as i32 - 960).unsigned_abs(),
            (y as i32 - 540).unsigned_abs(),
        );
        match (dx * 255 / 960).max(dy * 255 / 540) {
            0..=60 => 0,
            m => (m / 2 + r % 8).min(255) as u8,
        }
    });
    // a figure on a transparent box, soft edges
    let boxer = image(624, 1080, &|x, y, r| match (x * 7 / 624, y * 9 / 1080) {
        (0 | 6, _) | (_, 0) => 0,
        (1 | 5, _) => r as u8,
        _ => 255,
    });
    let logo = image(357, 178, &|x, y, r| match (x * 7 / 357, y * 9 / 178) {
        (0 | 6, _) | (_, 0) => 0,
        (1 | 5, _) | (_, 1) => r as u8,
        _ => 255,
    });
    let system = image(539, 181, &|x, y, r| match (x * 5 / 539, y * 5 / 181) {
        (0, _) | (_, 0) => 0,
        (1, 1) => r as u8,
        _ => 255,
    });
    let console = image(480, 261, &|x, y, r| {
        if (x + y) % 9 < 3 { 0 } else { r as u8 | 0x80 }
    });
    let text_data: Vec<u8> = (0..360 * 43u32)
        .map(|i| {
            if (i % 360) % 9 < 5 {
                255
            } else {
                (i * 13).to_le_bytes()[0]
            }
        })
        .collect();
    let text = Texture::new(TextureType::Alpha, true, false, 360, 43, Some(&text_data));
    let screen = Rect::new(0, 0, w, h);
    // `quad`, turned by `deg` degrees about `center` (ES's transform: the
    // angle in degrees, then sine and cosine in f32)
    let turned = |tex: &TextureRef, center: Vec2, scale: f32, deg: f32, col: u32, smooth: bool| {
        let size = Vec2::new(tex.width() as f32, tex.height() as f32) * scale;
        let mut cmd = quad(0.0, 0.0, size.x, size.y, col, screen, Some(tex));
        let (sin, cos) = deg.to_radians().sin_cos();
        for v in &mut cmd.verts {
            let d = v.pos - size * 0.5;
            v.pos = center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
        }
        let mut cmd = bounded(cmd.verts, screen, Some(tex));
        cmd.smooth = smooth;
        cmd
    };
    let full = |tex: &TextureRef| quad(0.0, 0.0, 1920.0, 1080.0, 0xFFFF_FFFF, screen, Some(tex));
    (0..HYPERMAX_PHASES)
        .map(|p| {
            let p = p as f32;
            // `wallpaper1` scales 1 to 1.2 and back in 3.2 s, `char` scales
            // and turns, `logoz` and `systemInfo` pulse: a few frames apart
            // at the board's frame rate
            let scale = 1.0 + 0.025 * p;
            let (ww, wh) = (1920.0 * scale, 1080.0 * scale);
            let mut cmds = vec![
                quad(
                    960.0 - ww / 2.0,
                    540.0 - wh / 2.0,
                    ww,
                    wh,
                    0xFFFF_FFFF,
                    screen,
                    Some(&wallpaper),
                ),
                full(&player),
                full(&fondo),
                turned(
                    &boxer,
                    Vec2::new(225.0, 570.0),
                    1.08 + 0.005 * p,
                    -5.5 + 0.7 * p,
                    0xFFFF_FFFF,
                    false,
                ),
            ];
            for i in 0..10 {
                let t = i as f32 - 4.5;
                let center = Vec2::new(1650.0 + t * t * 9.0, 540.0 + t * 93.0);
                cmds.push(turned(&logo, center, 1.0, t * 9.0, 0xFFFF_FF80, true));
            }
            cmds.push(turned(
                &system,
                Vec2::new(740.0, 100.0),
                1.0 + 0.01 * p,
                -4.0,
                0xFFFF_FFFF,
                false,
            ));
            cmds.push(turned(
                &text,
                Vec2::new(680.0, 930.0),
                1.0 + 0.01 * p,
                -4.0,
                0x0000_00FF,
                true,
            ));
            cmds.push(quad(
                960.0,
                756.0,
                480.0,
                261.0,
                0xFFFF_FFFF,
                screen,
                Some(&console),
            ));
            cmds
        })
        .collect()
}

/// The moments of [`half_hypermax_cmds`].
const HYPERMAX_PHASES: usize = 8;

/// The frames [`bench_half_hypermax`] draws before it counts: the
/// full-size one, then two half-size ones (the motion starts, then every
/// still layer is drawn as in any later frame).
const HYPERMAX_WARM_FRAMES: usize = 3;

/// Half-size frames of [`half_hypermax_cmds`], each a moment later than
/// the one before (the wallpaper, the boxer, the system's logo and the text
/// move; the carousel's logos do not), every frame a whole half-size
/// repaint on one thread, after [`HYPERMAX_WARM_FRAMES`] frames: steady
/// frames of the animation (`tools/guard/guard.py insn`, key
/// `half/hypermax`; `BENCH_N=<frames>`).
#[test]
#[ignore = "benchmark"]
fn bench_half_hypermax() {
    // `BENCH_ELEMENT=<i>`: the layer `i` alone (0 the wallpaper, 1 and 2
    // the overlays, 3 the boxer, 4..=13 the logos, 14 the system's logo, 15
    // the text, 16 the console), for the cost of each element of the
    // frame
    let element = std::env::var("BENCH_ELEMENT")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    // `BENCH_BACKGROUND=1`: the wallpaper in the FPGA's layer, the frame
    // drawn without it, keeping its alpha (see `background`)
    let layer = std::env::var_os("BENCH_BACKGROUND").is_some();
    let lists: Vec<DisplayList> = half_hypermax_cmds()
        .iter()
        .map(|cmds| match element {
            Some(i) => DisplayList::from_cmds(&cmds[i..=i]),
            None if layer => DisplayList::from_cmds(&cmds[1..]),
            None => DisplayList::from_cmds(cmds),
        })
        .collect();
    let (w, h) = (1920, 1080);
    let n: usize = std::env::var("BENCH_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    super::super::triangle::NO_AFFINE.set(std::env::var_os("BENCH_NO_AFFINE").is_some());
    let screen = Screen::new(true, true);
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(w, h, Box::new(screen.clone()))
    };
    // on this thread only (an instruction count sees all of the work)
    backend.test_bands = Some((band_rows(w / 2), u64::MAX));
    // `BENCH_NO_BOX_CACHE=1`: the still images box-filtered from their
    // texels on every frame (the frame's hash, `BENCH_HASH=1`, is the
    // same)
    if std::env::var_os("BENCH_NO_BOX_CACHE").is_some() {
        backend.box_cache().switch_off();
    }
    backend.bg.active = layer;
    backend.bg.shown.moves = layer;
    // the first frame is full-size (the second large frame starts the
    // motion), the next ones half-size
    let moment = |i: usize| &lists[i % lists.len()];
    backend.render_list(moment(0), &DisplayList::new(), true);
    for i in 1..HYPERMAX_WARM_FRAMES {
        backend.render_list(moment(i), moment(i - 1), true);
    }
    let start = std::time::Instant::now();
    for i in HYPERMAX_WARM_FRAMES..HYPERMAX_WARM_FRAMES + n {
        backend.render_list(moment(i), moment(i - 1), true);
    }
    let shown = u32::try_from(HYPERMAX_WARM_FRAMES - 1 + n).expect("a few frames");
    assert_eq!(backend.half_frames_shown(), (shown, true));
    if n > 0 {
        let (bytes, hits, fills) = backend.sources.stats();
        let (box_bytes, kept, box_fills, rows) = backend.box_cache().stats();
        // (`BENCH_HASH=1`: a hash of the last half-size frame, left out of
        // the instruction counts otherwise)
        let hash = std::env::var_os("BENCH_HASH").map_or(0, |_| {
            backend
                .half_frame_pixels()
                .iter()
                .fold(0xCBF2_9CE4_8422_2325u64, |h, &p| {
                    (h ^ u64::from(p)).wrapping_mul(0x0100_0000_01B3)
                })
        });
        println!(
            "half-size frame: {:.2} ms; source cache: {bytes} bytes, {hits} hits, {fills} fills; \
             box cache: {box_bytes} bytes, {kept} textures, {box_fills} fills, {rows} rows; \
             frame {hash:016x}",
            start.elapsed().as_secs_f64() * 1000.0
                / f64::from(u32::try_from(n).expect("a few frames"))
        );
    }
}

/// Half-size frames of [`half_carousel`], every frame a whole half-size
/// repaint, on one thread. For instruction counts under qemu
/// (`tools/guard/guard.py insn`, key `half/carousel`): `BENCH_N=<frames>`
/// (10 by default; 0 measures the scene's construction alone).
#[test]
#[ignore = "benchmark"]
fn bench_half_frame() {
    bench_half_list(&half_carousel());
}

/// The half-size frames of `list`, every frame a whole half-size repaint
/// on one thread, timed.
fn bench_half_list(list: &DisplayList) {
    let (w, h) = (1920, 1080);
    let n: u32 = std::env::var("BENCH_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    super::super::triangle::NO_AFFINE.set(std::env::var_os("BENCH_NO_AFFINE").is_some());
    let screen = Screen::new(true, true);
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(w, h, Box::new(screen.clone()))
    };
    // on this thread only (an instruction count sees all of the work)
    backend.test_bands = Some((band_rows(w / 2), u64::MAX));
    // the second large frame starts the motion
    backend.render_list(list, &DisplayList::new(), true);
    let start = std::time::Instant::now();
    for _ in 0..n {
        backend.render_list(list, list, true);
    }
    if n > 0 {
        assert_eq!(backend.half_frames_shown(), (n, true));
        println!(
            "half-size frame: {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
        );
    }
}

/// The textures of [`carbon_carousel`]: carbon's tiled carbon fiber
/// (32x32, opaque, `GL_REPEAT`), its center fade (32x32) and bottom bar
/// (2x58), a system's controller overlay (an SVG rasterized at 576x337),
/// three logos (SVGs rasterized at their maximum size times the
/// carousel's `logoScale`, 1.2: 576 wide) and a font atlas.
struct CarbonTextures {
    fiber: TextureRef,
    fade: TextureRef,
    bar: TextureRef,
    controller: TextureRef,
    logos: [TextureRef; 3],
    atlas: TextureRef,
}

impl CarbonTextures {
    fn new() -> Self {
        let mut state = 0xCA2B_0A11u32;
        let mut rng = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let mut image = |tw: u32, th: u32, repeat: bool, alpha: &dyn Fn(u32, u32) -> u8| {
            let data: Vec<u8> = (0..tw * th)
                .flat_map(|i| {
                    let mut texel = rng().to_le_bytes();
                    texel[3] = alpha(i % tw, i / tw);
                    texel
                })
                .collect();
            Texture::new(TextureType::Rgba, true, repeat, tw, th, Some(&data))
        };
        // opaque shapes with soft edges over transparent texels
        let shapes = |x: u32, y: u32| match (x / 24 + y / 24) % 3 {
            0 => 0,
            1 => 255,
            _ => (x * 7 + y * 3).to_le_bytes()[0],
        };
        let atlas_data: Vec<u8> = (0..256 * 256u32)
            .map(|i| {
                if (i % 7) < 3 {
                    255
                } else {
                    (i * 13).to_le_bytes()[0]
                }
            })
            .collect();
        Self {
            fiber: image(32, 32, true, &|_, _| 255),
            fade: image(32, 32, false, &|x, _| (x * 8).to_le_bytes()[0]),
            bar: image(2, 58, false, &|_, _| 255),
            controller: image(576, 337, false, &shapes),
            logos: [
                image(576, 170, false, &shapes),
                image(576, 142, false, &shapes),
                image(575, 131, false, &shapes),
            ],
            atlas: Texture::new(
                TextureType::Alpha,
                false,
                false,
                256,
                256,
                Some(&atlas_data),
            ),
        }
    }
}

/// An `ImageComponent`'s quad as ES draws it: the texture's top row at
/// `v` = `py` (1 unless tiled), its bottom at 0 (`updateVertices`), from
/// (`x`, `y`) to (`x1`, `y1`) in screen pixels, `u` up to `pu`.
fn es_image(
    tex: &TextureRef,
    [x, y, x1, y1]: [f32; 4],
    [pu, pv]: [f32; 2],
    col: u32,
    clip: Rect,
) -> DrawCmd {
    let v = |px: f32, py: f32, u: f32, t: f32| Vertex::new(Vec2::new(px, py), Vec2::new(u, t), col);
    bounded(
        vec![
            v(x, y, 0.0, pv),
            v(x, y1, 0.0, 0.0),
            v(x1, y, pu, pv),
            v(x1, y1, pu, 0.0),
        ],
        clip,
        Some(tex),
    )
}

/// A screen coordinate as a float, exactly.
fn coord(v: i32) -> f32 {
    f32::from(i16::try_from(v).expect("a screen coordinate"))
}

/// carbon's system view at 1920x1080 while the carousel scrolls, its
/// camera at `cam` thousandths of a system (fractional during the
/// slide), as ES's
/// `SystemView::render` draws it with ES's rendering: the background
/// extras of the two systems on screen (carbon fiber tiled over the
/// screen, the center fade, the bottom bar, the controller overlay), each
/// system's translated by `(i - cam) * 1920` (rounded by `setMatrix`);
/// then the carousel's band and its five logos (the three of
/// `maxLogoCount` and the scrolling buffers), each scaled between
/// `1 / 1.2` and 1 by its distance to the camera (the translation rounded,
/// the scaled size not), the system's line of text and the help bar.
fn carbon_carousel(t: &CarbonTextures, cam: i16) -> DisplayList {
    carbon_carousel_over(t, cam, false)
}

/// [`carbon_carousel`], `layer`: the tiled carbon fiber shown by the
/// FPGA's layer (left out of the frame, as `background` takes it).
fn carbon_carousel_over(t: &CarbonTextures, cam: i16, layer: bool) -> DisplayList {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut cmds = Vec::new();
    let cam = i32::from(cam);
    let first = cam.div_euclid(1000);
    for i in [first, first + 1] {
        // (rounded)
        let left = ((i * 1000 - cam) * 1920 + 500).div_euclid(1000);
        let clip = Rect::new(left, 0, 1920, 1080).intersect(&screen);
        let x = coord(left);
        if !layer {
            cmds.push(es_image(
                &t.fiber,
                [x, 0.0, x + 1920.0, 1080.0],
                [60.0, 33.75],
                0xFFFF_FFFF,
                clip,
            ));
        }
        cmds.extend([
            es_image(
                &t.fade,
                [x, 270.0, x + 1920.0, 810.0],
                [1.0, 1.0],
                0x8B00_0050,
                clip,
            ),
            es_image(
                &t.bar,
                [x, 1010.0, x + 1920.0, 1080.0],
                [1.0, 1.0],
                0x8B00_00C0,
                clip,
            ),
            es_image(
                &t.controller,
                [x + 672.0, 48.0, x + 1248.0, 385.0],
                [1.0, 1.0],
                0x8B00_00FF,
                clip,
            ),
        ]);
    }
    let band = Rect::new(0, 414, 1920, 251);
    cmds.push(solid(0.0, 414.0, 1920.0, 251.0, 0xFFFF_FFD8, band));
    let center = cam / 1000;
    for i in center - 2..=center + 2 {
        // in thousandths, then in systems
        let away = (i * 1000 - cam).unsigned_abs().min(1000);
        let distance = coord(i * 1000 - cam) / 1000.0;
        let scale = (1.0 + 0.2 * (1.0 - distance.abs())).clamp(1.0, 1.2) / 1.2;
        let tex = &t.logos[i.rem_euclid(3) as usize];
        let size = |v: u32| f32::from(u16::try_from(v).expect("a texture size"));
        let (tw, th) = (size(tex.width()), size(tex.height()));
        let x = (960.0 + distance * 640.0 - scale * tw / 2.0).round();
        let y = (539.5 - scale * th / 2.0).round();
        // 0x80 to 0xFF, rounded
        let opacity = 128 + (127 * (1000 - away) + 500) / 1000;
        cmds.push(es_image(
            tex,
            [x, y, x + scale * tw, y + scale * th],
            [1.0, 1.0],
            0xFFFF_FF00 | opacity,
            band,
        ));
    }
    // the system's line of text (22 glyphs) and the help bar's 30, 17x30
    // texels at their size
    for (i, y) in (0..52u8).map(|i| (i, if i < 22 { 682.0 } else { 1031.0 })) {
        let x = 700.0 + f32::from(i % 30) * 20.0;
        let mut glyph = quad(x, y, 17.0, 30.0, 0x7D7D_7DFF, screen, Some(&t.atlas));
        let (u0, v0) = (f32::from(i % 14) * 18.0 / 256.0, 0.25);
        let (u1, v1) = (u0 + 17.0 / 256.0, v0 + 30.0 / 256.0);
        for (v, (u, t)) in glyph
            .verts
            .iter_mut()
            .zip([(u0, v0), (u0, v1), (u1, v0), (u1, v1)])
        {
            v.tex = Vec2::new(u, t);
        }
        cmds.push(glyph);
    }
    DisplayList::from_cmds(&cmds)
}

/// The cameras of [`carbon_carousel`]'s frames (thousandths of a
/// system): a slide from one system to the next as the eased cursor
/// animation gives them, all fractional.
const CARBON_CAMS: [i16; 8] = [3137, 3291, 3418, 3533, 3652, 3771, 3884, 3962];

/// carbon's carousel sliding ([`CARBON_CAMS`]) drawn as half-size
/// frames: the box filter ([`box_filter`](super::super::box_filter))
/// draws each quad of the carbon fiber and of the controller overlays,
/// images drawn at their size upside down (ES's textures: `v` from 1 at
/// the top to 0) on whole 1080p pixels (`setMatrix` rounds the
/// translations); the logos, scaled by their distance to the camera, keep
/// the bilinear filter. One band (each quad drawn once per frame).
#[test]
fn a_moving_carbon_carousel_takes_the_box_filter() {
    // (the paths the motion's half-size copies replace)
    motion_mips::set_off(true);
    let (w, h) = (1920, 1080);
    let textures = CarbonTextures::new();
    let screen = Screen::new(true, true);
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(w, h, Box::new(screen.clone()))
    };
    backend.test_bands = Some((h / 2, u64::MAX));
    let mut prev = carbon_carousel(&textures, 3000);
    backend.render_list(&prev, &DisplayList::new(), true);
    let before = super::super::box_filter::taken();
    let mut images = 0;
    for cam in CARBON_CAMS {
        let list = carbon_carousel(&textures, cam);
        // the carbon fiber and the controller overlays on screen
        images += list
            .iter()
            .filter(|(cmd, _)| {
                cmd.texture.as_ref().is_some_and(|t| {
                    Rc::ptr_eq(t, &textures.fiber) || Rc::ptr_eq(t, &textures.controller)
                }) && !cmd.bounds.intersect(&cmd.clip).is_empty()
            })
            .count();
        backend.render_list(&list, &prev, true);
        prev = list;
    }
    assert_eq!(backend.half_frames_shown(), (8, true));
    assert!(images >= 3 * CARBON_CAMS.len(), "{images} images");
    let taken = super::super::box_filter::taken() - before;
    assert_eq!(taken as usize, images, "quads box-filtered");
}

/// carbon's sliding carousel's half-size frames are the bilinear
/// filter's ([`super::super::draw_quads`] on the general loop) to within
/// three steps per channel: the box filter's weights taken as 128 where
/// the float texture coordinates round one or two 256ths off the texel
/// corner (the carbon fiber, `v` from 33.75 down to 0, does).
#[test]
fn a_moving_carbon_carousel_is_the_bilinear_filter_to_three_steps() {
    use super::super::{Columns, Target, draw, draw_quads, prepare};
    // (the paths the motion's half-size copies replace)
    motion_mips::set_off(true);
    let (w, h) = (960, 540);
    let textures = CarbonTextures::new();
    let screen = Rect::new(0, 0, w, h);
    let mut cols = Columns::default();
    let mut halved = DisplayList::new();
    let (mut differ, mut pixels, mut worst) = (0, 0, 0);
    BUILT_MIPS_ONLY.set(true);
    for cam in CARBON_CAMS {
        halve(
            &carbon_carousel(&textures, cam),
            &mut halved,
            None,
            Halved::Both,
        );
        let mut got = vec![0xFF00_0000; 960 * 540];
        let mut bilinear = got.clone();
        for (cmd, verts) in halved.iter() {
            let clip = cmd.clip.intersect(&screen);
            if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
                continue;
            }
            prepare(cmd, verts, clip);
            draw(&mut Target::new(&mut got, w), clip, cmd, verts, &mut cols);
            draw_quads(&mut Target::new(&mut bilinear, w), clip, cmd, verts, None);
        }
        pixels += got.len();
        for (&g, &b) in got.iter().zip(&bilinear) {
            differ += u32::from(g != b);
            for (g, b) in g.to_le_bytes().into_iter().zip(b.to_le_bytes()) {
                worst = worst.max(g.abs_diff(b));
            }
        }
    }
    BUILT_MIPS_ONLY.set(false);
    eprintln!("{differ} of {pixels} pixels differ, by at most {worst}");
    assert!(worst <= 3, "the largest difference: {worst}");
}

/// A surface showing half-size frames, copying nothing.
struct Discard;

impl Surface for Discard {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}

    fn half_frames(&self) -> bool {
        true
    }

    fn present_half(&mut self, _: &[u32], _: i32, _: i32, _: &[Rect], _: HalfPlace) -> bool {
        true
    }
}

/// Half-size frames of `lists` in turn (the first one drawn at full
/// size to start the motion, then `BENCH_N` frames cycling through the
/// others, 8 by default; 0 measures the scene's construction and the
/// first, full-size frame alone), every frame a whole half-size repaint,
/// on one thread (an instruction count sees all of the work). `copy`: the
/// surface copies the frames it is shown, as the other tests' (the copy
/// is 6.2 M ARMv7 instructions of a half-size frame, byte by byte: the
/// carbon bench keeps it for its baseline); without it the surface
/// discards them and the count is the drawing's. `rung`: the quality
/// ladder's rung of the motion's frames (`None`: the 960x540 frames, as
/// without a frame time). The copying surface shows a Sinden border
/// around the half-size frames (the lists of the other benches have none).
fn bench_slide(lists: &[DisplayList], copy: bool, warm: bool, rung: Option<Rung>) {
    bench_slide_over(lists, copy, warm, rung, (false, false));
}

/// [`bench_slide`], `(layer, sliding)`: the frames drawn over the FPGA's
/// background layer (each pixel's alpha kept, see `background`; the lists
/// without their bottom image), which moves at every frame (`sliding`:
/// the motion counts the whole screen as moving) or not.
fn bench_slide_over(
    lists: &[DisplayList],
    copy: bool,
    warm: bool,
    rung: Option<Rung>,
    (layer, sliding): (bool, bool),
) {
    let (w, h) = (1920, 1080);
    let n: u32 = std::env::var("BENCH_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8);
    let surface: Box<dyn Surface> = if copy {
        Box::new(Screen::new(true, true).with_border())
    } else {
        Box::new(Discard)
    };
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(w, h, surface)
    };
    // on this thread only (an instruction count sees all of the work),
    // in the bands of the frame's width
    let width = match rung {
        Some(Rung::Native | Rung::Nearest) => w,
        _ => w / 2,
    };
    backend.test_bands = Some((band_rows(width), u64::MAX));
    backend.motion.quality.ladder.force(rung);
    // (still under the motion's frames: the frames' own changes measured)
    backend.bg.active = layer;
    backend.bg.shown.shifted = sliding;
    // the second large frame starts the motion
    backend.render_list(&lists[0], &DisplayList::new(), true);
    let mut prev = 0;
    let mut frames = (1..lists.len()).cycle();
    if warm {
        // one pass through the slide before the frames counted: what the
        // first half-size frames do once (the half-size buffer, the
        // textures' alpha runs) is not a frame of the motion
        for k in frames.by_ref().take(lists.len() - 1) {
            backend.render_list(&lists[k], &lists[prev], true);
            prev = k;
        }
    }
    let start = std::time::Instant::now();
    for k in frames.take(n.try_into().expect("a frame count")) {
        backend.render_list(&lists[k], &lists[prev], true);
        prev = k;
    }
    if n > 0 {
        assert!(backend.half_frames_shown().1);
        println!(
            "motion frame ({:?}): {:.2} ms",
            rung.unwrap_or(Rung::Half),
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
        );
    }
}

/// The Sinden border: `t` pixels of white on the four sides, drawn by the
/// frame's last commands, and told to the renderer as a frame.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn with_border(mut cmds: Vec<DrawCmd>, t: i32) -> DisplayList {
    let (w, h, t) = (W as f32, H as f32, t as f32);
    let white = 0xFFFF_FFFF;
    cmds.extend([
        solid(0.0, 0.0, w, t, white, SCREEN),
        solid(w - t, 0.0, t, h, white, SCREEN),
        solid(0.0, h - t, w, t, white, SCREEN),
        solid(0.0, 0.0, t, h, white, SCREEN),
    ]);
    let mut list = DisplayList::from_cmds(&cmds);
    list.frame_border = Some(FrameBorder {
        left: t as i32,
        top: t as i32,
        right: t as i32,
        bottom: t as i32,
        color: 0xFF_FFFF,
    });
    list
}

/// Half-size frames of a slide inside the border a surface shows itself:
/// the screen inside the border, halved, whole or repainted in parts, is
/// the full-size frame at the sample points; the border is handed to the
/// surface; the full-size frames have the border as any frame.
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn half_size_frames_leave_the_border_to_the_surface() {
    for t in [4, 5, 7] {
        let screen = Screen::new(true, true).with_border();
        let mut b = backend(&screen);
        let mut prev = DisplayList::new();
        let (iw, ih) = ((W - 2 * t) / 2, (H - 2 * t) / 2);
        let mut halves = 0;
        for i in 0..10 {
            let list = with_border(slide_cmds(-40.0 + 6.0 * i as f32), t);
            let full = crate::core::renderer::software::rasterize(&list, W, H);
            b.render_list(&list, &prev, false);
            prev = list;
            let s = screen.shown.borrow();
            if !b.half_frames_shown().1 || !s.half_on_display {
                continue;
            }
            halves += 1;
            assert_eq!(s.half_size, (iw, ih), "border {t}");
            assert_eq!(
                s.border,
                Some(FrameBorder {
                    left: t,
                    top: t,
                    right: t,
                    bottom: t,
                    color: 0xFF_FFFF
                })
            );
            for hy in 0..ih {
                for hx in 0..iw {
                    assert_eq!(
                        s.half[(hy * iw + hx) as usize] & 0x00FF_FFFF,
                        full[((t + 2 * hy + 1) * W + t + 2 * hx + 1) as usize] & 0x00FF_FFFF,
                        "border {t}, frame {i}, pixel {hx}, {hy}"
                    );
                }
            }
        }
        assert!(halves >= 5, "border {t}: {halves} half-size frames");
    }
}

/// Batocera's UI shrunk inside the border (I13, the renderer's screen
/// margin): the slide is recorded inside the margin, the border around it
/// on the whole screen. Nothing of the UI lies on the border; the
/// half-size frame shown is the shrunk UI halved (the border left to the
/// surface), repainted whole or in parts, for borders of odd and even
/// widths. (The scaled slide's edges are not on whole pixels: a half-size
/// pixel samples the point `2h + 1`, the full-size pixel `2h + 1.5`, so
/// the two frames may differ along those edges.)
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn half_size_frames_of_the_ui_shrunk_inside_the_border() {
    let _lock = crate::core::test_lock::lock();
    for t in [4, 5, 7] {
        let screen = Screen::new(true, true).with_border();
        let mut b = backend(&screen);
        let mut prev = DisplayList::new();
        let inside = Rect::new(t, t, W - 2 * t, H - 2 * t);
        let (iw, ih) = ((W - 2 * t) / 2, (H - 2 * t) / 2);
        let mut halves = 0;
        for i in 0..10 {
            let ui = crate::core::renderer::margin::record_inside(
                &slide(-40.0 + 6.0 * i as f32),
                W,
                H,
                t,
            );
            assert!(ui.len() >= 2, "border {t}, frame {i}");
            for (c, _) in ui.iter() {
                assert_eq!(c.bounds.intersect(&inside), c.bounds);
                assert_eq!(c.clip.intersect(&inside), c.clip);
            }
            let list = with_border(ui.to_draw_cmds(), t);
            let mut expected = DisplayList::new();
            halve(&list, &mut expected, Some(inside), Halved::Both);
            let want = crate::core::renderer::software::rasterize(&expected, iw, ih);
            b.render_list(&list, &prev, false);
            prev = list;
            let s = screen.shown.borrow();
            if !b.half_frames_shown().1 || !s.half_on_display {
                continue;
            }
            halves += 1;
            assert_eq!(s.half_size, (iw, ih), "border {t}");
            for hy in 0..ih {
                for hx in 0..iw {
                    assert_eq!(
                        s.half[(hy * iw + hx) as usize] & 0x00FF_FFFF,
                        want[(hy * iw + hx) as usize] & 0x00FF_FFFF,
                        "border {t}, frame {i}, pixel {hx}, {hy}"
                    );
                }
            }
        }
        assert!(halves >= 3, "border {t}: {halves} half-size frames");
    }
}

/// The motion ends: the full-size frame has the border drawn in it, as
/// without half-size frames, and the one after a change of the border
/// repaints the whole half-size frame.
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn full_size_frames_keep_the_border_and_a_changed_border_repaints() {
    let screen = Screen::new(true, true).with_border();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..4 {
        play(
            &mut b,
            &mut prev,
            [with_border(slide_cmds(-30.0 + 10.0 * i as f32), 5)],
        );
    }
    assert!(b.half_frames_shown().1);
    // the border grows (another size setting) while the slide goes on:
    // a half-size frame of the new size, repainted whole
    let list = with_border(slide_cmds(20.0), 7);
    let full = crate::core::renderer::software::rasterize(&list, W, H);
    play(&mut b, &mut prev, [list]);
    {
        let s = screen.shown.borrow();
        assert_eq!(s.half_size, ((W - 14) / 2, (H - 14) / 2));
        assert_eq!(s.border.map(|b| b.left), Some(7));
        let iw = (W - 14) / 2;
        for hy in 0..(H - 14) / 2 {
            for hx in 0..iw {
                assert_eq!(
                    s.half[(hy * iw + hx) as usize] & 0x00FF_FFFF,
                    full[((7 + 2 * hy + 1) * W + 7 + 2 * hx + 1) as usize] & 0x00FF_FFFF,
                    "pixel {hx}, {hy}"
                );
            }
        }
    }
    // the slide stops: calm frames, then the whole screen at the full
    // size, border included
    let still = || with_border(slide_cmds(0.0), 7);
    for _ in 0..CALM {
        play(&mut b, &mut prev, [still()]);
    }
    play(&mut b, &mut prev, [still()]);
    assert!(!b.half_frames_shown().1);
    let want = crate::core::renderer::software::rasterize(&still(), W, H);
    assert!(b.frame() == want.as_slice(), "the frame drawn");
    let s = screen.shown.borrow();
    assert!(!s.half_on_display);
    assert!(s.full == want, "the frame presented");
    // the border's pixels are white in it (the 1080p border is exact)
    for y in 0..H {
        for x in 0..W {
            let on_border = x < 7 || y < 7 || x >= W - 7 || y >= H - 7;
            if on_border {
                assert_eq!(want[(y * W + x) as usize] & 0x00FF_FFFF, 0xFF_FFFF);
            }
        }
    }
}

/// A surface that cannot show the border (or a border with an odd inside,
/// or one that is not a frame) gets the whole screen halved, as before.
#[test]
#[allow(clippy::cast_precision_loss)]
fn without_a_surface_for_the_border_the_whole_screen_is_halved() {
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..6 {
        play(
            &mut b,
            &mut prev,
            [with_border(slide_cmds(-30.0 + 8.0 * i as f32), 5)],
        );
    }
    let s = screen.shown.borrow();
    assert!(s.halves > 0);
    assert_eq!(s.half_size, (W / 2, H / 2));
    assert_eq!(s.border, None);
    drop(s);
    // (the sides of a frame that fits: an even inside, not empty)
    let f = |l, t, r, bt| FrameBorder {
        left: l,
        top: t,
        right: r,
        bottom: bt,
        color: 0,
    };
    assert!(border_fits(&f(5, 5, 5, 5), W, H));
    assert!(border_fits(&f(5, 3, 7, 1), W, H));
    assert!(!border_fits(&f(5, 5, 4, 5), W, H));
    assert!(!border_fits(&f(5, 5, 5, 4), W, H));
    assert!(!border_fits(&f(-2, 5, 5, 5), W, H));
    assert!(!border_fits(&f(W / 2, 5, W / 2, 5), W, H));
}

/// `halve` with an inside: the origin moves to its corner, what lies
/// outside is clipped away (the border's own commands among it).
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn halving_the_inside_of_a_border_clips_the_border_away() {
    let list = with_border(slide_cmds(3.0), 6);
    let mut halved = DisplayList::new();
    let inside = Rect::new(6, 6, W - 12, H - 12);
    halve(&list, &mut halved, Some(inside), Halved::Both);
    assert_eq!(halved.cmds().len(), list.cmds().len());
    let buf = Rect::new(0, 0, (W - 12) / 2, (H - 12) / 2);
    for c in halved.cmds() {
        assert_eq!(buf.intersect(&c.clip), c.clip);
        assert_eq!(c.clip.intersect(&c.bounds), c.bounds);
    }
    // (the four commands of the border keep, at most, the row of pixels
    // their bounds' margin puts inside; their quads draw nothing there:
    // the pixels of `half_size_frames_leave_the_border_to_the_surface`)
    // the vertices are moved and halved
    let (a, b) = (&list.vertices()[0], &halved.vertices()[0]);
    assert_eq!(b.pos.x, (a.pos.x - 6.0) * 0.5);
    assert_eq!(b.pos.y, (a.pos.y - 6.0) * 0.5);
}

/// Half-size frames of [`carbon_carousel`] sliding ([`CARBON_CAMS`] in
/// turn). For instruction counts under qemu (`tools/guard/guard.py insn`,
/// key `half/carbon slide`): `BENCH_N=<frames>` (see [`bench_slide`]).
#[test]
#[ignore = "benchmark"]
fn bench_half_carbon_slide() {
    let textures = CarbonTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| carbon_carousel(&textures, cam))
        .collect();
    bench_slide(&lists, true, false, None);
}

/// [`bench_half_carbon_slide`] with the tiled carbon fiber in the FPGA's
/// layer (insn guard key `half/carbon slide, layer`).
#[test]
#[ignore = "benchmark"]
fn bench_half_carbon_slide_layer() {
    let textures = CarbonTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| carbon_carousel_over(&textures, cam, true))
        .collect();
    bench_slide_over(&lists, true, false, None, (true, true));
}

/// A random RGBA texture (`opaque`: alpha 255, else alphas biased to 0
/// and 255, as the other scenes' textures).
fn random_texture(seed: u32, (w, h): (u32, u32), opaque: bool) -> TextureRef {
    let mut state = seed;
    let mut rng = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let data: Vec<u8> = (0..w * h)
        .flat_map(|_| {
            let mut texel = rng().to_le_bytes();
            texel[3] = match (opaque, texel[3] % 4) {
                (true, _) | (_, 1) => 255,
                (_, 0) => 0,
                _ => texel[3],
            };
            texel
        })
        .collect();
    Texture::new(TextureType::Rgba, true, false, w, h, Some(&data))
}

/// An image drawn with Batocera's rendering (every texture `GL_LINEAR`,
/// the translations not rounded): [`es_image`]'s quad, `smooth`.
fn smooth_image(tex: &TextureRef, pos: [f32; 4], col: u32, clip: Rect) -> DrawCmd {
    let mut cmd = es_image(tex, pos, [1.0, 1.0], col, clip);
    cmd.smooth = true;
    cmd
}

/// `thousandths` of a pixel as a screen coordinate.
fn thousandths(thousandths: i32) -> f32 {
    let (whole, part) = (thousandths.div_euclid(1000), thousandths.rem_euclid(1000));
    coord(whole) + f32::from(i16::try_from(part).expect("below 1000")) / 1000.0
}

/// The textures of [`batocera_carousel`]: carbon-batocera's system
/// backgrounds (1280x720 JPEGs, opaque), its overlay (1280x720, mostly
/// transparent), `backfade.png` (1920x1080) and three logos.
struct BatoceraTextures {
    backgrounds: [TextureRef; 2],
    overlay: TextureRef,
    backfade: TextureRef,
    logos: [TextureRef; 3],
}

impl BatoceraTextures {
    fn new() -> Self {
        Self {
            backgrounds: [
                random_texture(0xBA70_0001, (1280, 720), true),
                random_texture(0xBA70_0002, (1280, 720), true),
            ],
            overlay: random_texture(0xBA70_0003, (1280, 720), false),
            backfade: random_texture(0xBA70_0004, (1920, 1080), false),
            logos: [
                random_texture(0xBA70_0005, (576, 170), false),
                random_texture(0xBA70_0006, (576, 142), false),
                random_texture(0xBA70_0007, (575, 131), false),
            ],
        }
    }
}

/// carbon-batocera's system view at 1920x1080 while the carousel scrolls,
/// its camera at `cam` thousandths of a system, with Batocera's rendering
/// (nothing rounded): each system's background (a 1280x720 JPEG
/// stretched over the screen, 1.33 texels per half-size pixel) translated
/// by `(i - cam) * 1920`, the static overlay (alpha `0x0C`, stretched
/// too) and `backfade.png` (two texels per pixel on whole pixels), five
/// logos scaled by the theme's `logoScale` (a texel per 1.25 pixels at
/// 1080p) fading with their distance. The textured gradient and the list
/// rows of the real theme are not drawn.
fn batocera_carousel(textures: &BatoceraTextures, cam: i16) -> DisplayList {
    batocera_carousel_over(textures, cam, false)
}

/// [`batocera_carousel`], `layer`: the larger of the two backgrounds shown
/// by the FPGA's layer (left out of the frame, as `background` blanks it).
fn batocera_carousel_over(textures: &BatoceraTextures, cam: i16, layer: bool) -> DisplayList {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut cmds = Vec::new();
    let cam = i32::from(cam);
    let first = cam.div_euclid(1000);
    // (the first one's width on screen, in thousandths of a pixel)
    let left_width = (first + 1) * 1000 - cam;
    let larger = if left_width * 2 >= 1000 {
        first
    } else {
        first + 1
    };
    for i in [first, first + 1] {
        if layer && i == larger {
            continue;
        }
        let at = (i * 1000 - cam) * 1920;
        let left = thousandths(at);
        let clip = Rect::new(at.div_euclid(1000).max(0), 0, 1920, 1080).intersect(&screen);
        cmds.push(smooth_image(
            &textures.backgrounds[i.rem_euclid(2) as usize],
            [left, 0.0, left + 1920.0, 1080.0],
            0xFFFF_FFFF,
            clip,
        ));
    }
    cmds.push(smooth_image(
        &textures.overlay,
        [0.0, 0.0, 1920.0, 1080.0],
        0xFFFF_FF0C,
        screen,
    ));
    cmds.push(smooth_image(
        &textures.backfade,
        [0.0, 0.0, 1920.0, 1080.0],
        0xFFFF_FFFF,
        screen,
    ));
    let center = cam / 1000;
    for i in center - 2..=center + 2 {
        let away = (i * 1000 - cam).unsigned_abs().min(1000);
        let distance = coord(i * 1000 - cam) / 1000.0;
        let tex = &textures.logos[i.rem_euclid(3) as usize];
        let size = |v: u32| f32::from(u16::try_from(v).expect("a texture size"));
        let (width, height) = (size(tex.width()) * 1.25, size(tex.height()) * 1.25);
        let x = 960.0 + distance * 700.0 - width / 2.0;
        let y = 539.5 - height / 2.0;
        let opacity = 128 + (127 * (1000 - away) + 500) / 1000;
        cmds.push(smooth_image(
            tex,
            [x, y, x + width, y + height],
            0xFFFF_FF00 | opacity,
            screen,
        ));
    }
    DisplayList::from_cmds(&cmds)
}

/// carbon-batocera's carousel sliding ([`CARBON_CAMS`]): for instruction
/// counts under qemu (insn guard key `half/batocera slide`).
#[test]
#[ignore = "benchmark"]
fn bench_half_batocera_slide() {
    let textures = BatoceraTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| batocera_carousel(&textures, cam))
        .collect();
    bench_slide(&lists, false, true, None);
}

/// [`bench_half_batocera_slide`] with the larger background in the FPGA's
/// layer (insn guard key `half/batocera slide, layer`): carbon-batocera
/// with its default subsets, each system's background sliding.
#[test]
#[ignore = "benchmark"]
fn bench_half_batocera_slide_layer() {
    let textures = BatoceraTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| batocera_carousel_over(&textures, cam, true))
        .collect();
    bench_slide_over(&lists, false, true, None, (true, true));
}

/// The textures of [`batocera_static_carousel`]: carbon-batocera's
/// `bg.png` (opaque), a controller overlay (its SVG at 0.3 of the screen,
/// with alpha), the bottom bar and three logos.
struct StaticTextures {
    background: TextureRef,
    controller: TextureRef,
    bar: TextureRef,
    logos: [TextureRef; 3],
}

impl StaticTextures {
    fn new() -> Self {
        Self {
            background: random_texture(0xBA75_0001, (1280, 720), true),
            controller: random_texture(0xBA75_0002, (576, 324), false),
            bar: random_texture(0xBA75_0003, (1280, 47), false),
            logos: [
                random_texture(0xBA75_0005, (576, 170), false),
                random_texture(0xBA75_0006, (576, 142), false),
                random_texture(0xBA75_0007, (575, 131), false),
            ],
        }
    }
}

/// carbon-batocera's system view as its `views/system.xml` draws it, at
/// 1920x1080 while the carousel scrolls, its camera at `cam` thousandths
/// of a system, with Batocera's rendering: for each of the two systems on
/// screen, clipped to its part of the screen (`render_extras_batocera`),
/// the still background (`extra="static"`: `bg.png` tinted by
/// `${backgroundColor}` at `<scale>1.10</scale>` from the corner) and the
/// controller overlay sliding with it (`extra="true"`); the five logos
/// as [`batocera_carousel`]'s; each system's bottom bar (static, tinted).
/// `layer`: the background shown by the FPGA's layer (left out of the
/// frame; its second part is blanked there, which draws nothing either).
fn batocera_static_carousel(textures: &StaticTextures, cam: i16, layer: bool) -> DisplayList {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut cmds = Vec::new();
    let cam = i32::from(cam);
    let mut bars = Vec::new();
    for i in [cam.div_euclid(1000), cam.div_euclid(1000) + 1] {
        let at = (i * 1000 - cam) * 1920;
        let left = at.div_euclid(1000);
        let part = Rect::new(left, 0, 1920, 1080).intersect(&screen);
        if part.is_empty() {
            continue;
        }
        if !layer {
            cmds.push(smooth_image(
                &textures.background,
                [0.0, 0.0, 1920.0 * 1.1, 1080.0 * 1.1],
                0x2E34_40FF,
                part,
            ));
        }
        let x = thousandths(at) + 960.0 - 288.0;
        cmds.push(smooth_image(
            &textures.controller,
            [x, 205.2 - 162.0, x + 576.0, 205.2 + 162.0],
            0xFFFF_FFFF,
            part,
        ));
        bars.push(smooth_image(
            &textures.bar,
            [0.0, 1009.8, 1920.0, 1080.0],
            0x1C1F_26FF,
            part,
        ));
    }
    let center = cam / 1000;
    for i in center - 2..=center + 2 {
        let away = (i * 1000 - cam).unsigned_abs().min(1000);
        let distance = coord(i * 1000 - cam) / 1000.0;
        let tex = &textures.logos[i.rem_euclid(3) as usize];
        let size = |v: u32| f32::from(u16::try_from(v).expect("a texture size"));
        let (width, height) = (size(tex.width()) * 1.25, size(tex.height()) * 1.25);
        let x = 960.0 + distance * 700.0 - width / 2.0;
        let y = 539.5 - height / 2.0;
        let opacity = 128 + (127 * (1000 - away) + 500) / 1000;
        cmds.push(smooth_image(
            tex,
            [x, y, x + width, y + height],
            0xFFFF_FF00 | opacity,
            screen,
        ));
    }
    cmds.extend(bars);
    DisplayList::from_cmds(&cmds)
}

/// carbon-batocera's carousel sliding over its still tinted background
/// ([`CARBON_CAMS`], [`batocera_static_carousel`]): for instruction counts
/// under qemu (insn guard keys `half/batocera static` and, with
/// `BENCH_BACKGROUND=1`, the background in the FPGA's layer, `half/batocera
/// static, layer`).
#[test]
#[ignore = "benchmark"]
fn bench_half_batocera_static() {
    let layer = std::env::var_os("BENCH_BACKGROUND").is_some();
    let textures = StaticTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| batocera_static_carousel(&textures, cam, layer))
        .collect();
    bench_slide_over(&lists, false, true, None, (layer, false));
}

/// The textures of [`knulli_carousel`]: `white.png` (24x24 of one texel
/// value, not white) and two logos (1728 pixels wide, with alpha).
struct KnulliTextures {
    white: TextureRef,
    logos: [TextureRef; 2],
}

impl KnulliTextures {
    fn new() -> Self {
        let bytes: Vec<u8> = std::iter::repeat_n([0xFF, 0xF1, 0xE8, 0xFF], 24 * 24)
            .flatten()
            .collect();
        Self {
            white: Texture::new(TextureType::Rgba, true, false, 24, 24, Some(&bytes)),
            logos: [
                random_texture(0x4B_0001, (1728, 324), false),
                random_texture(0x4B_0002, (1728, 274), false),
            ],
        }
    }
}

/// A quad of `tex` over `pos` with its own corner colors (`0xRRGGBBAA`:
/// top-left, bottom-left, top-right, bottom-right), as ES's images.
fn cornered(tex: &TextureRef, [x, y, x1, y1]: [f32; 4], c: [u32; 4], clip: Rect) -> DrawCmd {
    let v = |px: f32, py: f32, u: f32, t: f32, col: u32| {
        Vertex::new(Vec2::new(px, py), Vec2::new(u, t), col)
    };
    bounded(
        vec![
            v(x, y, 0.0, 1.0, c[0]),
            v(x, y1, 0.0, 0.0, c[1]),
            v(x1, y, 1.0, 1.0, c[2]),
            v(x1, y1, 1.0, 0.0, c[3]),
        ],
        clip,
        Some(tex),
    )
}

/// knulli's system view at 1920x1080 while the carousel scrolls, its
/// camera at `cam` thousandths of a system, with Batocera's rendering:
/// for each of the two systems on screen (`render_extras_batocera`: the
/// leaving one over the screen, the entering one from its first pixel),
/// translated with it, its background's four full-screen quads of
/// `white.png` (`hide` in the base color, the half-screen `colorTop` and
/// `colorBottom` gradients of the main color, the smooth `colorMask`
/// from the base color to the main one across); the carousel's
/// transparent rectangle; each system's logo (1728 pixels wide, scaled
/// 1.0, smooth) and its reflection, sliding with it. `layer`: the larger
/// system's background shown by the FPGA's layer (left out of the frame,
/// as `background` drops and blanks it). The help bar and the clock are
/// not drawn.
fn knulli_carousel(textures: &KnulliTextures, cam: i16, layer: bool) -> DisplayList {
    let screen = Rect::new(0, 0, 1920, 1080);
    let mut cmds = Vec::new();
    let cam = i32::from(cam);
    let first = cam.div_euclid(1000);
    let left_width = (first + 1) * 1000 - cam;
    let larger = if left_width * 2 >= 1000 {
        first
    } else {
        first + 1
    };
    let (main0, main13, base7f) = (0x4E97_D100, 0x4E97_D113, 0x1212_127F);
    for i in [first, first + 1] {
        let at = (i * 1000 - cam) * 1920;
        let x = thousandths(at);
        let part = if i == first {
            screen
        } else {
            Rect::new(at.div_euclid(1000) + 1, 0, 1920, 1080).intersect(&screen)
        };
        if layer && i == larger {
            continue;
        }
        let white = &textures.white;
        cmds.push(cornered(
            white,
            [x, 0.0, x + 1920.0, 1080.0],
            [0x1212_12FF; 4],
            part,
        ));
        cmds.push(cornered(
            white,
            [x, 0.0, x + 1920.0, 540.0],
            [main0, main13, main0, main13],
            part,
        ));
        cmds.push(cornered(
            white,
            [x, 540.0, x + 1920.0, 1080.0],
            [main13, main0, main13, main0],
            part,
        ));
        let mut mask = cornered(
            white,
            [x, 0.0, x + 1920.0, 1080.0],
            [base7f, base7f, main0, main0],
            part,
        );
        mask.smooth = true;
        cmds.push(mask);
    }
    cmds.push(solid(0.0, 0.0, 1920.0, 1080.0, 0, screen));
    for i in [first, first + 1] {
        let tex = &textures.logos[i.rem_euclid(2) as usize];
        let h = f32::from(u16::try_from(tex.height()).expect("a texture size"));
        let x = thousandths((i * 1000 - cam) * 1920) + 96.0;
        let y = 540.0 - h / 2.0;
        cmds.push(smooth_image(
            tex,
            [x, y, x + 1728.0, y + h],
            0xFFFF_FFFF,
            screen,
        ));
        let mut reflection = smooth_image(
            tex,
            [x, y + h, x + 1728.0, y + 2.0 * h],
            0xFFFF_FF0C,
            screen,
        );
        for v in &mut reflection.verts {
            v.tex.y = 1.0 - v.tex.y;
        }
        cmds.push(reflection);
    }
    DisplayList::from_cmds(&cmds)
}

/// knulli's carousel sliding ([`CARBON_CAMS`], [`knulli_carousel`]): for
/// instruction counts under qemu (insn guard keys `half/knulli slide` and,
/// with `BENCH_BACKGROUND=1`, the larger system's background stack in the
/// FPGA's layer, `half/knulli slide, layer`).
#[test]
#[ignore = "benchmark"]
fn bench_half_knulli_slide() {
    let layer = std::env::var_os("BENCH_BACKGROUND").is_some();
    let textures = KnulliTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| knulli_carousel(&textures, cam, layer))
        .collect();
    bench_slide_over(&lists, false, true, None, (layer, layer));
}

/// art-book-next's system view at 1920x1080 while its carousel scrolls,
/// its camera at `cam` thousandths of a strip, with Batocera's rendering:
/// seven 454x1080 opaque strips drawn 502 pixels wide (1.8 texels per
/// half-size pixel across, exactly two down), side by side.
fn art_book_carousel(strips: &[TextureRef; 7], cam: i16) -> DisplayList {
    let screen = Rect::new(0, 0, 1920, 1080);
    let cam = i32::from(cam);
    let mut cmds = Vec::new();
    for (i, tex) in (0..).zip(strips) {
        let at = (i * 1000 - cam) * 502 + 90_000;
        let x = thousandths(at);
        let clip = Rect::new(at.div_euclid(1000).max(0), 0, 503, 1080).intersect(&screen);
        if clip.is_empty() {
            continue;
        }
        cmds.push(smooth_image(
            tex,
            [x, 0.0, x + 502.0, 1080.0],
            0xFFFF_FFFF,
            clip,
        ));
    }
    DisplayList::from_cmds(&cmds)
}

/// art-book-next's carousel sliding (insn guard key `half/art-book
/// slide`).
#[test]
#[ignore = "benchmark"]
fn bench_half_art_book_slide() {
    let strips: [TextureRef; 7] = std::array::from_fn(|i| {
        random_texture(0xA27B_0000 + u32::try_from(i).unwrap(), (454, 1080), true)
    });
    let lists: Vec<DisplayList> = std::iter::once(0)
        .chain(ART_BOOK_CAMS)
        .map(|cam| art_book_carousel(&strips, cam))
        .collect();
    bench_slide(&lists, false, true, None);
}

/// The cameras of [`art_book_carousel`]'s frames after the first.
const ART_BOOK_CAMS: [i16; 7] = [137, 291, 418, 533, 652, 771, 884];

/// art-book-next's carousel tapped once (insn guard key `half/art-book
/// tap`): one step of ES's slide (500 ms, its cubic ease-out) at 15
/// frames per second (the board's), from the screen at rest to the
/// frames after the motion's end, the motion clock 66 ms a frame: all of
/// a tap's frames (the first one at the full size, seven half-size ones,
/// the full-size repaint that ends the motion), counted as one. `BENCH_N`
/// taps, back and forth. For comparisons, `BENCH_COPIES=0`: no half-size
/// copy; `BENCH_COPIES=long`: every motion taken as a long one (copies
/// built from the second half-size frame on).
#[test]
#[ignore = "benchmark"]
#[allow(clippy::cast_possible_truncation)]
fn bench_half_art_book_tap() {
    let strips: [TextureRef; 7] = std::array::from_fn(|i| {
        random_texture(0xA27B_0000 + u32::try_from(i).unwrap(), (454, 1080), true)
    });
    let n: u32 = std::env::var("BENCH_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let copies = std::env::var("BENCH_COPIES").unwrap_or_default();
    motion_mips::set_off(copies == "0");
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(1920, 1080, Box::new(Discard))
    };
    backend.test_bands = Some((band_rows(960), u64::MAX));
    // the screen at rest
    let mut prev = art_book_carousel(&strips, 0);
    backend.render_list(&prev, &DisplayList::new(), true);
    let frame = std::time::Duration::from_millis(66);
    let mut clock = std::time::Duration::ZERO;
    for tap in 0..n {
        let (from, to) = if tap % 2 == 0 {
            (0.0, 1000.0)
        } else {
            (1000.0, 0.0)
        };
        // the slide's cameras, then the frames at rest that end the motion
        let cams = (1..=8)
            .map(|k| {
                let t = (f64::from(k) * 66.0 / 500.0).min(1.0) - 1.0;
                from + (to - from) * (t * t * t + 1.0)
            })
            .chain(std::iter::repeat_n(to, CALM as usize + 1));
        for cam in cams {
            clock += frame;
            if copies != "long" {
                motion_mips::set_clock(Some(clock));
            }
            let list = art_book_carousel(&strips, cam.round() as i16);
            backend.render_list(&list, &prev, false);
            prev = list;
        }
        assert!(!backend.half_frames_shown().1, "the motion ended");
    }
    motion_mips::set_clock(None);
    motion_mips::set_off(false);
}

/// The half-size frames of `lists` drawn as a half-size frame draws them
/// (the span loops, `linear` the NEON loop's scalar twins) and by the
/// general loop (the bilinear filter): the pixels that differ, the pixels
/// compared and the largest difference of a channel.
fn half_frames_against_bilinear(lists: &[DisplayList]) -> (u32, usize, u8) {
    use super::super::{Columns, Target, draw, draw_quads, linear, prepare};
    // (the paths the motion's half-size copies replace)
    motion_mips::set_off(true);
    let (w, h) = (960, 540);
    let screen = Rect::new(0, 0, w, h);
    let mut cols = Columns::default();
    let mut halved = DisplayList::new();
    let (mut differ, mut pixels, mut worst) = (0, 0, 0);
    BUILT_MIPS_ONLY.set(true);
    linear::force(Some(true));
    for list in lists {
        halve(list, &mut halved, None, Halved::Both);
        let mut got = vec![0xFF00_0000; 960 * 540];
        let mut bilinear = got.clone();
        for (cmd, verts) in halved.iter() {
            let clip = cmd.clip.intersect(&screen);
            if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
                continue;
            }
            prepare(cmd, verts, clip);
            draw(&mut Target::new(&mut got, w), clip, cmd, verts, &mut cols);
            draw_quads(&mut Target::new(&mut bilinear, w), clip, cmd, verts, None);
        }
        pixels += got.len();
        for (&g, &b) in got.iter().zip(&bilinear) {
            differ += u32::from(g != b);
            for (g, b) in g.to_le_bytes().into_iter().zip(b.to_le_bytes()) {
                worst = worst.max(g.abs_diff(b));
            }
        }
    }
    linear::force(None);
    BUILT_MIPS_ONLY.set(false);
    (differ, pixels, worst)
}

/// art-book-next's sliding carousel's half-size frames are the bilinear
/// filter's, bit for bit: its strips (exactly two texel rows per pixel row,
/// 1.8 texels per pixel across) are not the box filter's, and no loop takes
/// a shortcut on their rows.
#[test]
fn a_moving_art_book_carousel_is_the_bilinear_filter() {
    let strips: [TextureRef; 7] = std::array::from_fn(|i| {
        random_texture(0xA27B_0000 + u32::try_from(i).unwrap(), (454, 1080), true)
    });
    let lists: Vec<DisplayList> = std::iter::once(0)
        .chain(ART_BOOK_CAMS)
        .map(|cam| art_book_carousel(&strips, cam))
        .collect();
    let (differ, pixels, worst) = half_frames_against_bilinear(&lists);
    eprintln!("{differ} of {pixels} pixels differ, by at most {worst}");
    assert_eq!(differ, 0);
}

/// carbon-batocera's sliding carousel's half-size frames are the bilinear
/// filter's to within three steps per channel (the backfade's weights near
/// 128 taken as 128 by the box filter, as in carbon's).
#[test]
fn a_moving_batocera_carousel_is_the_bilinear_filter_to_three_steps() {
    let textures = BatoceraTextures::new();
    let lists: Vec<DisplayList> = CARBON_CAMS
        .into_iter()
        .map(|cam| batocera_carousel(&textures, cam))
        .collect();
    let (differ, pixels, worst) = half_frames_against_bilinear(&lists);
    eprintln!("{differ} of {pixels} pixels differ, by at most {worst}");
    assert!(worst <= 3, "the largest difference: {worst}");
}

// --- The quality ladder: frames halved along one axis (Q1), nearest texels
// for what moves (Q2) ---------------------------------------------------

/// The test screen's size as coordinates.
const SCREEN_W: f32 = 64.0;
const SCREEN_H: f32 = 48.0;

/// `list` halved along `halved` and drawn whole (nothing moving): what a
/// frame halved so draws at its sample points.
fn axis_frame(list: &DisplayList, halved: Halved) -> Vec<u32> {
    let mut l = DisplayList::new();
    halve(list, &mut l, None, halved);
    let w = if halved.x() { W / 2 } else { W };
    let h = if halved.y() { H / 2 } else { H };
    let mut b = SoftwareBackend::new(w, h, Box::new(NoSurface));
    BUILT_MIPS_ONLY.set(true);
    b.render_list(&l, &DisplayList::new(), true);
    BUILT_MIPS_ONLY.set(false);
    b.frame().to_vec()
}

/// A frame halved along the columns only samples each 1080p row at the
/// pixel `2x + 1`, along the rows only each column at the row `2y + 1`.
#[test]
fn frames_halved_along_one_axis_sample_the_full_frame() {
    let mut x = 11u32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    // (below `n`, as an integer and as a float)
    let mut below = |n: u32| i32::try_from(next() % n).expect("a small number");
    let float = |v: i32| f32::from(i16::try_from(v).expect("a small number"));
    let (w, h) = (usize::try_from(W).unwrap(), usize::try_from(H).unwrap());
    for _ in 0..20 {
        let cmds: Vec<DrawCmd> = (0..10)
            .map(|_| {
                let clip = Rect::new(below(40) - 4, below(30) - 4, below(50), below(40))
                    .intersect(&SCREEN);
                let (px, py) = (float(below(70) - 6), float(below(50) - 6));
                let (cw, ch) = (float(below(40) + 1), float(below(30) + 1));
                let col = (below(0x7FFF_FFFF).cast_unsigned() << 1) | 0x10;
                solid(px, py, cw, ch, col, clip)
            })
            .collect();
        let list = DisplayList::from_cmds(&cmds);
        let full = crate::core::renderer::software::rasterize(&list, W, H);
        let columns = axis_frame(&list, Halved::Columns);
        let rows = axis_frame(&list, Halved::Rows);
        let rgb = |p: u32| p & 0x00FF_FFFF;
        for y in 0..h {
            for hx in 0..w / 2 {
                assert_eq!(
                    rgb(columns[y * w / 2 + hx]),
                    rgb(full[y * w + 2 * hx + 1]),
                    "columns: pixel {hx}, {y}"
                );
            }
        }
        for hy in 0..h / 2 {
            for x in 0..w {
                assert_eq!(
                    rgb(rows[hy * w + x]),
                    rgb(full[(2 * hy + 1) * w + x]),
                    "rows: pixel {x}, {hy}"
                );
            }
        }
    }
}

/// Frames halved along one axis (the ladder at Q1) repainted by their
/// changes are the frames drawn whole, bit for bit, the moving quads with
/// the nearest texel in both; they are shown halved along the motion's
/// axis, which the frames' moving quads give.
#[test]
fn axis_frames_repaint_what_changed() {
    for seed in 1..6 {
        let screen = Screen::new(true, true);
        let mut b = backend(&screen);
        let mut whole = backend(&Screen::new(true, true));
        b.motion.quality.ladder.force(Some(Rung::Axis));
        whole.motion.quality.ladder.force(Some(Rung::Axis));
        let mut prev = DisplayList::new();
        for (i, list) in random_frames(seed, 6).into_iter().enumerate() {
            b.render_list(&list, &prev, false);
            whole.render_list(&list, &prev, true);
            if i >= 1 {
                assert!(b.half_frames_shown().1, "seed {seed} frame {i}");
                let shown = screen.shown.borrow();
                let halved = b.motion.quality.axis.expect("the motion's axis");
                assert_eq!(shown.halved, halved);
                let size = (
                    if halved.x() { W / 2 } else { W },
                    if halved.y() { H / 2 } else { H },
                );
                assert_eq!(shown.half_size, size);
                assert_eq!(
                    shown.half,
                    whole.half_frame_pixels(),
                    "seed {seed} frame {i}"
                );
                assert_eq!(b.half_frame_pixels(), &shown.half[..]);
            }
            prev = list;
        }
    }
}

/// A smooth (Batocera) image magnified 1.5x, still, and another at `x`,
/// over a background whose color changes every frame (`k`: the whole
/// screen repaints, a motion).
fn nearest_scene(k: u32, x: f32, still: &TextureRef, moving: &TextureRef) -> Vec<DrawCmd> {
    let image = |tex: &TextureRef, x: f32, y: f32| {
        let size = |v: u32| f32::from(u16::try_from(v).expect("a small texture"));
        let (w, h) = (size(tex.width()) * 1.5, size(tex.height()) * 1.5);
        let mut cmd = quad(x, y, w, h, 0xFFFF_FFFF, SCREEN, Some(tex));
        cmd.smooth = true;
        cmd
    };
    vec![
        solid(0.0, 0.0, SCREEN_W, SCREEN_H, 0x1020_30FF + (k << 8), SCREEN),
        image(still, 2.0, 2.0),
        image(moving, x, 20.0),
    ]
}

/// The ladder at Q2: the quad that moves is drawn with the nearest texel,
/// the still one with its filter; a capture during the motion and the
/// frame that ends it are ES's frames, exact.
#[test]
fn nearest_frames_take_the_nearest_texel_for_what_moves() {
    let (still, moving) = (texture(3, true), texture(8, true));
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    b.motion.quality.ladder.force(Some(Rung::Nearest));
    let mut prev = DisplayList::new();
    let mut differ = 0;
    for i in 0..6u16 {
        let cmds = nearest_scene(u32::from(i), 30.0 + f32::from(i) * 2.0, &still, &moving);
        let list = DisplayList::from_cmds(&cmds);
        b.render_list(&list, &prev, false);
        if i >= 1 {
            let full = screen.shown.borrow().full.clone();
            // the moving image as ES draws a nearest one
            let mut nearest = cmds.clone();
            nearest[2].smooth = false;
            let want =
                crate::core::renderer::software::rasterize(&DisplayList::from_cmds(&nearest), W, H);
            assert_eq!(full, want, "frame {i}");
            differ += u32::from(full != crate::core::renderer::software::rasterize(&list, W, H));
            assert!(b.motion.quality.degraded);
        }
        prev = list;
    }
    assert!(
        differ >= 4,
        "{differ} frames differ from the bilinear filter"
    );
    assert_eq!(screen.shown.borrow().halves, 0);
    // a capture: the frame shown, exact (and nothing presented)
    let presents = screen.shown.borrow().full_dirty.len();
    let mut got = None;
    assert!(b.capture_shown(&prev, &mut |px, _, _| got = Some(px.to_vec())));
    assert_eq!(
        got.unwrap(),
        crate::core::renderer::software::rasterize(&prev, W, H)
    );
    assert_eq!(screen.shown.borrow().full_dirty.len(), presents);
    // the motion goes on, then stops: the whole screen, exact
    let mut last = DisplayList::new();
    for i in 6..9u16 {
        last = DisplayList::from_cmds(&nearest_scene(
            u32::from(i),
            30.0 + f32::from(i) * 2.0,
            &still,
            &moving,
        ));
        play(
            &mut b,
            &mut prev,
            [DisplayList::from_cmds(&last.to_draw_cmds())],
        );
    }
    assert!(b.motion.quality.degraded);
    for _ in 0..CALM {
        play(
            &mut b,
            &mut prev,
            [DisplayList::from_cmds(&last.to_draw_cmds())],
        );
    }
    assert!(!b.half_frames_shown().1);
    assert!(!b.motion.quality.degraded);
    let shown = screen.shown.borrow();
    assert_eq!(shown.full_dirty.last(), Some(&SCREEN));
    assert_eq!(
        shown.full,
        crate::core::renderer::software::rasterize(&last, W, H)
    );
}

/// The ladder follows the frame times the surface measures: 960x540
/// until one is measured, one rung up after frames with room, back down
/// after frames over two refreshes.
#[test]
fn the_ladder_follows_the_frame_times() {
    use std::time::Duration;
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut k = 0u8;
    let mut frames = |b: &mut SoftwareBackend, prev: &mut DisplayList, n: usize| {
        for _ in 0..n {
            k = (k + 1) % 5;
            play(b, prev, [slide(-f32::from(k) * 8.0)]);
        }
    };
    // no measure: the 960x540 frames
    frames(&mut b, &mut prev, 12);
    assert_eq!(screen.shown.borrow().halved, Halved::Both);
    assert_eq!(screen.shown.borrow().half_size, (W / 2, H / 2));
    // 12 ms frames: halved along the columns only (no quad moves: the
    // columns)
    screen.busy.set(Some(Duration::from_millis(12)));
    frames(&mut b, &mut prev, 10);
    assert_eq!(b.motion.quality.ladder.rung(), Rung::Axis);
    assert_eq!(screen.shown.borrow().halved, Halved::Columns);
    assert_eq!(screen.shown.borrow().half_size, (W / 2, H));
    // 15 ms at Q1: Q2 at the full size, then 20 ms at Q2: native
    screen.busy.set(Some(Duration::from_millis(15)));
    frames(&mut b, &mut prev, 10);
    assert_eq!(b.motion.quality.ladder.rung(), Rung::Nearest);
    screen.busy.set(Some(Duration::from_millis(20)));
    frames(&mut b, &mut prev, 10);
    assert_eq!(b.motion.quality.ladder.rung(), Rung::Native);
    let halves = screen.shown.borrow().halves;
    assert!(!screen.shown.borrow().half_on_display);
    // the native frames are the list's, exact
    assert_eq!(
        screen.shown.borrow().full,
        crate::core::renderer::software::rasterize(&prev, W, H)
    );
    // 100 ms frames: two of them, then 960x540 again
    screen.busy.set(Some(Duration::from_millis(100)));
    frames(&mut b, &mut prev, 3);
    assert_eq!(b.motion.quality.ladder.rung(), Rung::Half);
    assert_eq!(screen.shown.borrow().halves, halves + 1);
    assert_eq!(screen.shown.borrow().halved, Halved::Both);
    assert!(b.half_frames_shown().1);
}

/// What moves: the commands paired with one of `prev` drawing the same
/// texture elsewhere (at the same place of the list, or one place off).
#[test]
fn moving_quads_pair_the_commands_by_texture() {
    let t: Vec<TextureRef> = (0..4).map(|i| texture(i + 1, true)).collect();
    let image = |k: usize, x: f32| quad(x, 4.0, 6.0, 5.0, 0xFFFF_FFFF, SCREEN, Some(&t[k]));
    let prev = DisplayList::from_cmds(&[
        solid(0.0, 0.0, SCREEN_W, SCREEN_H, 0x0000_00FF, SCREEN),
        image(0, 0.0),
        image(1, 10.0),
        image(2, 20.0),
    ]);
    // a new image before them, one moved by a pixel, one still, one by two
    let cur = DisplayList::from_cmds(&[
        solid(0.0, 0.0, SCREEN_W, SCREEN_H, 0x0000_10FF, SCREEN),
        image(3, 40.0),
        image(0, 1.0),
        image(1, 10.0),
        image(2, 22.0),
    ]);
    let mut out = vec![];
    let (dx, dy) = moving_quads(&prev, &cur, &mut out);
    assert_eq!(out, [false, false, true, false, true]);
    assert_eq!((dx, dy), (3.0, 0.0));
    // nothing moves between a list and itself
    assert_eq!(moving_quads(&cur, &cur, &mut out), (0.0, 0.0));
    assert!(!out.contains(&true));
}

/// The rung named by `BENCH_RUNG` (`native`, `nearest`, `columns`; the
/// 960x540 frames otherwise).
fn bench_rung() -> Option<Rung> {
    match std::env::var("BENCH_RUNG").as_deref() {
        Ok("native") => Some(Rung::Native),
        Ok("nearest") => Some(Rung::Nearest),
        Ok("columns") => Some(Rung::Axis),
        _ => None,
    }
}

/// The motion frames of carbon-batocera's sliding carousel at the ladder's
/// rung `BENCH_RUNG` (insn guard keys `motion/batocera native`,
/// `motion/batocera nearest`, `motion/batocera columns`: native, Q2, Q1;
/// `half/batocera slide` is the 960x540 frames).
#[test]
#[ignore = "benchmark"]
fn bench_motion_batocera_slide() {
    let textures = BatoceraTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| batocera_carousel(&textures, cam))
        .collect();
    bench_slide(&lists, false, true, bench_rung());
}

/// art-book-next's sliding carousel at the rung `BENCH_RUNG` (insn guard
/// keys `motion/art-book native`, `motion/art-book nearest`,
/// `motion/art-book columns`).
#[test]
#[ignore = "benchmark"]
fn bench_motion_art_book_slide() {
    let strips: [TextureRef; 7] = std::array::from_fn(|i| {
        random_texture(0xA27B_0000 + u32::try_from(i).unwrap(), (454, 1080), true)
    });
    let lists: Vec<DisplayList> = std::iter::once(0)
        .chain(ART_BOOK_CAMS)
        .map(|cam| art_book_carousel(&strips, cam))
        .collect();
    bench_slide(&lists, false, true, bench_rung());
}

/// carbon's sliding carousel (ES's rendering, whole pixels) at the rung
/// `BENCH_RUNG` (insn guard key `motion/carbon columns`: Q1, its images
/// on the 2x1 box filter; `half/carbon slide` is the 960x540 frames).
#[test]
#[ignore = "benchmark"]
fn bench_motion_carbon_slide() {
    let textures = CarbonTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| carbon_carousel(&textures, cam))
        .collect();
    bench_slide(&lists, false, true, bench_rung());
}

/// carbon's sliding carousel at Q1 (halved along the columns): its carbon
/// fiber and controller overlays, two texels per pixel across and one
/// down, take the 2x1 box filter, moving or not.
#[test]
fn a_carbon_carousel_halved_along_the_columns_takes_the_2x1_box_filter() {
    let (w, h) = (1920, 1080);
    let textures = CarbonTextures::new();
    let screen = Screen::new(true, true);
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(w, h, Box::new(screen.clone()))
    };
    // (one band: each quad counted once)
    backend.test_bands = Some((h, u64::MAX));
    backend.motion.quality.ladder.force(Some(Rung::Axis));
    let mut prev = carbon_carousel(&textures, 3000);
    backend.render_list(&prev, &DisplayList::new(), true);
    let before = super::super::box_filter::taken();
    let mut images = 0;
    for cam in CARBON_CAMS {
        let list = carbon_carousel(&textures, cam);
        images += list
            .iter()
            .filter(|(cmd, _)| {
                cmd.texture.as_ref().is_some_and(|t| {
                    Rc::ptr_eq(t, &textures.fiber) || Rc::ptr_eq(t, &textures.controller)
                }) && !cmd.bounds.intersect(&cmd.clip).is_empty()
            })
            .count();
        backend.render_list(&list, &prev, true);
        prev = list;
    }
    assert_eq!(backend.half_frames_shown(), (8, true));
    let shown = screen.shown.borrow();
    assert_eq!(
        (shown.halved, shown.half_size),
        (Halved::Columns, (w / 2, h))
    );
    assert!(images >= 3 * CARBON_CAMS.len(), "{images} images");
    let taken = super::super::box_filter::taken() - before;
    assert_eq!(taken as usize, images, "quads box-filtered");
}

/// The 2x1 box filter of carbon's sliding carousel halved along the
/// columns is the bilinear filter to within three steps per channel (the
/// columns' weights near 128 taken as 128, the rows' exact).
#[test]
fn a_carbon_carousel_halved_along_the_columns_is_the_bilinear_filter_to_three_steps() {
    use super::super::{Columns, Target, draw, draw_quads, prepare};
    let (w, h) = (960, 1080);
    let textures = CarbonTextures::new();
    let screen = Rect::new(0, 0, w, h);
    let mut cols = Columns::default();
    let mut halved = DisplayList::new();
    let (mut differ, mut pixels, mut worst) = (0, 0, 0);
    let before = super::super::box_filter::taken();
    BUILT_MIPS_ONLY.set(true);
    for cam in CARBON_CAMS {
        halve(
            &carbon_carousel(&textures, cam),
            &mut halved,
            None,
            Halved::Columns,
        );
        let mut got = vec![0xFF00_0000; 960 * 1080];
        let mut bilinear = got.clone();
        for (cmd, verts) in halved.iter() {
            let clip = cmd.clip.intersect(&screen);
            if clip.is_empty() || cmd.bounds.intersect(&clip).is_empty() {
                continue;
            }
            prepare(cmd, verts, clip);
            let mut t = Target::new(&mut got, w);
            t.motion.columns = true;
            draw(&mut t, clip, cmd, verts, &mut cols);
            draw_quads(&mut Target::new(&mut bilinear, w), clip, cmd, verts, None);
        }
        pixels += got.len();
        for (&g, &b) in got.iter().zip(&bilinear) {
            differ += u32::from(g != b);
            for (g, b) in g.to_le_bytes().into_iter().zip(b.to_le_bytes()) {
                worst = worst.max(g.abs_diff(b));
            }
        }
    }
    BUILT_MIPS_ONLY.set(false);
    eprintln!("{differ} of {pixels} pixels differ, by at most {worst}");
    assert!(super::super::box_filter::taken() > before);
    assert!(worst <= 3, "the largest difference: {worst}");
}

/// A 1080p surface with the menu core's sprite layer (ABI 1.6), taking
/// every source and every frame's sprites.
struct SpriteLayer;

impl Surface for SpriteLayer {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}

    fn sprite_window(&mut self) -> Option<crate::app::mister::compositor::SpriteWindow> {
        Some(crate::app::mister::compositor::SpriteWindow {
            x: 0,
            y: 0,
            scale: 1,
            out_w: 1920,
            out_h: 1080,
        })
    }

    fn upload_sprite_source(&mut self, _: &super::super::sprite::SpriteSource) -> bool {
        true
    }

    fn sprite_source_held(&mut self, _: u64) -> bool {
        true
    }

    fn show_sprites(&mut self, _: &[(u64, crate::app::mister::compositor::abi::Sprite)]) -> bool {
        true
    }
}

/// A frame's list, its sprite candidates and their sources.
type SpriteScene = (
    DisplayList,
    Vec<crate::core::renderer::sprites::Candidate>,
    DisplayList,
);

/// A frame of [`carbon_carousel`] at `cam` over a camera page (the
/// extras, its first eight commands, in the page), with the logos as
/// sprite candidates (their sources the logo at its size and opacity 255,
/// their keys their systems'): the list, the candidates, their sources.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn carbon_sprite_frame(t: &CarbonTextures, cam: i16) -> SpriteScene {
    let mut list = carbon_carousel(t, cam);
    list.drop_head(8);
    let band = Rect::new(0, 414, 1920, 251);
    let mut cands = Vec::new();
    let mut sources = Vec::new();
    for k in 1..6 {
        let cmd = &list.cmds()[k];
        let v = list.verts(cmd);
        let tex = cmd.texture.clone().expect("a logo");
        let (tw, th) = (tex.width(), tex.height());
        // (the system's: the carousel's entry)
        let key = (i32::from(cam) / 1000 - 3 + k as i32) as u64;
        cands.push(crate::core::renderer::sprites::Candidate {
            spec: crate::core::renderer::SpriteSpec {
                key,
                x: v[0].pos.x,
                y: v[0].pos.y,
                scale: (v[2].pos.x - v[0].pos.x) / tw as f32,
                opacity: (v[0].col & 0xFF) as u8,
                width: tw as i32,
                height: th as i32,
            },
            start: k,
            end: k + 1,
            source: sources.len()..sources.len() + 1,
            clip: band,
        });
        sources.push(es_image(
            &tex,
            [0.0, 0.0, tw as f32, th as f32],
            [1.0, 1.0],
            0xFFFF_FFFF,
            Rect::new(0, 0, tw as i32, th as i32),
        ));
    }
    (list, cands, DisplayList::from_cmds(&sources))
}

/// carbon's sliding carousel ([`CARBON_CAMS`]) drawn as frames over a
/// camera page at 1080p (the extras in the page, out of the frame), its
/// logos at `0x80` shown by the menu core's sprite layer over the band
/// (drawn into their sources, cut around them), the two nearest the
/// centre (fading) drawn; `BENCH_SPRITES=0`: no sprite layer, every logo
/// drawn (the frames over a page before the sprites). For instruction
/// counts under qemu (`tools/guard/guard.py insn`, keys `sprites/carbon
/// slide` and `sprites/carbon slide, none`): `BENCH_N=<frames>` after a
/// pass that makes the sources.
#[test]
#[ignore = "benchmark"]
fn bench_sprites_carbon_slide() {
    let n: u32 = std::env::var("BENCH_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8);
    let sprites = std::env::var("BENCH_SPRITES").map_or(true, |v| v != "0");
    let textures = CarbonTextures::new();
    let frames: Vec<_> = CARBON_CAMS
        .iter()
        .map(|&cam| carbon_sprite_frame(&textures, cam))
        .collect();
    let surface: Box<dyn Surface> = if sprites {
        Box::new(SpriteLayer)
    } else {
        Box::new(Discard)
    };
    let mut backend = {
        let _lock = crate::core::test_lock::lock();
        SoftwareBackend::new(1920, 1080, surface)
    };
    backend.test_bands = Some((band_rows(1920), u64::MAX));
    // (frames over a page: drawn keeping their alpha, at the full size)
    backend.pages.active = true;
    let mut prev = DisplayList::new();
    let mut before = frames.len() - 1;
    let mut draw = |backend: &mut SoftwareBackend, k: usize, prev: &mut DisplayList| {
        let (list, cands, sources) = &frames[k];
        let keys: Vec<_> = frames[before]
            .1
            .iter()
            .map(|c| (c.spec.key, c.source.clone()))
            .collect();
        let f = crate::core::renderer::SpriteFrame {
            cands,
            sources,
            prev_sources: &frames[before].2,
            prev: &keys,
            dropped: 0,
        };
        let mut list = list.copy();
        backend.sprite_frame(&mut list, Some(&f), true);
        backend.render_list(&list, prev, true);
        *prev = list;
        before = k;
    };
    // a pass that makes the sources (one a frame, once their bakes held)
    for k in (0..frames.len()).cycle().take(3 * frames.len()) {
        draw(&mut backend, k, &mut prev);
    }
    let start = std::time::Instant::now();
    for k in (0..frames.len())
        .cycle()
        .take(usize::try_from(n).unwrap_or(0))
    {
        draw(&mut backend, k, &mut prev);
    }
    if n > 0 {
        assert_eq!(backend.sprites.active, sprites);
        println!(
            "frame over a page ({}): {:.2} ms",
            if sprites { "sprites" } else { "no sprite" },
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
        );
    }
}

/// Batocera's UI shrunk inside the Sinden border (the renderer's screen
/// margin), on a surface that shows the border: the frames recorded with
/// their layout ([`crate::core::renderer::margin::record_with_border`]),
/// the half-size frames are drawn from the layout and are, bit for bit,
/// the half-size frames of the same slide without a margin or a border
/// (halved both ways, or along the motion's axis), the surface told to
/// scale them into the margin's inside with the border around it; the
/// full-size frame that ends the motion is the frame inside the margin,
/// as before.
#[test]
#[allow(clippy::cast_precision_loss)]
fn half_size_frames_inside_a_margin_are_the_frames_without_one() {
    use crate::core::renderer::margin::record_with_border;
    let _lock = crate::core::test_lock::lock();
    for rung in [None, Some(Rung::Axis)] {
        for t in [4, 5, 7] {
            let plain_screen = Screen::new(true, true);
            let screen = Screen::new(true, true).with_border();
            let (mut plain_b, mut b) = (backend(&plain_screen), backend(&screen));
            plain_b.motion.quality.ladder.force(rung);
            b.motion.quality.ladder.force(rung);
            let (mut plain_prev, mut prev) = (DisplayList::new(), DisplayList::new());
            let mut halves = 0;
            for i in 0..10 {
                let plain = slide(-40.0 + 6.0 * i as f32);
                let list = record_with_border(&plain, W, H, t);
                assert!(list.layout().is_some());
                plain_b.render_list(&plain, &plain_prev, false);
                b.render_list(&list, &prev, false);
                (plain_prev, prev) = (plain, list);
                let (p, s) = (plain_screen.shown.borrow(), screen.shown.borrow());
                let at = format!("{rung:?}, border {t}, frame {i}");
                // (the motion's rule measures the changes on the screen:
                // inside the margin, against its inside)
                if !s.half_on_display || !p.half_on_display {
                    continue;
                }
                halves += 1;
                assert_eq!((s.half_size, s.halved), (p.half_size, p.halved), "{at}");
                assert_eq!(s.window, Some(Rect::new(t, t, W - 2 * t, H - 2 * t)));
                assert_eq!(s.border.map(|b| (b.left, b.bottom)), Some((t, t)));
                assert!(s.half == p.half, "{at}");
            }
            assert!(halves >= 5, "border {t}: {halves} half-size frames");
            if rung.is_some() {
                assert_eq!(screen.shown.borrow().halved, Halved::Columns);
            }
            // the slide stops: calm frames, then the frame inside the
            // margin at the full size
            let still = || record_with_border(&slide(0.0), W, H, t);
            for _ in 0..=CALM {
                let list = still();
                b.render_list(&list, &prev, false);
                prev = list;
            }
            assert!(!b.half_frames_shown().1);
            let want = crate::core::renderer::software::rasterize(&still(), W, H);
            assert!(
                b.frame() == want.as_slice(),
                "border {t}: the full-size frame"
            );
            assert!(screen.shown.borrow().full == want, "border {t}: presented");
        }
    }
}

/// Without a surface that shows the border, or with a margin that is not
/// the border's inside, the half-size frames are drawn from the frame's
/// list as before (the layout ignored).
#[test]
#[allow(clippy::cast_precision_loss)]
fn a_layout_the_surface_cannot_show_is_left_aside() {
    use crate::core::renderer::margin::record_with_border;
    let _lock = crate::core::test_lock::lock();
    // no border on the surface: the whole screen halved
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..6 {
        let list = record_with_border(&slide(-30.0 + 8.0 * i as f32), W, H, 5);
        b.render_list(&list, &prev, false);
        prev = list;
    }
    {
        let s = screen.shown.borrow();
        assert!(s.halves > 0);
        assert_eq!(
            (s.half_size, s.border, s.window),
            ((W / 2, H / 2), None, None)
        );
    }
    // a margin narrower than the border: the screen inside the border
    let screen = Screen::new(true, true).with_border();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..6 {
        let mut list = record_with_border(&slide(-30.0 + 8.0 * i as f32), W, H, 5);
        list.frame_border = list.frame_border.map(|f| FrameBorder {
            left: 7,
            top: 7,
            right: 7,
            bottom: 7,
            ..f
        });
        b.render_list(&list, &prev, false);
        prev = list;
    }
    let s = screen.shown.borrow();
    assert!(s.halves > 0);
    assert_eq!(s.window, None);
    assert_eq!(s.half_size, ((W - 14) / 2, (H - 14) / 2));
}

/// [`bench_half_carbon_slide`] inside the screen margin of a 26-pixel
/// Sinden border (the `medium` size at 1920x1080), on a surface that
/// shows the border: the frames recorded through the renderer with their
/// layout ([`crate::core::renderer::margin::record_with_border`]), the
/// half-size frames drawn from it. For instruction counts under qemu
/// (`tools/guard/guard.py insn`, key `half/carbon slide, margin`):
/// `BENCH_N=<frames>` (see [`bench_slide`]).
#[test]
#[ignore = "benchmark"]
fn bench_half_carbon_slide_margin() {
    let _lock = crate::core::test_lock::lock();
    let textures = CarbonTextures::new();
    let lists: Vec<DisplayList> = std::iter::once(3000)
        .chain(CARBON_CAMS)
        .map(|cam| {
            crate::core::renderer::margin::record_with_border(
                &carbon_carousel(&textures, cam),
                1920,
                1080,
                26,
            )
        })
        .collect();
    bench_slide(&lists, true, false, None);
}
