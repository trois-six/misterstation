//! The sources: their opaque part, their rows and formats.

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
    let (s, at) = make_source(7, &px, 40, 20).unwrap();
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
    assert_eq!(make_source(8, &[0; 16], 4, 4).map(|(s, _)| s.id), None);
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
    let (src, at) = make_source(1, &px, 30, 20).unwrap();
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
    let (s, at) = make_source(1, &px, 8, 6).unwrap();
    assert_eq!((at, s.width, s.height), ((1, 0), 6, 5));
}
