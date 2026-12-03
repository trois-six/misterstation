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
    self, FrameBorder, Geometry, Halved, PageSpec, Texture, TextureRef, TextureType, Vertex,
};

thread_local! {
    /// The scene's [`PageSpec::left_ms`].
    static LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(60_000) };
    /// A still frame opens a group for the page of the move to the next
    /// system ([`PageSpec::ahead`]).
    static AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A flat band of this colour (`0xRRGGBBAA`, 0: none) under the
    /// scene's logo, as a carousel's (ES's default `FFFFFFD8`).
    static BAND: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The logo's opacity (the carousel's, by its distance to the centre).
    static OPACITY: std::cell::Cell<u8> = const { std::cell::Cell::new(255) };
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
    page: Option<(u64, u32, u32, PagePixels)>,
    /// An upload not done yet, and the frames it still takes.
    pending: Option<(PageImage, u32)>,
    uploads: u32,
    /// This frame's page and offset (16.16).
    placement: Option<(u64, i32, i32)>,
    /// A page drawn ahead: `(id, width, height, pixels, next row)`.
    writing: Option<(u64, u32, u32, PagePixels, u32)>,
    /// Rows of pages drawn ahead written, and pages drawn ahead dropped.
    rows: u32,
    drops: u32,
    /// Sprite sources uploaded, frames that showed sprites, the first
    /// sprite of the last one.
    sources: u32,
    sprite_frames: u32,
    sprite: Option<abi::Sprite>,
    /// The sprites of the last frame that showed some, and the sources
    /// uploaded (their number, format, bytes, palette).
    sprites: Vec<(u64, abi::Sprite)>,
    bank: Vec<Uploaded>,
}

/// A sprite source the surface took.
struct Uploaded {
    id: u64,
    format: abi::SpriteFormat,
    bytes: Vec<u8>,
    palette: Option<Box<[u32; 256]>>,
}

/// A surface with a page layer (`layer`) whose uploads take `delay`
/// frames; it shows half-size frames when `half`; its pages in `format`
/// (RGB565 by default, XRGB8888 for the menu core of ABI 1.5).
#[derive(Clone)]
struct Screen {
    shown: Rc<RefCell<Shown>>,
    layer: bool,
    delay: u32,
    half: bool,
    /// A sprite layer (the menu core of ABI 1.6).
    sprites: bool,
    format: PageFormat,
}

impl Screen {
    fn new(layer: bool, delay: u32) -> Self {
        Self {
            shown: Rc::default(),
            layer,
            delay,
            half: false,
            sprites: false,
            format: PageFormat::Rgb565,
        }
    }

    /// [`Screen::new`] with the pages of the menu core of ABI 1.5.
    fn xrgb(layer: bool, delay: u32) -> Self {
        Self {
            format: PageFormat::Xrgb8888,
            ..Self::new(layer, delay)
        }
    }

    /// [`Screen::xrgb`] with the sprite layer of the menu core of ABI 1.6.
    fn sprites() -> Self {
        Self {
            sprites: true,
            ..Self::xrgb(true, 0)
        }
    }
}

/// An RGB565 page's pixels.
fn rgb565_of(p: &PagePixels) -> &[u16] {
    match p {
        PagePixels::Rgb565(p) => p,
        PagePixels::Xrgb8888(_) => panic!("an XRGB8888 page"),
    }
}

/// An XRGB8888 page's pixels.
fn xrgb_of(p: &PagePixels) -> &[u32] {
    match p {
        PagePixels::Xrgb8888(p) => p,
        PagePixels::Rgb565(_) => panic!("an RGB565 page"),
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
        _: Halved,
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

    fn page_format(&mut self) -> PageFormat {
        self.format
    }

    fn upload_page(&mut self, page: PageImage) -> bool {
        assert_eq!(page.pixels.rows().format(), self.format);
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
        rows: PageRows<'_>,
    ) -> bool {
        assert_eq!(rows.format(), self.format);
        let mut s = self.shown.borrow_mut();
        if top == 0 {
            if s.pending.is_some() || s.writing.is_some() {
                return false;
            }
            s.page = None;
            let n = (width * height) as usize;
            let pixels = match self.format {
                PageFormat::Rgb565 => PagePixels::Rgb565(vec![0; n]),
                PageFormat::Xrgb8888 => PagePixels::Xrgb8888(vec![0; n]),
            };
            s.writing = Some((id, width, height, pixels, 0));
        }
        let Some(w) = &mut s.writing else {
            return false;
        };
        let start = (top * width) as usize;
        if w.0 != id || w.4 != top || start + rows.len() > w.3.len() {
            return false;
        }
        match (&mut w.3, rows) {
            (PagePixels::Rgb565(p), PageRows::Rgb565(r)) => {
                p[start..start + r.len()].copy_from_slice(r);
            }
            (PagePixels::Xrgb8888(p), PageRows::Xrgb8888(r)) => {
                p[start..start + r.len()].copy_from_slice(r);
            }
            _ => return false,
        }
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

    fn sprite_window(&mut self) -> Option<crate::app::mister::compositor::SpriteWindow> {
        self.sprites
            .then_some(crate::app::mister::compositor::SpriteWindow {
                x: 0,
                y: 0,
                scale: 1,
                out_w: W as u32,
                out_h: H as u32,
            })
    }

    fn upload_sprite_source(
        &mut self,
        source: &crate::core::renderer::software::sprite::SpriteSource,
    ) -> bool {
        assert_eq!(source.bytes.len(), (source.stride * source.height) as usize);
        let mut s = self.shown.borrow_mut();
        s.sources += 1;
        s.bank.push(Uploaded {
            id: source.id,
            format: source.format,
            bytes: source.bytes.clone(),
            palette: source.palette.clone(),
        });
        true
    }

    fn sprite_source_held(&mut self, _: u64) -> bool {
        true
    }

    fn show_sprites(&mut self, sprites: &[(u64, abi::Sprite)]) -> bool {
        let mut s = self.shown.borrow_mut();
        s.sprite_frames += 1;
        s.sprite = sprites.first().map(|&(_, p)| p);
        // (no allocation once warm: the frames' allocations are counted)
        s.sprites.clear();
        s.sprites.extend_from_slice(sprites);
        true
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
        let band = BAND.get();
        if band != 0 {
            renderer::set_matrix(&Transform::IDENTITY);
            renderer::draw_rect(0.0, 16.0, WF, 30.0, band, band);
        }
        let x = 20.0 - (cam - 2.0) * 7.0;
        let opacity = OPACITY.get();
        translated(x, 20.0);
        // (a sprite candidate when the backend has a sprite layer: the
        // same commands in the frame)
        let sprite = renderer::sprites_wanted();
        if sprite {
            let spec = renderer::SpriteSpec {
                key: 1,
                x,
                y: 20.0,
                scale: 1.0,
                opacity,
                width: 50,
                height: 20,
            };
            renderer::begin_sprite(spec, || quad(&s.logo, 50.0, 20.0, 0xFFFF_FFFF));
        }
        quad(&s.logo, 50.0, 20.0, 0xFFFF_FF00 | u32::from(opacity));
        if sprite {
            renderer::end_sprite();
        }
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
    let (pid, pw, ph, px) = s.page.as_ref().unwrap();
    assert_eq!(*pid, id);
    let mut out = s.frame.clone();
    for (i, o) in out.iter_mut().enumerate() {
        let (sx, sy) = ((i % W as usize) as u32, (i / W as usize) as u32);
        let page = page_pixel(
            px,
            (*pw, *ph),
            (W as u32, H as u32),
            (x as u32, y as u32),
            (sx, sy),
        );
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
            let got = rgb565_of(&page)[(y * 2 * W + x) as usize];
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

/// The logo of the scene's frames over a page, shown by a sprite layer
/// (ABI 1.6): its source made once its commands held for two frames,
/// then the logo out of the frames over the page (transparent where it
/// was), placed where the frame drew it; a capture is the whole frame,
/// and the frames without a page (the still ones) are the software's, bit
/// for bit.
#[test]
fn the_logo_over_a_page_goes_to_the_sprite_layer() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let cams = slide();
    let want = reference(&scene, &cams);
    let screen = Screen::sprites();
    start(&screen);
    let mut sprite_frames = Vec::new();
    for (i, &(cam, moving)) in cams.iter().enumerate() {
        frame(&scene, cam, moving, false, OVER);
        let before = screen.shown.borrow().sprite_frames;
        let (got, paged) = screen_of(&screen.shown);
        let s = screen.shown.borrow();
        if s.sprite_frames > before || (i > 0 && s.sprite.is_some() && paged) {
            sprite_frames.push(i);
        }
        if !paged {
            assert!(got == want[i], "frame {i} without a page");
        }
        drop(s);
        if i == 6 {
            let mut captured = Vec::new();
            assert!(renderer::capture_frame(&mut |f, _, _| captured = f.to_vec()));
            assert!(captured == want[6], "a capture draws the logo back");
        }
    }
    drop(renderer::deinit());
    let s = screen.shown.borrow();
    assert_eq!(s.sources, 1, "one source, kept");
    assert!(
        s.sprite_frames >= 5,
        "{} frames with sprites",
        s.sprite_frames
    );
    // the last frame with a sprite: the logo at its place, 1:1
    let p = s.sprite.unwrap();
    let cam = cams[cams.len() - 3].0;
    let x = 20.0 - (cam - 2.0) * 7.0;
    assert_eq!(p.dst_x, (x - 0.5).ceil() as u32);
    assert_eq!(
        (p.dst_y, p.step_x, p.step_y, p.opacity),
        (20, 0x10000, 0x10000, 255)
    );
    assert!(p.bilinear && p.src_w <= 52 && p.dst_w <= 52);
}

/// A frame over a page with a sprite: the frame lacks the logo (its
/// pixels transparent there), the rest drawn as before.
#[test]
fn a_frame_with_a_sprite_leaves_the_logo_transparent() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let screen = Screen::sprites();
    start(&screen);
    let cam = |i: u32| 2.05 + i as f32 * 0.01;
    for i in 0..6 {
        frame(&scene, cam(i), true, false, OVER);
    }
    assert!(screen.shown.borrow().sprite_frames > 0);
    let s = screen.shown.borrow();
    let p = s.sprite.unwrap();
    // inside the logo's rectangle: nothing of the frame (the page and the
    // sprite show there)
    let at = |x: u32, y: u32| s.frame[(y * W as u32 + x) as usize];
    assert_eq!(at(p.dst_x + 10, 30) >> 24, 0);
    // the bar under it is still drawn in the frame
    assert_ne!(at(50, 58) >> 24, 0);
    drop(s);
    drop(renderer::deinit());
}

/// [`sprite_at`]'s answer.
type SpritePixel = ([u8; 4], u8, bool, Option<[u8; 4]>);

/// The core's pixel (R, G, B, A) of the sprite of `s` at output pixel
/// (`x`, `y`) (the model's sample of the source the surface took), with
/// its opacity, whether its source is premultiplied, and its palette's
/// entry 0 (R, G, B, A).
fn sprite_at(s: &Shown, x: u32, y: u32) -> Option<SpritePixel> {
    use crate::app::mister::compositor::abi::model;
    const SRC: u32 = 0x1000_0000;
    const PAL: u32 = 0x2000_0000;
    let &(id, sp) = s.sprites.iter().find(|(_, p)| {
        (p.dst_x..p.dst_x + p.dst_w).contains(&x) && (p.dst_y..p.dst_y + p.dst_h).contains(&y)
    })?;
    let up = s.bank.iter().find(|u| u.id == id)?;
    let rd = |a: u32| -> u8 {
        if a >= PAL {
            let i = (a - PAL) as usize;
            up.palette
                .as_ref()
                .map_or(0, |p| p[i / 4].to_le_bytes()[i % 4])
        } else {
            up.bytes.get((a - SRC) as usize).copied().unwrap_or(0)
        }
    };
    let cfg = model::Config {
        spr_pal: PAL,
        ..Default::default()
    };
    let mut at = sp;
    at.base += SRC;
    at.pal = 0;
    let px = model::sprite_pixel(&rd, &cfg, &at, x - sp.dst_x, y);
    let entry0 = up.palette.as_ref().map(|p| {
        let [b, g, r, a] = p[0].to_le_bytes();
        [r, g, b, a]
    });
    Some((
        px,
        sp.opacity,
        up.format == abi::SpriteFormat::PPal8,
        entry0,
    ))
}

/// What a frame put on the screen as the core composes it: the page, the
/// sprites of the frame (`sprites`: it showed some), the frame; whether a
/// page was under it; and for each pixel whether a sprite drew there
/// something else than its source's entry 0 (the layers under the
/// element: the element itself, sampled where the frame drew it
/// otherwise).
fn composed(shown: &RefCell<Shown>, sprites: bool) -> (Vec<u32>, bool, Vec<bool>) {
    let mut s = shown.borrow_mut();
    let Some((id, x, y)) = s.placement.take() else {
        return (s.frame.clone(), false, vec![false; s.frame.len()]);
    };
    let (pid, pw, ph, px) = s.page.as_ref().unwrap();
    assert_eq!(*pid, id);
    let mut out = s.frame.clone();
    let mut element = vec![false; out.len()];
    for (i, o) in out.iter_mut().enumerate() {
        let (sx, sy) = ((i % W as usize) as u32, (i / W as usize) as u32);
        let page = page_pixel(
            px,
            (*pw, *ph),
            (W as u32, H as u32),
            (x as u32, y as u32),
            (sx, sy),
        );
        let mut under = page.to_le_bytes();
        if let Some((sp, op, premul, entry0)) = sprites.then(|| sprite_at(&s, sx, sy)).flatten() {
            // ([r, g, b, a] over the page's [b, g, r, a])
            for (k, u) in under.iter_mut().take(3).enumerate() {
                *u = abi::blend(sp[2 - k], *u, sp[3], op, premul);
            }
            element[i] = entry0 != Some(sp);
        }
        let ui = o.to_le_bytes();
        let c = |k: usize| abi::blend(ui[k], under[k], ui[3], 255, true);
        *o = u32::from_le_bytes([c(0), c(1), c(2), 255]);
    }
    (out, true, element)
}

/// The logo over a translucent band (ES's default carousel colour) while
/// the extras slide over a page: its source is the band and the logo over
/// it (the band its palette's entry 0), shown opaque over the logo's
/// place, the frame transparent there and the band whole around it. As
/// the core composes them, every pixel but the logo's own (bilinear at a
/// fraction of a pixel) is the software frame's, to the core's rounding;
/// the frames without a page and a capture are the software's, bit for
/// bit.
#[test]
fn a_logo_over_a_translucent_band_goes_to_the_sprite_layer() {
    let _lock = crate::core::test_lock::lock();
    BAND.set(0xFFFF_FFD8);
    let scene = Scene::new();
    let cams = slide();
    let want = reference(&scene, &cams);
    let screen = Screen::sprites();
    start(&screen);
    let mut with = 0;
    for (i, &(cam, moving)) in cams.iter().enumerate() {
        let before = screen.shown.borrow().sprite_frames;
        frame(&scene, cam, moving, false, OVER);
        let sprites = screen.shown.borrow().sprite_frames > before;
        let (got, paged, element) = composed(&screen.shown, sprites);
        if !paged {
            assert!(got == want[i], "frame {i} without a page");
            continue;
        }
        with += usize::from(sprites);
        let s = screen.shown.borrow();
        for (j, (p, q)) in got.iter().zip(&want[i]).enumerate() {
            if element[j] {
                continue;
            }
            let (worst, _) = diff(&[*p], &[*q]);
            assert!(
                worst.iter().all(|&w| w <= 3),
                "frame {i}, pixel {j}: {worst:?}"
            );
        }
        if sprites {
            // the frame transparent over the sprite
            let sp = s.sprites[0].1;
            let at = |x: u32, y: u32| s.frame[(y * W as u32 + x) as usize];
            assert_eq!(at(sp.dst_x, sp.dst_y) >> 24, 0);
            assert_eq!(
                at(sp.dst_x + sp.dst_w - 1, sp.dst_y + sp.dst_h - 1) >> 24,
                0
            );
            assert_eq!((sp.opacity, sp.fmt), (255, abi::SpriteFormat::PPal8));
        }
        drop(s);
        if i == 6 {
            let mut captured = Vec::new();
            assert!(renderer::capture_frame(&mut |f, _, _| captured = f.to_vec()));
            assert!(
                captured == want[6],
                "a capture draws the logo and the band back"
            );
        }
    }
    drop(renderer::deinit());
    BAND.set(0);
    let s = screen.shown.borrow();
    assert!(with >= 5, "{with} frames with sprites");
    assert_eq!(s.sources, 1, "one source, kept");
    // the band over transparent black, premultiplied
    assert_eq!(s.bank[0].palette.as_ref().unwrap()[0], 0xD8D8_D8D8);
}

/// A logo over a band whose opacity changes at each frame (the carousel's
/// two nearest the centre) has no source that holds: it stays in the
/// frame; at a steady opacity it goes to the sprite layer, its opacity
/// drawn into its source.
#[test]
fn a_logo_fading_over_a_band_stays_in_the_frame() {
    let _lock = crate::core::test_lock::lock();
    BAND.set(0xFFFF_FFD8);
    let scene = Scene::new();
    let cams = slide();
    let screen = Screen::sprites();
    start(&screen);
    for (i, &(cam, moving)) in cams.iter().enumerate() {
        OPACITY.set(0x80 + 8 * i as u8);
        frame(&scene, cam, moving, false, OVER);
    }
    drop(renderer::deinit());
    assert_eq!(screen.shown.borrow().sprite_frames, 0);
    assert_eq!(screen.shown.borrow().sources, 0);
    let screen = Screen::sprites();
    start(&screen);
    OPACITY.set(0x80);
    for &(cam, moving) in &cams {
        frame(&scene, cam, moving, false, OVER);
    }
    drop(renderer::deinit());
    OPACITY.set(255);
    BAND.set(0);
    let s = screen.shown.borrow();
    assert!(
        s.sprite_frames >= 5,
        "{} frames with sprites",
        s.sprite_frames
    );
    assert_eq!(s.sources, 1);
    assert_eq!(s.sprite.unwrap().opacity, 255);
}

/// At rest, with the page of the next move drawn ahead, the logo's source
/// is made once that page is (one source a frame, then nothing more): the
/// motion shows the logo in the sprite layer from its first frame over
/// the page.
#[test]
fn the_sources_of_a_screen_at_rest_are_made_ahead() {
    let _lock = crate::core::test_lock::lock();
    BAND.set(0xFFFF_FFD8);
    let scene = Scene::new();
    let screen = Screen::sprites();
    start(&screen);
    STEP_ROWS.set(16);
    still(&scene, 2.0, true, 12);
    {
        let s = screen.shown.borrow();
        assert_eq!((s.sources, s.sprite_frames), (1, 0));
    }
    // more rest: nothing more made
    still(&scene, 2.0, true, 6);
    assert_eq!(screen.shown.borrow().sources, 1);
    // the first moving frame, over the page drawn ahead: the sprite
    frame(&scene, 2.0 + 3.0 / WF, true, false, OVER);
    STEP_ROWS.set(0);
    drop(renderer::deinit());
    BAND.set(0);
    let s = screen.shown.borrow();
    assert!(s.placement.is_some(), "over the page drawn ahead");
    assert_eq!((s.sources, s.sprite_frames), (1, 1));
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
    // the pages of stage A, the bilinear ones of ABI 1.5, and with the
    // sprite layer of ABI 1.6 (the logo out of the frames, over nothing or
    // over a band)
    for screen in [
        Screen::new(true, 0),
        Screen::xrgb(true, 0),
        Screen::sprites(),
    ] {
        page_frames_allocate_nothing_on(&screen);
    }
    // the logo over a translucent band: the band drawn into its source,
    // cut around it in the frames
    BAND.set(0xFFFF_FFD8);
    page_frames_allocate_nothing_on(&Screen::sprites());
    BAND.set(0);
}

#[cfg(feature = "perf-stats")]
fn page_frames_allocate_nothing_on(screen: &Screen) {
    let scene = Scene::new();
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
    crate::core::renderer::software::wait_helpers_started();
    let before = crate::core::perf_stats::heap().0;
    for i in 10..40 {
        frame(&scene, cam(i), true, false, OVER);
        screen.shown.borrow_mut().placement = None;
    }
    assert_eq!(crate::core::perf_stats::heap().0, before);
    assert_eq!(screen.shown.borrow().uploads, 1);
    if screen.sprites {
        let s = screen.shown.borrow();
        assert_eq!(s.sources, 1);
        assert!(
            s.sprite_frames >= 30,
            "{} frames with sprites",
            s.sprite_frames
        );
    }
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

// ---- ABI 1.5: XRGB8888 pages, shown bilinear --------------------------------

/// The systems' extras at rest (no UI) at camera `cam`, drawn whole.
fn still_screen(scene: &Scene, cam: f32) -> Vec<u32> {
    let screen = Screen::new(false, 0);
    start(&screen);
    frame(scene, cam, false, true, OVER);
    let f = screen.shown.borrow().frame.clone();
    drop(renderer::deinit());
    f
}

#[test]
fn the_1_5_page_holds_the_two_still_screens_exactly() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let got = run(&Screen::xrgb(true, 0), &scene, &slide(), OVER);
    let (_, pw, ph, page) = got.shown.borrow().page.clone().unwrap();
    assert_eq!((pw, ph), (192, 64));
    let rest = [still_screen(&scene, 2.0), still_screen(&scene, 3.0)];
    for y in 0..H {
        for x in 0..2 * W {
            let (slot, sx) = ((x / W) as usize, x % W);
            let want = rest[slot][(y * W + sx) as usize];
            let got = xrgb_of(&page)[(y * 2 * W + x) as usize];
            // (no dither: the frame's own pixels, opaque)
            assert_eq!(got, want, "page pixel {x}, {y}");
        }
    }
}

#[test]
fn frames_over_a_1_5_page_compose_to_the_software_frames() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let cams = slide();
    let want = reference(&scene, &cams);
    let got = run(&Screen::xrgb(true, 0), &scene, &cams, OVER);
    let paged: Vec<bool> = got.screens.iter().map(|s| s.1).collect();
    // as stage A's: made on the second moving frame, shown from the third
    let mut expect = vec![false; cams.len()];
    for e in &mut expect[4..13] {
        *e = true;
    }
    assert_eq!(paged, expect);
    for (i, ((frame, paged), want)) in got.screens.iter().zip(&want).enumerate() {
        if *paged {
            // whole camera pixels: the page exact, only the core's blend
            // of the UI (its rounding) differs
            let (worst, mean) = diff(frame, want);
            assert!(worst.iter().all(|&w| w <= 3), "frame {i}: {worst:?}");
            assert!(mean.abs() < 0.5, "frame {i}: mean {mean}");
        } else {
            assert!(frame == want, "frame {i} differs");
        }
    }
}

#[test]
fn frames_over_a_1_5_page_interpolate_the_frames_drawn_whole() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    // the extras alone (no UI over them), the camera at fractions of a
    // pixel: a frame over the page is, pixel for pixel, the core's
    // bilinear sample between the frames drawn whole at the camera's
    // whole pixel and the next one
    let mut cams = vec![(2.0, false), (2.0, false), (2.0 + 1.0 / WF, true)];
    for k in [2.0, 5.25, 9.5, 17.75, 30.4, 44.6, 70.125, 94.9] {
        cams.push((2.0 + k / WF, true));
    }
    let screen = Screen::xrgb(true, 0);
    start(&screen);
    let mut shown = Vec::new();
    for &(cam, moving) in &cams {
        frame(&scene, cam, moving, true, OVER);
        let pos = screen.shown.borrow().placement.map(|(_, x, y)| (x, y));
        shown.push((screen_of(&screen.shown).0, pos));
    }
    drop(renderer::deinit());
    let mut fractions = 0;
    for (i, (got, pos)) in shown.iter().enumerate().skip(4) {
        let (x, y) = pos.unwrap_or_else(|| panic!("frame {i}: no page"));
        assert_eq!(y, 0);
        let (k, f) = (x >> 16, ((x >> 8) & 255) as u8);
        fractions += usize::from(f != 0);
        let a = still_screen(&scene, 2.0 + k as f32 / WF);
        let b = still_screen(&scene, 2.0 + (k + 1) as f32 / WF);
        for (j, &p) in got.iter().enumerate() {
            let (pa, pb) = (a[j].to_le_bytes(), b[j].to_le_bytes());
            let c = |n: usize| abi::bilinear(pa[n], pb[n], pa[n], pb[n], f, 0);
            let want = u32::from_le_bytes([c(0), c(1), c(2), 255]);
            assert_eq!(p, want, "frame {i} ({k} + {f}/256), pixel {j}");
        }
    }
    assert!(fractions >= 6, "{fractions} frames at a fraction");
}

#[test]
fn the_page_pixel_is_the_models_bilinear_background_layer() {
    use crate::app::mister::compositor::abi::{RgbFormat, RgbLayer, rgb_pixel};
    let (pw, ph, screen) = (20u32, 10u32, (8u32, 6u32));
    let mut rng = Rng(77);
    let px: Vec<u32> = (0..pw * ph).map(|_| rng.next()).collect();
    let page = PagePixels::Xrgb8888(px.clone());
    let base = 0x2400_0000u32;
    let rd = |addr: u32| {
        let i = (addr - base) as usize;
        px[i / 4].to_le_bytes()[i % 4]
    };
    for (x, y) in [
        (0, 0),
        (0x8000, 0),
        (0x3_4C00, 0x1_2A00),
        (0xC_0000, 0x4_0000),
        (0xB_FF00, 0x3_0100),
        (0x5_0001, 0x2_FFFF),
    ] {
        let (wx, wy) = (x >> 16, y >> 16);
        // the compositor's table (`mister::compositor::page`)
        let layer = RgbLayer {
            enable: true,
            bilinear: true,
            fmt: RgbFormat::Xrgb8888,
            opacity: 255,
            base: base + (wy * pw + wx) * 4,
            stride: pw * 4,
            src_w: (screen.0 + 1).min(pw - wx),
            src_h: (screen.1 + 1).min(ph - wy),
            dst_w: screen.0,
            dst_h: screen.1,
            step_x: 0x10000,
            step_y: 0x10000,
            offs_x: (x & 0xFFFF) as i32,
            offs_y: (y & 0xFFFF) as i32,
            ..RgbLayer::default()
        };
        for sy in 0..screen.1 {
            for sx in 0..screen.0 {
                let [r, g, b, _] = rgb_pixel(&rd, &layer, sx, sy);
                let got = page_pixel(&page, (pw, ph), screen, (x, y), (sx, sy));
                assert_eq!(got, u32::from_le_bytes([b, g, r, 255]), "{x:#x}, {y:#x}");
            }
        }
    }
}

/// The page simulator of the layer census (`perf-stats`) shows an
/// XRGB8888 page as the core of ABI 1.5 does: bilinear, from the model.
#[cfg(feature = "perf-stats")]
#[test]
fn the_simulated_1_5_layer_shows_the_bilinear_page() {
    use crate::app::mister::compositor::abi::{RgbFormat, RgbLayer, rgb_pixel};

    struct Capture(Rc<RefCell<Vec<u32>>>);
    impl Surface for Capture {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, _: Rect) {
            *self.0.borrow_mut() = frame.to_vec();
        }
    }

    let shown = Rc::new(RefCell::new(Vec::new()));
    let mut sim = PageSim::new(
        Box::new(Capture(shown.clone())),
        std::time::Duration::ZERO,
        1,
        PageFormat::Xrgb8888,
    );
    assert_eq!(sim.page_format(), PageFormat::Xrgb8888);
    let (pw, ph, w, h) = (16u32, 6u32, 8i32, 4i32);
    let mut rng = Rng(5);
    let px: Vec<u32> = (0..pw * ph).map(|_| rng.next() | 0xFF00_0000).collect();
    // (an RGB565 page is refused)
    assert!(!sim.upload_page(PageImage {
        id: 1,
        width: pw,
        height: ph,
        pixels: PagePixels::Rgb565(vec![0; (pw * ph) as usize]),
    }));
    assert!(sim.upload_page(PageImage {
        id: 2,
        width: pw,
        height: ph,
        pixels: PagePixels::Xrgb8888(px.clone()),
    }));
    // the camera 3.3 pixels in, the UI transparent
    let (x, y) = (0x3_4CCC, 0x1_8000);
    assert!(sim.show_page(2, x, y));
    sim.present(&vec![0; (w * h) as usize], w, h, Rect::new(0, 0, w, h));
    let got = shown.borrow().clone();
    let base = 0x2400_0000u32;
    let rd = |addr: u32| {
        let i = (addr - base) as usize;
        px[i / 4].to_le_bytes()[i % 4]
    };
    let (wx, wy) = (x as u32 >> 16, y as u32 >> 16);
    let layer = RgbLayer {
        enable: true,
        bilinear: true,
        fmt: RgbFormat::Xrgb8888,
        opacity: 255,
        base: base + (wy * pw + wx) * 4,
        stride: pw * 4,
        src_w: (w as u32 + 1).min(pw - wx),
        src_h: (h as u32 + 1).min(ph - wy),
        dst_w: w as u32,
        dst_h: h as u32,
        step_x: 0x10000,
        step_y: 0x10000,
        offs_x: x & 0xFFFF,
        offs_y: y & 0xFFFF,
        ..RgbLayer::default()
    };
    let mut interpolated = 0;
    for sy in 0..h as u32 {
        for sx in 0..w as u32 {
            let [r, g, b, _] = rgb_pixel(&rd, &layer, sx, sy);
            let want = u32::from_le_bytes([b, g, r, 255]);
            let i = (sy * w as u32 + sx) as usize;
            assert_eq!(got[i], want, "pixel {sx}, {sy}");
            let nearest = px[((wy + sy) * pw + wx + sx) as usize];
            interpolated += usize::from(got[i] != nearest);
        }
    }
    // (between the page's pixels, not one of them)
    assert!(interpolated > (w * h) as usize / 2, "{interpolated}");
}
