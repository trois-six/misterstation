//! The frame drawn without its bottom image against the frame drawn with
//! it, the choice of the image, and the frames without the layer.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::{mix, mix_k, mul255};
use super::*;
use crate::app::mister::compositor::abi;
use crate::core::math::Vec2;
use crate::core::renderer::{Backend, Texture, VideoKey};

const W: i32 = 96;
const H: i32 = 64;
/// [`W`] and [`H`] as `f32`.
const WF: f32 = 96.0;
const HF: f32 = 64.0;
const SCREEN: Rect = Rect::new(0, 0, W, H);

/// What the surface was given.
#[derive(Default)]
struct Shown {
    /// The full-size frame (the presented rectangles copied).
    frame: Vec<u32>,
    /// The quads the layer showed, one per frame asked.
    quads: Vec<([f32; 4], [f32; 4], Rect, u8)>,
    asked: u32,
}

/// A surface with a layer under the frame (`layer`) that takes the
/// quads (`accept`).
#[derive(Clone)]
struct Screen {
    shown: Rc<RefCell<Shown>>,
    layer: bool,
    accept: bool,
}

impl Screen {
    fn new(layer: bool, accept: bool) -> Self {
        Self {
            shown: Rc::default(),
            layer,
            accept,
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
            for y in r.y..r.y + r.h {
                let at = |x: i32| usize::try_from(y * width + x).expect("on the screen");
                let (a, b) = (at(r.x), at(r.x + r.w));
                s.frame[a..b].copy_from_slice(&frame[a..b]);
            }
        }
    }

    fn background_layer(&self) -> bool {
        self.layer
    }

    fn show_background(&mut self, quad: &BackgroundQuad<'_>) -> bool {
        let mut s = self.shown.borrow_mut();
        s.asked += 1;
        if self.accept {
            s.quads.push((quad.rect, quad.tex, quad.clip, quad.alpha));
        }
        self.accept
    }
}

fn backend(screen: &Screen) -> SoftwareBackend {
    let _lock = crate::core::test_lock::lock();
    SoftwareBackend::new(W, H, Box::new(screen.clone()))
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

/// An RGBA texture of random texels, opaque or with runs of transparent,
/// opaque and translucent alphas.
fn texture(rng: &mut Rng, w: u32, h: u32, opaque: bool, linear: bool) -> TextureRef {
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    let mut alpha = 255u32;
    for i in 0..w * h {
        if !opaque && i % 7 == 0 {
            alpha = match rng.next() % 4 {
                0 => 0,
                1 => 255,
                _ => rng.next() & 0xFF,
            };
        }
        let [blue, green, red, _] = rng.next().to_le_bytes();
        bytes.extend_from_slice(&[blue, green, red, alpha.to_le_bytes()[0]]);
    }
    Texture::new(TextureType::Rgba, linear, false, w, h, Some(&bytes))
}

/// A quad's vertices (ES's layout) and its recorded bounds.
fn quad(
    rect: [f32; 4],
    tex: [f32; 4],
    col: u32,
    texture: Option<&TextureRef>,
    clip: Rect,
) -> DrawCmd {
    let [x0, y0, x1, y1] = rect;
    let [u0, v0, u1, v1] = tex;
    let v = |x: f32, y: f32, u: f32, t: f32| Vertex::new(Vec2::new(x, y), Vec2::new(u, t), col);
    shape(
        vec![
            v(x0, y0, u0, v0),
            v(x0, y1, u0, v1),
            v(x1, y0, u1, v0),
            v(x1, y1, u1, v1),
        ],
        texture,
        clip,
    )
}

/// A triangle strip with the bounds the renderer records.
#[allow(clippy::cast_possible_truncation)] // (screen coordinates)
fn shape(verts: Vec<Vertex>, texture: Option<&TextureRef>, clip: Rect) -> DrawCmd {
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

const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// The wallpaper at `scale` about the screen's center, with `alpha`.
fn wallpaper(tex: &TextureRef, scale: f32, alpha: u32) -> DrawCmd {
    let (cx, cy) = (WF / 2.0, HF / 2.0);
    let (hw, hh) = (WF * scale / 2.0, HF * scale / 2.0);
    quad(
        [cx - hw, cy - hh, cx + hw, cy + hh],
        WHOLE,
        0xFFFF_FF00 | alpha,
        Some(tex),
        SCREEN,
    )
}

/// What a theme draws over its wallpaper, every pixel loop of the
/// renderer: an overlay of alpha runs 1:1, a translucent overlay scaled
/// (`GL_LINEAR`), an image shrunk (the box filter), a turned image, a
/// glyph atlas, stacked flat layers, a gradient, an opaque box, lines.
fn overlays(rng: &mut Rng) -> Vec<DrawCmd> {
    let full = [0.0, 0.0, WF, HF];
    let overlay = texture(rng, W as u32, H as u32, false, false);
    let scaled = texture(rng, 40, 30, false, true);
    let big = texture(rng, 120, 80, false, true);
    let turned = texture(rng, 24, 16, false, true);
    let glyphs: Vec<u8> = (0..32 * 16).map(|_| (rng.next() & 0xFF) as u8).collect();
    let atlas = Texture::from_alpha(32, 16, glyphs, false);
    let mut cmds = vec![
        quad(full, WHOLE, 0xFFFF_FFFF, Some(&overlay), SCREEN),
        quad(
            [5.0, 3.0, 85.0, 60.0],
            WHOLE,
            0xFFFF_FFC0,
            Some(&scaled),
            SCREEN,
        ),
        quad(
            [50.0, 8.0, 80.0, 28.0],
            WHOLE,
            0xFFFF_FFFF,
            Some(&big),
            SCREEN,
        ),
    ];
    // turned 20 degrees about (30, 40)
    let (s, c) = 20f32.to_radians().sin_cos();
    let at = |x: f32, y: f32, u: f32, t: f32| {
        let (dx, dy) = (x - 12.0, y - 8.0);
        Vertex::new(
            Vec2::new(30.0 + dx * c - dy * s, 40.0 + dx * s + dy * c),
            Vec2::new(u, t),
            0xFFFF_FF90,
        )
    };
    cmds.push(shape(
        vec![
            at(0.0, 0.0, 0.0, 0.0),
            at(0.0, 16.0, 0.0, 1.0),
            at(24.0, 0.0, 1.0, 0.0),
            at(24.0, 16.0, 1.0, 1.0),
        ],
        Some(&turned),
        SCREEN,
    ));
    cmds.push(quad(
        [10.0, 44.0, 42.0, 60.0],
        WHOLE,
        0x2040_80FF,
        Some(&atlas),
        SCREEN,
    ));
    // flat layers stacked (a run drawn a row at a time)
    cmds.push(quad(full, WHOLE, 0x1020_3060, None, SCREEN));
    cmds.push(quad(
        [0.0, 20.0, 96.0, 40.0],
        WHOLE,
        0x8040_2080,
        None,
        SCREEN,
    ));
    cmds.push(quad(
        [0.0, 24.0, 96.0, 36.0],
        WHOLE,
        0xFFFF_FF30,
        None,
        SCREEN,
    ));
    // a gradient
    let mut g = quad([60.0, 30.0, 90.0, 62.0], WHOLE, 0xFF00_0020, None, SCREEN);
    g.verts[1].col = 0x00FF_00E0;
    g.verts[3].col = 0x00FF_00E0;
    cmds.push(g);
    cmds.push(quad(
        [70.0, 2.0, 78.0, 6.0],
        WHOLE,
        0xFFFF_FFFF,
        None,
        SCREEN,
    ));
    let mut lines = shape(
        vec![
            Vertex::new(Vec2::new(2.0, 2.0), Vec2::new(0.0, 0.0), 0xFFFF_0070),
            Vertex::new(Vec2::new(90.0, 50.0), Vec2::new(0.0, 0.0), 0xFFFF_0070),
        ],
        None,
        SCREEN,
    );
    lines.kind = Primitive::Lines;
    cmds.push(lines);
    cmds
}

/// The core's composition of the UI (premultiplied, its alpha in the top
/// byte) over the layer's picture `w`, per channel.
fn compose(ui: u32, w: u32) -> u32 {
    let (ui, w) = (ui.to_le_bytes(), w.to_le_bytes());
    let out: [u8; 4] = std::array::from_fn(|c| {
        if c == 3 {
            255
        } else {
            abi::blend(ui[c], w[c], ui[3], 255, true)
        }
    });
    u32::from_le_bytes(out)
}

fn worst(a: u32, b: u32) -> u32 {
    [16, 8, 0]
        .iter()
        .map(|s| ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF))
        .max()
        .unwrap_or(0)
}

#[test]
fn mix_keeps_the_coverage_and_opaque_pixels() {
    let mut rng = Rng(0x5EED_0001);
    for _ in 0..20_000 {
        let (d, s, a) = (rng.next(), rng.next(), rng.next() & 0xFF);
        // over an opaque pixel: the opaque pixel it always was
        let opaque = d | 0xFF00_0000;
        let ch = |x: u32, y: u32, shift: u32| {
            mul255((x >> shift) & 0xFF, a) + mul255((y >> shift) & 0xFF, 255 - a)
        };
        let want = 0xFF00_0000 | ch(s, opaque, 16) << 16 | ch(s, opaque, 8) << 8 | ch(s, opaque, 0);
        assert_eq!(mix(opaque, s, a), want);
        assert_eq!(mix_k::<true>(opaque, s, a), want);
        // over any pixel: the colors as before, the coverages' "over"
        let got = mix_k::<true>(d, s, a);
        assert_eq!(
            got & 0x00FF_FFFF,
            ch(s, d, 16) << 16 | ch(s, d, 8) << 8 | ch(s, d, 0)
        );
        assert_eq!(got >> 24, a + mul255(d >> 24, 255 - a));
    }
}

#[test]
fn a_one_pass_alpha_composes_what_the_software_draws() {
    // the key's check with the bottom image in place of the video: any
    // stack of source-over layers drawn over transparent black keeps `B`
    // and the alpha the core composes over `W` into the frame drawn over
    // `W` (two roundings instead of one)
    let mut rng = Rng(0x1234_5678);
    let mut worst_diff = 0;
    for _ in 0..20_000 {
        let layers: Vec<(u32, u32)> = (0..rng.next() % 5)
            .map(|_| (rng.next() & 0x00FF_FFFF, rng.next() & 0xFF))
            .collect();
        let draw = |d: u32| {
            layers.iter().fold(d, |d, &(c, a)| {
                if a == 0 {
                    d
                } else {
                    mix_k::<true>(d, c | a << 24, a)
                }
            })
        };
        let ui = draw(0);
        for _ in 0..8 {
            let w = rng.next() | 0xFF00_0000;
            worst_diff = worst_diff.max(worst(compose(ui, w), draw(w)));
        }
    }
    assert!(worst_diff <= 3, "worst difference {worst_diff}");
}

/// The frame drawn over `wall` (the wallpaper alone drawn, the overlays
/// over it) against the frame drawn without it, composed over it as the
/// core does: the same within rounding.
fn check_one_pass(bands: Option<(i32, u64)>, seed: u32) {
    let mut rng = Rng(seed);
    let tex = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    for (scale, alpha) in [(1.0, 255), (1.13, 255), (1.2, 0xA0)] {
        let wall = wallpaper(&tex, scale, alpha);
        let mut all = vec![wall.clone()];
        all.extend(over.iter().cloned());
        let draw = |cmds: &[DrawCmd], keep: bool| {
            let screen = Screen::new(false, false);
            let mut b = backend(&screen);
            if let Some(bands) = bands {
                b.test_bands = Some(bands);
            }
            b.bg.active = keep;
            // twice: the second frame is drawn from the caches the first
            // one filled (alpha runs, kept sources)
            let list = DisplayList::from_cmds(cmds);
            b.render_list(&list, &DisplayList::new(), true);
            b.render_list(&list, &DisplayList::new(), true);
            b.frame().to_vec()
        };
        let frame = draw(&all, false);
        let under = draw(std::slice::from_ref(&wall), false);
        let ui = draw(&over, true);
        let mut worst_diff = 0;
        for i in 0..frame.len() {
            worst_diff = worst_diff.max(worst(compose(ui[i], under[i]), frame[i]));
        }
        assert!(
            worst_diff <= 3,
            "scale {scale}, alpha {alpha:#x}: worst difference {worst_diff}"
        );
        // where nothing is drawn over the wallpaper the UI is transparent
        let nothing = draw(&[], true);
        assert!(nothing.iter().all(|&p| p == 0));
    }
}

#[test]
fn a_frame_drawn_without_its_bottom_image_composes_the_frame() {
    check_one_pass(None, 0xBAC6_0001);
    check_one_pass(None, 0xBAC6_0002);
}

#[test]
fn bands_and_the_helper_thread_keep_the_alpha() {
    // bands of 7 rows, every repaint drawn by both threads
    check_one_pass(Some((7, 0)), 0xBAC6_0003);
}

/// Frames of the wallpaper moving under the overlays, through
/// `swap_buffers`'s steps: `background_head`, then the frame.
fn frame(
    b: &mut SoftwareBackend,
    list: &DisplayList,
    prev: &DisplayList,
    allowed: bool,
) -> DisplayList {
    let mut list = DisplayList::from_cmds(&list.to_draw_cmds());
    list.frame_border = None;
    let n = b.background_head(&list, allowed);
    list.drop_head(n);
    b.render_list(&list, prev, false);
    list
}

fn scene(rng: &mut Rng, tex: &TextureRef, over: &[DrawCmd], scale: f32) -> DisplayList {
    let _ = rng;
    let mut cmds = vec![wallpaper(tex, scale, 255)];
    cmds.extend(over.iter().cloned());
    DisplayList::from_cmds(&cmds)
}

#[test]
fn the_layer_takes_a_bottom_image_from_its_second_move_until_it_stops() {
    let mut rng = Rng(0xBAC6_0004);
    let tex = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut taken = Vec::new();
    // still, then moving, then still again
    let scales = [
        1.0, 1.0, 1.0, 1.01, 1.02, 1.03, 1.04, 1.04, 1.04, 1.04, 1.04, 1.05,
    ];
    for &s in &scales {
        let list = scene(&mut rng, &tex, &over, s);
        let drawn = frame(&mut b, &list, &prev, true);
        taken.push(drawn.len() < list.len());
        prev = drawn;
    }
    // first move (frame 3) no, second (4) yes, ... three still frames
    // (7, 8, 9) end it at the third, the next move does not restart it
    assert_eq!(
        taken,
        [
            false, false, false, false, true, true, true, true, true, false, false, false
        ]
    );
    let shown = screen.shown.borrow();
    assert_eq!(shown.quads.len(), 5);
    let (rect, tex_coords, clip, alpha) = shown.quads[0];
    let hw = WF * 1.02 / 2.0;
    assert_eq!(
        rect,
        [
            48.0 - hw,
            32.0 - HF * 1.02 / 2.0,
            48.0 + hw,
            32.0 + HF * 1.02 / 2.0
        ]
    );
    assert_eq!((tex_coords, clip, alpha), (WHOLE, SCREEN, 255));
}

#[test]
fn frames_are_the_same_without_the_layer_and_after_it() {
    let mut rng = Rng(0xBAC6_0005);
    let tex = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    let scales: Vec<f32> = (0..12u8).map(|i| 1.0 + 0.01 * f32::from(i)).collect();
    // no layer on this surface, not allowed, or declined: today's frames
    for (layer, accept, allowed) in [
        (false, true, true),
        (true, true, false),
        (true, false, true),
    ] {
        let screen = Screen::new(layer, accept);
        let mut b = backend(&screen);
        let reference = Screen::new(false, false);
        let mut r = backend(&reference);
        let (mut prev, mut rprev) = (DisplayList::new(), DisplayList::new());
        for &s in &scales {
            let list = scene(&mut rng, &tex, &over, s);
            prev = frame(&mut b, &list, &prev, allowed);
            r.render_list(&list, &rprev, false);
            rprev = list;
            assert_eq!(
                b.frame(),
                r.frame(),
                "layer {layer}, accept {accept}, allowed {allowed}"
            );
        }
        assert!(!b.bg.active);
    }
    // with the layer: the frame after it is the frame drawn without it
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let reference = Screen::new(false, false);
    let mut r = backend(&reference);
    let (mut prev, mut rprev) = (DisplayList::new(), DisplayList::new());
    let mut seen = false;
    for i in 0..16u8 {
        let s = if i < 10 {
            1.0 + 0.01 * f32::from(i)
        } else {
            1.1
        };
        let list = scene(&mut rng, &tex, &over, s);
        prev = frame(&mut b, &list, &prev, true);
        r.render_list(&list, &rprev, false);
        rprev = list;
        seen |= b.bg.active;
        if !b.bg.active {
            assert_eq!(b.frame(), r.frame(), "frame {i}");
            assert_eq!(screen.shown.borrow().frame, reference.shown.borrow().frame);
        }
    }
    assert!(seen);
}

#[test]
fn captures_draw_the_bottom_image_back() {
    let mut rng = Rng(0xBAC6_0006);
    let tex = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut list = DisplayList::new();
    for i in 0..4u8 {
        list = scene(&mut rng, &tex, &over, 1.0 + 0.01 * f32::from(i));
        prev = frame(&mut b, &list, &prev, true);
    }
    assert!(b.bg.active);
    let reference = Screen::new(false, false);
    let mut r = backend(&reference);
    r.render_list(&list, &DisplayList::new(), true);
    for _ in 0..2 {
        let mut got = Vec::new();
        assert!(b.capture_shown(&prev, &mut |px, _, _| got = px.to_vec()));
        assert_eq!(got, r.frame());
    }
    // the next frame, drawn without it again, repaints everything
    let next = scene(&mut rng, &tex, &over, 1.04);
    frame(&mut b, &next, &prev, true);
    assert!(b.bg.active);
    let ui = Screen::new(false, false);
    let mut u = backend(&ui);
    u.bg.active = true;
    let mut without = DisplayList::from_cmds(&next.to_draw_cmds());
    without.drop_head(1);
    u.render_list(&without, &DisplayList::new(), true);
    assert_eq!(b.frame(), u.frame());
}

#[test]
fn only_a_plain_bottom_image_is_taken() {
    let mut rng = Rng(0xBAC6_0007);
    let tex = texture(&mut rng, 120, 80, true, true);
    let alpha_tex = texture(&mut rng, 120, 80, false, true);
    let full = [0.0, 0.0, WF, HF];
    let ok = |cmds: Vec<DrawCmd>| candidate(&DisplayList::from_cmds(&cmds), W, H).is_some();
    let top = quad([4.0, 4.0, 20.0, 20.0], WHOLE, 0xFFFF_FF80, None, SCREEN);
    let base = quad(full, WHOLE, 0xFFFF_FFFF, Some(&tex), SCREEN);
    assert!(ok(vec![base.clone(), top.clone()]));
    // faded: the layer's opacity
    assert!(ok(vec![quad(full, WHOLE, 0xFFFF_FF40, Some(&tex), SCREEN)]));
    // an image (ES's texels bottom row first: its top samples `v` = 1)
    let image = DisplayList::from_cmds(&[quad(
        full,
        [0.0, 1.0, 1.0, 0.0],
        0xFFFF_FFFF,
        Some(&tex),
        SCREEN,
    )]);
    let c = candidate(&image, W, H).expect("an image");
    assert!(c.quad.flipped);
    assert_eq!(c.quad.tex, WHOLE);
    // cropped at its top (`v` 0.9 there): the picture's 0.1
    let crop = DisplayList::from_cmds(&[quad(
        full,
        [0.0, 0.9, 1.0, 0.0],
        0xFFFF_FFFF,
        Some(&tex),
        SCREEN,
    )]);
    let c = candidate(&crop, W, H).expect("a cropped image");
    assert!((c.quad.tex[1] - 0.1).abs() < 1e-6 && (c.quad.tex[3] - 1.0).abs() < 1e-6);
    // tinted, texels with alpha, untextured, mirrored, tiled, small
    assert!(!ok(vec![quad(
        full,
        WHOLE,
        0xFF80_80FF,
        Some(&tex),
        SCREEN
    )]));
    assert!(!ok(vec![quad(
        full,
        WHOLE,
        0xFFFF_FFFF,
        Some(&alpha_tex),
        SCREEN
    )]));
    assert!(!ok(vec![quad(full, WHOLE, 0x2040_60FF, None, SCREEN)]));
    assert!(!ok(vec![quad(
        full,
        [1.0, 0.0, 0.0, 1.0],
        0xFFFF_FFFF,
        Some(&tex),
        SCREEN
    )]));
    assert!(!ok(vec![quad(
        full,
        [0.0, 0.0, 2.0, 1.0],
        0xFFFF_FFFF,
        Some(&tex),
        SCREEN
    )]));
    assert!(!ok(vec![quad(
        [0.0, 0.0, 40.0, 30.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(&tex),
        SCREEN
    )]));
    // turned
    let mut turned = base.clone();
    turned.verts[0].pos.x += 1.0;
    assert!(!ok(vec![turned]));
    // a blend reading the destination over it (a menu's selector bar)
    let mut invert = top.clone();
    (invert.src, invert.dst) = (Blend::OneMinusDstColor, Blend::Zero);
    assert!(!ok(vec![base.clone(), invert]));
    // a video key
    let mut keyed = DisplayList::from_cmds(&[base.clone(), top.clone()]);
    keyed.video_key = Some(VideoKey {
        cmd: 1,
        white: 0xFFFF_FFFF,
    });
    assert!(candidate(&keyed, W, H).is_none());
    // a light gun's border: the layer stays inside it
    let mut framed = DisplayList::from_cmds(&[base, top]);
    framed.frame_border = Some(crate::core::renderer::FrameBorder {
        left: 3,
        top: 2,
        right: 5,
        bottom: 4,
        color: 0xFF_FFFF,
    });
    let c = candidate(&framed, W, H).expect("framed");
    assert_eq!(c.quad.clip, Rect::new(3, 2, W - 8, H - 6));
}

#[test]
fn a_menu_or_another_image_gives_the_frame_its_bottom_image_back() {
    let mut rng = Rng(0xBAC6_0008);
    let tex = texture(&mut rng, 120, 80, true, true);
    let other = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for i in 0..4u8 {
        prev = frame(
            &mut b,
            &scene(&mut rng, &tex, &over, 1.0 + 0.01 * f32::from(i)),
            &prev,
            true,
        );
    }
    assert!(b.bg.active);
    // a menu opens: off at once
    prev = frame(&mut b, &scene(&mut rng, &tex, &over, 1.05), &prev, false);
    assert!(!b.bg.active);
    for i in 0..3u8 {
        prev = frame(
            &mut b,
            &scene(&mut rng, &tex, &over, 1.06 + 0.01 * f32::from(i)),
            &prev,
            true,
        );
    }
    assert!(b.bg.active);
    // another image: drawn until it moved twice
    prev = frame(&mut b, &scene(&mut rng, &other, &over, 1.0), &prev, true);
    assert!(!b.bg.active);
    prev = frame(&mut b, &scene(&mut rng, &other, &over, 1.01), &prev, true);
    assert!(!b.bg.active);
    frame(&mut b, &scene(&mut rng, &other, &over, 1.02), &prev, true);
    assert!(b.bg.active);
}

/// Inside Batocera's screen margin (a Sinden border, the frames recorded
/// with their layout for MiSTer's half-size frames): the layer shows the
/// bottom image where the frame shows it, scaled into the margin's inside
/// and clipped to it, for the still and the motion frames alike, and the
/// frame's layout loses the image with the frame (one command for each).
#[test]
fn inside_a_margin_the_layer_shows_the_image_where_the_frame_does() {
    use crate::core::renderer::margin::{Viewport, record_with_border};
    let _lock = crate::core::test_lock::lock();
    let mut rng = Rng(0xBAC6_0011);
    let tex = texture(&mut rng, 120, 80, true, true);
    let over = overlays(&mut rng);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let border = 5;
    let v = Viewport::new(border, border, W, H).expect("a margin");
    let mut prev = DisplayList::new();
    for s in [1.0, 1.01, 1.02, 1.03] {
        let mut list = record_with_border(&scene(&mut rng, &tex, &over, s), W, H, border);
        let recorded = list.len();
        let bottom = b.background_head(&list, true);
        list.drop_head(bottom);
        assert_eq!(list.len(), recorded - bottom);
        assert_eq!(list.layout().map(|l| l.list.len()), Some(list.len()));
        b.render_list(&list, &prev, false);
        prev = list;
    }
    let shown = screen.shown.borrow();
    assert_eq!(shown.quads.len(), 2);
    let (rect, _, clip, _) = shown.quads[1];
    let (hw, hh) = (WF * 1.03 / 2.0, HF * 1.03 / 2.0);
    let top_left = v.map_point(Vec2::new(48.0 - hw, 32.0 - hh));
    let bottom_right = v.map_point(Vec2::new(48.0 + hw, 32.0 + hh));
    for (got, want) in rect
        .iter()
        .zip([top_left.x, top_left.y, bottom_right.x, bottom_right.y])
    {
        assert!((got - want).abs() < 1e-3, "{rect:?}");
    }
    assert_eq!(clip.intersect(&v.rect), clip);
    assert!(!clip.is_empty());
}
