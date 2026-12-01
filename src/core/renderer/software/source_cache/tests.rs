#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test scenes: small pixel and texel counts"
)]

use super::super::{SoftwareBackend, Surface};
use super::*;
use crate::core::math::Vec2;
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, FrameBorder, Halved, Primitive, Rect, Texture,
    TextureRef, TextureType,
};

const W: i32 = 320;
const H: i32 = 240;
const SCREEN: Rect = Rect::new(0, 0, W, H);

/// A surface that shows half-size frames when `half` (MiSTer's menu core),
/// and nothing else.
struct Shows {
    half: bool,
}

impl Surface for Shows {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}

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
        self.half
    }
}

/// Random texels (`alpha` of each texel from its column and row).
fn image(seed: u32, tw: u32, th: u32, repeat: bool, alpha: &dyn Fn(u32, u32) -> u8) -> TextureRef {
    Texture::new(
        TextureType::Rgba,
        true,
        repeat,
        tw,
        th,
        Some(&texels(seed, tw, th, alpha)),
    )
}

fn texels(seed: u32, tw: u32, th: u32, alpha: &dyn Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut state = seed | 1;
    (0..tw * th)
        .flat_map(|i| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let mut t = state.to_le_bytes();
            t[3] = alpha(i % tw, i / tw);
            t
        })
        .collect()
}

/// A sprite's alpha: transparent around, soft edges, opaque inside.
fn sprite(tw: u32, th: u32) -> impl Fn(u32, u32) -> u8 {
    move |x, y| match (x * 7 / tw, y * 7 / th) {
        (0 | 6, _) | (_, 0 | 6) => 0,
        (1 | 5, _) | (_, 1 | 5) => (x * 37 + y * 11) as u8,
        _ => 255,
    }
}

/// `tex` drawn `size` pixels large, turned by `deg` degrees about
/// `center` (ES's transform), texture coordinates up to `reach` (beyond 1:
/// tiled), in `col` (`0xRRGGBBAA`), clipped to `clip`.
#[allow(clippy::too_many_arguments)]
fn turned(
    tex: &TextureRef,
    center: Vec2,
    size: Vec2,
    deg: f32,
    reach: f32,
    col: u32,
    clip: Rect,
    smooth: bool,
) -> DrawCmd {
    let (sin, cos) = deg.to_radians().sin_cos();
    let v = |x: f32, y: f32, u: f32, t: f32| {
        let d = Vec2::new(x, y) - size * 0.5;
        Vertex::new(
            center + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos),
            Vec2::new(u, t),
            col,
        )
    };
    let verts = vec![
        v(0.0, 0.0, 0.0, reach),
        v(0.0, size.y, 0.0, 0.0),
        v(size.x, 0.0, reach, reach),
        v(size.x, size.y, reach, 0.0),
    ];
    let mut cmd = bounded(verts, clip, Some(tex));
    cmd.smooth = smooth;
    cmd
}

/// An axis-aligned quad.
fn quad(x: f32, y: f32, w: f32, h: f32, col: u32, tex: Option<&TextureRef>) -> DrawCmd {
    let vert =
        |px: f32, py: f32, tx: f32, ty: f32| Vertex::new(Vec2::new(px, py), Vec2::new(tx, ty), col);
    bounded(
        vec![
            vert(x, y, 0.0, 0.0),
            vert(x, y + h, 0.0, 1.0),
            vert(x + w, y, 1.0, 0.0),
            vert(x + w, y + h, 1.0, 1.0),
        ],
        SCREEN,
        tex,
    )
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

/// The textures of [`Scene`].
struct Scene {
    wallpaper: TextureRef,
    logo: TextureRef,
    tiles: TextureRef,
    text: TextureRef,
    plain: TextureRef,
}

/// What a frame of [`Scene`] changes.
#[derive(Clone, Copy, Default)]
struct Moment {
    /// The wallpaper's scale step (it moves when this changes).
    wallpaper: u32,
    /// The second logo's extra turn, the third one's tint, the fourth
    /// one's clip.
    turn: f32,
    tint: u32,
    clip: i32,
    /// The small square moving over the first logo (`None`: none).
    square: Option<i32>,
}

impl Scene {
    fn new() -> Self {
        let text: Vec<u8> = (0..90 * 20u32)
            .map(|i| {
                if (i % 90) % 7 < 4 {
                    255
                } else {
                    (i * 13) as u8
                }
            })
            .collect();
        Self {
            wallpaper: image(1, 64, 48, false, &|_, _| 255),
            logo: image(2, 96, 48, false, &sprite(96, 48)),
            tiles: image(3, 16, 16, true, &|x, y| (x * 16 + y) as u8),
            text: Texture::new(TextureType::Alpha, true, false, 90, 20, Some(&text)),
            plain: image(4, 40, 40, false, &|x, _| if x < 20 { 255 } else { 0x90 }),
        }
    }

    /// The frame at `m`: the wallpaper, then turned images of every kind
    /// (filtered and not, white, faded, tinted, tiled, alpha texels, cut by
    /// a clip and by the screen's edge), then the square.
    fn list(&self, m: Moment) -> DisplayList {
        let s = 1.0 + 0.03 * m.wallpaper as f32;
        let (ww, wh) = (W as f32 * s, H as f32 * s);
        let mut cmds = vec![quad(
            (W as f32 - ww) / 2.0,
            (H as f32 - wh) / 2.0,
            ww,
            wh,
            0xFFFF_FFFF,
            Some(&self.wallpaper),
        )];
        let logo = Vec2::new(96.0, 48.0);
        for i in 0..4 {
            let t = i as f32 - 1.5;
            let (deg, col, clip) = match i {
                1 => (t * 9.0 + m.turn, 0xFFFF_FF80, SCREEN),
                2 => (t * 9.0, 0xFFFF_FFFF ^ (m.tint << 8), SCREEN),
                3 => (t * 9.0, 0xFFFF_FF80, Rect::new(200 + m.clip, 0, 120, 200)),
                _ => (t * 9.0, 0xFFFF_FF80, SCREEN),
            };
            let center = Vec2::new(250.0 + t * t * 8.0, 120.0 + t * 50.0);
            cmds.push(turned(&self.logo, center, logo, deg, 1.0, col, clip, true));
        }
        // nearest, white and opaque where the texels are
        cmds.push(turned(
            &self.logo,
            Vec2::new(70.0, 70.0),
            Vec2::new(120.0, 60.0),
            -5.5,
            1.0,
            0xFFFF_FFFF,
            SCREEN,
            false,
        ));
        // tiled, filtered, tinted
        cmds.push(turned(
            &self.tiles,
            Vec2::new(80.0, 170.0),
            Vec2::new(90.0, 60.0),
            12.0,
            3.0,
            0x80C0_FFE0,
            SCREEN,
            true,
        ));
        // alpha texels (text), black
        cmds.push(turned(
            &self.text,
            Vec2::new(160.0, 215.0),
            Vec2::new(90.0, 20.0),
            -4.0,
            1.0,
            0x0000_00FF,
            SCREEN,
            true,
        ));
        // half off the screen, translucent texels
        cmds.push(turned(
            &self.plain,
            Vec2::new(310.0, 10.0),
            Vec2::new(60.0, 60.0),
            33.0,
            1.0,
            0xFFFF_FFFF,
            SCREEN,
            false,
        ));
        if let Some(x) = m.square {
            cmds.push(quad(x as f32, 80.0, 12.0, 12.0, 0x2080_40C0, None));
        }
        DisplayList::from_cmds(&cmds)
    }
}

/// The moments of the characterization: the wallpaper moving (whole
/// repaints, half-size frames on a surface showing them), the logos'
/// texels, transform, tint and clip changing in turn, then the wallpaper
/// still and a square moving over a logo (partial repaints: a part of the
/// logos drawn again), then the wallpaper moving again.
fn moments() -> Vec<Moment> {
    let mut m = Moment::default();
    let mut out = vec![];
    for f in 0..32u32 {
        match f {
            0..=9 | 22..=31 => {
                m.wallpaper = f;
                m.square = None;
            }
            _ => m.square = Some(170 + (i32::try_from(f).expect("a frame number") - 10) * 5),
        }
        if f == 6 {
            m.turn = 2.5;
        }
        if f == 7 || f == 25 {
            m.tint ^= 0x40;
        }
        if f == 8 || f == 27 {
            m.clip += 7;
        }
        out.push(m);
    }
    out
}

/// Draws [`moments`] with the cache and without it, frame by frame, and
/// compares the frames (the full-size frame, the half-size one when it is
/// shown); returns the cache's (bytes, hits, fills).
fn compare(half: bool, bands: Option<(i32, u64)>) -> (usize, u64, u64) {
    compare_inside(half, bands, None)
}

/// [`compare`], the scene recorded inside a screen margin of `margin`
/// pixels (Batocera's UI shrunk inside a Sinden border) when one is given.
fn compare_inside(half: bool, bands: Option<(i32, u64)>, margin: Option<i32>) -> (usize, u64, u64) {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let mut on = SoftwareBackend::new(W, H, Box::new(Shows { half }));
    let mut off = SoftwareBackend::new(W, H, Box::new(Shows { half }));
    off.sources.switch_off();
    on.test_bands = bands;
    off.test_bands = bands;
    let mut prev = DisplayList::new();
    for (f, m) in moments().into_iter().enumerate() {
        if f == 4 || f == 24 {
            // the logos' texels change (a version later)
            let data = texels(f as u32, 96, 48, &sprite(96, 48));
            scene.logo.update(0, 0, 96, 48, &data);
        }
        let mut list = scene.list(m);
        if let Some(t) = margin {
            list = crate::core::renderer::margin::record_inside(&list, W, H, t);
        }
        on.render_list(&list, &prev, false);
        off.render_list(&list, &prev, false);
        assert_eq!(on.half_frames_shown(), off.half_frames_shown(), "frame {f}");
        assert!(
            on.frame() == off.frame(),
            "frame {f}: full-size frames differ"
        );
        if on.half_frames_shown().1 {
            assert!(
                on.half_frame_pixels() == off.half_frame_pixels(),
                "frame {f}: half-size frames differ"
            );
        }
        prev = list;
    }
    if half {
        assert!(on.half_frames_shown().0 > 0, "no half-size frame");
    }
    on.sources.stats()
}

#[test]
fn kept_sources_draw_what_the_stepped_loop_draws() {
    // full-size frames, one thread
    let (bytes, hits, fills) = compare(false, Some((band_rows(), u64::MAX)));
    assert!(hits > 0 && fills > 0, "{hits} hits, {fills} fills");
    assert!(bytes <= CAP_BYTES);
}

#[test]
fn kept_sources_draw_what_the_stepped_loop_draws_in_half_size_frames() {
    let (_, hits, fills) = compare(true, Some((band_rows(), u64::MAX)));
    assert!(hits > 0 && fills > 0, "{hits} hits, {fills} fills");
}

#[test]
fn kept_sources_draw_what_the_stepped_loop_draws_in_bands_on_two_threads() {
    // bands of 7 rows, the helper thread drawing every repaint
    for half in [false, true] {
        let (_, hits, fills) = compare(half, Some((7, 0)));
        assert!(hits > 0 && fills > 0, "{hits} hits, {fills} fills");
    }
}

/// Batocera's UI shrunk inside a Sinden border (I13): every picture is
/// drawn scaled into the inside; the sources kept still draw what the
/// stepped loop draws, at both sizes, for margins of odd and even widths.
#[test]
fn kept_sources_draw_what_the_stepped_loop_draws_inside_a_screen_margin() {
    for (t, half) in [(4, false), (5, true), (7, false)] {
        let (_, hits, fills) = compare_inside(half, Some((band_rows(), u64::MAX)), Some(t));
        assert!(
            hits > 0 && fills > 0,
            "margin {t}: {hits} hits, {fills} fills"
        );
    }
}

/// The default band height at [`W`].
fn band_rows() -> i32 {
    super::super::band_rows(W)
}

#[test]
fn a_triangle_is_kept_from_its_second_frame() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let mut b = SoftwareBackend::new(W, H, Box::new(Shows { half: false }));
    b.test_bands = Some((H, u64::MAX));
    let mut prev = DisplayList::new();
    let mut frame = |b: &mut SoftwareBackend, m: Moment| {
        let list = scene.list(m);
        b.render_list(&list, &prev, false);
        prev = list;
        b.sources.stats()
    };
    let at = |f: u32| Moment {
        wallpaper: f,
        ..Moment::default()
    };
    // seen, kept, then blended from the cache
    assert_eq!(frame(&mut b, at(0)), (0, 0, 0));
    let (bytes, hits, fills) = frame(&mut b, at(1));
    assert!(bytes > 0 && hits == 0 && fills > 0);
    let (_, hits, again) = frame(&mut b, at(2));
    assert_eq!((hits, again), (fills, fills));
    // a logo turning every frame is never kept: the same count kept
    let kept = frame(&mut b, at(3)).2;
    for f in 4..10 {
        let m = Moment {
            turn: f as f32,
            ..at(f)
        };
        assert_eq!(frame(&mut b, m).2, kept);
    }
}

#[test]
fn unused_sources_are_freed() {
    let _lock = crate::core::test_lock::lock();
    let scene = Scene::new();
    let mut b = SoftwareBackend::new(W, H, Box::new(Shows { half: false }));
    let mut prev = DisplayList::new();
    for f in 0..4 {
        let list = scene.list(Moment {
            wallpaper: f,
            ..Moment::default()
        });
        b.render_list(&list, &prev, false);
        prev = list;
    }
    assert!(b.sources.stats().0 > 0);
    // the screen still (the main loop's frames go on): freed by the frame
    // after `IDLE_FRAMES` frames without a use
    for _ in 0..IDLE_FRAMES {
        b.render_list(&prev, &prev, false);
    }
    assert!(b.sources.stats().0 > 0);
    b.render_list(&prev, &prev, false);
    assert_eq!(b.sources.stats().0, 0);
    assert_eq!(b.sources.lock().slots.capacity(), 0);
}

#[test]
fn kept_sources_stay_within_the_cap() {
    // more turned images than the cap holds: the first ones are kept, the
    // others drawn as before, frame after frame (no thrashing), every
    // pixel as without the cache
    let _lock = crate::core::test_lock::lock();
    let (w, h) = (1280, 720);
    let logo = image(9, 400, 300, false, &sprite(400, 300));
    let wallpaper = image(10, 64, 48, false, &|_, _| 255);
    let screen = Rect::new(0, 0, w, h);
    let list = |f: u32| {
        let mut cmds = vec![quad(
            -(f as f32),
            0.0,
            w as f32 + 20.0,
            h as f32,
            0xFFFF_FFFF,
            Some(&wallpaper),
        )];
        cmds[0].clip = screen;
        cmds[0].bounds = screen;
        for i in 0..8 {
            let center = Vec2::new(160.0 + 140.0 * i as f32, 200.0 + 40.0 * (i % 3) as f32);
            cmds.push(turned(
                &logo,
                center,
                Vec2::new(400.0, 300.0),
                30.0 + i as f32,
                1.0,
                0xFFFF_FF80,
                screen,
                true,
            ));
        }
        DisplayList::from_cmds(&cmds)
    };
    let mut on = SoftwareBackend::new(w, h, Box::new(Shows { half: false }));
    let mut off = SoftwareBackend::new(w, h, Box::new(Shows { half: false }));
    // one thread: with the helper, a band can find a slot the other band
    // is filling and fill it a frame later, so the count of fills would
    // depend on the threads' timing (the two-thread cases are
    // `kept_sources_draw_what_the_stepped_loop_draws_in_bands_on_two_threads`)
    on.no_helper = true;
    off.no_helper = true;
    off.sources.switch_off();
    let mut prev = DisplayList::new();
    let mut fills = vec![];
    for f in 0..6 {
        let l = list(f);
        on.render_list(&l, &prev, false);
        off.render_list(&l, &prev, false);
        assert!(on.frame() == off.frame(), "frame {f}");
        let (bytes, _, filled) = on.sources.stats();
        assert!(bytes <= CAP_BYTES, "{bytes} bytes");
        fills.push(filled);
        prev = l;
    }
    // filled once (the second frame), then only blended
    assert!(fills[1] > 0);
    assert_eq!(fills[5], fills[1]);
}

#[test]
fn texture_ids_are_unique() {
    let a = image(1, 2, 2, false, &|_, _| 255);
    let b = image(1, 2, 2, false, &|_, _| 255);
    assert_ne!(a.id(), b.id());
}
