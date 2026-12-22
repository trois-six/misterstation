//! Port of `es-core/src/math`: vectors, the affine transform and the scalar
//! helpers (`Math::lerp`, `Math::Scroll::bounce`, ...).

use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

pub const PI: f64 = std::f64::consts::PI;

pub fn deg_to_rad(deg: f32) -> f32 {
    (f64::from(deg) * (PI / 180.0)) as f32
}

/// `Math::round`: rounds half up (`floor(x + 0.5)`), unlike `f32::round`.
pub fn round(x: f32) -> f32 {
    floor(x + 0.5)
}

/// Magnitude from which every `f32` is an integer (2^23).
const INTEGRAL: f32 = 8_388_608.0;

/// `f32::floor`, the same result for every input (the sign of a zero,
/// infinities, NaN), without a library call. The Cortex-A9's VFPv3 (and
/// baseline x86-64) has no rounding instruction: `f32::floor` is a call to
/// `floorf`, on every frame's coordinates. Below 2^23 in magnitude, the
/// truncating conversion to `i32` (one instruction) corrected by one;
/// from 2^23 (and for NaN) `x` itself.
#[inline(always)]
pub fn floor(x: f32) -> f32 {
    if x.abs() < INTEGRAL {
        let t = x as i32 as f32;
        // the sign of `x`: `floor(-0.0)` is -0.0
        (if t > x { t - 1.0 } else { t }).copysign(x)
    } else {
        x
    }
}

/// `f32::ceil`, as [`floor`]: the same result for every input
/// (`ceil(-0.5)` is -0.0), without a library call.
#[inline(always)]
pub fn ceil(x: f32) -> f32 {
    if x.abs() < INTEGRAL {
        let t = x as i32 as f32;
        (if t < x { t + 1.0 } else { t }).copysign(x)
    } else {
        x
    }
}

/// `n as f32`: a count, index or length in pixels as a coordinate.
#[inline]
#[must_use]
pub const fn to_f32(n: i32) -> f32 {
    n as f32
}

/// `x as i32`: truncating, saturating, NaN to 0.
#[inline]
#[must_use]
pub const fn trunc_i32(x: f32) -> i32 {
    x as i32
}

/// A length or index as the `i32` ES counts with (saturating).
#[inline]
#[must_use]
pub fn to_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// An `i32` of ES as an index; a negative one is out of any range.
#[inline]
#[must_use]
pub fn to_index(n: i32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// `x as i64` (truncating, saturating, NaN to 0), without the
/// `__aeabi_f2lz` library call 32-bit ARM makes for every float to 64-bit
/// integer conversion: through the single-instruction `i32` conversion
/// within its range.
#[inline(always)]
pub fn to_i64(x: f32) -> i64 {
    if x.abs() < 2_147_483_648.0 {
        i64::from(x as i32)
    } else {
        x as i64
    }
}

pub fn clamp(min: f32, max: f32, x: f32) -> f32 {
    x.min(max).max(min)
}

pub fn lerp(start: f32, end: f32, fraction: f32) -> f32 {
    start + (end - start) * clamp(0.0, 1.0, fraction)
}

pub fn smoother_step(left: f32, right: f32, x: f32) -> f32 {
    let x = clamp(0.0, 1.0, (x - left) / (right - left));
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// `Math::Scroll`: offsets for text marquees.
pub mod scroll {
    use super::lerp;
    #[cfg(test)]
    use super::smoother_step;

    #[cfg(test)]
    pub fn bounce(delay: f32, scroll_time: f32, current: f32, length: f32) -> f32 {
        if current < delay {
            0.0
        } else if current < delay + scroll_time {
            lerp(
                0.0,
                length,
                smoother_step(0.0, 1.0, (current - delay) / scroll_time),
            )
        } else if current < delay + scroll_time + delay {
            length
        } else if current < delay + scroll_time + delay + scroll_time {
            let fraction = (current - delay - scroll_time - delay) / scroll_time;
            lerp(length, 0.0, smoother_step(0.0, 1.0, fraction))
        } else {
            0.0
        }
    }

    pub fn r#loop(delay: f32, scroll_time: f32, current: f32, length: f32) -> f32 {
        if current < delay {
            0.0
        } else if current < delay + scroll_time {
            lerp(0.0, length, (current - delay) / scroll_time)
        } else {
            0.0
        }
    }
}

macro_rules! vec_ops {
    ($t:ident { $($f:ident),+ }) => {
        impl Add for $t { type Output = $t; fn add(self, o: $t) -> $t { $t { $($f: self.$f + o.$f),+ } } }
        impl Sub for $t { type Output = $t; fn sub(self, o: $t) -> $t { $t { $($f: self.$f - o.$f),+ } } }
        impl Mul for $t { type Output = $t; fn mul(self, o: $t) -> $t { $t { $($f: self.$f * o.$f),+ } } }
        impl Div for $t { type Output = $t; fn div(self, o: $t) -> $t { $t { $($f: self.$f / o.$f),+ } } }
        impl Mul<f32> for $t { type Output = $t; fn mul(self, o: f32) -> $t { $t { $($f: self.$f * o),+ } } }
        impl Div<f32> for $t { type Output = $t; fn div(self, o: f32) -> $t { $t { $($f: self.$f / o),+ } } }
        impl Neg for $t { type Output = $t; fn neg(self) -> $t { $t { $($f: -self.$f),+ } } }
        impl AddAssign for $t { fn add_assign(&mut self, o: $t) { $(self.$f += o.$f;)+ } }
        impl SubAssign for $t { fn sub_assign(&mut self, o: $t) { $(self.$f -= o.$f;)+ } }
        impl MulAssign<f32> for $t { fn mul_assign(&mut self, o: f32) { $(self.$f *= o;)+ } }
        impl $t {
            pub const ZERO: $t = $t { $($f: 0.0),+ };
            #[must_use]
            pub fn round(self) -> $t { $t { $($f: round(self.$f)),+ } }
            #[must_use]
            pub fn lerp(start: $t, end: $t, fraction: f32) -> $t {
                $t { $($f: lerp(start.$f, end.$f, fraction)),+ }
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}
vec_ops!(Vec2 { x, y });

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v }
    }
}

impl From<Vec3> for Vec2 {
    fn from(v: Vec3) -> Self {
        Self { x: v.x, y: v.y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
vec_ops!(Vec3 { x, y, z });

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

impl From<Vec2> for Vec3 {
    fn from(v: Vec2) -> Self {
        Self {
            x: v.x,
            y: v.y,
            z: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}
vec_ops!(Vec4 { x, y, z, w });

impl Vec4 {
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Vec2i {
    pub x: i32,
    pub y: i32,
}

impl Vec2i {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// `Transform4x4f`: column-major affine matrix. Only the 3x3 linear part and
/// the translation are ever used; the last row is always `0 0 0 1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Columns: x axis, y axis, z axis, translation.
    pub m: [f32; 16],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        m: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    };

    pub fn translation(&self) -> Vec3 {
        Vec3::new(self.m[12], self.m[13], self.m[14])
    }

    /// The identity moved by `t`.
    pub fn from_translation(t: Vec3) -> Self {
        let mut m = Self::IDENTITY;
        m.set_translation(t);
        m
    }

    pub fn set_translation(&mut self, t: Vec3) {
        self.m[12] = t.x;
        self.m[13] = t.y;
        self.m[14] = t.z;
    }

    pub fn translate(&mut self, t: Vec3) -> &mut Self {
        let m = &mut self.m;
        m[12] += m[0] * t.x + m[4] * t.y + m[8] * t.z;
        m[13] += m[1] * t.x + m[5] * t.y + m[9] * t.z;
        m[14] += m[2] * t.x + m[6] * t.y + m[10] * t.z;
        self
    }

    pub fn scale(&mut self, s: f32) -> &mut Self {
        self.scale3(Vec3::new(s, s, s))
    }

    pub fn scale3(&mut self, s: Vec3) -> &mut Self {
        let m = &mut self.m;
        for i in 0..3 {
            m[i] *= s.x;
            m[4 + i] *= s.y;
            m[8 + i] *= s.z;
        }
        self
    }

    pub fn rotate_z(&mut self, angle: f32) -> &mut Self {
        let (s, c) = (-angle).sin_cos();
        let m = &mut self.m;
        let t = [
            m[0] * c + m[4] * -s,
            m[1] * c + m[5] * -s,
            m[2] * c + m[6] * -s,
            m[0] * s + m[4] * c,
            m[1] * s + m[5] * c,
            m[2] * s + m[6] * c,
        ];
        m[0] = t[0];
        m[1] = t[1];
        m[2] = t[2];
        m[4] = t[3];
        m[5] = t[4];
        m[6] = t[5];
        self
    }

    /// Rounds the translation, as the GL renderers do in `setMatrix`.
    pub fn round(&mut self) -> &mut Self {
        self.m[12] = round(self.m[12]);
        self.m[13] = round(self.m[13]);
        self.m[14] = round(self.m[14]);
        self
    }

    /// The "optimized invert" from ES, valid for affine matrices.
    #[must_use]
    pub fn inverse(&self) -> Transform {
        let o = &self.m;
        let mut t = [0.0f32; 16];
        t[0] = o[5] * o[10] - o[9] * o[6];
        t[1] = -(o[1] * o[10] - o[9] * o[2]);
        t[2] = o[1] * o[6] - o[5] * o[2];
        t[4] = -(o[4] * o[10] - o[8] * o[6]);
        t[5] = o[0] * o[10] - o[8] * o[2];
        t[6] = -(o[0] * o[6] - o[4] * o[2]);
        t[8] = o[4] * o[9] - o[8] * o[5];
        t[9] = -(o[0] * o[9] - o[8] * o[1]);
        t[10] = o[0] * o[5] - o[4] * o[1];
        t[12] = -((o[4] * (o[9] * o[14] - o[10] * o[13])) - (o[8] * (o[5] * o[14] - o[6] * o[13]))
            + (o[12] * (o[5] * o[10] - o[6] * o[9])));
        t[13] = (o[0] * (o[9] * o[14] - o[10] * o[13])) - (o[8] * (o[1] * o[14] - o[2] * o[13]))
            + (o[12] * (o[1] * o[10] - o[2] * o[9]));
        t[14] = -((o[0] * (o[5] * o[14] - o[6] * o[13])) - (o[4] * (o[1] * o[14] - o[2] * o[13]))
            + (o[12] * (o[1] * o[6] - o[2] * o[5])));
        t[15] = 1.0;
        let mut det = o[0] * t[0] + o[4] * t[1] + o[8] * t[2];
        if det != 0.0 {
            det = 1.0 / det;
        }
        for i in [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14] {
            t[i] *= det;
        }
        Transform { m: t }
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        let m = &self.m;
        Vec3::new(
            m[0] * v.x + m[4] * v.y + m[8] * v.z + m[12],
            m[1] * v.x + m[5] * v.y + m[9] * v.z + m[13],
            m[2] * v.x + m[6] * v.y + m[10] * v.z + m[14],
        )
    }

    pub fn apply2(&self, v: Vec2) -> Vec2 {
        let m = &self.m;
        Vec2::new(
            m[0] * v.x + m[4] * v.y + m[12],
            m[1] * v.x + m[5] * v.y + m[13],
        )
    }

    /// True when the matrix only translates and scales (no rotation/shear).
    pub fn is_axis_aligned(&self) -> bool {
        self.m[1] == 0.0 && self.m[4] == 0.0
    }
}

impl Mul for Transform {
    type Output = Transform;
    fn mul(self, other: Transform) -> Transform {
        let t = &self.m;
        let o = &other.m;
        let mut r = [0.0f32; 16];
        for col in 0..3 {
            let c = col * 4;
            for row in 0..3 {
                r[c + row] = t[row] * o[c] + t[4 + row] * o[c + 1] + t[8 + row] * o[c + 2];
            }
        }
        for row in 0..3 {
            r[12 + row] = t[row] * o[12] + t[4 + row] * o[13] + t[8 + row] * o[14] + t[12 + row];
        }
        r[15] = 1.0;
        Transform { m: r }
    }
}

impl Mul<Vec3> for Transform {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 {
        self.apply(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Floats around every power of two, integers and halves, signed
    /// zeros, the limits of the fast paths, infinities and NaN.
    fn edge_floats() -> Vec<f32> {
        let mut v = vec![
            0.0,
            -0.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
            f32::EPSILON,
            INTEGRAL,
            2_147_483_648.0,
            9.223_372e18,
            1.0e30,
        ];
        for e in -30..64 {
            let p = 2f32.powi(e);
            for x in [p, p + 0.5, p - 0.5, p * 1.5] {
                for y in [
                    x,
                    f32::from_bits(x.to_bits().wrapping_add(1)),
                    f32::from_bits(x.to_bits().wrapping_sub(1)),
                ] {
                    v.extend([y, -y]);
                }
            }
        }
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..100_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let x = f32::from_bits(seed as u32);
            v.push(x);
            // screen-sized coordinates
            v.push((seed >> 40) as f32 / 4096.0 - 2048.0);
        }
        v
    }

    #[test]
    fn fast_rounding_is_std_rounding_bit_for_bit() {
        let same = |a: f32, b: f32| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
        for x in edge_floats() {
            assert!(same(floor(x), x.floor()), "floor {x:e} {:08x}", x.to_bits());
            assert!(same(ceil(x), x.ceil()), "ceil {x:e} {:08x}", x.to_bits());
            assert!(same(round(x), (x + 0.5).floor()), "round {x:e}");
            assert_eq!(to_i64(x), x as i64, "to_i64 {x:e}");
        }
    }

    #[test]
    fn round_is_half_up() {
        assert_eq!(round(0.5), 1.0);
        assert_eq!(round(-0.5), 0.0);
        assert_eq!(round(1.49), 1.0);
    }

    #[test]
    fn translate_then_scale_composes_like_es() {
        let mut t = Transform::IDENTITY;
        t.translate(Vec3::new(10.0, 20.0, 0.0)).scale(2.0);
        let p = t * Vec3::new(1.0, 1.0, 0.0);
        assert_eq!(p, Vec3::new(12.0, 22.0, 0.0));
    }

    #[test]
    fn inverse_roundtrips() {
        let mut t = Transform::IDENTITY;
        t.translate(Vec3::new(5.0, -3.0, 0.0))
            .scale(4.0)
            .rotate_z(0.3);
        let p = Vec3::new(7.0, 11.0, 0.0);
        let back = t.inverse() * (t * p);
        assert!((back.x - p.x).abs() < 1e-4 && (back.y - p.y).abs() < 1e-4);
    }

    #[test]
    fn bounce_waits_scrolls_and_returns() {
        assert_eq!(scroll::bounce(100.0, 200.0, 50.0, 30.0), 0.0);
        assert_eq!(scroll::bounce(100.0, 200.0, 350.0, 30.0), 30.0);
        assert_eq!(scroll::bounce(100.0, 200.0, 700.0, 30.0), 0.0);
    }
}
