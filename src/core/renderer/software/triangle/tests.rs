//! The identities `draw` relies on to give `general`'s pixels (the whole
//! loops are compared in `software::tests`,
//! `rotated_quads_draw_what_the_general_loop_draws`).

use super::*;

/// `x.clamp(0.0, 255.0) as u32` is `(x as u32).min(255)` for every `f32`:
/// all the values around the clamp's edges, every integer and half in
/// range, the specials, and a sweep of bit patterns.
#[test]
fn integer_clamp_is_the_float_clamp() {
    let reference = |x: f32| x.clamp(0.0, 255.0) as u32;
    let fast = |x: f32| (x as u32).min(255);
    let mut values = vec![
        f32::NAN,
        -f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -0.0,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
        255.0,
        255.999_98,
        256.0,
        4_294_967_296.0,
    ];
    values.extend((-512..=1024).map(|i| i as f32 * 0.5));
    for x in [0.0f32, 1.0, 254.0, 255.0, 256.0] {
        let mut d = x;
        for _ in 0..64 {
            d = d.next_down();
            values.push(d);
        }
        let mut u = x;
        for _ in 0..64 {
            u = u.next_up();
            values.push(u);
        }
    }
    values.extend((0..=u32::MAX).step_by(65_521).map(f32::from_bits));
    for x in values {
        assert_eq!(fast(x), reference(x), "{x:?} ({:#x})", x.to_bits());
    }
}

/// `tinted` is `modulate` of the unpacked texel and color, packed again,
/// for every channel value pair (each channel at a time), and leaves the
/// texel as it is for a white color.
#[test]
fn tinted_is_modulate() {
    for t in 0..=255u32 {
        for k in 0..=255u32 {
            let texel = t << 24 | (255 - t) << 16 | (t ^ 0x5A) << 8 | (t / 3);
            let color = k << 24 | (k / 2) << 16 | (255 - k) << 8 | (k ^ 0xA5);
            assert_eq!(
                tinted(texel, color),
                argb(modulate(rgba_of_argb(texel), rgba_of_argb(color))),
                "{texel:08x} {color:08x}"
            );
        }
        assert_eq!(tinted(t * 0x0101_0101, u32::MAX), t * 0x0101_0101);
    }
}

/// The packed fetches are the unpacked ones, packed.
#[test]
fn packed_fetches_are_the_fetches() {
    let rgba: Vec<u32> = (0..35u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect();
    let alpha: Vec<u8> = (0..35u8).map(|i| i.wrapping_mul(97)).collect();
    for (texels, repeat) in [
        (Texels::Rgba(&rgba), false),
        (Texels::Rgba(&rgba), true),
        (Texels::Alpha(&alpha), false),
        (Texels::Alpha(&alpha), true),
    ] {
        let sm = Sampler {
            texels,
            w: 7,
            h: 5,
            repeat,
        };
        for u in (-600..600).step_by(7) {
            for v in (-500..500).step_by(11) {
                let (u16, v16) = (i64::from(u) << 13, i64::from(v) << 13);
                assert_eq!(sm.fetch_argb(u16, v16), argb(sm.fetch(u16, v16)));
                assert_eq!(
                    sm.fetch_linear_argb(u * 3, v * 3),
                    argb(sm.fetch_linear(u * 3, v * 3))
                );
            }
        }
    }
}
