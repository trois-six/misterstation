//! Frames over the page of their camera group against the software frames
//! of the same scene: the frames without a page bit for bit, the frames
//! over it composed by the core's formula within RGB565's step, the page
//! itself, the switches, the fallbacks.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::manual_assert_eq
)] // (the test scenes' small screen coordinates; lists without `Debug`)

use std::cell::RefCell;
use std::rc::Rc;

use super::super::{SoftwareBackend, Surface};
use super::*;
use crate::app::mister::compositor::abi;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{
    self, FrameBorder, Geometry, PageSpec, Texture, TextureRef, TextureType, Vertex,
};

thread_local! {
    /// The scene's [`PageSpec::left_ms`].
    static LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(60_000) };
    /// A still frame opens a group for the page of the move to the next
    /// system ([`PageSpec::ahead`]).
    static AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const W: i32 = 96;
const H: i32 = 64;
const WF: f32 = 96.0;

/// What the surface was given.
#[derive(Default)]
struct Shown {
    /// The full-size frame (the presented rectangles copied).
    frame: Vec<u32>,
    /// Pixels presented by the last frame.
    presented: u64,
    /// Half-size frames presented.
    halves: u32,
    /// The page shown and its uploads: `(id, width, height, pixels)`.
    page: Option<(u64, u32, u32, Vec<u16>)>,
    /// An upload not done yet, and the frames it still takes.
    pending: Option<(PageImage, u32)>,
    uploads: u32,
    /// This frame's page and offset.
    placement: Option<(u64, i32, i32)>,
    /// A page drawn ahead: `(id, width, height, pixels, next row)`.
    writing: Option<(u64, u32, u32, Vec<u16>, u32)>,
    /// Rows of pages drawn ahead written, and pages drawn ahead dropped.
    rows: u32,
    drops: u32,
}

/// A surface with a page layer (`layer`) whose uploads take `delay`
/// frames; it shows half-size frames when `half`.
#[derive(Clone)]
struct Screen {
    shown: Rc<RefCell<Shown>>,
    layer: bool,
    delay: u32,
    half: bool,
}

impl Screen {
    fn new(layer: bool, delay: u32) -> Self {
        Self {
            shown: Rc::default(),
            layer,
            delay,
            half: false,
        }
    }
}

impl Surface for Screen {
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
        self.present_rects(frame, width, height, &[dirty], dirty);
    }

    fn present_rects(&mut self, frame: &[u32], width: i32, _: i32, rects: &[Rect], _: Rect) {
        let mut s = self.shown.borrow_mut();
        s.frame.resize(frame.len(), 0);
        for r in rects {
            s.presented += (r.w * r.h) as u64;
            for y in r.y..r.y + r.h {
                let a = (y * width + r.x) as usize;
                let b = a + r.w as usize;
                s.frame[a..b].copy_from_slice(&frame[a..b]);
            }
        }
    }

    fn half_frames(&self) -> bool {
        self.half
    }

    fn present_half(
        &mut self,
        _: &[u32],
        _: i32,
        _: i32,
        _: &[Rect],
        _: Option<FrameBorder>,
    ) -> bool {
        self.shown.borrow_mut().halves += 1;
        true
    }

    fn page_layer(&self) -> bool {
        // (once a frame: the upload's clock)
        let mut s = self.shown.borrow_mut();
        if let Some((_, left)) = &mut s.pending {
            if *left == 0 {
                let (img, _) = s.pending.take().unwrap();
                s.page = Some((img.id, img.width, img.height, img.pixels));
            } else {
                *left -= 1;
            }
        }
        self.layer
    }

    fn page_free(&mut self) -> bool {
        self.shown.borrow().pending.is_none()
    }

    fn upload_page(&mut self, page: PageImage) -> bool {
        let mut s = self.shown.borrow_mut();
        s.uploads += 1;
        s.page = None;
        s.pending = Some((page, self.delay));
        true
    }

    fn show_page(&mut self, id: u64, x: i32, y: i32) -> bool {
        let mut s = self.shown.borrow_mut();
        if s.page.as_ref().is_some_and(|p| p.0 == id) {
            s.placement = Some((id, x, y));
            true
        } else {
            false
        }
    }

    fn page_slots(&mut self) -> usize {
        1
    }

    fn page_held(&mut self, id: u64) -> bool {
        let s = self.shown.borrow();
        s.page.as_ref().is_some_and(|p| p.0 == id)
            || s.pending.as_ref().is_some_and(|p| p.0.id == id)
            || s.writing.as_ref().is_some_and(|w| w.0 == id)
    }

    fn write_page_rows(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        top: u32,
        rows: &[u16],
    ) -> bool {
        let mut s = self.shown.borrow_mut();
        if top == 0 {
            if s.pending.is_some() || s.writing.is_some() {
                return false;
            }
            s.page = None;
            s.writing = Some((id, width, height, vec![0; (width * height) as usize], 0));
        }
        let Some(w) = &mut s.writing else {
            return false;
        };
        let start = (top * width) as usize;
        if w.0 != id || w.4 != top || start + rows.len() > w.3.len() {
            return false;
        }
        w.3[start..start + rows.len()].copy_from_slice(rows);
        w.4 += rows.len() as u32 / width;
        let n = rows.len() as u32 / width;
        if w.4 == height {
            let (id, width, height, pixels, _) = s.writing.take().unwrap();
            s.page = Some((id, width, height, pixels));
        }
        s.rows += n;
        true
    }

    fn drop_page(&mut self, id: u64) {
        let mut s = self.shown.borrow_mut();
        if s.writing.as_ref().is_some_and(|w| w.0 == id) {
            s.writing = None;
            s.drops += 1;
        }
        if s.page.as_ref().is_some_and(|p| p.0 == id) {
            s.page = None;
        }
    }
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// A `w` x `h` RGBA texture of random texels, opaque or of random alphas.
fn texture(rng: &mut Rng, w: u32, h: u32, opaque: bool) -> TextureRef {
    let mut bytes = Vec::new();
    for _ in 0..w * h {
        let [r, g, b, a] = rng.next().to_le_bytes();
        bytes.extend_from_slice(&[r, g, b, if opaque { 255 } else { a }]);
    }
    Texture::new(TextureType::Rgba, false, false, w, h, Some(&bytes))
}

/// The scene's textures: three systems' backgrounds, a translucent image,
/// a logo.
struct Scene {
    backgrounds: Vec<TextureRef>,
    image: TextureRef,
    logo: TextureRef,
}

impl Scene {
    fn new() -> Self {
        let mut rng = Rng(0x2545_F491);
        Self {
            backgrounds: (0..3).map(|_| texture(&mut rng, 48, 32, true)).collect(),
            image: texture(&mut rng, 40, 30, false),
            logo: texture(&mut rng, 25, 10, false),
        }
    }
}

/// A textured quad `w` x `h` at the matrix's origin (ES's vertex order).
fn quad(tex: &TextureRef, w: f32, h: f32, col: u32) {
    renderer::bind_texture(Some(tex));
    let v = |x, y, u, t| Vertex::new(Vec2::new(x, y), Vec2::new(u, t), col);
    renderer::draw_triangle_strips(&[
        v(0.0, 0.0, 0.0, 0.0),
        v(0.0, h, 0.0, 1.0),
        v(w, 0.0, 1.0, 0.0),
        v(w, h, 1.0, 1.0),
    ]);
    renderer::bind_texture(None);
}

fn translated(x: f32, y: f32) {
    renderer::set_matrix(&Transform::from_translation(Vec3::new(x, y, 0.0)));
}

/// A carousel frame on a camera at `cam` (`render_extras`' layout): the
/// systems' extras (a camera group when `moving`), then the UI (a logo
/// moving with the camera, a translucent bar, an opaque box) unless
/// `bare`. `over`: the UI's blend factors.
fn frame(s: &Scene, cam: f32, moving: bool, bare: bool, over: (renderer::Blend, renderer::Blend)) {
    renderer::allow_background_layer(true);
    renderer::push_clip_rect(Vec2i::new(0, 0), Vec2i::new(W, H));
    let first = crate::core::math::floor(cam);
    #[allow(clippy::cast_possible_truncation)]
    let p = first as i32;
    let ahead = !moving && AHEAD.get();
    if moving || ahead {
        renderer::begin_page_group(PageSpec {
            key: u64::from(p.unsigned_abs()),
            layout: renderer::PageLayout::Wide,
            left_ms: if ahead { 0 } else { LEFT.get() },
            ahead,
            camera: Vec2::new((cam - first) * WF, 0.0),
        });
    }
    for i in p - 1..=p + 2 {
        let tx = (i as f32 - cam) * WF;
        #[allow(clippy::cast_possible_truncation)]
        renderer::push_clip_rect_at(
            Vec2i::new(tx as i32, 0),
            Vec2i::new(W, H),
            Vec2::new(tx, 0.0),
            Vec2i::new(W, H),
        );
        translated(tx, 0.0);
        quad(
            &s.backgrounds[i.rem_euclid(3) as usize],
            WF,
            64.0,
            0xFFFF_FFFF,
        );
        translated(tx + 10.3, 5.7);
        quad(&s.image, 40.0, 30.0, 0xFFFF_FFC0);
        translated(tx, 0.0);
        renderer::draw_rect(60.0, 40.0, 30.0, 20.0, 0x3080_C080, 0x3080_C080);
        renderer::pop_clip_rect();
    }
    if moving || ahead {
        renderer::end_page_group();
    }
    renderer::pop_clip_rect();
    if !bare {
        translated(20.0 - (cam - 2.0) * 7.0, 20.0);
        quad(&s.logo, 50.0, 20.0, 0xFFFF_FFFF);
        renderer::set_matrix(&Transform::IDENTITY);
        renderer::draw_rect_ex(
            0.0,
            54.0,
            96.0,
            10.0,
            0x0000_00C0,
            0x0000_00C0,
            false,
            over.0,
            over.1,
        );
        renderer::draw_rect(4.0, 57.0, 20.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
    }
    renderer::swap_buffers();
}

const OVER: (renderer::Blend, renderer::Blend) =
    (renderer::Blend::SrcAlpha, renderer::Blend::OneMinusSrcAlpha);

/// What a frame put on the screen: the frame, or the frame composed over
/// the page (the core's formula); and whether a page was under it.
fn screen_of(shown: &RefCell<Shown>) -> (Vec<u32>, bool) {
    let mut s = shown.borrow_mut();
    let Some((id, x, y)) = s.placement.take() else {
        return (s.frame.clone(), false);
    };
    let (pid, pw, _, px) = s.page.as_ref().unwrap();
    assert_eq!(*pid, id);
    let pw = *pw as usize;
    let mut out = s.frame.clone();
    for (i, o) in out.iter_mut().enumerate() {
        let (sx, sy) = (i % W as usize, i / W as usize);
        let page = decode565(px[(sy + y as usize) * pw + sx + x as usize]);
        let (ui, bg) = (o.to_le_bytes(), page.to_le_bytes());
        let c = |k: usize| abi::blend(ui[k], bg[k], ui[3], 255, true);
        *o = u32::from_le_bytes([c(0), c(1), c(2), 255]);
    }
    (out, true)
}

struct Run {
    screens: Vec<(Vec<u32>, bool)>,
    shown: Rc<RefCell<Shown>>,
}

/// The frames of `cams` (`(camera, moving)`) on `screen`.
fn run(
    screen: &Screen,
    scene: &Scene,
    cams: &[(f32, bool)],
    over: (renderer::Blend, renderer::Blend),
) -> Run {
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    let mut screens = Vec::new();
    for &(cam, moving) in cams {
        frame(scene, cam, moving, false, over);
        screens.push(screen_of(&screen.shown));
    }
    drop(renderer::deinit());
    Run {
        screens,
        shown: screen.shown.clone(),
    }
}

/// A slide from system 2 to 3: still, moving on whole camera pixels, still.
fn slide() -> Vec<(f32, bool)> {
    let mut cams = vec![(2.0, false), (2.0, false)];
    for k in [3, 9, 17, 30, 44, 58, 70, 81, 88, 93, 95] {
        cams.push((2.0 + k as f32 / WF, true));
    }
    cams.extend([(3.0, false), (3.0, false)]);
    cams
}

fn reference(scene: &Scene, cams: &[(f32, bool)]) -> Vec<Vec<u32>> {
    run(&Screen::new(false, 0), scene, cams, OVER)
        .screens
        .into_iter()
        .map(|(f, paged)| {
            assert!(!paged);
            f
        })
        .collect()
}

/// The largest difference per channel (red, green, blue) and the mean
/// signed difference over every channel.
fn diff(a: &[u32], b: &[u32]) -> ([i32; 3], f64) {
    let mut worst = [0; 3];
    let mut sum = 0i64;
    for (p, q) in a.iter().zip(b) {
        for (k, shift) in [16, 8, 0].into_iter().enumerate() {
            let d = ((p >> shift) & 0xFF) as i32 - ((q >> shift) & 0xFF) as i32;
            worst[k] = worst[k].max(d.abs());
            sum += i64::from(d);
        }
    }
    (worst, sum as f64 / (a.len() * 3) as f64)
}

#[test]
fn frames_over_the_page_compose_to_the_software_frames() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let cams = slide();
    let want = reference(&scene, &cams);
    let got = run(&Screen::new(true, 0), &scene, &cams, OVER);
    let paged: Vec<bool> = got.screens.iter().map(|s| s.1).collect();
    // the page is made on the second moving frame (its content held),
    // shown from the third, until the motion stops
    let mut expect = vec![false; cams.len()];
    for e in &mut expect[4..13] {
        *e = true;
    }
    assert_eq!(paged, expect);
    assert_eq!(got.shown.borrow().uploads, 1);
    for (i, ((frame, paged), want)) in got.screens.iter().zip(&want).enumerate() {
        if *paged {
            // RGB565's step (8.2 levels of red and blue, 4 of green,
            // dithered) and the core's blend (3 levels)
            let (worst, mean) = diff(frame, want);
            assert!(
                worst[0] <= 11 && worst[1] <= 7 && worst[2] <= 11,
                "frame {i}: {worst:?}"
            );
            assert!(mean.abs() < 1.5, "frame {i}: mean {mean}");
        } else {
            assert!(frame == want, "frame {i} differs");
        }
    }
}

#[test]
fn frames_without_a_page_are_the_software_frames_bit_for_bit() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    // fractional cameras too
    let mut cams = slide();
    cams.insert(5, (2.317, true));
    cams.insert(9, (2.6666, true));
    let want = reference(&scene, &cams);
    // an upload that never ends: every frame drawn in software
    let got = run(&Screen::new(true, 1000), &scene, &cams, OVER);
    for (i, ((frame, paged), want)) in got.screens.iter().zip(&want).enumerate() {
        assert!(!paged);
        assert!(frame == want, "frame {i} differs");
    }
    // without a page layer: nothing made, nothing recorded twice
    let got = run(&Screen::new(false, 0), &scene, &cams, OVER);
    assert_eq!(got.shown.borrow().uploads, 0);
}

#[test]
fn the_page_holds_the_two_still_screens_in_rgb565() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let got = run(&Screen::new(true, 0), &scene, &slide(), OVER);
    let (_, pw, ph, page) = got.shown.borrow().page.clone().unwrap();
    assert_eq!((pw, ph), (192, 64));
    // the systems' extras at rest, without the UI
    let screen = Screen::new(false, 0);
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    let mut rest = Vec::new();
    for cam in [2.0, 3.0] {
        frame(&scene, cam, false, true, OVER);
        rest.push(screen.shown.borrow().frame.clone());
    }
    drop(renderer::deinit());
    for y in 0..H {
        for x in 0..2 * W {
            let (slot, sx) = ((x / W) as usize, x % W);
            let want = rest[slot][(y * W + sx) as usize];
            let got = page[(y * 2 * W + x) as usize];
            assert_eq!(got, rgb565(want, x, y), "page pixel {x}, {y}");
        }
    }
}

#[test]
fn a_frame_over_the_page_repaints_what_moves_over_it() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let got = run(&Screen::new(true, 0), &scene, &slide(), OVER);
    // (`presented` counts the last frame's; the run's frames are summed)
    drop(got);
    let screen = Screen::new(true, 0);
    let cams = slide();
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    let mut presented = Vec::new();
    for &(cam, moving) in &cams {
        screen.shown.borrow_mut().presented = 0;
        frame(&scene, cam, moving, false, OVER);
        presented.push(screen.shown.borrow().presented);
        screen.shown.borrow_mut().placement = None;
    }
    drop(renderer::deinit());
    let all = (W * H) as u64;
    // the switch to the page repaints the whole screen, the frames over it
    // the logo's rows only; leaving it, the whole screen again
    assert_eq!(presented[4], all);
    for p in &presented[5..13] {
        assert!(*p < all / 3, "{presented:?}");
    }
    assert_eq!(presented[13], all);
}

#[test]
fn half_size_frames_are_the_fallback_not_the_frames_over_a_page() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let cams = slide();
    // the page ready after 4 frames: half-size frames meanwhile
    let mut screen = Screen::new(true, 4);
    screen.half = true;
    let got = run(&screen, &scene, &cams, OVER);
    let paged = got.screens.iter().filter(|s| s.1).count();
    let halves = got.shown.borrow().halves;
    assert!(paged > 0 && halves > 0, "{paged} pages, {halves} halves");
    assert!(paged + halves as usize <= cams.len());
}

#[test]
fn a_capture_over_a_page_is_the_whole_frame() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let cams = slide();
    let want = reference(&scene, &cams[..7]);
    let screen = Screen::new(true, 0);
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    for &(cam, moving) in &cams[..7] {
        frame(&scene, cam, moving, false, OVER);
    }
    assert!(screen.shown.borrow().placement.is_some());
    let mut captured = Vec::new();
    assert!(renderer::capture_frame(&mut |f, _, _| captured = f.to_vec()));
    drop(renderer::deinit());
    assert!(captured == want[6]);
}

#[test]
fn a_blend_reading_the_destination_over_the_page_keeps_the_frames_in_software() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let blend = (
        renderer::Blend::OneMinusDstColor,
        renderer::Blend::OneMinusSrcAlpha,
    );
    let got = run(&Screen::new(true, 0), &scene, &slide(), blend);
    assert!(got.screens.iter().all(|s| !s.1));
    assert_eq!(got.shown.borrow().uploads, 0);
}

/// The slide's frames with a new translucent image in every system's
/// extras at every frame (a video's pictures, an image fading in), on
/// `screen`: what was shown, with the page under it.
fn changing(screen: &Screen) -> Vec<(Vec<u32>, bool)> {
    let mut scene = Scene::new();
    let mut rng = Rng(7);
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    let mut out = Vec::new();
    for &(cam, moving) in &slide() {
        scene.image = texture(&mut rng, 40, 30, false);
        frame(&scene, cam, moving, false, OVER);
        out.push(screen_of(&screen.shown));
    }
    drop(renderer::deinit());
    out
}

#[test]
fn a_group_whose_content_changes_keeps_a_page_of_what_holds() {
    let _lock = crate::core::test_lock::lock();
    let want = changing(&Screen::new(false, 0));
    let screen = Screen::new(true, 0);
    let got = changing(&screen);
    // the first system's background holds (the first commands of the
    // group): the page is made of it alone, the rest of the group drawn
    // over it
    assert_eq!(screen.shown.borrow().uploads, 1);
    assert!(got.iter().filter(|s| s.1).count() >= 8);
    for (i, ((frame, paged), (want, _))) in got.iter().zip(&want).enumerate() {
        if *paged {
            let (worst, _) = diff(frame, want);
            assert!(
                worst[0] <= 11 && worst[1] <= 7 && worst[2] <= 11,
                "frame {i}: {worst:?}"
            );
        } else {
            assert!(frame == want, "frame {i} differs");
        }
    }
}

#[test]
fn a_group_whose_first_command_changes_stays_in_software() {
    let _lock = crate::core::test_lock::lock();
    let mut scene = Scene::new();
    let mut rng = Rng(9);
    let screen = Screen::new(true, 0);
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    for &(cam, moving) in &slide() {
        // a new background every frame: nothing holds
        scene.backgrounds[2] = texture(&mut rng, 48, 32, true);
        frame(&scene, cam, moving, false, OVER);
        assert!(screen.shown.borrow_mut().placement.take().is_none());
    }
    drop(renderer::deinit());
    assert_eq!(screen.shown.borrow().uploads, 0);
}

#[test]
fn the_dither_stays_within_a_step_and_averages_to_the_color() {
    for c in (0..=255u32).step_by(5) {
        let p = 0xFF00_0000 | c << 16 | c << 8 | c;
        let mut sum = [0i64; 3];
        for y in 0..4 {
            for x in 0..4 {
                let d = decode565(rgb565(p, x, y));
                for (k, shift) in [16, 8, 0].into_iter().enumerate() {
                    let v = i64::from((d >> shift) & 0xFF);
                    let step = if k == 1 { 5 } else { 9 };
                    assert!((v - i64::from(c)).abs() < step, "{c}: {v}");
                    sum[k] += v;
                }
            }
        }
        for s in sum {
            assert!(
                (s as f64 / 16.0 - f64::from(c)).abs() <= 2.0,
                "{c}: {}",
                s / 16
            );
        }
    }
    // black and white stay
    assert_eq!(decode565(rgb565(0xFF00_0000, 3, 1)), 0xFF00_0000);
    assert_eq!(decode565(rgb565(0xFFFF_FFFF, 2, 2)), 0xFFFF_FFFF);
}

/// Frames over a page allocate nothing once warm (the recorder's lists,
/// the group's commands kept for a capture, the comparisons). The
/// `perf-stats` feature's allocator counts every thread's allocations:
/// run alone, as `cargo test --lib --features perf-stats -- --ignored
/// --exact core::renderer::software::page::tests::page_frames_allocate_nothing`.
#[cfg(feature = "perf-stats")]
#[test]
#[ignore = "process-wide counters: run alone"]
fn page_frames_allocate_nothing() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let screen = Screen::new(true, 0);
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
    let cam = |i: u32| 2.05 + (i % 40) as f32 * 0.0217;
    for i in 0..10 {
        frame(&scene, cam(i), true, false, OVER);
        screen.shown.borrow_mut().placement = None;
    }
    assert_eq!(screen.shown.borrow().uploads, 1);
    let before = crate::core::perf_stats::heap().0;
    for i in 10..40 {
        frame(&scene, cam(i), true, false, OVER);
        screen.shown.borrow_mut().placement = None;
    }
    assert_eq!(crate::core::perf_stats::heap().0, before);
    assert_eq!(screen.shown.borrow().uploads, 1);
    drop(renderer::deinit());
}

#[test]
fn no_page_is_made_for_a_motion_ending_before_it_would_show() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    // (a 192x64 page costs at least 0.7 ms before it shows)
    LEFT.set(1);
    let got = run(&Screen::new(true, 0), &scene, &slide(), OVER);
    LEFT.set(60_000);
    assert_eq!(got.shown.borrow().uploads, 0);
    assert!(got.screens.iter().all(|s| !s.1));
}

/// The renderer on `screen`.
fn start(screen: &Screen) {
    renderer::init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(SoftwareBackend::new(W, H, Box::new(screen.clone()))),
    );
}

/// Still frames at `cam`: with the group of the page drawn ahead when
/// `ahead`.
fn still(scene: &Scene, cam: f32, ahead: bool, n: usize) {
    AHEAD.set(ahead);
    for _ in 0..n {
        frame(scene, cam, false, false, OVER);
    }
    AHEAD.set(false);
}

#[test]
fn a_page_drawn_ahead_at_rest_shows_from_the_first_moving_frame() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let mut cams = vec![(2.0, false); 8];
    cams.extend(slide()[2..].iter().copied());
    let want = reference(&scene, &cams);
    // uploads that never end: the motion can only show the page drawn
    // ahead; 16 rows a frame
    AHEAD.set(true);
    STEP_ROWS.set(16);
    let got = run(&Screen::new(true, 1000), &scene, &cams, OVER);
    AHEAD.set(false);
    STEP_ROWS.set(0);
    let paged: Vec<bool> = got.screens.iter().map(|s| s.1).collect();
    let mut expect = vec![false; cams.len()];
    for e in &mut expect[8..19] {
        *e = true;
    }
    assert_eq!(paged, expect);
    let s = got.shown.borrow();
    assert_eq!(s.uploads, 0);
    // the page in 4 frames at rest (from the second, whose group held);
    // at rest again, the next system's page begins
    assert_eq!((s.rows, s.drops), (64 + 16, 0));
    for (i, ((frame, paged), want)) in got.screens.iter().zip(&want).enumerate() {
        if *paged {
            let (worst, mean) = diff(frame, want);
            assert!(
                worst[0] <= 11 && worst[1] <= 7 && worst[2] <= 11,
                "frame {i}: {worst:?}"
            );
            assert!(mean.abs() < 1.5, "frame {i}: mean {mean}");
        } else {
            // (the still frames drawing ahead: the software frames)
            assert!(frame == want, "frame {i} differs");
        }
    }
}

#[test]
fn a_page_drawn_ahead_is_the_page_a_motion_draws() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let made = run(&Screen::new(true, 0), &scene, &slide(), OVER);
    let (_, _, _, want) = made.shown.borrow().page.clone().unwrap();
    let screen = Screen::new(true, 0);
    start(&screen);
    STEP_ROWS.set(20);
    still(&scene, 2.0, true, 6);
    STEP_ROWS.set(0);
    drop(renderer::deinit());
    let (_, w, h, got) = screen.shown.borrow().page.clone().unwrap();
    assert_eq!((w, h), (192, 64));
    assert!(got == want);
}

#[test]
fn a_page_drawn_ahead_stops_with_the_rest_and_not_after_it_is_whole() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let screen = Screen::new(true, 0);
    start(&screen);
    STEP_ROWS.set(16);
    // two steps (the first two frames present the screen), then a frame
    // without the group (a menu, another view)
    still(&scene, 2.0, true, 4);
    assert_eq!(screen.shown.borrow().rows, 32);
    still(&scene, 2.0, false, 1);
    assert_eq!(screen.shown.borrow().drops, 1);
    assert!(screen.shown.borrow().writing.is_none());
    // at rest again: drawn from its first row
    still(&scene, 2.0, true, 6);
    assert_eq!(screen.shown.borrow().rows, 32 + 64);
    assert!(screen.shown.borrow().page.is_some());
    // whole: no more rows, no more frames asked for
    for _ in 0..5 {
        crate::core::frame_elision::clear_request();
        still(&scene, 2.0, true, 1);
        assert!(!crate::core::frame_elision::is_requested());
    }
    assert_eq!(screen.shown.borrow().rows, 32 + 64);
    STEP_ROWS.set(0);
    drop(renderer::deinit());
}

#[test]
fn pages_drawn_ahead_are_bounded_until_the_camera_moves() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let screen = Screen::new(true, 0);
    start(&screen);
    STEP_ROWS.set(16);
    // a page dropped again and again: four, then none
    for _ in 0..8 {
        still(&scene, 2.0, true, 2);
        still(&scene, 2.0, false, 1);
    }
    assert_eq!(screen.shown.borrow().drops, 4);
    // the camera moves over a page: drawn ahead again
    for &(cam, moving) in &slide() {
        frame(&scene, cam, moving, false, OVER);
        screen.shown.borrow_mut().placement = None;
    }
    still(&scene, 3.0, true, 2);
    still(&scene, 3.0, false, 1);
    assert_eq!(screen.shown.borrow().drops, 5);
    STEP_ROWS.set(0);
    drop(renderer::deinit());
}
