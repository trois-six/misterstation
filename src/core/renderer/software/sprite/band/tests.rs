//! The flat layers under a sprite: its place, the layers found under it,
//! the source drawn over them, the pieces of the layers cut around it.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)] // (small test sizes and coordinates)

use super::*;

/// An untextured quad of `col` (`0xRRGGBBAA`) from (`x`, `y`), `w` x `h`,
/// in `clip`.
fn solid(x: f32, y: f32, w: f32, h: f32, col: u32, clip: Rect) -> DrawCmd {
    let v = |a: f32, b: f32| Vertex::new(Vec2::new(a, b), Vec2::new(0.0, 0.0), col);
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![v(x, y), v(x, y + h), v(x + w, y), v(x + w, y + h)],
        tex_version: 0,
        texture: None,
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip,
        bounds: Rect::new(x as i32, y as i32, w.ceil() as i32 + 1, h.ceil() as i32 + 1)
            .intersect(&clip),
        smooth: false,
    }
}

const SCREEN: Rect = Rect {
    x: 0,
    y: 0,
    w: 200,
    h: 100,
};

fn spec(x: f32, y: f32, scale: f32) -> SpriteSpec {
    SpriteSpec {
        key: 1,
        x,
        y,
        scale,
        opacity: 255,
        width: 20,
        height: 10,
    }
}

#[test]
fn a_place_is_the_source_rounded_out_in_its_clip() {
    let s = (200, 100);
    assert_eq!(
        hole_of(&spec(10.25, 5.5, 1.0), SCREEN, s, false),
        Rect::new(10, 5, 21, 11)
    );
    assert_eq!(
        hole_of(&spec(10.0, 5.0, 0.5), SCREEN, s, false),
        Rect::new(10, 5, 10, 5)
    );
    // clipped by its clip rectangle and the screen
    let clip = Rect::new(15, 0, 100, 8);
    assert_eq!(
        hole_of(&spec(10.0, 5.0, 1.0), clip, s, false),
        Rect::new(15, 5, 15, 3)
    );
    assert!(hole_of(&spec(-40.0, 5.0, 1.0), SCREEN, s, false).is_empty());
    // out of its clip rectangle: moved into it when `near`
    assert_eq!(
        hole_of(&spec(-40.0, 5.0, 1.0), SCREEN, s, true),
        Rect::new(0, 5, 20, 10)
    );
    assert_eq!(
        hole_of(&spec(250.0, 5.0, 1.0), SCREEN, s, true),
        Rect::new(180, 5, 20, 10)
    );
}

#[test]
fn flat_layers_covering_the_place_are_found_under_it() {
    let band = solid(0.0, 20.0, 200.0, 40.0, 0xFFFF_FFD8, SCREEN);
    let fade = solid(0.0, 0.0, 200.0, 100.0, 0x0000_0040, SCREEN);
    let clear = solid(0.0, 0.0, 200.0, 100.0, 0x1234_5600, SCREEN);
    let list = DisplayList::from_cmds(&[fade.clone(), clear, band.clone()]);
    let hole = Rect::new(30, 25, 20, 10);
    let mut out = Vec::new();
    assert!(stack_under(&list, &[], (0, 3), hole, &mut out));
    // (the transparent one draws nothing)
    assert_eq!(out, [(0, 0x0000_0040), (2, 0xFFFF_FFD8)]);
    let bake = bake_of(&out, 0x80).unwrap();
    assert_eq!(bake.colours(), [0x0000_0040, 0xFFFF_FFD8]);
    assert_eq!(bake_of(&[], 0x80), None);
    // from the end of a page's group: the fade is in the page
    assert!(stack_under(&list, &[], (1, 3), hole, &mut out));
    assert_eq!(out, [(2, 0xFFFF_FFD8)]);
    // a candidate already taken out of the frame does not count
    assert!(stack_under(
        &list,
        std::slice::from_ref(&(0..1)),
        (0, 3),
        hole,
        &mut out
    ));
    assert_eq!(out, [(2, 0xFFFF_FFD8)]);
    // the band does not cover the place: false
    let low = Rect::new(30, 55, 20, 10);
    assert!(!stack_under(&list, &[], (0, 3), low, &mut out));
    // a gradient, a texture, another blend: false
    let mut gradient = band.clone();
    gradient.verts[1].col = 0x0000_00D8;
    let list = DisplayList::from_cmds(&[gradient]);
    assert!(!stack_under(&list, &[], (0, 1), hole, &mut out));
    let mut add = band;
    add.dst = Blend::One;
    let list = DisplayList::from_cmds(&[add]);
    assert!(!stack_under(&list, &[], (0, 1), hole, &mut out));
    // nothing under it: true, none
    let list = DisplayList::from_cmds(&[fade]);
    assert!(stack_under(&list, &[], (1, 1), hole, &mut out));
    assert!(out.is_empty());
}

/// Every pixel of `r` is in exactly one of `pieces` or one of `holes`.
fn tiles(r: Rect, holes: &[Rect], pieces: &[Rect]) {
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let p = Rect::new(x, y, 1, 1);
            let n = pieces
                .iter()
                .filter(|q| !q.intersect(&p).is_empty())
                .count();
            let h = holes.iter().any(|q| !q.intersect(&p).is_empty());
            assert_eq!(n, usize::from(!h), "pixel {x}, {y}");
        }
    }
    for q in pieces {
        assert!(!q.is_empty() && inside(*q, r));
    }
}

#[test]
fn the_layers_are_cut_in_pieces_around_the_places() {
    let (mut ys, mut out) = (Vec::new(), Vec::new());
    let band = Rect::new(0, 20, 200, 40);
    // three logos of different heights, one past the band's edge
    let holes = [
        Rect::new(10, 25, 30, 20),
        Rect::new(60, 30, 40, 10),
        Rect::new(150, 15, 60, 30),
    ];
    pieces(band, &holes, &mut ys, &mut out);
    tiles(band, &holes, &out);
    // none: the whole
    pieces(band, &[], &mut ys, &mut out);
    assert_eq!(out, [band]);
    // the whole of it: nothing
    pieces(band, &[band], &mut ys, &mut out);
    assert!(out.is_empty());
}

#[test]
fn a_cut_frame_draws_the_layers_around_the_places_only() {
    let band = solid(0.0, 20.0, 200.0, 40.0, 0xFFFF_FFD8, SCREEN);
    let logo = solid(30.0, 25.0, 20.0, 10.0, 0xFF00_00FF, SCREEN);
    let text = solid(0.0, 80.0, 50.0, 10.0, 0x00FF_00FF, SCREEN);
    let list = DisplayList::from_cmds(&[band, logo, text]);
    let hole = Rect::new(30, 25, 20, 10);
    let mut out = DisplayList::new();
    cut_frame(
        &list,
        std::slice::from_ref(&(1..2)),
        &[(0, hole)],
        &mut Cutter::default(),
        &mut out,
    );
    // the band's pieces, then the text; the logo left out
    let n = out.cmds().len();
    assert!(n >= 4);
    let pixels = |l: &DisplayList| super::super::super::rasterize_keep(l, 200, 100);
    let (got, whole) = (
        pixels(&out),
        pixels(&DisplayList::from_cmds(&[
            solid(0.0, 20.0, 200.0, 40.0, 0xFFFF_FFD8, SCREEN),
            solid(0.0, 80.0, 50.0, 10.0, 0x00FF_00FF, SCREEN),
        ])),
    );
    for y in 0..100 {
        for x in 0..200 {
            let i = (y * 200 + x) as usize;
            if hole.intersect(&Rect::new(x, y, 1, 1)).is_empty() {
                assert_eq!(got[i], whole[i], "pixel {x}, {y}");
            } else {
                assert_eq!(got[i], 0, "pixel {x}, {y} in the place");
            }
        }
    }
}

#[test]
fn a_source_over_layers_holds_them_and_the_element_at_its_opacity() {
    let content = DisplayList::from_cmds(&[solid(
        2.0,
        2.0,
        6.0,
        4.0,
        0xFF00_00FF,
        Rect::new(0, 0, 10, 8),
    )]);
    // its commands in the frame: at opacity 0x80, elsewhere
    let frame = DisplayList::from_cmds(&[
        solid(0.0, 0.0, 200.0, 100.0, 0xFFFF_FFD8, SCREEN),
        solid(52.0, 32.0, 6.0, 4.0, 0xFF00_0080, SCREEN),
    ]);
    let bake = bake_of(&[(0, 0xFFFF_FFD8)], 0x80).unwrap();
    let (px, bg) = draw_baked(&bake, &content, (&frame, 1..2), 10, 8).unwrap();
    // the band over transparent black, premultiplied
    assert_eq!(bg, 0xD8D8_D8D8);
    assert_eq!(px[0], bg);
    // the element at its frame's opacity over the band, as the frame
    // draws it
    let at = super::super::super::rasterize_keep(&frame, 200, 100);
    assert_eq!(px[3 * 10 + 4], at[33 * 200 + 54]);
    assert_eq!(px[9], at[0]);
    // other commands than the source's: none
    assert!(draw_baked(&bake, &content, (&frame, 0..2), 10, 8).is_none());
}
