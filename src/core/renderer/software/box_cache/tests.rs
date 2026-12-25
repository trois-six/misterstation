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
    Backend, Blend, DisplayList, DrawCmd, FrameBorder, Primitive, Rect, Texture, TextureRef,
    TextureType, Vertex,
};

const W: i32 = 320;
const H: i32 = 240;
const SCREEN: Rect = Rect::new(0, 0, W, H);

/// A surface that shows half-size frames (MiSTer's menu core), and the
/// half-size frame inside a border when `border`.
struct Shows {
    border: bool,
}

impl Surface for Shows {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}

    fn half_frames(&self) -> bool {
        true
    }

    fn half_border(&self) -> bool {
        self.border
    }

    fn present_half(
        &mut self,
        _: &[u32],
        _: i32,
        _: i32,
        _: &[Rect],
        _: crate::core::renderer::HalfPlace,
    ) -> bool {
        true
    }
}

/// Random texels (`alpha` of each texel from its column and row), as
/// `Texture::new` takes them.
fn texels(seed: u32, tw: u32, th: u32, alpha: &dyn Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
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

fn image(
    seed: u32,
    (tw, th): (u32, u32),
    repeat: bool,
    alpha: &dyn Fn(u32, u32) -> u8,
) -> TextureRef {
    Texture::new(
        TextureType::Rgba,
        true,
        repeat,
        tw,
        th,
        Some(&texels(seed, tw, th, alpha)),
    )
}

/// Alpha: transparent, translucent and opaque areas (an overlay).
fn overlay_alpha(x: u32, y: u32) -> u8 {
    match (x / 16 + y / 12) % 4 {
        0 => 0,
        1 => 255,
        k => (40 * k + x % 7) as u8,
    }
}

/// An image quad: `pos` (left, top, right, bottom) at 1080p, texture
/// coordinates `uv` (left, top, right, bottom), color `col`, clip `clip`.
fn quad(tex: &TextureRef, pos: [f32; 4], uv: [f32; 4], col: u32, clip: Rect) -> DrawCmd {
    let [x0, y0, x1, y1] = pos;
    let [u0, v0, u1, v1] = uv;
    let v = |x: f32, y: f32, u: f32, t: f32| Vertex::new(Vec2::new(x, y), Vec2::new(u, t), col);
    let bounds = Rect::new(
        x0.floor() as i32 - 1,
        y0.floor() as i32 - 1,
        (x1 - x0).ceil() as i32 + 3,
        (y1 - y0).ceil() as i32 + 3,
    );
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![
            v(x0, y0, u0, v0),
            v(x0, y1, u0, v1),
            v(x1, y0, u1, v0),
            v(x1, y1, u1, v1),
        ],
        tex_version: tex.version(),
        texture: Some(tex.clone()),
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip,
        bounds: bounds.intersect(&clip),
        smooth: false,
    }
}

/// `tex` drawn at its size with its top-left corner at (`x`, `y`), upside
/// down (as ES draws its images: its top row at `v` = 1) or upright.
fn at_size(tex: &TextureRef, x: f32, y: f32, col: u32, clip: Rect, upside_down: bool) -> DrawCmd {
    let (w, h) = (tex.width() as f32, tex.height() as f32);
    let uv = if upside_down {
        [0.0, 1.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0, 1.0]
    };
    quad(tex, [x, y, x + w, y + h], uv, col, clip)
}

fn solid(col: u32, area: [f32; 4]) -> DrawCmd {
    let [x0, y0, x1, y1] = area;
    let v = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), col);
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![v(x0, y0), v(x0, y1), v(x1, y0), v(x1, y1)],
        tex_version: 0,
        texture: None,
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip: SCREEN,
        bounds: Rect::new(
            x0 as i32 - 1,
            y0 as i32 - 1,
            (x1 - x0) as i32 + 3,
            (y1 - y0) as i32 + 3,
        )
        .intersect(&SCREEN),
        smooth: false,
    }
}

/// The still images of the scene, each a kind the box filter draws.
struct Scene {
    /// Full-screen overlay with alpha (Hypermax's `player.png`).
    overlay: TextureRef,
    /// Opaque, odd size (its last column and row clamped at half size).
    opaque: TextureRef,
    /// Alpha, odd size, drawn tinted and faded.
    tinted: TextureRef,
    /// 32x32 opaque, tiled over an area (carbon's fiber).
    tile: TextureRef,
    /// Alpha, drawn clipped.
    clipped: TextureRef,
}

impl Scene {
    fn new() -> Self {
        Self {
            overlay: image(1, (W as u32, H as u32), false, &overlay_alpha),
            opaque: image(2, (151, 133), false, &|_, _| 255),
            tinted: image(3, (149, 135), false, &overlay_alpha),
            tile: image(4, (32, 32), true, &|_, _| 255),
            clipped: image(5, (180, 150), false, &overlay_alpha),
        }
    }
}

/// What changes in a frame of [`moments`].
#[derive(Clone, Copy, Default)]
struct Moment {
    /// The background's color (a change repaints the whole screen).
    background: u32,
    /// The opaque image's offset (whole 1080p pixels).
    shift: (i16, i16),
    /// The clipped image's clip, its left edge.
    clip_x: i32,
    /// A translucent bar's top (a partial repaint as it moves), or none.
    bar: Option<i16>,
}

impl Scene {
    fn list(&self, m: Moment, border: Option<i32>) -> DisplayList {
        let screen = SCREEN;
        let (sx, sy) = (f32::from(m.shift.0), f32::from(m.shift.1));
        let mut cmds = vec![
            solid(m.background, [0.0, 0.0, W as f32, H as f32]),
            at_size(&self.overlay, 0.0, 0.0, 0xFFFF_FFFF, screen, true),
            at_size(
                &self.opaque,
                31.0 + sx,
                17.0 + sy,
                0xFFFF_FFFF,
                screen,
                true,
            ),
            at_size(&self.tinted, 150.0, 90.0, 0xC0A0_FF90, screen, false),
            quad(
                &self.tile,
                [10.0, 120.0, 210.0, 230.0],
                [0.0, 110.0 / 32.0, 200.0 / 32.0, 0.0],
                0xFFFF_FFFF,
                screen,
            ),
            at_size(
                &self.clipped,
                120.0,
                20.0,
                0xFFFF_FFFF,
                Rect::new(m.clip_x, 33, 141, 131),
                true,
            ),
        ];
        if let Some(y) = m.bar {
            let y = f32::from(y);
            cmds.push(solid(0x1030_5080, [0.0, y, W as f32, y + 70.0]));
        }
        let mut list = DisplayList::from_cmds(&cmds);
        if let Some(t) = border {
            list.frame_border = Some(FrameBorder {
                left: t,
                top: t,
                right: t,
                bottom: t,
                color: 0xFF_FFFF,
            });
        }
        list
    }
}

/// The frames: a moving background under the still images; then the
/// texels of the overlay updated, the tinted image dropped for another one,
/// the opaque image moved by even then odd pixels, the clip moved, a bar
/// moving over still images (partial repaints), the motion ending and
/// starting again.
fn moments() -> Vec<(Moment, Event)> {
    let mut out = Vec::new();
    let mut m = Moment {
        clip_x: 130,
        ..Moment::default()
    };
    for step in 0..60u32 {
        let event = match step {
            8 => Event::UpdateOverlay,
            14 => Event::ReplaceTinted,
            _ => Event::None,
        };
        match step {
            20 => m.shift = (2, 4),
            26 => m.shift = (3, 4),
            30 => m.shift = (3, 5),
            34 => m.clip_x = 131,
            38 => m.clip_x = 140,
            _ => {}
        }
        if (44..50).contains(&step) {
            // the background stops; a bar moves (dirty: a third of the screen)
            m.bar = Some(20 + 9 * (step as i16 - 44));
            out.push((m, event));
            continue;
        }
        m.bar = None;
        if (50..56).contains(&step) {
            // still: the motion ends, the frame is drawn at full size
            out.push((m, event));
            continue;
        }
        m.background = 0x2040_60FF ^ (step.wrapping_mul(0x0101_0300) & 0xFFFF_FF00);
        out.push((m, event));
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Event {
    None,
    /// The overlay's texels change (a later version).
    UpdateOverlay,
    /// The tinted image is dropped and another one made in its place
    /// (perhaps at the same address: another id).
    ReplaceTinted,
}

/// Draws [`moments`] with the cache and without it, frame by frame,
/// within a border of `border` pixels (a Sinden's, the inside at an odd
/// offset; with `shrunk`, the scene recorded inside it as Batocera's
/// screen margin shrinks the UI), and compares the frames (the full-size
/// frame, the half-size one when it is shown); returns the cache's stats.
fn compare(border: Option<i32>, shrunk: bool, bands: (i32, u64)) -> (usize, usize, u64, u64) {
    let _lock = crate::core::test_lock::lock();
    let mut scene = Scene::new();
    let shows = || {
        Box::new(Shows {
            border: border.is_some(),
        })
    };
    let mut on = SoftwareBackend::new(W, H, shows());
    let mut off = SoftwareBackend::new(W, H, shows());
    off.box_cache().switch_off();
    on.test_bands = Some(bands);
    off.test_bands = Some(bands);
    let mut prev = DisplayList::new();
    let mut halves = 0;
    for (f, (m, event)) in moments().into_iter().enumerate() {
        match event {
            Event::None => {}
            Event::UpdateOverlay => {
                // (the top-right corner, which no other image covers)
                let data = texels(f as u32, 80, 32, &overlay_alpha);
                scene.overlay.update(240, 0, 80, 32, &data);
            }
            Event::ReplaceTinted => {
                prev = DisplayList::new();
                scene.tinted = image(f as u32, (149, 135), false, &overlay_alpha);
            }
        }
        let mut list = scene.list(m, border);
        if let (Some(t), true) = (border, shrunk) {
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
            halves += 1;
            assert!(
                on.half_frame_pixels() == off.half_frame_pixels(),
                "frame {f}: half-size frames differ"
            );
        }
        prev = list;
    }
    assert!(halves > 40, "{halves} half-size frames");
    let (_, _, fills, reads) = off.box_cache().stats();
    assert_eq!(
        (fills, reads),
        (0, 0),
        "the cache switched off kept averages"
    );
    on.box_cache().stats()
}

/// The pixel rows of the scene's still images at half size: the overlay
/// (120), the opaque image (66), the tinted one (67), the tiles (55), the
/// clipped one (65).
const ROWS: u64 = 120 + 66 + 67 + 55 + 65;

#[test]
fn kept_averages_draw_what_the_box_filter_draws() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    // one thread, the default bands
    let (bytes, kept, fills, reads) =
        compare(None, false, (super::super::band_rows(W / 2), u64::MAX));
    // the five images, then the overlay updated, the tinted image
    // replaced, the opaque one moved by an odd pixel twice, the clip moved
    // twice
    assert!(fills >= 11, "{fills} fills");
    assert!(reads > 30 * ROWS, "{reads} rows read from the averages");
    assert!(
        kept <= 5 && bytes <= CAP_BYTES,
        "{kept} kept, {bytes} bytes"
    );
}

#[test]
fn kept_averages_draw_what_the_box_filter_draws_in_bands_on_two_threads() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    // bands of 7 rows, the helper thread drawing every repaint
    let (_, _, fills, reads) = compare(None, false, (7, 0));
    assert!(
        fills >= 11 && reads > 30 * ROWS,
        "{fills} fills, {reads} reads"
    );
}

#[test]
fn kept_averages_draw_what_the_box_filter_draws_inside_a_border() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    // the inside of a 5-pixel border: every image samples pairs of the
    // other parity
    let (_, _, fills, reads) = compare(Some(5), false, (super::super::band_rows(W / 2), u64::MAX));
    assert!(
        fills >= 11 && reads > 20 * ROWS,
        "{fills} fills, {reads} reads"
    );
}

/// Batocera's UI shrunk inside the border: the images are drawn
/// scaled into the inside, never at the box filter's weight 128, so no
/// averages are kept (the parity rule is never reached) and the frames are
/// the box filter's, for borders of odd and even widths, on one thread and
/// in bands on two.
#[test]
fn nothing_is_kept_for_images_shrunk_inside_a_border() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    for t in [4, 5] {
        for bands in [(super::super::band_rows(W / 2), u64::MAX), (7, 0)] {
            let (bytes, kept, fills, reads) = compare(Some(t), true, bands);
            assert_eq!((bytes, kept, fills, reads), (0, 0, 0, 0), "border {t}");
        }
    }
}

/// A cache fed half-size lists directly: `n` still 960x540 images with
/// alpha, each drawn at its half size over the 480x270 half-size screen.
fn still_images(n: u32) -> (Vec<TextureRef>, DisplayList) {
    let screen = Rect::new(0, 0, 480, 270);
    let textures: Vec<_> = (0..n)
        .map(|i| image(10 + i, (960, 540), false, &overlay_alpha))
        .collect();
    let cmds: Vec<_> = textures
        .iter()
        .map(|t| {
            quad(
                t,
                [0.0, 0.0, 480.0, 270.0],
                [0.0, 1.0, 1.0, 0.0],
                0xFFFF_FFFF,
                screen,
            )
        })
        .collect();
    (textures, DisplayList::from_cmds(&cmds))
}

/// Nothing is kept until an image repeats; at most [`CAP_BYTES`]
/// (the images past it are drawn from the texels, frame after frame,
/// without taking the room of those kept); the averages unused for
/// [`KEEP_FRAMES`] frames are freed.
#[test]
fn averages_are_kept_once_repeated_within_the_cap_and_freed() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    let screen = Rect::new(0, 0, 480, 270);
    // each image's averages: 480x270, 518,400 bytes
    let each = 480 * 270 * 4;
    let n = (CAP_BYTES / each) as u32 + 2;
    let (_textures, list) = still_images(n);
    let mut cache = BoxCache::default();
    cache.frame(&list, &[screen], screen);
    assert_eq!(cache.stats().0, 0, "kept on the first frame");
    assert_eq!(cache.kept.capacity(), 0);
    for _ in 0..3 {
        cache.frame(&list, &[screen], screen);
        let (bytes, kept, fills, _) = cache.stats();
        assert_eq!(kept, CAP_BYTES / each);
        assert_eq!(bytes, kept * each);
        assert_eq!(fills, kept as u64, "averages computed again");
    }
    // a frame drawing only a part of the screen: what it does not draw is
    // still kept for a while
    let corner = Rect::new(0, 0, 1, 1);
    cache.frame(&DisplayList::new(), &[corner], screen);
    assert_eq!(cache.stats().1, CAP_BYTES / each);
    for _ in 0..KEEP_FRAMES {
        cache.frame(&DisplayList::new(), &[corner], screen);
    }
    assert_eq!(cache.stats().0, 0);
    assert_eq!(cache.kept.capacity(), 0, "the averages are not freed");
}

/// Small images (under [`MIN_PIXELS`] drawn) and images that move are
/// never kept.
#[test]
fn small_and_moving_images_are_not_kept() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    let screen = Rect::new(0, 0, 480, 270);
    let tex = image(7, (100, 80), false, &overlay_alpha);
    let small = DisplayList::from_cmds(&[quad(
        &tex,
        [10.0, 10.0, 60.0, 50.0],
        [0.0, 0.0, 1.0, 1.0],
        0xFFFF_FFFF,
        screen,
    )]);
    let mut cache = BoxCache::default();
    for _ in 0..4 {
        cache.frame(&small, &[screen], screen);
    }
    assert_eq!(cache.stats(), (0, 0, 0, 0));
    let big = image(8, (400, 300), false, &overlay_alpha);
    for f in 0..8 {
        // half a pixel to the left each frame, partly off the screen: the
        // window changes
        let x = -(f as f32) * 0.5 - 0.5;
        let list = DisplayList::from_cmds(&[quad(
            &big,
            [x, 0.0, x + 200.0, 150.0],
            [0.0, 0.0, 1.0, 1.0],
            0xFFFF_FFFF,
            screen,
        )]);
        cache.frame(&list, &[screen], screen);
    }
    assert_eq!(cache.stats(), (0, 0, 0, 0));
}

/// The transparent spans of a row of averages: whole groups of
/// [`CLEAR_GROUP`] from the row's start (and its last, shorter group),
/// merged; [`AveragesRow::drawn`] gives every other position of a run, in
/// order, wherever the run starts and ends.
#[test]
fn transparent_spans_and_what_is_drawn() {
    // (the box filter's quads, not the motion's half-size copies)
    super::super::motion_mips::set_off(true);
    let mut state = 0x5EED_0001u32;
    for case in 0..2000 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let width = 1 + (state % 70) as usize;
        let rows = 1 + (state >> 8) as usize % 3;
        // runs of transparent and opaque-ish averages
        let px: Vec<u32> = (0..width * rows)
            .map(|i| {
                let k = (i as u32).wrapping_mul(0x9E37_79B9) ^ state;
                if (i / (1 + (state >> 12) as usize % 13) + case).is_multiple_of(3)
                    || k.is_multiple_of(17)
                {
                    k & 0x00FF_FFFF
                } else {
                    k | 0x0100_0000
                }
            })
            .collect();
        let (clear, starts) = clear_spans(&px, width);
        assert_eq!(starts.len(), rows + 1);
        for (r, row) in px.chunks_exact(width).enumerate() {
            let spans = &clear[starts[r] as usize..starts[r + 1] as usize];
            // each span: whole groups, all transparent, merged
            let mut last = None;
            for &[s, e] in spans {
                let (s, e) = (s as usize, e as usize);
                assert!(s < e && s % CLEAR_GROUP == 0, "{spans:?}");
                assert!(e % CLEAR_GROUP == 0 || e == width, "{spans:?}");
                assert!(row[s..e].iter().all(|&t| t >> 24 == 0));
                assert!(last.is_none_or(|l| l < s), "not merged: {spans:?}");
                last = Some(e);
            }
            // every whole transparent group is in a span
            for (g, group) in row.chunks(CLEAR_GROUP).enumerate() {
                let s = (g * CLEAR_GROUP) as u32;
                if group.iter().all(|&t| t >> 24 == 0) {
                    assert!(spans.iter().any(|&[a, b]| a <= s && s < b), "group {g}");
                }
            }
            let averages = AveragesRow {
                px: row,
                clear: spans,
                ox: 0,
                i0: 3,
            };
            for _ in 0..8 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let o = (state % width as u32) as usize;
                let n = 1 + (state >> 10) as usize % (width - o);
                let a = 2 * (o as u32 + 3);
                let drawn: Vec<_> = averages.drawn(a, n).collect();
                // in order, disjoint, not empty, inside the run
                for w in drawn.windows(2) {
                    assert!(w[0].end < w[1].start, "{drawn:?}");
                }
                let mut covered = vec![false; n];
                for r in &drawn {
                    assert!(r.start < r.end && r.end <= n, "{drawn:?}");
                    covered[r.clone()].fill(true);
                }
                for (i, &c) in covered.iter().enumerate() {
                    let in_span = spans
                        .iter()
                        .any(|&[s, e]| (s as usize..e as usize).contains(&(o + i)));
                    assert_eq!(
                        c, !in_span,
                        "case {case}: position {i} of {o}+{n}: {spans:?} {drawn:?}"
                    );
                }
            }
        }
    }
}
