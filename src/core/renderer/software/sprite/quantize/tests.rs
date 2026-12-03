//! The quantizer: exact palettes, the median cut, ARGB4444, the error
//! that picks between them.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)] // (small test pictures, channels named as in the formulas)

use super::*;

/// The premultiplied pixel the core shows for `q`'s pixel `i` (the
/// decoding of `FMT` 7 and 5: the entry, or the 4-bit values `v * 17`
/// with the colour weighed by the alpha).
fn shown(q: &Quantized, i: usize) -> u32 {
    match q {
        Quantized::Pal8 { indices, palette } => palette[indices[i] as usize],
        Quantized::Argb4444(p) => {
            let v = u32::from(p[i]);
            let [a, r, g, b] = [v >> 12, (v >> 8) & 15, (v >> 4) & 15, v & 15].map(|c| c * 17);
            let pm = |c: u32| (c * a + 127) / 255;
            a << 24 | pm(r) << 16 | pm(g) << 8 | pm(b)
        }
    }
}

/// `0xAARRGGBB` with the colour premultiplied by `a`.
fn premul(a: u32, r: u32, g: u32, b: u32) -> u32 {
    let pm = |c: u32| (c * a + 127) / 255;
    a << 24 | pm(r) << 16 | pm(g) << 8 | pm(b)
}

/// A soft-edged disc of `colours` rings on transparent black, `n` x `n`:
/// what a carousel logo looks like (few colours, antialiased edges).
fn logo(n: usize, colours: &[(u32, u32, u32)]) -> Vec<u32> {
    let c = n as f32 / 2.0;
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f32 + 0.5 - c, (i / n) as f32 + 0.5 - c);
            let d = (x * x + y * y).sqrt();
            let a = ((c - 1.0 - d) * 255.0 / 3.0).clamp(0.0, 255.0) as u32;
            let (r, g, b) = colours[((d / c) * colours.len() as f32) as usize % colours.len()];
            premul(a, r, g, b)
        })
        .collect()
}

/// The largest difference of a channel between `px` and what the core
/// shows of `q`.
fn worst(px: &[u32], q: &Quantized) -> u32 {
    (0..px.len())
        .map(|i| {
            (0..4)
                .map(|c| ch(px[i], c).abs_diff(ch(shown(q, i), c)))
                .max()
                .unwrap()
        })
        .max()
        .unwrap()
}

#[test]
fn few_colours_are_kept_exactly() {
    let px: Vec<u32> = (0..64 * 32)
        .map(|i| premul(255, (i % 7) * 30, 10, (i % 5) * 50))
        .collect();
    let q = quantize_over(&px, 64, 32, 0);
    assert!(matches!(q, Quantized::Pal8 { .. }));
    assert_eq!(worst(&px, &q), 0);
    // 255 colours besides transparent black: still exact
    let px: Vec<u32> = (0..510)
        .map(|i| {
            if i % 2 == 0 {
                0
            } else {
                premul(255, i / 2, 0, 0)
            }
        })
        .collect();
    let q = quantize_over(&px, 510, 1, 0);
    let Quantized::Pal8 { indices, palette } = &q else {
        panic!("not a palette");
    };
    assert_eq!(worst(&px, &q), 0);
    assert_eq!((indices[0], palette[0]), (0, 0));
}

#[test]
fn a_logo_takes_a_palette_close_to_its_pixels() {
    let px = logo(96, &[(230, 40, 40), (250, 250, 250), (20, 60, 200)]);
    let q = quantize_over(&px, 96, 96, 0);
    let Quantized::Pal8 { indices, palette } = &q else {
        panic!("a logo is palettized");
    };
    // transparent black stays exact, entry 0
    for (i, &p) in px.iter().enumerate() {
        if p == 0 {
            assert_eq!(indices[i], 0);
        }
    }
    // premultiplied entries: no colour above its alpha
    for &e in palette.iter() {
        for c in 0..3 {
            assert!(ch(e, c) <= ch(e, 3), "{e:#x}");
        }
    }
    assert!(worst(&px, &q) <= 24, "{}", worst(&px, &q));
}

#[test]
fn noise_takes_argb4444() {
    let mut s = 1u32;
    let mut rnd = || {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
        s >> 8
    };
    let px: Vec<u32> = (0..64 * 64)
        .map(|_| premul(255, rnd() & 255, rnd() & 255, rnd() & 255))
        .collect();
    let q = quantize_over(&px, 64, 64, 0);
    assert!(matches!(q, Quantized::Argb4444(_)));
    // the 4-bit rounding: at most half a step of 17, and the alpha
    assert!(worst(&px, &q) <= 9, "{}", worst(&px, &q));
}

#[test]
fn argb4444_edges_keep_their_neighbour_s_colour() {
    // an opaque red pixel between transparent ones
    let px = [0, premul(255, 255, 0, 0), 0, 0];
    let out = argb4444(&px, 2, 2);
    assert_eq!(out[1], 0xFF00);
    // the transparent neighbours: red, alpha 0; the corner keeps black
    assert_eq!((out[0], out[3]), (0x0F00, 0x0F00));
    assert_eq!(out[2], 0);
}

#[test]
fn the_smaller_error_picks_the_format() {
    // a smooth ramp of alpha and colour (many colours): whichever keeps
    // it better, within ARGB4444's error
    let px: Vec<u32> = (0..128 * 64)
        .map(|i| {
            let (x, y) = ((i % 128) as u32, (i / 128) as u32);
            premul(x * 2, 255 - x, y * 4, 128)
        })
        .collect();
    let q = quantize_over(&px, 128, 64, 0);
    let other = match &q {
        Quantized::Pal8 { .. } => Quantized::Argb4444(argb4444(&px, 128, 64)),
        Quantized::Argb4444(_) => {
            let (indices, palette, _) = median_cut(&px, 0);
            Quantized::Pal8 { indices, palette }
        }
    };
    let sq = |q: &Quantized| -> u64 {
        (0..px.len())
            .map(|i| {
                (0..4)
                    .map(|c| u64::from(ch(px[i], c).abs_diff(ch(shown(q, i), c))).pow(2))
                    .sum::<u64>()
            })
            .sum()
    };
    assert!(sq(&q) <= sq(&other));
    let (_, _, err) = median_cut(&px, 0);
    let measured = match &q {
        Quantized::Pal8 { .. } => err,
        Quantized::Argb4444(_) => argb4444_error(&px),
    };
    assert_eq!(measured, sq(&q));
}

#[test]
fn an_empty_source_is_a_palette_of_transparent_black() {
    let q = quantize_over(&[0; 16], 4, 4, 0);
    assert_eq!(
        q,
        Quantized::Pal8 {
            indices: vec![0; 16],
            palette: Box::new([0; 256])
        }
    );
}

/// A logo drawn over a translucent band (`0xD8` of white, premultiplied):
/// the band is entry 0, exact, whether the logo's colours fit a palette or
/// not, and the source stays palettized.
#[test]
fn the_band_under_a_logo_is_entry_0_exactly() {
    let band = premul(0xD8, 255, 255, 255);
    let over = |p: u32| {
        // the logo's premultiplied pixel over the band
        let a = p >> 24;
        let mix = |s: usize| ch(p, s) + (ch(band, s) * (255 - a) + 127) / 255;
        mix(3) << 24 | mix(2) << 16 | mix(1) << 8 | mix(0)
    };
    // few colours: the exact palette
    let few: Vec<u32> = logo(24, &[(200, 0, 0), (0, 0, 200)])
        .into_iter()
        .map(over)
        .collect();
    let Quantized::Pal8 { indices, palette } = quantize_over(&few, 24, 24, band) else {
        panic!("palettized");
    };
    assert_eq!(palette[0], band);
    for (i, &p) in few.iter().enumerate() {
        assert_eq!(palette[indices[i] as usize], p);
        assert_eq!(indices[i] == 0, p == band);
    }
    // noise over the band: the median cut, the band still exact
    let mut s = 11u32;
    let mut noisy = vec![band; 32 * 32];
    for p in &mut noisy[100..900] {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
        *p = 0xFF00_0000 | (s >> 8);
    }
    let Quantized::Pal8 { indices, palette } = quantize_over(&noisy, 32, 32, band) else {
        panic!("palettized");
    };
    assert_eq!(palette[0], band);
    assert!(indices[..100].iter().all(|&i| i == 0));
    assert!(indices[100..900].iter().all(|&i| i != 0));
    // (transparent black among them is a colour like the others)
    let mut with_black = few.clone();
    with_black[0] = 0;
    let Quantized::Pal8 { indices, palette } = quantize_over(&with_black, 24, 24, band) else {
        panic!("palettized");
    };
    assert_ne!(indices[0], 0);
    assert_eq!(palette[indices[0] as usize], 0);
}
