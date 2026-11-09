//! nanosvgrast: coverage, blending, strokes, gradients, the edge sort and
//! the defringe, as in ES's nanosvg.

use super::*;
use crate::core::utils::nanosvg;

fn raster(svg: &str, w: usize, h: usize, scale: f32) -> Vec<u8> {
    let image = nanosvg::parse(svg.as_bytes(), "px", 96.0);
    let mut dst = vec![0u8; w * h * 4];
    Rasterizer::new().rasterize(&image, 0.0, 0.0, scale, &mut dst, w, h, w * 4);
    dst
}

fn px(img: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * w + x) * 4;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

#[test]
fn opaque_fill_and_antialiased_edges() {
    // x from 1 to 2.5: pixel 1 fully covered, pixel 2 half covered
    let img = raster(
        "<svg width='4' height='2'><rect x='1' width='1.5' height='2' fill='#ff0000'/></svg>",
        4,
        2,
        1.0,
    );
    assert_eq!(px(&img, 4, 1, 0), [255, 0, 0, 255]);
    // 5 subsamples of weight 51 each, half covered: 5 * 25 = 125
    assert_eq!(px(&img, 4, 2, 0), [255, 0, 0, 125]);
    // the defringe gives transparent neighbours the color (x = 0 has no
    // left neighbour, and the right one is transparent too... except x = 3,
    // next to the edge pixel)
    assert_eq!(px(&img, 4, 3, 0), [255, 0, 0, 0]);
    assert_eq!(px(&img, 4, 0, 0), [255, 0, 0, 0]);
}

#[test]
fn full_coverage_is_255() {
    // 5 * 51 = 255 exactly
    let img = raster(
        "<svg width='2' height='2'><rect width='2' height='2' fill='#102030'/></svg>",
        2,
        2,
        1.0,
    );
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(px(&img, 2, x, y), [0x10, 0x20, 0x30, 255]);
        }
    }
}

#[test]
fn scale_and_opacity() {
    let img = raster(
        "<svg width='2' height='2'><rect width='1' height='1' fill='#ffffff' fill-opacity='0.5'/></svg>",
        4,
        4,
        2.0,
    );
    // (255 * 0.5) as u8 = 127, opacity 1: iu = 256, a = 127
    assert_eq!(px(&img, 4, 1, 1)[3], 127);
    assert_eq!(px(&img, 4, 2, 2)[3], 0);
}

#[test]
fn shapes_blend_over_each_other() {
    let img = raster(
        "<svg width='1' height='1'><rect width='1' height='1' fill='#0000ff'/><rect width='1' height='1' fill='#ff0000' opacity='0.5'/></svg>",
        1,
        1,
        1.0,
    );
    // premultiplied blend, then unpremultiplied: half red over blue (the
    // opacity is 127/255 after the 8-bit steps; checked against ES's
    // nanosvg)
    assert_eq!(px(&img, 1, 0, 0), [127, 0, 128, 255]);
}

#[test]
fn even_odd_and_non_zero() {
    let rings = |rule: &str| {
        raster(
            &format!(
                "<svg width='6' height='6'><path fill-rule='{rule}' d='M0 0h6v6h-6zM2 2h2v2h-2z'/></svg>"
            ),
            6,
            6,
            1.0,
        )
    };
    let nonzero = rings("nonzero");
    let evenodd = rings("evenodd");
    assert_eq!(px(&nonzero, 6, 3, 3)[3], 255);
    assert_eq!(px(&evenodd, 6, 3, 3)[3], 0);
    assert_eq!(px(&evenodd, 6, 0, 0)[3], 255);
}

#[test]
fn strokes() {
    // a 2 px horizontal line at y = 2: rows 1 and 2 covered
    let img = raster(
        "<svg width='6' height='4'><line x1='1' y1='2' x2='5' y2='2' stroke='#00ff00' stroke-width='2'/></svg>",
        6,
        4,
        1.0,
    );
    assert_eq!(px(&img, 6, 3, 1), [0, 255, 0, 255]);
    assert_eq!(px(&img, 6, 3, 2), [0, 255, 0, 255]);
    assert_eq!(px(&img, 6, 3, 0)[3], 0);
    // butt caps: nothing before x = 1
    assert_eq!(px(&img, 6, 0, 1)[3], 0);
    // square caps extend by half the width
    let img = raster(
        "<svg width='6' height='4'><line x1='1' y1='2' x2='5' y2='2' stroke='#00ff00' stroke-width='2' stroke-linecap='square'/></svg>",
        6,
        4,
        1.0,
    );
    assert_eq!(px(&img, 6, 0, 1)[3], 255);
    // too thin to be drawn
    let img = raster(
        "<svg width='6' height='4'><line x1='1' y1='2' x2='5' y2='2' stroke='#00ff00' stroke-width='0.005'/></svg>",
        6,
        4,
        1.0,
    );
    assert!(img.as_chunks::<4>().0.iter().all(|p| p[3] == 0));
}

#[test]
fn joins_caps_and_dashes_draw() {
    for extra in [
        "stroke-linejoin='round' stroke-linecap='round'",
        "stroke-linejoin='bevel'",
        "stroke-linejoin='miter' stroke-miterlimit='1'",
        "stroke-dasharray='3 2' stroke-dashoffset='1'",
        "stroke-dasharray='3' stroke-linecap='round'",
    ] {
        let img = raster(
            &format!(
                "<svg width='20' height='20'><path d='M2 2L18 2L18 18L2 18z' fill='none' stroke='#000' stroke-width='3' {extra}/></svg>"
            ),
            20,
            20,
            1.0,
        );
        // a corner is drawn, the inside isn't
        assert_eq!(px(&img, 20, 17, 2)[3], 255, "{extra}");
        assert_eq!(px(&img, 20, 10, 10)[3], 0, "{extra}");
    }
}

#[test]
fn huge_strokes_and_tiny_dashes_are_bounded() {
    // ES bug fixed: billions of edges (out of memory or a hang)
    assert_eq!(curve_divs(1e8, NSVG_PI, 0.25), MAX_CURVE_DIVS);
    // an infinite width: NaN, the minimum
    assert_eq!(curve_divs(f32::INFINITY, NSVG_PI, 0.25), 2);
    // a usual width is untouched
    assert_eq!(curve_divs(1.5, NSVG_PI, 0.25), 3);

    let start = std::time::Instant::now();
    for extra in [
        "stroke-width='1e8' stroke-linejoin='round' stroke-linecap='round'",
        "stroke-width='1' stroke-dasharray='0.000001 0.000001'",
    ] {
        let svg = format!(
            "<svg width='20' height='20'><path d='M0 0L4000 0L4000 4000L0 4000L0 1L4000 1' \
             fill='none' stroke='#000' {extra}/></svg>"
        );
        let image = nanosvg::parse(svg.as_bytes(), "px", 96.0);
        let mut dst = vec![0u8; 20 * 20 * 4];
        let mut r = Rasterizer::new();
        r.rasterize(&image, 0.0, 0.0, 1.0, &mut dst, 20, 20, 20 * 4);
        assert!(r.edges.len() <= MAX_EDGES, "{extra}");
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(60));

    let mut edges = vec![
        Edge {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 0.0,
            dir: 0,
        };
        MAX_EDGES
    ];
    add_edge(&mut edges, 0.0, 0.0, 1.0, 1.0);
    assert_eq!(edges.len(), MAX_EDGES);
}

/// FNV-1a of a raster.
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Rasters compared with ES's nanosvg (`nanosvg.h` and `nanosvgrast.h`
/// of ES `d9efd746`, compiled as ES compiles them: C++, GCC `-O2`,
/// x86-64): their FNV-1a hashes. The SVG files of the resources and of the
/// carbon theme are compared with ES itself by the reference tests
/// (`tests/es_reference_font.rs`, `svg_pixels`).
#[test]
fn rasters_match_es_nanosvg() {
    let cases: [(&str, usize, usize, f32, u64); 6] = [
        (
            "<svg width='20' height='20'><path d='M2 2L18 2L18 18L2 18z' fill='none' stroke='#000' stroke-width='3' stroke-dasharray='3 2' stroke-dashoffset='1'/></svg>",
            20,
            20,
            1.0,
            0xB533_7134_F066_809F,
        ),
        (
            "<svg width='24' height='24'><path d='M3 12l6 6L21 4' fill='none' stroke='#2a7' stroke-width='2.5' stroke-linecap='round' stroke-linejoin='round'/></svg>",
            48,
            48,
            2.0,
            0xEFAC_2D7C_240E_E7FA,
        ),
        (
            "<svg width='30' height='20' viewBox='0 0 15 10'><path d='M1 9 A7 7 0 0 1 14 9 Z' fill='#c33' stroke='#000' stroke-width='0.5' stroke-linejoin='bevel'/></svg>",
            45,
            30,
            1.5,
            0x5B20_8689_F595_6972,
        ),
        (
            "<svg width='32' height='32'><defs><radialGradient id='r' cx='40%' cy='40%' r='60%'><stop offset='0' stop-color='#fff'/><stop offset='0.5' stop-color='#88f' stop-opacity='0.8'/><stop offset='1' stop-color='#004'/></radialGradient></defs><circle cx='16' cy='16' r='14' fill='url(#r)'/></svg>",
            32,
            32,
            1.0,
            0xEAF8_E529_ED10_648F,
        ),
        (
            "<svg width='40' height='12'><g transform='rotate(10 20 6) skewX(15)'><rect x='2' y='2' width='36' height='8' rx='3' fill='rgb(10%, 60%, 30%)' fill-opacity='0.7'/><polygon points='5,2 9,10 1,10' fill='gold' fill-rule='evenodd'/></g></svg>",
            40,
            12,
            1.0,
            0x0B48_B8C3_BB41_96C0,
        ),
        (
            "<svg width='16' height='16'><path d='M8 1c3.9 0 7 3.1 7 7s-3.1 7-7 7-7-3.1-7-7 3.1-7 7-7zm0 2a5 5 0 100 10A5 5 0 008 3z' fill='#333'/><polyline points='4,8 7,11 12,5' fill='none' stroke='#fff' stroke-width='1.5' stroke-miterlimit='2'/></svg>",
            37,
            37,
            2.3125,
            0x0330_F83F_314E_EE18,
        ),
    ];
    for (svg, w, h, scale, hash) in cases {
        let img = raster(svg, w, h, scale);
        assert_eq!(fnv1a(&img), hash, "{svg}");
    }
}

#[test]
fn linear_gradient() {
    let img = raster(
        "<svg width='256' height='1'><defs><linearGradient id='g'><stop offset='0' stop-color='#000'/><stop offset='1' stop-color='#fff'/></linearGradient></defs><rect width='256' height='1' fill='url(#g)'/></svg>",
        256,
        1,
        1.0,
    );
    // ES's nanosvg: the color table and its 8-bit interpolation stop short
    // of white at the end
    assert_eq!(px(&img, 256, 0, 0), [0, 0, 0, 255]);
    assert_eq!(px(&img, 256, 128, 0), [126, 126, 126, 255]);
    assert_eq!(px(&img, 256, 255, 0), [253, 253, 253, 255]);
}

#[test]
fn radial_gradient() {
    let img = raster(
        "<svg width='20' height='20'><radialGradient id='g'><stop offset='0' stop-color='#fff'/><stop offset='1' stop-color='#000'/></radialGradient><rect width='20' height='20' fill='url(#g)'/></svg>",
        20,
        20,
        1.0,
    );
    assert!(px(&img, 20, 10, 10)[0] > 230);
    assert_eq!(px(&img, 20, 0, 0)[0], 0);
}

#[test]
fn hidden_shapes_are_skipped() {
    let img = raster(
        "<svg width='2' height='2'><rect width='2' height='2' display='none'/></svg>",
        2,
        2,
        1.0,
    );
    assert!(img.iter().all(|&b| b == 0));
}

#[test]
fn roundf_adds_half_in_double() {
    // 0.49999997 + 0.5 is 0.99999997 in double, 1.0 once a float
    assert_eq!(roundf(0.499_999_97), 1.0);
    assert_eq!(roundf(-0.499_999_97), -1.0);
    assert_eq!(roundf(1.5), 2.0);
    assert_eq!(roundf(-1.5), -2.0);
    assert_eq!(roundf(0.25), 0.0);
}

#[test]
fn edge_sort_is_glibcs_stable_merge_sort() {
    let edge = |y0: f32, dir: i32| Edge {
        x0: 0.0,
        y0,
        x1: 0.0,
        y1: 0.0,
        dir,
    };
    let mut edges: Vec<Edge> = [3.0, 1.0, 3.0, 2.0, 1.0, 0.0, 3.0]
        .iter()
        .enumerate()
        .map(|(i, &y)| edge(y, i as i32))
        .collect();
    let mut tmp = Vec::new();
    msort(&mut edges, &mut tmp);
    let order: Vec<i32> = edges.iter().map(|e| e.dir).collect();
    assert_eq!(order, [5, 1, 4, 3, 0, 2, 6]);
    // NaN keys (an inconsistent order): no panic, glibc's result
    let mut edges = vec![edge(2.0, 0), edge(f32::NAN, 1), edge(1.0, 2), edge(0.0, 3)];
    msort(&mut edges, &mut tmp);
    let order: Vec<i32> = edges.iter().map(|e| e.dir).collect();
    // [2, NaN] stays (NaN "equal"), [1, 0] -> [0, 1]; merge: 2 > 0, 2 > 1,
    // then the rest of the left half
    assert_eq!(order, [3, 2, 0, 1]);
}

#[test]
fn defringe_skips_the_first_column_and_row() {
    // nanosvg quirk kept: x-1 > 0 and y-1 > 0
    let w = 3;
    let mut img = vec![0u8; w * 3 * 4];
    let set = |img: &mut Vec<u8>, x: usize, y: usize, c: [u8; 4]| {
        let i = (y * w + x) * 4;
        img[i..i + 4].copy_from_slice(&c);
    };
    // opaque pixel at (0, 0) with a transparent one at (1, 0): x = 1 has
    // x-1 = 0, not > 0, so it doesn't take (0, 0)'s color
    set(&mut img, 0, 0, [200, 100, 50, 255]);
    // a half transparent pixel at (2, 2), premultiplied
    set(&mut img, 2, 2, [64, 32, 0, 128]);
    unpremultiply_alpha(&mut img, w, 3, w * 4);
    assert_eq!(&img[4..8], &[0, 0, 0, 0]);
    // (0, 1): its top neighbour (0, 0) is at y-1 = 0: skipped too
    assert_eq!(&img[w * 4..w * 4 + 4], &[0, 0, 0, 0]);
    // unpremultiplied: 64 * 255 / 128 = 127
    let i = (2 * w + 2) * 4;
    assert_eq!(&img[i..i + 4], &[127, 63, 0, 128]);
    // (1, 2) takes it from its right
    let i = (2 * w + 1) * 4;
    assert_eq!(&img[i..i + 4], &[127, 63, 0, 0]);
}

#[test]
fn degenerate_inputs_do_not_panic() {
    for svg in [
        "<svg width='4' height='4'><path d='M0 0L1e30 1L0 2z'/></svg>",
        "<svg width='4' height='4'><path d='M0 0L4 1e-7L0 4z'/></svg>",
        "<svg width='4' height='4'><rect width='4' height='4' fill='url(#g)'/><linearGradient id='g' x2='0'><stop offset='nan'/><stop offset='1'/></linearGradient></svg>",
        "<svg width='4' height='4'><path d='M1 1L1 1' stroke='#000'/></svg>",
        "<svg width='4' height='4'><path d='M0 0L4 4' stroke='#000' stroke-width='1e30'/></svg>",
        "<svg width='4' height='4'><path d='M0 0L4 4' stroke='#000' stroke-dasharray='1e-3 1e30'/></svg>",
        "<svg width='4' height='4'><rect width='4' height='4' transform='scale(0)' fill='url(#g)'/><linearGradient id='g'><stop/></linearGradient></svg>",
        "<svg width='4' height='4'><rect width='4' height='4' opacity='0e400'/></svg>",
    ] {
        raster(svg, 4, 4, 1.0);
        raster(svg, 4, 4, 0.0);
    }
    // a zero-size raster
    raster(
        "<svg width='4' height='4'><rect width='4' height='4'/></svg>",
        0,
        0,
        1.0,
    );
}

/// nanosvg's blend formula, without the shortcuts of [`blend`].
fn blend_formula(dst: &mut [u8], cover: u8, c: u32) {
    let ch = |shift: u32| ((c >> shift) & 0xff) as i32;
    let mut a = div255(i32::from(cover) * ch(24));
    let ia = 255 - a;
    let r = div255(ch(0) * a) + div255(ia * i32::from(dst[0]));
    let g = div255(ch(8) * a) + div255(ia * i32::from(dst[1]));
    let b = div255(ch(16) * a) + div255(ia * i32::from(dst[2]));
    a += div255(ia * i32::from(dst[3]));
    dst.copy_from_slice(&[r as u8, g as u8, b as u8, a as u8]);
}

#[test]
fn blend_shortcuts_give_the_formulas_result() {
    for v in 0..=255u32 {
        for cover in [0u8, 255] {
            for (c, d) in [
                (0xff00_0000 | v | (v << 8) | (v << 16), v as u8),
                (v << 24 | 0x0012_3456, 255 - v as u8),
                (0xff00_0000 | (255 - v), v as u8),
            ] {
                let mut fast = [d, d / 2, 255 - d, d];
                let mut slow = fast;
                blend(&mut fast, cover, c);
                blend_formula(&mut slow, cover, c);
                assert_eq!(fast, slow, "cover {cover} color {c:08x} dst {d}");
            }
        }
    }
    // the unpremultiply shortcut: v * 255 / 255 == v
    assert!((0..=255).all(|v: i32| v * 255 / 255 == v));
}
