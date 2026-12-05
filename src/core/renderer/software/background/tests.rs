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

/// A picture of the layer: its texture, tiling and color stack.
type Picture = (u64, Option<crate::core::renderer::Tile>, Option<ColorStack>);

/// A picture of a pair: its texture, quad, clip and opacity.
type PairPart = (u64, [f32; 4], Rect, u8);

/// What the surface was given.
#[derive(Default)]
struct Shown {
    /// The full-size frame (the presented rectangles copied).
    frame: Vec<u32>,
    /// The quads the layer showed, one per frame asked.
    quads: Vec<([f32; 4], [f32; 4], Rect, u8)>,
    /// Their tints and textures.
    tints: Vec<u32>,
    textures: Vec<u64>,
    asked: u32,
    /// With a latency: the pictures uploaded (two at most), the one being
    /// uploaded and the frames it still takes, the uploads started.
    pictures: Vec<Picture>,
    uploading: Option<(Picture, u32)>,
    uploads: u32,
    /// Pictures asked to be made without being shown.
    prepared: u32,
    /// The color stacks shown (`None`: a texture).
    stacks: Vec<Option<ColorStack>>,
    /// The tiled pictures shown.
    tiles: Vec<Option<crate::core::renderer::Tile>>,
    /// The half-size frame (the presented rectangles copied), and how
    /// many were shown.
    half: Vec<u32>,
    halves: u32,
    /// The pairs the two picture layers showed (ABI 1.7): each picture's
    /// texture, quad, clip and opacity, the lower first.
    pairs: Vec<[PairPart; 2]>,
    /// The bottom images of the frames at rest given to the surface.
    at_rest: Vec<Option<u64>>,
}

impl Shown {
    /// With a latency of `frames` frames: whether the picture `key` is
    /// there, its upload started (`upload`) when none runs; an upload goes
    /// on by a frame at each call.
    fn picture(&mut self, key: Picture, upload: bool, frames: u32) -> bool {
        if let Some((k, left)) = self.uploading.take() {
            if left <= 1 {
                self.pictures.push(k);
                if self.pictures.len() > 2 {
                    self.pictures.remove(0);
                }
            } else {
                self.uploading = Some((k, left - 1));
            }
        }
        let ready = self.pictures.contains(&key);
        if !ready && upload && self.uploading.is_none() {
            self.uploading = Some((key, frames));
            self.uploads += 1;
        }
        ready
    }
}

/// A surface with a layer under the frame (`layer`) that takes the
/// quads (`accept`).
#[derive(Clone)]
struct Screen {
    shown: Rc<RefCell<Shown>>,
    layer: bool,
    accept: bool,
    /// What else it shows.
    layers: Layers,
    /// A picture takes this many frames to upload, asked with `upload`
    /// (`None`: every picture is there).
    latency: Option<u32>,
    /// It shows two pictures in two layers (ABI 1.7).
    pairs: bool,
}

/// What a [`Screen`] shows besides the frame and the layer under it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layers {
    /// Nothing else.
    Frame,
    /// Half-size motion frames.
    Half,
    /// As the board (a probe of a real theme): half-size motion frames,
    /// the border shown around them, camera pages wanted (never shown).
    Board,
}

impl Screen {
    fn new(layer: bool, accept: bool) -> Self {
        Self {
            shown: Rc::default(),
            layer,
            accept,
            layers: Layers::Frame,
            latency: None,
            pairs: false,
        }
    }

    /// A surface that also shows two pictures in two layers (ABI 1.7).
    fn with_pairs(mut self) -> Self {
        self.pairs = true;
        self
    }

    /// A surface whose pictures take `frames` frames to upload, one at a
    /// time, two kept, as the compositor's.
    fn with_latency(mut self, frames: u32) -> Self {
        self.latency = Some(frames);
        self
    }

    /// A surface that also shows half-size motion frames.
    fn with_half(mut self) -> Self {
        self.layers = Layers::Half;
        self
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

    fn half_frames(&self) -> bool {
        self.layers != Layers::Frame
    }

    fn half_border(&self) -> bool {
        self.layers == Layers::Board
    }

    fn page_layer(&self) -> bool {
        self.layers == Layers::Board
    }

    fn present_half(
        &mut self,
        frame: &[u32],
        width: i32,
        _: i32,
        rects: &[Rect],
        _: crate::core::renderer::HalfPlace,
    ) -> bool {
        if self.layers == Layers::Frame {
            return false;
        }
        let mut s = self.shown.borrow_mut();
        s.half.resize(frame.len(), 0);
        for r in rects {
            for y in r.y..r.y + r.h {
                let at = |x: i32| usize::try_from(y * width + x).expect("on the screen");
                let (a, b) = (at(r.x), at(r.x + r.w));
                s.half[a..b].copy_from_slice(&frame[a..b]);
            }
        }
        s.halves += 1;
        true
    }

    fn background_layer(&self) -> bool {
        self.layer
    }

    fn prepare_background(&mut self, quad: &BackgroundQuad<'_>) {
        let mut s = self.shown.borrow_mut();
        s.prepared += 1;
        if let Some(frames) = self.latency {
            s.picture((quad.texture.id(), quad.tile, quad.stack), true, frames);
        }
    }

    fn show_pair(&mut self, lower: &BackgroundQuad<'_>, upper: &BackgroundQuad<'_>) -> bool {
        if self.pairs {
            let one = |q: &BackgroundQuad<'_>| (q.texture.id(), q.rect, q.clip, q.alpha);
            self.shown.borrow_mut().pairs.push([one(lower), one(upper)]);
        }
        self.pairs
    }

    fn picture_at_rest(&mut self, quad: Option<&BackgroundQuad<'_>>) {
        self.shown
            .borrow_mut()
            .at_rest
            .push(quad.map(|q| q.texture.id()));
    }

    fn show_background(&mut self, quad: &BackgroundQuad<'_>, upload: bool) -> bool {
        let mut s = self.shown.borrow_mut();
        s.asked += 1;
        let ready = match self.latency {
            None => true,
            Some(frames) => s.picture((quad.texture.id(), quad.tile, quad.stack), upload, frames),
        };
        if self.accept && ready {
            s.quads.push((quad.rect, quad.tex, quad.clip, quad.alpha));
            s.tints.push(quad.tint);
            s.textures.push(quad.texture.id());
            s.tiles.push(quad.tile);
            s.stacks.push(quad.stack);
        }
        self.accept && ready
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
    let n = b.background_head(&mut list, allowed);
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
    // tinted: baked into the picture
    let tinted = DisplayList::from_cmds(&[quad(full, WHOLE, 0xFF80_80C0, Some(&tex), SCREEN)]);
    let c = candidate(&tinted, W, H).expect("tinted");
    assert_eq!((c.quad.tint, c.quad.alpha), (0xFF_8080, 0xC0));
    // of two colors
    let mut two = quad(full, WHOLE, 0xFFFF_FFFF, Some(&tex), SCREEN);
    two.verts[3].col = 0xFF80_80FF;
    assert!(!ok(vec![two]));
    // texels with alpha, untextured, mirrored, tiled, small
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
        let bottom = b.background_head(&mut list, true);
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

/// Inside a Sinden border's margin the frame's tiled background is scaled
/// (not one texel per pixel); its layout has it as the frame without a
/// margin: the tiled picture is chosen there, placed where the frame
/// shows it.
#[test]
fn inside_a_margin_a_tiled_background_is_taken_from_the_layout() {
    use crate::core::renderer::margin::{Viewport, record_with_border};
    let _lock = crate::core::test_lock::lock();
    let mut rng = Rng(0xBAC6_002B);
    let tile = tile_texture(&mut rng, 8, 8);
    let fade = texture(&mut rng, 32, 32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let border = 5;
    let v = Viewport::new(border, border, W, H).expect("a margin");
    let list = record_with_border(&carbon_slide(&tile, &fade, &logos, 40), W, H, border);
    assert!(candidate(&list, W, H).is_none(), "scaled in the frame");
    let layout = list.layout().expect("a layout");
    let c = candidate(&layout.list, W, H).expect("one texel per pixel in the layout");
    assert!(c.quad.tile.is_some());
    assert_eq!(c.n, 2);
    let (rect, clip) = (c.quad.rect, c.quad.clip);
    let c = c.inside(&layout.viewport, list.frame_border(), W, H);
    let a = v.map_point(Vec2::new(rect[0], rect[1]));
    let b = v.map_point(Vec2::new(rect[2], rect[3]));
    assert_eq!(c.quad.rect, [a.x, a.y, b.x, b.y]);
    assert_eq!(c.quad.clip, v.map_rect(clip).intersect(&v.rect));
}

/// carbon-batocera's tint of its background (`${backgroundColor}`).
const TINT: u32 = 0x4080_C0FF;

/// carbon-batocera's background: an image (its texels bottom row first)
/// at 1.10 from the screen's corner, larger than the screen, tinted,
/// clipped to `clip`.
fn tinted_background(tex: &TextureRef, clip: Rect) -> DrawCmd {
    quad(
        [0.0, 0.0, WF * 1.1, HF * 1.1],
        [0.0, 1.0, 1.0, 0.0],
        TINT,
        Some(tex),
        clip,
    )
}

/// The textures of [`slide`]: the background, an overlay, the logos.
struct SlideTextures {
    background: TextureRef,
    overlay: TextureRef,
    logos: TextureRef,
}

impl SlideTextures {
    fn new(rng: &mut Rng) -> Self {
        Self {
            background: texture(rng, 120, 80, true, true),
            overlay: texture(rng, 40, 30, false, true),
            logos: texture(rng, 80, 40, false, true),
        }
    }
}

/// carbon-batocera's system view while its carousel slides: the system on
/// the right `edge` pixels from the screen's left (the screen's width:
/// one system), each system's still background (Batocera's `static`
/// extra) clipped to its part of the screen, an overlay in each part, the
/// logos (a strip wider than the screen) `logos` pixels along, a bar
/// over the screen's bottom.
fn slide(t: &SlideTextures, edge: i32, logos: f32) -> DisplayList {
    let left = Rect::new(0, 0, edge, H);
    let right = Rect::new(edge, 0, W - edge, H);
    let mut cmds = Vec::new();
    for (part, at) in [(left, edge - W), (right, edge)] {
        if part.is_empty() {
            continue;
        }
        #[allow(clippy::cast_precision_loss)] // (a few pixels)
        let x = at as f32;
        cmds.push(tinted_background(&t.background, part));
        cmds.push(quad(
            [x + 20.0, 10.0, x + 60.0, 40.0],
            WHOLE,
            0xFFFF_FFC0,
            Some(&t.overlay),
            part,
        ));
    }
    cmds.push(quad(
        [logos, 12.0, logos + 192.0, 52.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(&t.logos),
        SCREEN,
    ));
    cmds.push(quad([0.0, 56.0, WF, HF], WHOLE, 0x1020_30C0, None, SCREEN));
    DisplayList::from_cmds(&cmds)
}

/// The layer's background alone, under a full-screen quad of nothing
/// that moves (`at`) so that its frames are the motion's half-size ones
/// too.
fn background_alone(t: &SlideTextures, at: f32) -> DisplayList {
    DisplayList::from_cmds(&[
        tinted_background(&t.background, SCREEN),
        quad([at, 0.0, at + WF, HF], WHOLE, 0, None, SCREEN),
    ])
}

/// The slide's frames: two still, `moving` frames sliding, then still
/// ones until the motion ends; `(edge, logos)` of each.
#[allow(clippy::cast_precision_loss)] // (a few frames)
fn slide_frames(moving: i32) -> Vec<(i32, f32)> {
    let still = |n: usize| std::iter::repeat_n((70, 0.0), n);
    still(2)
        .chain((1..=moving).map(|i| (70 - 3 * i, -9.0 * i as f32)))
        .chain(std::iter::repeat_n(
            (70 - 3 * moving, -9.0 * moving as f32),
            8,
        ))
        .collect()
}

#[test]
fn a_still_tinted_background_goes_to_the_layer_under_a_motion() {
    let mut rng = Rng(0xBAC6_0021);
    let textures = SlideTextures::new(&mut rng);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    // the same frames without a layer, and the layer's picture alone
    let reference = Screen::new(false, false).with_half();
    let mut with_bg = backend(&reference);
    let alone = Screen::new(false, false).with_half();
    let mut alone_bg = backend(&alone);
    let (mut prev, mut rprev, mut uprev) =
        (DisplayList::new(), DisplayList::new(), DisplayList::new());
    let frames = slide_frames(10);
    let mut taken = Vec::new();
    let mut composed = 0;
    for (i, &(edge, logos)) in frames.iter().enumerate() {
        let list = slide(&textures, edge, logos);
        let recorded = list.len();
        prev = frame(&mut b, &list, &prev, true);
        taken.push(b.bg.active);
        if b.bg.active {
            // the layer took the first part, its twin blanked
            assert_eq!(prev.len(), recorded - 1);
            assert!(prev.cmds().iter().filter(|c| c.clip.is_empty()).count() <= 1);
        }
        with_bg.render_list(&list, &rprev, false);
        rprev = list;
        #[allow(clippy::cast_precision_loss)] // (a few frames)
        let alone_list = background_alone(&textures, i as f32);
        alone_bg.render_list(&alone_list, &uprev, false);
        uprev = alone_list;
        // a half-size frame drawn without the background, composed over
        // the background drawn alone at half the size as the core
        // composes the layer: the frame drawn with it, within rounding
        if b.bg.active && b.half_frames_shown().1 && with_bg.half_frames_shown().1 {
            let (over, alone_shown, with_shown) = (
                screen.shown.borrow(),
                alone.shown.borrow(),
                reference.shown.borrow(),
            );
            let (ui, under, want) = (&over.half, &alone_shown.half, &with_shown.half);
            assert_eq!(ui.len(), want.len());
            let worst_diff = (0..ui.len())
                .map(|p| worst(compose(ui[p], under[p]), want[p]))
                .max()
                .unwrap_or(0);
            assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
            composed += 1;
        }
    }
    // still: drawn; the motion starts at the first sliding frame (2: the
    // first frame, drawn whole, was a large one), the layer takes the
    // image from the next one, gives it back a frame before the motion
    // could end (after two calm frames: 14), and the motion ends three
    // calm frames later
    let want: Vec<bool> = (0..frames.len()).map(|i| (3..14).contains(&i)).collect();
    assert_eq!(taken, want);
    assert!(composed >= 8, "{composed} frames composed");
    // the picture: tinted, the whole screen (the two parts' clips)
    {
        let s = screen.shown.borrow();
        assert!(s.tints.iter().all(|&k| k == TINT >> 8));
        assert!(s.quads.iter().all(|q| q.2 == SCREEN && q.3 == 0xFF));
        assert_eq!(s.quads[0].0, [0.0, 0.0, WF * 1.1, HF * 1.1]);
        assert_eq!(s.quads[0].1, WHOLE);
    }
    // the frame that ends the motion is the full-size frame, exact
    assert!(!b.half_frames_shown().1 && !with_bg.half_frames_shown().1);
    let still = slide(
        &textures,
        frames[frames.len() - 1].0,
        frames[frames.len() - 1].1,
    );
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
    assert!(screen.shown.borrow().frame == exact, "the frame presented");
    assert_eq!(b.frame(), with_bg.frame());
}

#[test]
fn a_still_background_stays_in_still_frames_and_without_half_frames() {
    let mut rng = Rng(0xBAC6_0022);
    let t = SlideTextures::new(&mut rng);
    // no half-size frames on this surface: no motion, the image drawn
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let reference = Screen::new(false, false);
    let mut r = backend(&reference);
    let (mut prev, mut rprev) = (DisplayList::new(), DisplayList::new());
    for &(edge, logos) in &slide_frames(10) {
        let list = slide(&t, edge, logos);
        prev = frame(&mut b, &list, &prev, true);
        r.render_list(&list, &rprev, false);
        rprev = list;
        assert!(!b.bg.active);
        assert_eq!(b.frame(), r.frame());
    }
    assert_eq!(screen.shown.borrow().asked, 0);
}

#[test]
fn a_menu_or_a_capture_draws_the_still_background_back() {
    let mut rng = Rng(0xBAC6_0023);
    let t = SlideTextures::new(&mut rng);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let frames = slide_frames(10);
    let mut list = DisplayList::new();
    for &(edge, logos) in &frames[..7] {
        list = slide(&t, edge, logos);
        prev = frame(&mut b, &list, &prev, true);
    }
    assert!(b.bg.active);
    // a capture: the frame on display with its background, the twin's
    // part drawn by the first command's quad, bit for bit
    let exact = crate::core::renderer::software::rasterize(&list, W, H);
    for _ in 0..2 {
        let mut got = Vec::new();
        assert!(b.capture_shown(&prev, &mut |px, _, _| got = px.to_vec()));
        assert!(got == exact, "the capture");
    }
    // a menu opens: drawn in the frame at once
    let (edge, logos) = frames[7];
    frame(&mut b, &slide(&t, edge, logos), &prev, false);
    assert!(!b.bg.active);
}

#[test]
fn the_larger_bottom_image_goes_to_the_layer_with_its_copies_beside_it() {
    let mut rng = Rng(0xBAC6_0024);
    let t = SlideTextures::new(&mut rng);
    let other = texture(&mut rng, 120, 80, true, true);
    let part = |x: i32, w: i32| Rect::new(x, 0, w, H);
    // (the command shown, its copies, where)
    let chosen = |cmds: &[DrawCmd]| {
        candidate(&DisplayList::from_cmds(cmds), W, H)
            .map(|c| (c.parts[0], c.parts[1..c.n].to_vec(), c.quad.clip))
    };
    let first = tinted_background(&t.background, part(0, 40));
    let second = tinted_background(&t.background, part(40, W - 40));
    let between = quad(
        [2.0, 2.0, 30.0, 30.0],
        WHOLE,
        0xFFFF_FF80,
        None,
        part(0, 40),
    );
    // the same quad beside it, nothing drawn there before it: one picture
    assert_eq!(
        chosen(&[first.clone(), between.clone(), second.clone()]),
        Some((0, vec![2], SCREEN))
    );
    // something drawn where it goes before it: left in the frame (the
    // first part alone is less than half the screen: no layer)
    let wide = quad([2.0, 2.0, 60.0, 30.0], WHOLE, 0xFFFF_FF80, None, SCREEN);
    assert_eq!(chosen(&[first.clone(), wide, second.clone()]), None);
    // not beside it (a gap), elsewhere, of another color or texture: the
    // larger one alone
    let gap = tinted_background(&t.background, part(41, W - 41));
    assert_eq!(
        chosen(&[first.clone(), gap]),
        Some((1, vec![], part(41, W - 41)))
    );
    let mut moved = second.clone();
    moved.verts[0].pos.x += 1.0;
    moved.verts[1].pos.x += 1.0;
    assert_eq!(
        chosen(&[first.clone(), moved]),
        Some((1, vec![], part(40, W - 40)))
    );
    let mut repainted = second.clone();
    repainted.verts.iter_mut().for_each(|v| v.col = 0xFFFF_FFFF);
    assert_eq!(
        chosen(&[first.clone(), repainted]),
        Some((1, vec![], part(40, W - 40)))
    );
    let mut swapped = second.clone();
    swapped.texture = Some(other.clone());
    assert_eq!(
        chosen(&[first.clone(), swapped.clone()]),
        Some((1, vec![], part(40, W - 40)))
    );
    // the first one when it is the larger
    let big = tinted_background(&t.background, part(0, 60));
    let mut rest = tinted_background(&other, part(60, W - 60));
    rest.tex_version = other.version();
    assert_eq!(chosen(&[big.clone(), rest]), Some((0, vec![], part(0, 60))));
    // after a command drawing where it goes: not a bottom image
    let under = quad(
        [50.0, 2.0, 60.0, 12.0],
        WHOLE,
        0xFFFF_FF80,
        None,
        part(40, W - 40),
    );
    assert_eq!(
        chosen(&[first.clone(), under, swapped]),
        None,
        "the first part alone is less than half the screen"
    );
    // a vertical slide: parts one over the other
    let top = tinted_background(&t.background, Rect::new(0, 0, W, 20));
    let bottom = tinted_background(&t.background, Rect::new(0, 20, W, H - 20));
    assert_eq!(chosen(&[top, bottom]), Some((0, vec![1], SCREEN)));
}

/// carbon-batocera's system view with its default subsets (`systembackground`
/// "consoles": `bg.png` hidden), while its carousel slides: each system's
/// own background (`backgroundMachines`, an opaque picture of the console,
/// white) translated with its system, clipped to its part of the screen,
/// the static `backfade.png` (with alpha) over the whole screen, the
/// logos; `cam` in hundredths of a system.
fn machines(
    backgrounds: &[TextureRef],
    fade: &TextureRef,
    logos: &TextureRef,
    cam: i32,
) -> DisplayList {
    let mut cmds = Vec::new();
    for i in [cam.div_euclid(100), cam.div_euclid(100) + 1] {
        let at = ((i * 100 - cam) * W).div_euclid(100);
        let clip = Rect::new(at, 0, W, H).intersect(&SCREEN);
        if clip.is_empty() {
            continue;
        }
        #[allow(clippy::cast_precision_loss)] // (a few pixels)
        let x = at as f32;
        let tex = &backgrounds[i.rem_euclid(3) as usize];
        cmds.push(quad(
            [x, 0.0, x + WF, HF],
            [0.0, 1.0, 1.0, 0.0],
            0xFFFF_FFFF,
            Some(tex),
            clip,
        ));
    }
    cmds.push(quad(
        [0.0, 0.0, WF, HF],
        WHOLE,
        0xFFFF_FFFF,
        Some(fade),
        SCREEN,
    ));
    #[allow(clippy::cast_precision_loss)] // (a few pixels)
    let logos_at = -(cam as f32) * 0.4;
    cmds.push(quad(
        [logos_at, 20.0, logos_at + 192.0, 44.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(logos),
        SCREEN,
    ));
    DisplayList::from_cmds(&cmds)
}

#[test]
fn a_sliding_carousels_backgrounds_go_to_the_layer_the_larger_first() {
    let mut rng = Rng(0xBAC6_0025);
    let backgrounds: Vec<TextureRef> = (0..3)
        .map(|_| texture(&mut rng, 64, 36, true, true))
        .collect();
    let fade = texture(&mut rng, W as u32, H as u32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    let reference = Screen::new(false, false).with_half();
    let mut with_bg = backend(&reference);
    let alone = Screen::new(false, false).with_half();
    let mut alone_bg = backend(&alone);
    let (mut prev, mut rprev, mut uprev) =
        (DisplayList::new(), DisplayList::new(), DisplayList::new());
    // at rest, two steps of a held carousel, at rest again
    let cams: Vec<i32> = [0, 0]
        .into_iter()
        .chain((1..=16).map(|i| i * 12))
        .chain(std::iter::repeat_n(192, 8))
        .collect();
    let (mut taken, mut composed) = (0, 0);
    TRACE.set(Some(Vec::new()));
    for (i, &cam) in cams.iter().enumerate() {
        let list = machines(&backgrounds, &fade, &logos, cam);
        prev = frame(&mut b, &list, &prev, true);
        for l in TRACE.with_borrow_mut(|t| std::mem::take(t.as_mut().unwrap())) {
            println!("frame {i}: {l}");
        }
        with_bg.render_list(&list, &rprev, false);
        rprev = list.copy();
        // the layer's picture alone (the larger part), under a quad of
        // nothing that moves: the motion's half-size frames too
        let larger = candidate(&list, W, H).map(|c| c.parts[0]);
        let mut cmds = Vec::new();
        if let Some(h) = larger.filter(|_| b.bg.active) {
            let shown = screen.shown.borrow();
            let (_, _, clip, _) = *shown.quads.last().unwrap();
            let mut c = list.to_draw_cmds()[h].clone();
            c.clip = clip;
            c.bounds = c.bounds.intersect(&clip);
            cmds.push(c);
        }
        #[allow(clippy::cast_precision_loss)] // (a few frames)
        cmds.push(quad(
            [i as f32, 0.0, i as f32 + WF, HF],
            WHOLE,
            0,
            None,
            SCREEN,
        ));
        let alone_list = DisplayList::from_cmds(&cmds);
        alone_bg.render_list(&alone_list, &uprev, true);
        uprev = alone_list;
        if !b.bg.active {
            continue;
        }
        taken += 1;
        // the layer shows the larger part, the head of the frame or not
        assert_eq!(prev.len(), list.len() - usize::from(larger == Some(0)));
        if b.half_frames_shown().1 && with_bg.half_frames_shown().1 {
            let (over, alone_shown, with_shown) = (
                screen.shown.borrow(),
                alone.shown.borrow(),
                reference.shown.borrow(),
            );
            let worst_diff = (0..over.half.len())
                .map(|p| {
                    worst(
                        compose(over.half[p], alone_shown.half[p]),
                        with_shown.half[p],
                    )
                })
                .max()
                .unwrap_or(0);
            assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
            composed += 1;
        }
    }
    assert!(taken >= 12, "{taken} frames over the layer");
    assert!(composed >= 8, "{composed} frames composed");
    {
        let s = screen.shown.borrow();
        // each system's picture in turn
        let ids: Vec<u64> = backgrounds.iter().map(|t| t.id()).collect();
        assert!(
            ids.iter().all(|id| s.textures.contains(id)),
            "every system's picture shown"
        );
        assert!(s.tints.iter().all(|&k| k == 0xFF_FFFF));
    }
    // the frame that ends the motion is the full-size frame, exact
    assert!(!b.bg.active && !b.half_frames_shown().1);
    let still = machines(&backgrounds, &fade, &logos, 192);
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
    assert!(screen.shown.borrow().frame == exact, "the frame presented");
}

/// An opaque tile of `w` x `h` random texels, repeated (ES's `<tile>`).
fn tile_texture(rng: &mut Rng, w: u32, h: u32) -> TextureRef {
    let bytes: Vec<u8> = (0..w * h)
        .flat_map(|_| {
            let [blue, green, red, _] = rng.next().to_le_bytes();
            [blue, green, red, 255]
        })
        .collect();
    Texture::new(TextureType::Rgba, false, true, w, h, Some(&bytes))
}

/// carbon's system view (RetroPie) while its carousel slides, `cam` in
/// hundredths of a system: each system's extras translated with it (ES's
/// `renderExtras`), clipped to its part of the screen: the background
/// (`carbon_fiber.png` tiled over the screen, one texel per pixel, as
/// ES's tiled image vertices: `v` from the screen's height in tiles at
/// the top to 0), the center fade (with alpha); the carousel's band and
/// logos over everything.
fn carbon_slide(tile: &TextureRef, fade: &TextureRef, logos: &TextureRef, cam: i32) -> DisplayList {
    let mut cmds = Vec::new();
    #[allow(clippy::cast_precision_loss)] // (tile sizes)
    let (pu, pv) = (WF / tile.width() as f32, HF / tile.height() as f32);
    for i in [cam.div_euclid(100), cam.div_euclid(100) + 1] {
        let at = ((i * 100 - cam) * W).div_euclid(100);
        let part = Rect::new(at, 0, W, H).intersect(&SCREEN);
        if part.is_empty() {
            continue;
        }
        #[allow(clippy::cast_precision_loss)] // (a few pixels)
        let x = at as f32;
        cmds.push(quad(
            [x, 0.0, x + WF, HF],
            [0.0, pv, pu, 0.0],
            0xFFFF_FFFF,
            Some(tile),
            part,
        ));
        cmds.push(quad(
            [x, 16.0, x + WF, 48.0],
            WHOLE,
            0x8B00_0050,
            Some(fade),
            part,
        ));
    }
    cmds.push(quad(
        [0.0, 24.0, WF, 40.0],
        WHOLE,
        0xFFFF_FFD8,
        None,
        SCREEN,
    ));
    #[allow(clippy::cast_precision_loss)] // (a few pixels)
    let logos_at = -(cam as f32) * 0.4;
    cmds.push(quad(
        [logos_at, 26.0, logos_at + 192.0, 38.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(logos),
        SCREEN,
    ));
    DisplayList::from_cmds(&cmds)
}

#[test]
fn a_tiled_background_sliding_goes_to_the_layer_as_the_tile_repeated() {
    let mut rng = Rng(0xBAC6_0026);
    // (96 = 12 tiles: each system's tiles line up with the other's)
    let tile = tile_texture(&mut rng, 8, 8);
    let fade = texture(&mut rng, 32, 32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    let reference = Screen::new(false, false).with_half();
    let mut with_bg = backend(&reference);
    let alone = Screen::new(false, false).with_half();
    let mut alone_bg = backend(&alone);
    let (mut prev, mut rprev, mut uprev) =
        (DisplayList::new(), DisplayList::new(), DisplayList::new());
    let cams: Vec<i32> = [0, 0]
        .into_iter()
        .chain((1..=16).map(|i| i * 12))
        .chain(std::iter::repeat_n(192, 8))
        .collect();
    let (mut taken, mut composed, mut both) = (0, 0, 0);
    for (i, &cam) in cams.iter().enumerate() {
        let list = carbon_slide(&tile, &fade, &logos, cam);
        let chosen = candidate(&list, W, H).map(|c| (c.parts, c.n));
        prev = frame(&mut b, &list, &prev, true);
        with_bg.render_list(&list, &rprev, false);
        rprev = list.copy();
        // the layer's picture alone: the background's parts
        let mut cmds = Vec::new();
        if let Some((parts, n)) = chosen.filter(|_| b.bg.active) {
            let all = list.to_draw_cmds();
            cmds.extend(parts[..n].iter().map(|&p| all[p].clone()));
            both += usize::from(n == 2);
        }
        #[allow(clippy::cast_precision_loss)] // (a few frames)
        cmds.push(quad(
            [i as f32, 0.0, i as f32 + WF, HF],
            WHOLE,
            0,
            None,
            SCREEN,
        ));
        let alone_list = DisplayList::from_cmds(&cmds);
        alone_bg.render_list(&alone_list, &uprev, true);
        uprev = alone_list;
        if !b.bg.active {
            continue;
        }
        taken += 1;
        if b.half_frames_shown().1 && with_bg.half_frames_shown().1 {
            let (over, alone_shown, with_shown) = (
                screen.shown.borrow(),
                alone.shown.borrow(),
                reference.shown.borrow(),
            );
            let worst_diff = (0..over.half.len())
                .map(|p| {
                    worst(
                        compose(over.half[p], alone_shown.half[p]),
                        with_shown.half[p],
                    )
                })
                .max()
                .unwrap_or(0);
            assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
            composed += 1;
        }
    }
    assert!(taken >= 12, "{taken} frames over the layer");
    assert!(composed >= 8, "{composed} frames composed");
    assert!(both >= 8, "{both} frames with both systems' parts");
    {
        // one picture all along: the tile repeated over the screen and one
        // tile more, the same phase wherever the systems are, placed over
        // the screen
        let s = screen.shown.borrow();
        let first = s.tiles[0].expect("a tiled picture");
        assert!(s.tiles.iter().all(|t| *t == Some(first)));
        assert_eq!((first.width, first.height), (W as u32 + 8, H as u32 + 8));
        assert!(!first.down);
        for q in &s.quads {
            let [x0, y0, x1, y1] = q.0;
            assert_eq!(q.1, WHOLE);
            assert!(x0 <= 0.0 && x0 > -8.0 && y0 <= 0.0 && x1 >= WF && y1 >= HF);
        }
    }
    // the frame that ends the motion is the full-size frame, exact
    assert!(!b.bg.active && !b.half_frames_shown().1);
    let still = carbon_slide(&tile, &fade, &logos, 192);
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
    assert!(screen.shown.borrow().frame == exact, "the frame presented");
}

#[test]
fn a_tiled_background_is_taken_one_texel_per_pixel_only() {
    let mut rng = Rng(0xBAC6_0027);
    let tile = tile_texture(&mut rng, 8, 8);
    let tiling = |cmd: DrawCmd| {
        let list = DisplayList::from_cmds(&[cmd]);
        candidate(&list, W, H).map(|c| c.quad.tile)
    };
    // ES's tiled image over the screen: the tile repeated
    let es = quad(
        [0.0, 0.0, WF, HF],
        [0.0, 8.0, 12.0, 0.0],
        0xFFFF_FFFF,
        Some(&tile),
        SCREEN,
    );
    let t = tiling(es.clone()).flatten().expect("tiled");
    // (its top pixel samples the stored row 8 - 1, the rows going up)
    assert_eq!((t.col, t.row, t.down), (0, 7, false));
    // scaled (two texels per pixel), off whole pixels, not repeated
    let scaled = quad(
        [0.0, 0.0, WF, HF],
        [0.0, 16.0, 24.0, 0.0],
        0xFFFF_FFFF,
        Some(&tile),
        SCREEN,
    );
    assert_eq!(tiling(scaled), None);
    let mut half_pixel = es.clone();
    half_pixel.verts.iter_mut().for_each(|v| v.pos.x += 0.5);
    assert_eq!(tiling(half_pixel), None);
    let clamped = texture(&mut rng, 8, 8, true, false);
    let mut not_repeated = es.clone();
    not_repeated.texture = Some(clamped);
    assert_eq!(tiling(not_repeated), None);
    // an image drawn once is not tiled
    let once = quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FFFF, Some(&tile), SCREEN);
    assert_eq!(tiling(once), Some(None));
}

#[test]
fn a_capture_draws_a_tiled_background_back_exactly() {
    let mut rng = Rng(0xBAC6_0028);
    let tile = tile_texture(&mut rng, 8, 8);
    let fade = texture(&mut rng, 32, 32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut list = DisplayList::new();
    for cam in [0, 0, 12, 24, 36, 48, 60] {
        list = carbon_slide(&tile, &fade, &logos, cam);
        prev = frame(&mut b, &list, &prev, true);
    }
    assert!(b.bg.active);
    let exact = crate::core::renderer::software::rasterize(&list, W, H);
    let mut got = Vec::new();
    assert!(b.capture_shown(&prev, &mut |px, _, _| got = px.to_vec()));
    assert!(got == exact, "the capture");
}

#[test]
fn a_held_carousels_pictures_are_not_uploaded() {
    // carbon-batocera held on the board: a new system's picture larger
    // every three frames; uploads take two frames: none is asked for (they
    // would cost the frames more than they give), the layer stays off
    let mut rng = Rng(0xBAC6_0029);
    let backgrounds: Vec<TextureRef> = (0..3)
        .map(|_| texture(&mut rng, 64, 36, true, true))
        .collect();
    let fade = texture(&mut rng, W as u32, H as u32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half().with_latency(2);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    for cam in [0, 0].into_iter().chain((1..=24).map(|i| i * 34)) {
        prev = frame(
            &mut b,
            &machines(&backgrounds, &fade, &logos, cam),
            &prev,
            true,
        );
        assert!(!b.bg.active);
    }
    assert!(b.half_frames_shown().1, "a motion");
    assert_eq!(screen.shown.borrow().uploads, 0);
}

#[test]
fn a_tiled_picture_is_made_at_rest_and_shown_at_once() {
    // carbon's tiled fiber: one picture for every system, made while the
    // screen rests (the view's first frames), shown from the motion's
    // first frames that want it, and in the next motions
    let mut rng = Rng(0xBAC6_002A);
    let tile = tile_texture(&mut rng, 8, 8);
    let fade = texture(&mut rng, 32, 32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half().with_latency(2);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut first = None;
    for (i, cam) in [0, 0, 0, 0]
        .into_iter()
        .chain((1..=20).map(|i| i * 9))
        .enumerate()
    {
        prev = frame(
            &mut b,
            &carbon_slide(&tile, &fade, &logos, cam),
            &prev,
            true,
        );
        if b.bg.active && first.is_none() {
            first = Some(i);
        }
    }
    {
        let s = screen.shown.borrow();
        assert_eq!(s.uploads, 1);
        assert!(s.prepared >= 3, "made at rest");
    }
    // (as soon as the layer wants it: no wait for an upload)
    let first = first.expect("shown");
    assert!(first <= 7, "first shown at {first}");
    assert!(b.bg.active);
    // the next motion finds it there at once
    for cam in std::iter::repeat_n(180, 8).chain((1..=6).map(|i| 180 + i * 9)) {
        prev = frame(
            &mut b,
            &carbon_slide(&tile, &fade, &logos, cam),
            &prev,
            true,
        );
    }
    assert!(b.bg.active);
    assert_eq!(screen.shown.borrow().uploads, 1);
}

/// A probe of a real theme on this machine (not in the repository): the
/// theme set at `MISTERSTATION_PROBE_THEME` (a folder holding the set,
/// e.g. carbon-batocera) drives the system view at 1920x1080 over a
/// software renderer whose surface has the layer and half-size frames,
/// Right held; prints what `background` decided at each frame.
/// A 24x24 texture of one texel value (knulli's `white.png`), its bytes
/// `[r, g, b, a]`.
fn uniform_texture(rgba: [u8; 4]) -> TextureRef {
    uniform_sized(rgba, 24)
}

/// A `size` x `size` texture of one texel value.
fn uniform_sized(rgba: [u8; 4], size: u32) -> TextureRef {
    let bytes: Vec<u8> = std::iter::repeat_n(rgba, (size * size) as usize)
        .flatten()
        .collect();
    Texture::new(TextureType::Rgba, true, false, size, size, Some(&bytes))
}

/// A quad with its own corner colors (`0xRRGGBBAA`): top-left,
/// bottom-left, top-right, bottom-right.
fn gradient(
    rect: [f32; 4],
    colors: [u32; 4],
    texture: Option<&TextureRef>,
    clip: Rect,
    smooth: bool,
) -> DrawCmd {
    let [x0, y0, x1, y1] = rect;
    let v = |x: f32, y: f32, u: f32, t: f32, col: u32| {
        Vertex::new(Vec2::new(x, y), Vec2::new(u, t), col)
    };
    let mut cmd = shape(
        vec![
            v(x0, y0, 0.0, 0.0, colors[0]),
            v(x0, y1, 0.0, 1.0, colors[1]),
            v(x1, y0, 1.0, 0.0, colors[2]),
            v(x1, y1, 1.0, 1.0, colors[3]),
        ],
        texture,
        clip,
    );
    cmd.smooth = smooth;
    cmd
}

/// knulli's system background at `x`, `y` (`w` x `h`): `hide` (the theme's
/// base color over `white.png`, which is not white), `colorTop` and
/// `colorBottom` (vertical gradients of the main color, each half of it),
/// `colorMask` (smooth, the base color fading to the main color across:
/// the corners the theme's `gradientType="vertical"` gives), clipped to
/// `clip`.
fn knulli_stack(white: &TextureRef, at: (f32, f32), size: (f32, f32), clip: Rect) -> Vec<DrawCmd> {
    let ((x, y), (w, h)) = (at, size);
    let mid = y + h / 2.0;
    let (main0, main13, base7f) = (0x4E97_D100, 0x4E97_D113, 0x1212_127F);
    vec![
        quad([x, y, x + w, y + h], WHOLE, 0x1212_12FF, Some(white), clip),
        gradient(
            [x, y, x + w, mid],
            [main0, main13, main0, main13],
            Some(white),
            clip,
            false,
        ),
        gradient(
            [x, mid, x + w, y + h],
            [main13, main0, main13, main0],
            Some(white),
            clip,
            false,
        ),
        gradient(
            [x, y, x + w, y + h],
            [base7f, base7f, main0, main0],
            Some(white),
            clip,
            true,
        ),
    ]
}

/// The knulli color: `white.png` in the board's theme.
const KNULLI_WHITE: [u8; 4] = [0xFF, 0xF1, 0xE8, 0xFF];

/// The picture of `stack` at its quad's place (`rect`, on whole pixels)
/// where `clip` shows it, else opaque black: what the layer shows.
fn placed(stack: &ColorStack, rect: [f32; 4], clip: Rect) -> Vec<u32> {
    let mut out = vec![0xFF00_0000; (W * H) as usize];
    let mut row = vec![0; stack.width() as usize];
    #[allow(clippy::cast_possible_truncation)] // (whole pixels)
    let (x0, y0) = (rect[0] as i32, rect[1] as i32);
    for y in clip.y..clip.y + clip.h {
        stack.row(u32::try_from(y - y0).unwrap(), &mut row);
        for x in clip.x..clip.x + clip.w {
            out[usize::try_from(y * W + x).unwrap()] = row[usize::try_from(x - x0).unwrap()];
        }
    }
    out
}

#[test]
fn a_color_stacks_picture_is_what_the_frame_draws() {
    let mut rng = Rng(0xBAC6_0031);
    let mut layers_seen = [0; 5];
    for round in 0..300 {
        // the bottom image: at least half the screen, on whole pixels
        let (bw, bh) = (72 + rng.next() % 25, 48 + rng.next() % 17);
        let bx = rng.next() % (W.unsigned_abs() - bw + 1);
        let by = rng.next() % (H.unsigned_abs() - bh + 1);
        let float = |v: u32| f32::from(u16::try_from(v).unwrap());
        let (bx, by, bw, bh) = (float(bx), float(by), float(bw), float(bh));
        let [red, green, blue, _] = rng.next().to_le_bytes();
        let white = uniform_texture([red, green, blue, 255]);
        let col = rng.next() | 0xFF;
        let mut cmds = vec![quad(
            [bx, by, bx + bw, by + bh],
            WHOLE,
            col,
            Some(&white),
            SCREEN,
        )];
        // its layers: inside it, on quarter pixels, of one color or a
        // gradient along an axis, untextured or of one texel (with alpha)
        let n = 1 + rng.next() as usize % 4;
        for _ in 0..n {
            let quarter = |v: u32| float(v) / 4.0;
            let lx0 = bx + quarter(rng.next() % (4 * f32_u32(bw) - 8));
            let lx1 = (lx0 + 1.0 + quarter(rng.next() % (4 * f32_u32(bw)))).min(bx + bw);
            let ly0 = by + quarter(rng.next() % (4 * f32_u32(bh) - 8));
            let ly1 = (ly0 + 1.0 + quarter(rng.next() % (4 * f32_u32(bh)))).min(by + bh);
            let alpha = |rng: &mut Rng| match rng.next() % 4 {
                0 => 0,
                1 => 0xFF,
                _ => rng.next() & 0xFF,
            };
            // (a quad of nothing stays in the frame: not one)
            let (first, second) = (
                rng.next() & 0xFFFF_FF00 | alpha(&mut rng).max(1),
                rng.next() & 0xFFFF_FF00 | alpha(&mut rng),
            );
            let colors = match rng.next() % 3 {
                0 => [first; 4],
                1 => [first, second, first, second],
                _ => [first, first, second, second],
            };
            let tex = (rng.next().is_multiple_of(2)).then(|| {
                let mut texel = rng.next().to_le_bytes();
                texel[3] = u8::try_from(alpha(&mut rng)).unwrap();
                // (one texel: magnified however small the layer)
                uniform_sized(texel, 1)
            });
            cmds.push(gradient(
                [lx0, ly0, lx1, ly1],
                colors,
                tex.as_ref(),
                SCREEN,
                rng.next().is_multiple_of(2),
            ));
        }
        let list = DisplayList::from_cmds(&cmds);
        let c = candidate(&list, W, H).expect("a bottom image");
        let stack = c.quad.stack.expect("its color layers");
        assert_eq!(c.runs[0], 1 + n, "round {round}");
        layers_seen[n] += 1;
        assert_eq!((stack.width(), stack.height()), (f32_u32(bw), f32_u32(bh)));
        // each row of the picture is the frame's, bit for bit
        let frame = crate::core::renderer::software::rasterize(&list, W, H);
        let cover = Rect::new(f32_i32(bx), f32_i32(by), f32_i32(bw), f32_i32(bh));
        let picture = placed(&stack, [bx, by, bx + bw, by + bh], cover);
        for y in cover.y..cover.y + cover.h {
            for x in cover.x..cover.x + cover.w {
                let i = usize::try_from(y * W + x).unwrap();
                assert_eq!(
                    picture[i],
                    frame[i],
                    "round {round}: pixel {x}, {y} of {}",
                    describe(&list)
                );
            }
        }
    }
    assert!(layers_seen[1..].iter().all(|&k| k > 20), "{layers_seen:?}");
}

/// `v`, a whole number of pixels, as an integer.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn f32_u32(v: f32) -> u32 {
    v as u32
}

#[allow(clippy::cast_possible_truncation)]
fn f32_i32(v: f32) -> i32 {
    v as i32
}

#[test]
fn only_layers_the_renderer_draws_by_rows_or_columns_join_the_bottom_image() {
    let white = uniform_texture(KNULLI_WHITE);
    let mut rng = Rng(0xBAC6_0032);
    let noise = texture(&mut rng, 8, 8, false, true);
    let full = [0.0, 0.0, WF, HF];
    let runs = |cmds: Vec<DrawCmd>| {
        candidate(&DisplayList::from_cmds(&cmds), W, H).map(|c| (c.runs[0], c.quad.stack.is_some()))
    };
    let base = quad(full, WHOLE, 0x1212_12FF, Some(&white), SCREEN);
    let fade = |rect: [f32; 4], tex: Option<&TextureRef>, clip: Rect| {
        gradient(
            rect,
            [0x4E97_D100, 0x4E97_D140, 0x4E97_D100, 0x4E97_D140],
            tex,
            clip,
            false,
        )
    };
    // knulli's four: one picture
    assert_eq!(
        runs(knulli_stack(&white, (0.0, 0.0), (WF, HF), SCREEN)),
        Some((4, true))
    );
    // a layer, untextured too
    assert_eq!(
        runs(vec![base.clone(), fade(full, None, SCREEN)]),
        Some((2, true))
    );
    // up to the first that is not one: four corners of their own, a
    // texture of several texels, another clip, past the bottom image, a
    // texture repeated, minified to its mip levels
    let corners = gradient(
        full,
        [0x1111_1180, 0x2222_2280, 0x3333_3380, 0x4444_4480],
        None,
        SCREEN,
        false,
    );
    let repeated = {
        let bytes = [KNULLI_WHITE; 4].concat();
        Texture::new(TextureType::Rgba, false, true, 2, 2, Some(&bytes))
    };
    let mut minified = fade(full, Some(&white), SCREEN);
    for v in &mut minified.verts {
        v.tex = Vec2::new(v.tex.x * 8.0, v.tex.y * 8.0);
    }
    for (k, other) in [
        corners,
        fade(full, Some(&noise), SCREEN),
        fade(full, None, Rect::new(0, 0, W, H - 1)),
        fade([0.0, 0.0, WF + 1.0, HF], None, SCREEN),
        fade(full, Some(&repeated), SCREEN),
        minified,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            runs(vec![base.clone(), fade(full, None, SCREEN), other.clone()]),
            Some((2, true)),
            "layer {k}"
        );
        assert_eq!(runs(vec![base.clone(), other]), Some((1, false)));
    }
    // a bottom image of several texels, or translucent: no layers
    let picture = quad(
        full,
        WHOLE,
        0xFFFF_FFFF,
        Some(&texture(&mut rng, 8, 8, true, true)),
        SCREEN,
    );
    assert_eq!(
        runs(vec![picture, fade(full, None, SCREEN)]),
        Some((1, false))
    );
    let translucent = quad(full, WHOLE, 0x1212_12C0, Some(&white), SCREEN);
    assert_eq!(
        runs(vec![translucent, fade(full, None, SCREEN)]),
        Some((1, false))
    );
    // a quad of nothing (the carousel's transparent rectangle) stays in
    // the frame: the same picture with or without it
    let nothing = quad(full, WHOLE, 0, None, SCREEN);
    assert_eq!(
        runs(vec![
            base.clone(),
            fade(full, None, SCREEN),
            nothing.clone(),
            fade(full, None, SCREEN)
        ]),
        Some((2, true))
    );
    assert_eq!(runs(vec![base.clone(), nothing]), Some((1, false)));
    // at most four layers
    let mut five = vec![base];
    five.extend(std::iter::repeat_n(fade(full, None, SCREEN), 5));
    assert_eq!(runs(five), Some((5, true)));
}

/// knulli's system view while its carousel slides (the systems side by
/// side, `cam` in hundredths of a system, on fractional pixels): each
/// system's background stack translated with it, the leaving one clipped
/// to the screen, the entering one from its first pixel
/// (`render_extras_batocera`), the carousel's transparent rectangle, a
/// logo with alpha sliding faster.
fn knulli_slide(white: &TextureRef, logo: &TextureRef, cam: i32) -> DisplayList {
    let mut cmds = Vec::new();
    for i in [cam.div_euclid(100), cam.div_euclid(100) + 1] {
        #[allow(clippy::cast_precision_loss)] // (a few hundredths)
        let x = (i * 100 - cam) as f32 * WF / 100.0;
        let clip = Rect::new(pixels(x, x + WF).0.max(0), 0, W, H).intersect(&SCREEN);
        if clip.is_empty() {
            continue;
        }
        cmds.extend(knulli_stack(white, (x, 0.0), (WF, HF), clip));
    }
    cmds.push(quad([0.0, 0.0, WF, HF], WHOLE, 0, None, SCREEN));
    #[allow(clippy::cast_precision_loss)] // (a few pixels)
    let at = 20.0 - cam as f32 * 0.37;
    cmds.push(quad(
        [at, 16.0, at + 60.0, 40.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(logo),
        SCREEN,
    ));
    DisplayList::from_cmds(&cmds)
}

#[test]
fn a_sliding_color_stack_goes_to_the_layer_as_one_picture() {
    let mut rng = Rng(0xBAC6_0033);
    let white = uniform_texture(KNULLI_WHITE);
    let logo = texture(&mut rng, 40, 20, false, true);
    let screen = Screen::new(true, true).with_half().with_latency(2);
    let mut b = backend(&screen);
    let reference = Screen::new(false, false).with_half();
    let mut with_bg = backend(&reference);
    let alone = Screen::new(false, false).with_half();
    let mut alone_bg = backend(&alone);
    let (mut prev, mut rprev, mut uprev) =
        (DisplayList::new(), DisplayList::new(), DisplayList::new());
    // at rest, two steps of a held carousel (fractional pixels), at rest
    let cams: Vec<i32> = [0, 0, 0]
        .into_iter()
        .chain((1..=17).map(|i| i * 11))
        .chain(std::iter::repeat_n(187, 8))
        .collect();
    let (mut taken, mut composed) = (0, 0);
    for (i, &cam) in cams.iter().enumerate() {
        let list = knulli_slide(&white, &logo, cam);
        let recorded = list.len();
        prev = frame(&mut b, &list, &prev, true);
        with_bg.render_list(&list, &rprev, false);
        rprev = list.copy();
        // the layer's picture alone: the larger system's stack where the
        // layer shows it, under a quad of nothing that moves
        let larger = candidate(&list, W, H).map(|c| (c.parts[0], c.runs[0]));
        let mut cmds = Vec::new();
        if let Some((h, run)) = larger.filter(|_| b.bg.active) {
            let shown = screen.shown.borrow();
            let (_, _, clip, _) = *shown.quads.last().unwrap();
            for mut c in list.to_draw_cmds()[h..h + run].iter().cloned() {
                c.clip = clip;
                c.bounds = c.bounds.intersect(&clip);
                cmds.push(c);
            }
        }
        #[allow(clippy::cast_precision_loss)] // (a few frames)
        cmds.push(quad(
            [i as f32, 0.0, i as f32 + WF, HF],
            WHOLE,
            0,
            None,
            SCREEN,
        ));
        let alone_list = DisplayList::from_cmds(&cmds);
        alone_bg.render_list(&alone_list, &uprev, true);
        uprev = alone_list;
        if !b.bg.active {
            continue;
        }
        taken += 1;
        // the larger system's four commands leave the frame (the first
        // dropped, the others blanked)
        let (h, run) = larger.unwrap();
        assert_eq!(run, 4);
        assert_eq!(prev.len(), recorded - usize::from(h == 0));
        let blank = prev.cmds().iter().filter(|c| c.clip.is_empty()).count();
        assert_eq!(blank, if h == 0 { 3 } else { 4 }, "frame {i}");
        if b.half_frames_shown().1 && with_bg.half_frames_shown().1 {
            let (over, alone_shown, with_shown) = (
                screen.shown.borrow(),
                alone.shown.borrow(),
                reference.shown.borrow(),
            );
            let worst_diff = (0..over.half.len())
                .map(|p| {
                    worst(
                        compose(over.half[p], alone_shown.half[p]),
                        with_shown.half[p],
                    )
                })
                .max()
                .unwrap_or(0);
            assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
            composed += 1;
        }
    }
    assert!(taken >= 12, "{taken} frames over the layer");
    assert!(composed >= 8, "{composed} frames composed");
    {
        // one picture for both systems, made while the screen rested
        let s = screen.shown.borrow();
        assert!(s.stacks.iter().all(|t| t.is_some() && *t == s.stacks[0]));
        assert_eq!(s.uploads, 1);
        assert!(s.prepared > 0);
        assert!(s.quads.iter().all(|q| q.1 == WHOLE && q.3 == 0xFF));
    }
    // the frame that ends the motion is the full-size frame, exact
    assert!(!b.bg.active && !b.half_frames_shown().1);
    let still = knulli_slide(&white, &logo, 187);
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
    assert!(screen.shown.borrow().frame == exact, "the frame presented");
}

/// [`knulli_slide`] with the systems one over the other (`slideType`
/// vertical), `cam` in hundredths of a system, on whole pixels: a command
/// wholly off the screen is not recorded (the leaving system's top band,
/// here a quarter of it, while most of the system still shows).
fn knulli_vertical(white: &TextureRef, cam: i32) -> DisplayList {
    let mut cmds = Vec::new();
    for i in [cam.div_euclid(100), cam.div_euclid(100) + 1] {
        let at = ((i * 100 - cam) * H).div_euclid(100);
        #[allow(clippy::cast_precision_loss)] // (a few pixels)
        let y = at as f32;
        let clip = Rect::new(0, at.max(0), W, H).intersect(&SCREEN);
        let mut stack = knulli_stack(white, (0.0, y), (WF, HF), clip);
        // (the top band: a quarter of the system)
        stack[1].verts[1].pos.y = y + HF / 4.0;
        stack[1].verts[3].pos.y = y + HF / 4.0;
        for c in stack {
            let shows =
                c.verts.iter().any(|v| v.pos.y > 0.0) && c.verts.iter().any(|v| v.pos.y < HF);
            if shows && !clip.is_empty() {
                cmds.push(c);
            }
        }
    }
    DisplayList::from_cmds(&cmds)
}

#[test]
fn a_color_stack_partly_off_the_screen_is_the_same_picture() {
    let white = uniform_texture(KNULLI_WHITE);
    let screen = Screen::new(true, true).with_half().with_latency(2);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let cams: Vec<i32> = [0, 0, 0]
        .into_iter()
        .chain((1..=12).map(|i| i * 4))
        .chain(std::iter::repeat_n(48, 8))
        .collect();
    let mut partial = 0;
    for &cam in &cams {
        let list = knulli_vertical(&white, cam);
        // (the upper system larger, its top band off the screen)
        let c = candidate(&list, W, H);
        if c.as_ref()
            .is_some_and(|c| c.parts[0] == 0 && c.runs[0] == 3)
        {
            partial += 1;
        }
        prev = frame(&mut b, &list, &prev, true);
    }
    assert!(partial >= 3, "{partial} frames with a partial stack");
    let s = screen.shown.borrow();
    assert!(s.stacks.len() >= 8);
    assert!(s.stacks.iter().all(|t| t.is_some() && *t == s.stacks[0]));
    assert_eq!(s.uploads, 1);
}

#[test]
fn overlapping_copies_leave_the_later_one_in_the_frame() {
    // the layer under full-size frames (no half-size ones): a stack moving
    // by whole pixels, another system's drawn over part of it
    let white = uniform_texture(KNULLI_WHITE);
    let screen = Screen::new(true, true);
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut taken = 0;
    for i in 0..8u8 {
        let x = -f32::from(i);
        let mut cmds = knulli_stack(&white, (x, 0.0), (WF, HF), SCREEN);
        cmds.extend(knulli_stack(&white, (x + 70.0, 0.0), (WF, HF), SCREEN));
        cmds.push(quad(
            [30.0, 20.0, 50.0, 40.0],
            WHOLE,
            0x2040_60A0,
            None,
            SCREEN,
        ));
        let list = DisplayList::from_cmds(&cmds);
        prev = frame(&mut b, &list, &prev, true);
        if !b.bg.active {
            continue;
        }
        taken += 1;
        // the first system's stack in the layer, the second one drawn over
        // it: the frame composed over the picture is the frame
        let shown = screen.shown.borrow();
        let (rect, _, clip, _) = *shown.quads.last().unwrap();
        let stack = shown.stacks.last().unwrap().unwrap();
        assert_eq!(rect[0], x);
        let picture = placed(&stack, rect, clip);
        let exact = crate::core::renderer::software::rasterize(&list, W, H);
        let ui = b.frame();
        let worst_diff = (0..ui.len())
            .map(|p| worst(compose(ui[p], picture[p]), exact[p]))
            .max()
            .unwrap_or(0);
        assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
    }
    assert!(taken >= 4, "{taken} frames over the layer");
}

#[test]
fn a_capture_draws_a_color_stack_back_exactly() {
    let mut rng = Rng(0xBAC6_0034);
    let white = uniform_texture(KNULLI_WHITE);
    let logo = texture(&mut rng, 40, 20, false, true);
    let screen = Screen::new(true, true).with_half();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let mut list = DisplayList::new();
    for cam in [0, 0, 11, 22, 33, 44, 55] {
        list = knulli_slide(&white, &logo, cam);
        prev = frame(&mut b, &list, &prev, true);
    }
    assert!(b.bg.active);
    let exact = crate::core::renderer::software::rasterize(&list, W, H);
    for _ in 0..2 {
        let mut got = Vec::new();
        assert!(b.capture_shown(&prev, &mut |px, _, _| got = px.to_vec()));
        assert!(got == exact, "the capture");
    }
}

#[test]
#[ignore = "probe: needs a theme set on this machine"]
fn probe_a_real_themes_system_view() {
    use crate::app::views::system_view::SystemView;
    use crate::app::views::view_controller::test_util::{key, keyboard, load_systems, setup};
    use crate::core::gui_component::GuiComponent as _;
    use crate::core::math::Transform;
    use crate::core::renderer;
    let Some(theme) = std::env::var_os("MISTERSTATION_PROBE_THEME") else {
        eprintln!("SKIPPED probe_a_real_themes_system_view: MISTERSTATION_PROBE_THEME unset");
        return;
    };
    let theme = std::path::PathBuf::from(theme);
    let env = setup();
    let home = crate::core::utils::file_system_util::get_home_path();
    let themes = format!("{home}/.emulationstation/themes");
    std::fs::create_dir_all(&themes).unwrap();
    let name = theme.file_name().unwrap().to_str().unwrap().to_owned();
    std::os::unix::fs::symlink(&theme, format!("{themes}/{name}")).unwrap();
    crate::core::settings::set_string("ThemeSet", &name);
    let (w, h) = (1920, 1080);
    // as the board: two frames to upload a picture, camera pages, the
    // Sinden border's margin (`PROBE_BORDER` pixels, 0: none)
    let mut screen = Screen::new(true, true).with_half().with_latency(2);
    screen.layers = Layers::Board;
    let border: i32 = std::env::var("PROBE_BORDER")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    renderer::init(
        renderer::Geometry {
            window_width: w,
            window_height: h,
            screen_width: w,
            screen_height: h,
            ..Default::default()
        },
        Box::new(SoftwareBackend::new(w, h, Box::new(screen.clone()))),
    );
    // the board's settings
    crate::core::settings::set_int("MaxVRAM", 128);
    crate::core::settings::set_bool("ThreadedLoading", true);
    crate::core::settings::set_bool("SortAllSystems", true);
    crate::core::settings::set_string("TransitionStyle", "auto");
    let systems: Vec<(&str, &str)> = ["nes", "snes", "megadrive", "psx", "arcade", "gb"]
        .iter()
        .map(|s| (*s, ""))
        .collect();
    for (s, _) in &systems {
        env.write(&format!("{s}/a.nes"), "");
    }
    load_systems(&env, &systems);
    let mut v = SystemView::new();
    v.on_show();
    TRACE.set(Some(Vec::new()));
    let config = keyboard();
    let frames: usize = std::env::var("PROBE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    for i in 0..frames {
        if i == 4 {
            v.input(&config, key("right", 1));
        }
        v.update(50);
        renderer::allow_background_layer(true);
        renderer::set_screen_margin(border, border);
        renderer::set_matrix(&Transform::IDENTITY);
        v.render(&Transform::IDENTITY);
        if border > 0 {
            // (the gun manager's `render_borders`)
            renderer::set_screen_margin(0, 0);
            renderer::set_matrix(&Transform::IDENTITY);
            renderer::set_frame_border(crate::core::renderer::FrameBorder {
                left: border,
                top: border,
                right: border,
                bottom: border,
                color: 0xFF_FFFF,
            });
            #[allow(clippy::cast_precision_loss)] // (screen sizes)
            let (fw, fh, b) = (w as f32, h as f32, border as f32);
            for (x, y, rw, rh) in [
                (0.0, 0.0, fw, b),
                (fw - b, 0.0, b, fh),
                (0.0, fh - b, fw, b),
                (0.0, 0.0, b, fh),
            ] {
                renderer::draw_rect(x, y, rw, rh, 0xFFFF_FFFF, 0xFFFF_FFFF);
            }
            renderer::set_screen_margin(border, border);
        }
        renderer::swap_buffers();
        let lines = TRACE.with_borrow_mut(|t| std::mem::take(t.as_mut().unwrap()));
        for l in lines {
            println!("frame {i}: {l}");
        }
        let s = screen.shown.borrow();
        println!(
            "frame {i}: asked {} halves {} uploads {}",
            s.asked, s.halves, s.uploads
        );
    }
    TRACE.set(None);
    drop(renderer::deinit());
}

/// A cross-fade of two systems' pictures at step `t` of 8 (ABI 1.7's
/// case): the outgoing picture `a` fading out, the incoming one `b` over
/// it fading in and sliding in from the right, then a translucent fade
/// and logos that move.
fn crossfade(
    a: &TextureRef,
    b: &TextureRef,
    fade: &TextureRef,
    logos: &TextureRef,
    t: i32,
) -> DisplayList {
    let (out_alpha, in_alpha) = (0xFE - 0x10 * t as u32, 0x10 * t as u32);
    #[allow(clippy::cast_precision_loss)] // (a few pixels)
    let x = (8 - t) as f32 * 1.5;
    let flip = [0.0, 1.0, 1.0, 0.0];
    let mut cmds = vec![
        quad(
            [0.0, 0.0, WF, HF],
            flip,
            0xFFFF_FF00 | out_alpha,
            Some(a),
            SCREEN,
        ),
        quad(
            [x, 0.0, x + WF, HF],
            flip,
            0xFFFF_FF00 | in_alpha,
            Some(b),
            SCREEN,
        ),
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FFFF, Some(fade), SCREEN),
    ];
    #[allow(clippy::cast_precision_loss)] // (a few pixels)
    let logos_at = -(t as f32) * 6.0;
    cmds.push(quad(
        [logos_at, 20.0, logos_at + 192.0, 44.0],
        WHOLE,
        0xFFFF_FFFF,
        Some(logos),
        SCREEN,
    ));
    DisplayList::from_cmds(&cmds)
}

#[test]
fn a_cross_fade_goes_to_the_two_picture_layers_under_a_motion() {
    let mut rng = Rng(0xBAC6_0170);
    let a = texture(&mut rng, 64, 36, true, true);
    let bt = texture(&mut rng, 64, 36, true, true);
    let fade = texture(&mut rng, W as u32, H as u32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half().with_pairs();
    let mut b = backend(&screen);
    let reference = Screen::new(false, false).with_half();
    let mut with_bg = backend(&reference);
    let alone = Screen::new(false, false).with_half();
    let mut alone_bg = backend(&alone);
    let (mut prev, mut rprev, mut uprev) =
        (DisplayList::new(), DisplayList::new(), DisplayList::new());
    let steps: Vec<i32> = [0, 0].into_iter().chain(1..=8).chain([8; 6]).collect();
    let (mut paired, mut composed) = (0, 0);
    for (i, &t) in steps.iter().enumerate() {
        let list = crossfade(&a, &bt, &fade, &logos, t);
        let before = screen.shown.borrow().pairs.len();
        prev = frame(&mut b, &list, &prev, true);
        with_bg.render_list(&list, &rprev, false);
        rprev = list.copy();
        let pair = screen.shown.borrow().pairs.len() > before;
        // the two pictures alone, as the layers compose them, under a quad
        // of nothing that moves (the motion's half-size frames too)
        let mut cmds = Vec::new();
        if pair {
            cmds.extend(list.to_draw_cmds()[..2].iter().cloned());
        }
        #[allow(clippy::cast_precision_loss)] // (a few frames)
        cmds.push(quad(
            [i as f32, 0.0, i as f32 + WF, HF],
            WHOLE,
            0,
            None,
            SCREEN,
        ));
        let alone_list = DisplayList::from_cmds(&cmds);
        alone_bg.render_list(&alone_list, &uprev, true);
        uprev = alone_list;
        if !pair {
            continue;
        }
        paired += 1;
        // both pictures left the frame
        assert_eq!(prev.len(), list.len() - 1, "frame {i}");
        assert!(prev.cmds()[0].verts.is_empty() || prev.len() == list.len() - 1);
        {
            let s = screen.shown.borrow();
            let [lower, upper] = *s.pairs.last().unwrap();
            assert_eq!(
                (lower.0, upper.0),
                (a.id(), bt.id()),
                "frame {i}: the outgoing one under"
            );
            assert_eq!((lower.3, upper.3), (0xFE - 0x10 * t as u8, 0x10 * t as u8));
        }
        if b.half_frames_shown().1 && with_bg.half_frames_shown().1 {
            let (over, alone_shown, with_shown) = (
                screen.shown.borrow(),
                alone.shown.borrow(),
                reference.shown.borrow(),
            );
            let worst_diff = (0..over.half.len())
                .map(|p| {
                    worst(
                        compose(over.half[p], alone_shown.half[p]),
                        with_shown.half[p],
                    )
                })
                .max()
                .unwrap_or(0);
            assert!(worst_diff <= 3, "frame {i}: worst difference {worst_diff}");
            composed += 1;
        }
    }
    assert!(paired >= 5, "{paired} frames over the two layers");
    assert!(composed >= 4, "{composed} frames composed");
    // the frames at rest gave their bottom image (the outgoing picture,
    // then the incoming one once it is the bottom one)
    assert!(screen.shown.borrow().at_rest.contains(&Some(a.id())));
    // the frame that ends the motion is the full-size frame, exact
    assert!(!b.half_frames_shown().1);
    let still = crossfade(&a, &bt, &fade, &logos, 8);
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
}

#[test]
fn a_slides_two_pictures_go_to_the_two_picture_layers() {
    let mut rng = Rng(0xBAC6_0171);
    let backgrounds: Vec<TextureRef> = (0..3)
        .map(|_| texture(&mut rng, 64, 36, true, true))
        .collect();
    let fade = texture(&mut rng, W as u32, H as u32, false, true);
    let logos = texture(&mut rng, 80, 40, false, true);
    let screen = Screen::new(true, true).with_half().with_pairs();
    let mut b = backend(&screen);
    let mut prev = DisplayList::new();
    let cams: Vec<i32> = [0, 0]
        .into_iter()
        .chain((1..=16).map(|i| i * 12))
        .chain(std::iter::repeat_n(192, 8))
        .collect();
    for &cam in &cams {
        let list = machines(&backgrounds, &fade, &logos, cam);
        prev = frame(&mut b, &list, &prev, true);
    }
    let s = screen.shown.borrow();
    assert!(
        s.pairs.len() >= 8,
        "{} frames over the two layers",
        s.pairs.len()
    );
    for [lower, upper] in &s.pairs {
        // two systems' pictures side by side
        assert_ne!(lower.0, upper.0);
        // (their clips out to whole half-size pixels: a column at the seam)
        assert!(lower.2.intersect(&upper.2).w <= 2);
    }
    // the frame that ends the motion is the full-size frame, exact
    let still = machines(&backgrounds, &fade, &logos, 192);
    let exact = crate::core::renderer::software::rasterize(&still, W, H);
    assert!(b.frame() == exact.as_slice(), "the last frame");
}

#[test]
fn a_picture_over_other_commands_is_no_pair() {
    let mut rng = Rng(0xBAC6_0172);
    let a = texture(&mut rng, 64, 36, true, true);
    let bt = texture(&mut rng, 64, 36, true, true);
    let small = texture(&mut rng, 8, 8, true, true);
    let list = DisplayList::from_cmds(&[
        quad(
            [0.0, 0.0, 4.0, 4.0],
            WHOLE,
            0xFFFF_FFFF,
            Some(&small),
            SCREEN,
        ),
        quad(
            [0.0, 0.0, WF, HF],
            WHOLE,
            0xFFFF_FF80,
            Some(&a),
            Rect::new(4, 0, 92, 64),
        ),
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FF80, Some(&bt), SCREEN),
    ]);
    let c = candidate(&list, W, H).expect("a bottom image");
    // the third command draws over the first one too
    assert!(upper_of(&list, &c, W, H).is_err());
    // a translucent picture over it
    let alpha = texture(&mut rng, 64, 36, false, true);
    let list = DisplayList::from_cmds(&[
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FF80, Some(&a), SCREEN),
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FF80, Some(&alpha), SCREEN),
    ]);
    let c = candidate(&list, W, H).expect("a bottom image");
    assert!(upper_of(&list, &c, W, H).is_err());
    let list = DisplayList::from_cmds(&[
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FF80, Some(&a), SCREEN),
        quad([0.0, 0.0, WF, HF], WHOLE, 0xFFFF_FF80, Some(&bt), SCREEN),
    ]);
    let c = candidate(&list, W, H).expect("a bottom image");
    assert_eq!(upper_of(&list, &c, W, H).map(|u| u.parts[0]).ok(), Some(1));
}
