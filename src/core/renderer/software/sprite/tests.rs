//! The sources: their opaque part, their rows and formats; their
//! placement on the output; the frames that leave the candidates out.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)] // (small test sizes and coordinates)

use super::*;

/// A `w` x `h` picture, transparent but for an opaque rectangle of
/// `colour` from (`x`, `y`), `rw` x `rh`.
fn picture(
    w: usize,
    h: usize,
    (x, y, rw, rh): (usize, usize, usize, usize),
    colour: u32,
) -> Vec<u32> {
    let mut px = vec![0u32; w * h];
    for row in y..y + rh {
        px[row * w + x..row * w + x + rw].fill(colour);
    }
    px
}

#[test]
fn the_opaque_part_keeps_a_transparent_pixel_around_it() {
    let px = picture(40, 20, (10, 5, 7, 3), 0xFF11_2233);
    assert_eq!(opaque_bounds(&px, 40, 20), Some((9, 4, 9, 5)));
    // at the picture's edges: none outside it
    let px = picture(40, 20, (0, 0, 40, 2), 0xFF11_2233);
    assert_eq!(opaque_bounds(&px, 40, 20), Some((0, 0, 40, 3)));
    assert_eq!(opaque_bounds(&[0; 64], 8, 8), None);
}

#[test]
fn a_source_s_rows_are_packed_on_8_bytes() {
    let px = picture(40, 20, (10, 5, 7, 3), 0xFF11_2233);
    let (s, at) = make_source(7, &px, (40, 20), 0).unwrap();
    assert_eq!(at, (9, 4));
    assert_eq!((s.id, s.width, s.height), (7, 9, 5));
    assert_eq!((s.format, s.stride), (SpriteFormat::PPal8, 16));
    assert_eq!(s.bytes.len(), 16 * 5);
    let palette = s.palette.as_ref().unwrap();
    // row 1, pixels 1 to 7 the colour, the margins transparent
    let row = &s.bytes[16..32];
    assert_eq!(row[0], 0);
    assert!(
        row[1..8]
            .iter()
            .all(|&i| palette[i as usize] == 0xFF11_2233)
    );
    assert_eq!(row[8], 0);
    assert!(s.bytes[..16].iter().all(|&i| i == 0));
    assert_eq!(make_source(8, &[0; 16], (4, 4), 0).map(|(s, _)| s.id), None);
}

#[test]
fn many_colours_go_to_argb4444_rows() {
    // noise: ARGB4444, 2 bytes a pixel, the stride rounded up
    let mut s = 7u32;
    let px: Vec<u32> = (0..30 * 20)
        .map(|_| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            0xFF00_0000 | (s >> 8)
        })
        .collect();
    let (src, at) = make_source(1, &px, (30, 20), 0).unwrap();
    assert_eq!(at, (0, 0));
    assert_eq!(
        (src.format, src.width, src.stride),
        (SpriteFormat::Argb4444, 30, 64)
    );
    assert!(src.palette.is_none());
    let first = u16::from_le_bytes([src.bytes[0], src.bytes[1]]);
    assert_eq!(first >> 12, 15);
}

#[test]
fn an_element_is_drawn_over_transparent_black_keeping_its_alpha() {
    use crate::core::math::Vec2;
    use crate::core::renderer::{Blend, DisplayList, DrawCmd, Primitive, Rect, Vertex};
    let v = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), 0xFF00_0080);
    let quad = DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![v(2.0, 1.0), v(2.0, 4.0), v(6.0, 1.0), v(6.0, 4.0)],
        tex_version: 0,
        texture: None,
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip: Rect::new(0, 0, 100, 100),
        bounds: Rect::new(2, 1, 4, 3),
        smooth: false,
    };
    let px = super::super::rasterize_keep(&DisplayList::from_cmds(&[quad]), 8, 6);
    assert_eq!(px.len(), 48);
    // red at half alpha, premultiplied; transparent black around it
    assert_eq!(px[8 + 2], 0x8080_0000);
    assert_eq!(px[3 * 8 + 5], 0x8080_0000);
    assert_eq!((px[0], px[8 + 1], px[4 * 8 + 2]), (0, 0, 0));
    let (s, at) = make_source(1, &px, (8, 6), 0).unwrap();
    assert_eq!((at, s.width, s.height), ((1, 0), 6, 5));
}

// ---- where a source is shown ---------------------------------------------

/// The 1080p output at 1:1.
const WIN: SpriteWindow = SpriteWindow {
    x: 0,
    y: 0,
    scale: 1,
    out_w: 1920,
    out_h: 1080,
};

fn at(x: f64, y: f64, scale: f64) -> Placement {
    Placement {
        x,
        y,
        scale,
        clip: Rect::new(0, 0, 1920, 1080),
        opacity: 200,
    }
}

fn placed(source: (u32, u32, u32, SpriteFormat), p: &Placement, win: SpriteWindow) -> Vec<Sprite> {
    let mut out = Vec::new();
    let _ = place(source, p, win, None, &mut out);
    out
}

const LOGO: (u32, u32, u32, SpriteFormat) = (40, 20, 40, SpriteFormat::PPal8);

#[test]
fn a_source_at_whole_pixels_is_drawn_pixel_for_pixel() {
    let s = placed(LOGO, &at(100.0, 50.0, 1.0), WIN);
    assert_eq!(s.len(), 1);
    let s = s[0];
    assert_eq!((s.dst_x, s.dst_y, s.dst_w, s.dst_h), (100, 50, 40, 20));
    assert_eq!(
        (s.step_x, s.step_y, s.offs_x, s.offs_y),
        (0x10000, 0x10000, 0, 0)
    );
    assert_eq!((s.src_w, s.src_h, s.stride, s.base), (40, 20, 40, 0));
    assert!(s.enable && s.bilinear && !s.swap_rb);
    assert_eq!((s.fmt, s.opacity), (SpriteFormat::PPal8, 200));
    assert!(s.row_fits());
}

#[test]
fn fractions_of_a_pixel_and_scales_go_to_the_positions() {
    // the output pixels whose centre lies in the source, sampled at their
    // centre
    let s = placed(LOGO, &at(100.25, 50.0, 1.0), WIN)[0];
    assert_eq!((s.dst_x, s.dst_w, s.offs_x), (100, 40, -0x4000));
    let s = placed(LOGO, &at(100.75, 50.0, 1.0), WIN)[0];
    assert_eq!((s.dst_x, s.dst_w, s.offs_x), (101, 40, 0x4000));
    let s = placed(LOGO, &at(100.0, 50.0, 0.5), WIN)[0];
    assert_eq!(
        (s.dst_w, s.dst_h, s.step_x, s.step_y),
        (20, 10, 0x20000, 0x20000)
    );
    assert_eq!(s.offs_x, 0x8000);
    // clipped left: the first pixel shown is the clip's
    let mut p = at(100.0, 50.0, 1.0);
    p.clip = Rect::new(110, 0, 1000, 1000);
    let s = placed(LOGO, &p, WIN)[0];
    assert_eq!((s.dst_x, s.dst_w, s.offs_x), (110, 30, 10 << 16));
    // a framebuffer shown 2x: the output's pixels
    let win = SpriteWindow { scale: 2, ..WIN };
    let s = placed(LOGO, &at(100.0, 50.0, 1.0), win)[0];
    assert_eq!((s.dst_x, s.dst_y, s.dst_w, s.dst_h), (200, 100, 80, 40));
    assert_eq!((s.step_x, s.offs_x), (0x8000, -0x4000));
    // nothing on the screen: none
    assert!(placed(LOGO, &at(-100.0, 50.0, 1.0), WIN).is_empty());
    assert!(placed(LOGO, &at(1919.6, 50.0, 1.0), WIN).is_empty());
}

#[test]
fn wide_sources_are_pieces_side_by_side() {
    let wide = (1200, 10, 2400, SpriteFormat::Argb4444);
    let s = placed(wide, &at(0.0, 0.0, 1.0), WIN);
    let spans: Vec<_> = s
        .iter()
        .map(|p| (p.dst_x, p.dst_w, p.base, p.src_w))
        .collect();
    assert_eq!(
        spans,
        [
            (0, 504, 0, 505),
            (504, 504, 1008, 505),
            (1008, 192, 2016, 192)
        ]
    );
    // each piece's first pixel sampled where the whole source would be
    for p in &s {
        assert_eq!(p.offs_x, 0);
        assert!(p.row_fits());
    }
    // scaled: the pieces still tile the source's pixels, no gap, no
    // overlap
    let s = placed(wide, &at(10.3, 0.0, 0.7), WIN);
    for pair in s.windows(2) {
        assert_eq!(pair[0].dst_x + pair[0].dst_w, pair[1].dst_x);
    }
    let last = s[s.len() - 1];
    assert_eq!(last.dst_x + last.dst_w - s[0].dst_x, 840);
}

// ---- the frames ------------------------------------------------------------

use crate::core::math::Vec2;
use crate::core::renderer::sprites::Candidate;
use crate::core::renderer::{DrawCmd, Primitive, SpriteSpec, Vertex};
use std::cell::RefCell;
use std::rc::Rc;

/// A surface with a sprite layer on a 200x100 output, recording the
/// sprites shown.
#[derive(Clone, Default)]
struct Layer {
    shown: Rc<RefCell<Vec<(u64, Sprite)>>>,
    sources: Rc<RefCell<u32>>,
}

impl Surface for Layer {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}

    fn sprite_window(&mut self) -> Option<SpriteWindow> {
        Some(SpriteWindow {
            out_w: 200,
            out_h: 100,
            ..WIN
        })
    }

    fn upload_sprite_source(&mut self, _: &SpriteSource) -> bool {
        *self.sources.borrow_mut() += 1;
        true
    }

    fn sprite_source_held(&mut self, _: u64) -> bool {
        true
    }

    fn show_sprites(&mut self, sprites: &[(u64, Sprite)]) -> bool {
        *self.shown.borrow_mut() = sprites.to_vec();
        true
    }
}

/// An untextured `w` x `h` quad of `col` (`0xRRGGBBAA`) at (`x`, `y`).
#[allow(clippy::cast_possible_truncation)] // (test sizes)
fn solid(x: f32, y: f32, w: f32, h: f32, col: u32) -> DrawCmd {
    let v = |a: f32, b: f32| Vertex::new(Vec2::new(a, b), Vec2::new(0.0, 0.0), col);
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![v(x, y), v(x, y + h), v(x + w, y), v(x + w, y + h)],
        tex_version: 0,
        texture: None,
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip: Rect::new(0, 0, 200, 100),
        bounds: Rect::new(x as i32, y as i32, w as i32, h as i32),
        smooth: false,
    }
}

/// A frame: `under` commands, then candidates `(key, x, y, colour)` of
/// 10x10 quads (their sources the same quad at the origin); what the
/// backend leaves in the frame, and the sprites shown. Each source's
/// commands held since the previous frame.
fn sprite_frame(
    backend: &mut SoftwareBackend,
    under: &[DrawCmd],
    cands: &[(u64, f32, f32, u32)],
) -> DisplayList {
    let mut cmds = under.to_vec();
    let mut sources = Vec::new();
    let mut list = Vec::new();
    for (i, &(key, x, y, col)) in cands.iter().enumerate() {
        list.push(Candidate {
            spec: SpriteSpec {
                key,
                x,
                y,
                scale: 1.0,
                opacity: 255,
                width: 10,
                height: 10,
            },
            start: cmds.len(),
            end: cmds.len() + 1,
            source: i..i + 1,
            clip: Rect::new(0, 0, 200, 100),
        });
        cmds.push(solid(x, y, 10.0, 10.0, col));
        sources.push(solid(0.0, 0.0, 10.0, 10.0, col));
    }
    let sources = DisplayList::from_cmds(&sources);
    let prev: Vec<_> = list
        .iter()
        .map(|c| (c.spec.key, c.source.clone()))
        .collect();
    let frame = SpriteFrame {
        cands: &list,
        sources: &sources,
        prev_sources: &sources,
        prev: &prev,
        dropped: 0,
    };
    let mut out = DisplayList::from_cmds(&cmds);
    backend.pages.active = true;
    SoftwareBackend::sprite_frame(backend, &mut out, Some(&frame), true);
    out
}

fn backend(layer: &Layer) -> SoftwareBackend {
    SoftwareBackend::new(200, 100, Box::new(layer.clone()))
}

#[test]
fn a_candidate_with_nothing_under_it_leaves_the_frame() {
    let layer = Layer::default();
    let mut b = backend(&layer);
    // its source made in the first frame its commands held: shown at once
    let out = sprite_frame(&mut b, &[], &[(1, 20.0, 30.0, 0xFF00_00FF)]);
    assert_eq!(out.cmds().len(), 0);
    let shown = layer.shown.borrow().clone();
    assert_eq!(shown.len(), 1);
    let s = shown[0].1;
    assert_eq!((s.dst_x, s.dst_y, s.dst_w, s.dst_h), (20, 30, 10, 10));
    assert_eq!(*layer.sources.borrow(), 1);
    // again: the same source
    let out = sprite_frame(&mut b, &[], &[(1, 21.0, 30.0, 0xFF00_00FF)]);
    assert_eq!(out.cmds().len(), 0);
    assert_eq!(*layer.sources.borrow(), 1);
    assert_eq!(layer.shown.borrow()[0].1.dst_x, 21);
    // a capture puts it back where it was
    let full = b.sprites_for_capture().unwrap();
    assert_eq!(full.cmds().len(), 1);
    // without a page under the frame: none
    layer.shown.borrow_mut().clear();
    let cmds = [solid(21.0, 30.0, 10.0, 10.0, 0xFF00_00FF)];
    let mut list = DisplayList::from_cmds(&cmds);
    b.pages.active = false;
    SoftwareBackend::sprite_frame(&mut b, &mut list, None, true);
    assert!(!b.sprites.active);
}

#[test]
fn what_lies_under_or_over_another_sprite_stays_in_the_frame() {
    let layer = Layer::default();
    let mut b = backend(&layer);
    // a gradient under the candidate (not a flat layer): drawn first, it
    // must stay under
    let mut under = solid(0.0, 0.0, 100.0, 100.0, 0x2020_20FF);
    under.verts[1].col = 0x4040_40FF;
    for _ in 0..2 {
        let out = sprite_frame(
            &mut b,
            std::slice::from_ref(&under),
            &[(1, 20.0, 30.0, 0xFF00_00FF)],
        );
        assert_eq!(out.cmds().len(), 2);
        assert!(!b.sprites.active);
    }
    // a transparent one draws nothing: no matter
    let clear = solid(0.0, 0.0, 100.0, 100.0, 0x2020_2000);
    let out = sprite_frame(&mut b, &[clear], &[(1, 20.0, 30.0, 0xFF00_00FF)]);
    assert_eq!(out.cmds().len(), 1);
    assert!(b.sprites.active);
    // two candidates overlapping: the later one, over the first, stays in
    // the frame (over the sprite)
    let out = sprite_frame(
        &mut b,
        &[],
        &[(1, 20.0, 30.0, 0xFF00_00FF), (2, 25.0, 35.0, 0x00FF_00FF)],
    );
    assert_eq!(out.cmds().len(), 1);
    assert_eq!(layer.shown.borrow().len(), 1);
}

#[test]
fn eight_sprites_a_line_and_four_palettes() {
    let layer = Layer::default();
    let mut b = backend(&layer);
    // ten of one source on one line: eight shown
    let row: Vec<_> = (0..10)
        .map(|i| (7, 15.0 * i as f32, 40.0, 0xFF00_00FF))
        .collect();
    let out = sprite_frame(&mut b, &[], &row);
    assert_eq!(out.cmds().len(), 2);
    let shown = layer.shown.borrow().clone();
    assert_eq!(shown.len(), 8);
    // by increasing dst_x
    assert!(shown.windows(2).all(|p| p[0].1.dst_x < p[1].1.dst_x));
    // on two lines: all of them
    let rows: Vec<_> = (0..10)
        .map(|i| (7, 15.0 * (i % 5) as f32, 20.0 * (i / 5) as f32, 0xFF00_00FF))
        .collect();
    let out = sprite_frame(&mut b, &[], &rows);
    assert_eq!(out.cmds().len(), 0);
    // five sources of their own palettes (one made a frame): four shown
    let five: Vec<_> = (0..5u32)
        .map(|i| {
            (
                10 + u64::from(i),
                15.0 * i as f32,
                70.0,
                0xFF00_00FF | (i << 16),
            )
        })
        .collect();
    for _ in 0..5 {
        let _ = sprite_frame(&mut b, &[], &five);
    }
    let out = sprite_frame(&mut b, &[], &five);
    assert_eq!(out.cmds().len(), 1);
    assert_eq!(layer.shown.borrow().len(), 4);
}

#[test]
fn flat_layers_under_a_candidate_are_drawn_into_its_source() {
    let layer = Layer::default();
    let mut b = backend(&layer);
    // a translucent band under the candidate: its source is made once the
    // band and the candidate's opacity held for two frames
    let band = solid(0.0, 20.0, 200.0, 40.0, 0xFFFF_FFD8);
    let cand = [(1, 20.25, 30.0, 0xFF00_00FF)];
    let out = sprite_frame(&mut b, std::slice::from_ref(&band), &cand);
    assert_eq!(out.cmds().len(), 2);
    assert!(!b.sprites.active);
    let out = sprite_frame(&mut b, std::slice::from_ref(&band), &cand);
    assert!(b.sprites.active);
    assert_eq!(*layer.sources.borrow(), 1);
    // shown opaque over its place (whole pixels), the band cut around it
    let shown = layer.shown.borrow().clone();
    assert_eq!(shown.len(), 1);
    let s = shown[0].1;
    assert_eq!((s.dst_x, s.dst_y, s.dst_w, s.dst_h), (20, 30, 11, 10));
    assert_eq!((s.opacity, s.fmt), (255, SpriteFormat::PPal8));
    assert_eq!(s.offs_x, -0x4000);
    assert!(out.cmds().len() >= 4);
    let hole = Rect::new(20, 30, 11, 10);
    for cmd in out.cmds() {
        assert!(cmd.clip.intersect(&hole).is_empty());
    }
    // a capture: the band whole, the candidate back
    let full = b.sprites_for_capture().unwrap();
    assert_eq!(full.cmds().len(), 2);
    // a band that does not cover its place: in the frame
    let short = solid(0.0, 35.0, 200.0, 40.0, 0xFFFF_FFD8);
    for _ in 0..2 {
        let out = sprite_frame(&mut b, std::slice::from_ref(&short), &cand);
        assert_eq!(out.cmds().len(), 2);
    }
    assert!(!b.sprites.active);
}
