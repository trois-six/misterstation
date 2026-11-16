//! The software renderer's row kernels: NEON assembly on ARMv7 with NEON
//! (the DE10-Nano's Cortex-A9), the scalar code of [`super`] elsewhere.
//! Not an ES file.
//!
//! Each kernel is bit for bit its scalar twin (the `*_scalar` functions,
//! compared on random rows by the tests below, which run on ARM under
//! `scripts/test-arm.sh`): the blend of [`super::mix`] per channel is
//! `mul255(s, a) + mul255(d, 255 - a)`, and NEON computes `mul255(x, k)`
//! (`t = x * k + 128`, `(t + (t >> 8)) >> 8`) exactly with `vmull.u8`
//! (`p = x * k`), `vrshr.u16 #8` (`(p + 128) >> 8`) and `vraddhn.u16`
//! (`(p + that + 128) >> 8`, the same sum; at most 65,407, no 16-bit
//! overflow). Eight pixels per iteration, their channels split by
//! `vld4.8` (a `0xAARRGGBB` pixel is the bytes B, G, R, A in memory).
//!
//! The 32-bit ARM NEON intrinsics are unstable in Rust (only AArch64's are
//! stable), hence `asm!`, which is stable: each loop is one assembly block
//! working on pointers and a count, the tails in Rust.
//!
//! Measured on the DE10-Nano (1920x1080 carbon system view): see
//! `docs/research/mister-fpga-acceleration.md`.

#![allow(unsafe_code)]

use super::{mix, mul255};

/// Pixels per iteration of the NEON loops.
#[cfg(neon_asm)]
const LANES: usize = 8;

/// `dst[i] = over(dst[i], src[i])`: each `0xAARRGGBB` source blended over
/// its opaque destination pixel with its own alpha ([`mix`]).
///
/// Every pixel is blended, whatever its alpha: testing the alphas of each
/// chunk first (moving them from NEON to core registers) costs more on the
/// Cortex-A9 than it saves unless whole chunks are transparent or opaque
/// (`bench_over` on the DE10-Nano: 3.3 and 5.2 ns per pixel against 7.8
/// for those, 10.2 against 7.8 for translucent ones); the image loops skip
/// and copy those from the texture's alpha runs instead
/// (`super::run_spans`).
#[inline]
pub(super) fn over(dst: &mut [u32], src: &[u32]) {
    let n = dst.len().min(src.len());
    let (dst, src) = (&mut dst[..n], &src[..n]);
    #[cfg(neon_asm)]
    let (dst, src) = {
        let body = n - n % LANES;
        if body > 0 {
            // SAFETY: `dst` and `src` hold `n >= body` pixels and `body` is
            // a multiple of 8, as `neon::over` requires.
            unsafe { neon::over(dst.as_mut_ptr(), src.as_ptr(), body) };
        }
        (&mut dst[body..], &src[body..])
    };
    over_scalar(dst, src);
}

/// [`over`] in Rust: [`super::over_span`]'s chunks, which skip
/// transparent sources and copy opaque ones.
pub(super) fn over_scalar(dst: &mut [u32], src: &[u32]) {
    super::over_span(dst, super::Run(src));
}

/// `dst[i] = mix(dst[i], s, a)`: the color `s` (`0x..RRGGBB`) with the
/// alpha `a` blended over each pixel.
#[inline]
pub(super) fn over_const(dst: &mut [u32], s: u32, a: u32) {
    #[cfg(neon_asm)]
    let dst = {
        let n = dst.len();
        let body = n - n % LANES;
        if body > 0 {
            let k = |shift: u32| mul255((s >> shift) & 0xFF, a);
            // SAFETY: `dst` holds `n >= body` pixels and `body` is a
            // multiple of 8.
            unsafe { neon::over_const(dst.as_mut_ptr(), body, [k(0), k(8), k(16)], 255 - a) };
        }
        &mut dst[body..]
    };
    over_const_scalar(dst, s, a);
}

/// [`over_const`] in Rust.
pub(super) fn over_const_scalar(dst: &mut [u32], s: u32, a: u32) {
    for d in dst {
        *d = mix(*d, s, a);
    }
}

/// Modulates each byte of each pixel by the same byte of `k`
/// (`mul255(x, k)`: [`super::modulate`] of a texel by a color packed like
/// the texels).
#[inline]
pub(super) fn tint(buf: &mut [u32], k: u32) {
    #[cfg(neon_asm)]
    let buf = {
        let n = buf.len();
        let body = n - n % LANES;
        if body > 0 {
            let kb = k.to_le_bytes().map(u32::from);
            // SAFETY: `buf` holds `n >= body` pixels and `body` is a
            // multiple of 8.
            unsafe { neon::tint(buf.as_mut_ptr(), body, kb) };
        }
        &mut buf[body..]
    };
    tint_scalar(buf, k);
}

/// [`tint`] in Rust.
pub(super) fn tint_scalar(buf: &mut [u32], k: u32) {
    let k = k.to_le_bytes();
    for x in buf {
        let b = x.to_le_bytes();
        *x = u32::from_le_bytes([
            mul255(u32::from(b[0]), u32::from(k[0])) as u8,
            mul255(u32::from(b[1]), u32::from(k[1])) as u8,
            mul255(u32::from(b[2]), u32::from(k[2])) as u8,
            mul255(u32::from(b[3]), u32::from(k[3])) as u8,
        ]);
    }
}

/// Copies `src` into `dst` (the framebuffer, write-combined memory): 64
/// bytes per NEON store pair with the source preloaded ahead, about 1.5
/// times `copy_from_slice` there (measured: 760 against 500 MB/s).
#[inline]
pub(crate) fn copy_pixels(dst: &mut [u32], src: &[u32]) {
    let n = dst.len().min(src.len());
    let (dst, src) = (&mut dst[..n], &src[..n]);
    #[cfg(neon_asm)]
    let (dst, src) = {
        // 16 pixels (64 bytes) per iteration
        let body = n - n % 16;
        if body > 0 {
            // SAFETY: `dst` and `src` hold `n >= body` pixels (`4 * body`
            // bytes, a multiple of 64), and two slices (one `&mut`) don't
            // overlap.
            unsafe { neon::copy(dst.as_mut_ptr().cast(), src.as_ptr().cast(), body * 4) };
        }
        (&mut dst[body..], &src[body..])
    };
    dst.copy_from_slice(src);
}

/// Copies `src` to `dst`, uncached device memory (MiSTer's FPGA
/// compositor's buffers in `/dev/mem`): the 64-byte blocks with the store
/// pairs of [`copy_pixels`], each at the destination's alignment (the C
/// library's `memcpy` aligns its loads instead, so with a source 8 bytes
/// off, each of its 16-byte stores straddles two 16-byte blocks), the tail
/// (under 64 bytes) with `copy_nonoverlapping`.
///
/// # Safety
///
/// `dst` is valid for writes of `src.len()` bytes, does not overlap `src`,
/// and is 16-byte aligned (unaligned stores fault on device memory).
#[inline]
pub(crate) unsafe fn copy_to_device(dst: *mut u8, src: &[u8]) {
    #[cfg(neon_asm)]
    let (dst, src) = {
        let body = src.len() - src.len() % 64;
        if body > 0 {
            // SAFETY: `dst` takes `src.len() >= body` bytes (the caller's
            // contract), `body` is a non-zero multiple of 64, and they
            // don't overlap.
            unsafe { neon::copy(dst, src.as_ptr(), body) };
        }
        (dst.wrapping_add(body), &src[body..])
    };
    // SAFETY: `dst` takes `src.len()` bytes and does not overlap it (the
    // caller's contract, minus the bytes copied above).
    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len()) }
}

#[cfg(neon_asm)]
mod neon {
    use std::arch::asm;

    /// The blend of `n` pixels of `src` over `dst`.
    ///
    /// # Safety
    ///
    /// `dst` and `src` are valid for `n` pixels (reads; writes of `dst`),
    /// `n` is a non-zero multiple of 8; they don't overlap unless equal.
    pub(super) unsafe fn over(dst: *mut u32, src: *const u32, n: usize) {
        // SAFETY: the loop reads and writes `n` pixels from each pointer,
        // 8 at a time (the caller's contract); only the listed NEON
        // registers are written.
        unsafe {
            asm!(
                "1:",
                "vld4.8 {{d0-d3}}, [{s}]!",
                "vld4.8 {{d4-d7}}, [{d}]",
                "vmvn d7, d3",
                "vmull.u8 q8, d0, d3",
                "vmull.u8 q9, d1, d3",
                "vmull.u8 q10, d2, d3",
                "vmull.u8 q11, d4, d7",
                "vmull.u8 q12, d5, d7",
                "vmull.u8 q13, d6, d7",
                "vrshr.u16 q14, q8, #8",
                "vrshr.u16 q15, q9, #8",
                "vraddhn.u16 d0, q8, q14",
                "vraddhn.u16 d1, q9, q15",
                "vrshr.u16 q14, q10, #8",
                "vrshr.u16 q15, q11, #8",
                "vraddhn.u16 d2, q10, q14",
                "vraddhn.u16 d4, q11, q15",
                "vrshr.u16 q14, q12, #8",
                "vrshr.u16 q15, q13, #8",
                "vraddhn.u16 d5, q12, q14",
                "vraddhn.u16 d6, q13, q15",
                "vadd.i8 d4, d4, d0",
                "vadd.i8 d5, d5, d1",
                "vadd.i8 d6, d6, d2",
                "vmov.i8 d7, #255",
                "vst4.8 {{d4-d7}}, [{d}]!",
                "subs {n}, {n}, #8",
                "bne 1b",
                s = inout(reg) src => _,
                d = inout(reg) dst => _,
                n = inout(reg) n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                options(nostack),
            );
        }
    }

    /// `n` pixels of `dst` become `k + mul255(d, ia)` per channel (`k`:
    /// the source's channels already multiplied by its alpha, blue first),
    /// opaque.
    ///
    /// # Safety
    ///
    /// `dst` is valid for reads and writes of `n` pixels, `n` a non-zero
    /// multiple of 8.
    pub(super) unsafe fn over_const(dst: *mut u32, n: usize, k: [u32; 3], ia: u32) {
        // SAFETY: the loop reads and writes `n` pixels at `dst`, 8 at a
        // time (the caller's contract); only the listed NEON registers are
        // written.
        unsafe {
            asm!(
                "vdup.8 d16, {kb}",
                "vdup.8 d17, {kg}",
                "vdup.8 d18, {kr}",
                "vdup.8 d19, {ia}",
                "1:",
                "vld4.8 {{d0-d3}}, [{d}]",
                "vmull.u8 q10, d0, d19",
                "vmull.u8 q11, d1, d19",
                "vmull.u8 q12, d2, d19",
                "vrshr.u16 q13, q10, #8",
                "vrshr.u16 q14, q11, #8",
                "vrshr.u16 q15, q12, #8",
                "vraddhn.u16 d0, q10, q13",
                "vraddhn.u16 d1, q11, q14",
                "vraddhn.u16 d2, q12, q15",
                "vadd.i8 d0, d0, d16",
                "vadd.i8 d1, d1, d17",
                "vadd.i8 d2, d2, d18",
                "vmov.i8 d3, #255",
                "vst4.8 {{d0-d3}}, [{d}]!",
                "subs {n}, {n}, #8",
                "bne 1b",
                kb = in(reg) k[0],
                kg = in(reg) k[1],
                kr = in(reg) k[2],
                ia = in(reg) ia,
                d = inout(reg) dst => _,
                n = inout(reg) n => _,
                out("q0") _, out("q1") _, out("q8") _, out("q9") _,
                out("q10") _, out("q11") _, out("q12") _, out("q13") _,
                out("q14") _, out("q15") _,
                options(nostack),
            );
        }
    }

    /// Each byte of `n` pixels at `buf` multiplied by the same byte of `k`
    /// (blue, green, red, alpha), `mul255`.
    ///
    /// # Safety
    ///
    /// `buf` is valid for reads and writes of `n` pixels, `n` a non-zero
    /// multiple of 8.
    pub(super) unsafe fn tint(buf: *mut u32, n: usize, k: [u32; 4]) {
        // SAFETY: the loop reads and writes `n` pixels at `buf`, 8 at a
        // time (the caller's contract); only the listed NEON registers are
        // written.
        unsafe {
            asm!(
                "vdup.8 d16, {kb}",
                "vdup.8 d17, {kg}",
                "vdup.8 d18, {kr}",
                "vdup.8 d19, {ka}",
                "1:",
                "vld4.8 {{d0-d3}}, [{p}]",
                "vmull.u8 q10, d0, d16",
                "vmull.u8 q11, d1, d17",
                "vmull.u8 q12, d2, d18",
                "vmull.u8 q13, d3, d19",
                "vrshr.u16 q14, q10, #8",
                "vrshr.u16 q15, q11, #8",
                "vraddhn.u16 d0, q10, q14",
                "vraddhn.u16 d1, q11, q15",
                "vrshr.u16 q14, q12, #8",
                "vrshr.u16 q15, q13, #8",
                "vraddhn.u16 d2, q12, q14",
                "vraddhn.u16 d3, q13, q15",
                "vst4.8 {{d0-d3}}, [{p}]!",
                "subs {n}, {n}, #8",
                "bne 1b",
                kb = in(reg) k[0],
                kg = in(reg) k[1],
                kr = in(reg) k[2],
                ka = in(reg) k[3],
                p = inout(reg) buf => _,
                n = inout(reg) n => _,
                out("q0") _, out("q1") _, out("q8") _, out("q9") _,
                out("q10") _, out("q11") _, out("q12") _, out("q13") _,
                out("q14") _, out("q15") _,
                options(nostack),
            );
        }
    }

    /// Copies `n` bytes, 64 at a time, preloading the source 192 bytes
    /// ahead. The loads take any alignment (`vld1` without an alignment
    /// hint, from normal memory); the stores are as aligned as `dst`.
    ///
    /// # Safety
    ///
    /// `dst` is valid for writes and `src` for reads of `n` bytes, `n` a
    /// non-zero multiple of 64; they don't overlap.
    pub(super) unsafe fn copy(dst: *mut u8, src: *const u8, n: usize) {
        // SAFETY: the loop reads `n` bytes at `src` and writes `n` at
        // `dst` (the caller's contract; `pld` never faults); only the
        // listed NEON registers are written.
        unsafe {
            asm!(
                "1:",
                "pld [{s}, #192]",
                "vld1.32 {{d0-d3}}, [{s}]!",
                "vld1.32 {{d4-d7}}, [{s}]!",
                "vst1.32 {{d0-d3}}, [{d}]!",
                "vst1.32 {{d4-d7}}, [{d}]!",
                "subs {n}, {n}, #64",
                "bne 1b",
                s = inout(reg) src => _,
                d = inout(reg) dst => _,
                n = inout(reg) n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                options(nostack),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 32) as u32
        }

        /// Pixels with alphas biased to 0 and 255 (as images have them).
        fn pixels(&mut self, n: usize) -> Vec<u32> {
            (0..n)
                .map(|_| {
                    let p = self.next();
                    match p % 4 {
                        0 => p & 0x00FF_FFFF,
                        1 => p | 0xFF00_0000,
                        _ => p,
                    }
                })
                .collect()
        }
    }

    /// Every length 0..=40 (the 8-pixel bodies and their tails), at every
    /// start alignment of 0..4 pixels.
    fn rows(rng: &mut Rng, f: &mut dyn FnMut(&mut Rng, usize, usize)) {
        for len in 0..=40 {
            for start in 0..4 {
                f(rng, start, len);
            }
        }
    }

    #[test]
    fn over_is_mix_per_pixel() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        rows(&mut rng, &mut |rng, start, len| {
            let src = rng.pixels(start + len);
            let dst: Vec<u32> = rng
                .pixels(start + len)
                .iter()
                .map(|p| p | 0xFF00_0000)
                .collect();
            let (mut a, mut b) = (dst.clone(), dst);
            over(&mut a[start..], &src[start..]);
            for (d, &s) in b[start..].iter_mut().zip(&src[start..]) {
                *d = mix(*d, s, s >> 24);
            }
            assert_eq!(a, b, "start {start} len {len}");
        });
        // the blend of each alpha against each extreme channel value
        let src: Vec<u32> = (0..=255u32).map(|a| a << 24 | 0x00FF_00FF).collect();
        let dst = vec![0xFF00_FF00; 256];
        let (mut a, mut b) = (dst.clone(), dst);
        over(&mut a, &src);
        for (d, &s) in b.iter_mut().zip(&src) {
            *d = mix(*d, s, s >> 24);
        }
        assert_eq!(a, b);
    }

    /// Rows made of runs of transparent, opaque and translucent pixels
    /// (the chunks `over` skips, copies and blends, and runs not aligned
    /// on them).
    fn runs(rng: &mut Rng, n: usize) -> Vec<u32> {
        let mut v = Vec::with_capacity(n);
        while v.len() < n {
            let len = 1 + (rng.next() % 40) as usize;
            let kind = rng.next() % 3;
            for _ in 0..len.min(n - v.len()) {
                let p = rng.next();
                v.push(match kind {
                    0 => p & 0x00FF_FFFF,
                    1 => p | 0xFF00_0000,
                    _ => p,
                });
            }
        }
        v
    }

    #[test]
    fn over_is_mix_on_runs() {
        let mut rng = Rng(0x0F0F_1234_5678_9ABC);
        for len in [0, 7, 8, 9, 64, 913, 914, 1920] {
            for start in 0..4 {
                for _ in 0..20 {
                    let src = runs(&mut rng, start + len);
                    let dst: Vec<u32> = rng
                        .pixels(start + len)
                        .iter()
                        .map(|p| p | 0xFF00_0000)
                        .collect();
                    let (mut a, mut b) = (dst.clone(), dst);
                    over(&mut a[start..], &src[start..]);
                    for (d, &s) in b[start..].iter_mut().zip(&src[start..]) {
                        *d = mix(*d, s, s >> 24);
                    }
                    assert_eq!(a, b, "start {start} len {len}");
                }
            }
        }
    }

    /// Times `over` on rows of transparent, opaque, translucent and mixed
    /// sources (`cargo test --release bench_over -- --ignored
    /// --nocapture`, on the board for NEON).
    #[test]
    #[ignore]
    fn bench_over() {
        let mut rng = Rng(5);
        let n = 914;
        let opaque: Vec<u32> = rng.pixels(n).iter().map(|p| p | 0xFF00_0000).collect();
        let translucent: Vec<u32> = rng
            .pixels(n)
            .iter()
            .map(|p| p & 0x80FF_FFFF | 0x0100_0000)
            .collect();
        let rows: [(&str, Vec<u32>); 4] = [
            ("transparent", vec![0x0012_3456; n]),
            ("opaque", opaque),
            ("translucent", translucent),
            ("runs", runs(&mut rng, n)),
        ];
        let mut dst: Vec<u32> = rng.pixels(n).iter().map(|p| p | 0xFF00_0000).collect();
        let reps = 20_000;
        for (name, src) in &rows {
            let t = std::time::Instant::now();
            for _ in 0..reps {
                over(&mut dst, std::hint::black_box(src));
            }
            let ns = t.elapsed().as_secs_f64() * 1e9 / (reps * n) as f64;
            println!("over {name}: {ns:.2} ns/pixel");
        }
        std::hint::black_box(&dst);
    }

    #[test]
    fn over_const_is_over_const_scalar() {
        let mut rng = Rng(0x0123_4567_89AB_CDEF);
        for a in [1, 2, 127, 128, 216, 253, 254] {
            rows(&mut rng, &mut |rng, start, len| {
                let s = rng.next() & 0x00FF_FFFF;
                let dst: Vec<u32> = rng
                    .pixels(start + len)
                    .iter()
                    .map(|p| p | 0xFF00_0000)
                    .collect();
                let (mut x, mut y) = (dst.clone(), dst);
                over_const(&mut x[start..], s, a);
                over_const_scalar(&mut y[start..], s, a);
                assert_eq!(x, y, "alpha {a} start {start} len {len}");
            });
        }
    }

    #[test]
    fn tint_is_tint_scalar() {
        let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
        rows(&mut rng, &mut |rng, start, len| {
            let k = rng.next();
            let buf = rng.pixels(start + len);
            let (mut a, mut b) = (buf.clone(), buf);
            tint(&mut a[start..], k);
            tint_scalar(&mut b[start..], k);
            assert_eq!(a, b, "start {start} len {len}");
        });
    }

    #[test]
    fn tint_is_modulate_per_texel() {
        let mut rng = Rng(42);
        let k = 0x508B_0000u32;
        let texels = rng.pixels(64);
        let mut tinted = texels.clone();
        tint(&mut tinted, k);
        let unpack = |p: u32| [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF, p >> 24];
        for (t, &x) in texels.iter().zip(&tinted) {
            let m = super::super::modulate(unpack(*t), unpack(k));
            assert_eq!(super::super::argb(m), x);
        }
    }

    #[test]
    fn copy_pixels_copies() {
        let mut rng = Rng(7);
        rows(&mut rng, &mut |rng, start, len| {
            let src = rng.pixels(start + len);
            let mut dst = vec![0; start + len];
            copy_pixels(&mut dst[start..], &src[start..]);
            assert_eq!(dst[start..], src[start..]);
        });
    }

    /// Every length, from every source alignment, to an aligned
    /// destination: the bytes copied, nothing written past them.
    #[test]
    fn copy_to_device_copies() {
        let src: Vec<u8> = (0..700u32).map(|i| (i * 7 + 3) as u8).collect();
        let mut buf = vec![0u8; 700];
        let skip = (16 - buf.as_ptr() as usize % 16) % 16;
        let dst = &mut buf[skip..];
        for off in 0..16 {
            for len in (0..300).chain([512, 576, 640, 655]) {
                dst.fill(0xAA);
                // SAFETY: `dst` holds over 655 bytes at a 16-byte aligned
                // address, apart from `src`.
                unsafe { copy_to_device(dst.as_mut_ptr(), &src[off..off + len]) };
                assert_eq!(dst[..len], src[off..off + len], "{off} {len}");
                assert!(dst[len..].iter().all(|&b| b == 0xAA), "{off} {len}");
            }
        }
    }
}
