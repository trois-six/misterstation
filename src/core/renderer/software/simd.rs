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
//! The same code without the assembly (the safe twins and the interleaved
//! loops, to measure one against the other on the board): build without
//! `--cfg=neon_asm`, which `.cargo/config.toml` sets for the ARMv7 targets
//! (`build.rs` only declares it), by replacing the target's flags, e.g.
//! `CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-C
//! target-cpu=cortex-a9 --cfg=libc_unstable_musl_v1_2"` (see "`GL_LINEAR`
//! with NEON" in `docs/porting/backend-native.md`).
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
/// (`super::run_spans`). The destination is preloaded ahead (`pld`): 8.4
/// instead of 12.6 ns per pixel over a band's rows in the L2 cache.
#[inline]
pub(super) fn over(dst: &mut [u32], src: &[u32]) {
    let n = dst.len().min(src.len());
    let (dst, src) = (&mut dst[..n], &src[..n]);
    #[cfg(neon_asm)]
    let (dst, src) = {
        let body = n - n % LANES;
        if body > 0 {
            neon::over(&mut dst[..body], &src[..body]);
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
/// alpha `a` blended over each pixel (the destination preloaded ahead, as
/// in [`over`]: 5.6 instead of 10.4 ns per pixel over a band's rows).
#[inline]
pub(super) fn over_const(dst: &mut [u32], s: u32, a: u32) {
    #[cfg(neon_asm)]
    let dst = {
        let n = dst.len();
        let body = n - n % LANES;
        if body > 0 {
            let k = |shift: u32| mul255((s >> shift) & 0xFF, a);
            neon::over_const(&mut dst[..body], [k(0), k(8), k(16)], 255 - a);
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

/// `out[i]` = the 2x2 box average of the texels `r0[2i]`, `r0[2i + 1]`,
/// `r1[2i]` and `r1[2i + 1]` ([`super::box_filter`]): each byte the floor
/// average of the floor averages of the rows' pairs, the weight-128 row
/// of `lerp_texel`. NEON: four pixels per iteration, two `vld2.32` and
/// three halving adds (`vhadd.u8`), where LLVM's loop took 17 instructions
/// a pixel.
///
/// Panics when `r0` or `r1` hold fewer than `2 * out.len()` texels.
#[inline]
pub(super) fn average_rows(out: &mut [u32], r0: &[u32], r1: &[u32]) {
    let n = out.len();
    let (r0, r1) = (&r0[..2 * n], &r1[..2 * n]);
    #[cfg(neon_asm)]
    let (out, r0, r1) = {
        let body = n - n % 4;
        if body > 0 {
            neon::average_rows(&mut out[..body], &r0[..2 * body], &r1[..2 * body]);
        }
        (&mut out[body..], &r0[2 * body..], &r1[2 * body..])
    };
    average_rows_scalar(out, r0, r1);
}

/// [`average_rows`] in Rust.
pub(super) fn average_rows_scalar(out: &mut [u32], r0: &[u32], r1: &[u32]) {
    use super::box_filter::average;
    let (r0, r1) = (r0.as_chunks::<2>().0, r1.as_chunks::<2>().0);
    for ((t, &[a, b]), &[c, d]) in out.iter_mut().zip(r0).zip(r1) {
        *t = average(average(a, b), average(c, d));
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
            neon::tint(&mut buf[..body], kb);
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

/// Eight pixel columns of a `GL_LINEAR` quad ([`super::linear`]): the two
/// taps of each (`Sampler::taps`) as offsets into the 16 texels of a texel
/// row from `base` (its window), and the 8-bit weight of the second. Laid
/// out as the NEON loop loads it: the three byte vectors, then the base.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) a: [u8; 8],
    pub(super) b: [u8; 8],
    pub(super) w: [u8; 8],
    pub(super) base: u32,
    _pad: u32,
}

// the NEON loop's offsets: the byte vectors at 0, 8 and 16, the base at
// 24, a window every 32 bytes
const _: () = assert!(
    std::mem::size_of::<Window>() == 32
        && std::mem::offset_of!(Window, w) == 16
        && std::mem::offset_of!(Window, base) == 24
);

impl Window {
    /// The window from `base` of the taps `a` and `b` (each at most
    /// `base + 15`), weighted by `w`.
    pub(super) fn new(base: u32, a: [u8; 8], b: [u8; 8], w: [u8; 8]) -> Self {
        Self {
            a,
            b,
            w,
            base,
            _pad: 0,
        }
    }
}

/// A quad's [`Window`]s, one per eight pixel columns, and how many texels
/// of a texel row they read ([`filter_windows`] checks the row once, not
/// each window): 16 texels each, or 32 (`wide`: a footprint of two texels
/// per pixel or more, whose eight columns span more than 16).
#[derive(Default)]
pub(super) struct Windows {
    windows: Vec<Window>,
    /// The end of the furthest window: `base` plus its texels.
    reach: usize,
    wide: bool,
}

impl Windows {
    /// Fills the windows with `fill` (their taps within 16 texels of their
    /// base, or 32 if `wide`), then measures their reach.
    ///
    /// A `fill` that panics (caught by an unwind) leaves windows that no
    /// texel row reaches: [`filter_windows`] then panics instead of reading
    /// past the row.
    pub(super) fn fill(&mut self, wide: bool, fill: impl FnOnce(&mut Vec<Window>)) {
        self.windows.clear();
        self.reach = usize::MAX;
        self.wide = wide;
        fill(&mut self.windows);
        let texels = if wide { 32 } else { 16 };
        // (saturating: a base near `u32::MAX` doesn't wrap on 32 bits)
        self.reach = self
            .windows
            .iter()
            .map(|w| (w.base as usize).saturating_add(texels))
            .max()
            .unwrap_or(0);
    }

    pub(super) fn get(&self) -> &[Window] {
        &self.windows
    }

    /// The windows take 32 texels, not 16.
    pub(super) fn wide(&self) -> bool {
        self.wide
    }
}

/// `GL_LINEAR` along the texel row `row`: the pixel columns of each window
/// ([`filter_window_scalar`]), planar (blue, green, red, alpha: eight
/// bytes each), into `out` (one entry per window).
///
/// NEON: the window's 16 texels loaded and split into channels
/// (`vld4.8`), each tap picked by a table lookup (`vtbl.8`), and
/// interpolated as [`super::lerp_channel`] (`a * 256 + (b - a) * w` in
/// wrapping 16-bit lanes: `vshll`, `vmlal`, `vmlsl`, then the high bytes),
/// instead of two loads per pixel column and the interleaved bytes'
/// arithmetic.
///
/// Panics when `row` holds fewer texels than the windows reach or `out`
/// fewer entries than there are windows.
#[inline]
pub(super) fn filter_windows(windows: &Windows, row: &[u32], out: &mut [[u8; 32]]) {
    filter(windows, row, None, out, false);
}

/// [`filter_windows`] of opaque texels: the three color planes only (the
/// first 24 bytes of each entry, the alpha plane is left as it is: one
/// vector table lookup and one interpolation fewer per eight pixels).
#[inline]
pub(super) fn filter_windows_opaque(windows: &Windows, row: &[u32], out: &mut [[u8; 32]]) {
    filter(windows, row, None, out, true);
}

/// [`filter_windows`] along the texel by texel average of two rows
/// ([`average`](super::box_filter::average): `(a + b) >> 1` per channel),
/// each window's 16 texels averaged before its taps are picked: `GL_LINEAR`
/// of the rows' average, where [`filter_windows`] of each row then
/// [`lerp_tint_over`] at the weight 128 averages the filtered rows (the
/// two differ by rounding: at most two steps per channel).
#[inline]
pub(super) fn filter_windows_averaged(
    windows: &Windows,
    rows: [&[u32]; 2],
    out: &mut [[u8; 32]],
    opaque: bool,
) {
    filter(windows, rows[0], Some(rows[1]), out, opaque);
}

#[inline]
fn filter(
    windows: &Windows,
    row: &[u32],
    average: Option<&[u32]>,
    out: &mut [[u8; 32]],
    opaque: bool,
) {
    let w = &windows.windows;
    assert!(row.len() >= windows.reach && out.len() >= w.len());
    assert!(average.is_none_or(|r| r.len() >= windows.reach));
    assert!(
        average.is_none() || !windows.wide,
        "averaged rows take narrow windows"
    );
    #[cfg(neon_asm)]
    if !w.is_empty() {
        neon::filter_windows(windows, row, average, &mut out[..w.len()], opaque);
        return;
    }
    for (w, o) in w.iter().zip(out) {
        let filtered = match average {
            None if windows.wide => filter_window_wide_scalar(w, row),
            None => filter_window_scalar(w, row),
            Some(row1) => filter_window_averaged_scalar(w, row, row1),
        };
        let n = if opaque { 24 } else { 32 };
        o[..n].copy_from_slice(&filtered[..n]);
    }
}

/// [`filter_window_scalar`] along the average of two rows.
pub(super) fn filter_window_averaged_scalar(w: &Window, row0: &[u32], row1: &[u32]) -> [u8; 32] {
    let base = w.base as usize;
    let averaged: [u32; 16] =
        std::array::from_fn(|i| super::box_filter::average(row0[base + i], row1[base + i]));
    filter_window_scalar(&Window::new(0, w.a, w.b, w.w), &averaged)
}

/// [`filter_windows`] of one window in Rust: [`super::lerp_channel`] of
/// each channel of the texels `row[base + a]` and `row[base + b]` by the
/// lane's weight. Panics when the window reaches past `row`.
pub(super) fn filter_window_scalar(w: &Window, row: &[u32]) -> [u8; 32] {
    filter_window_span(w, row, 16)
}

/// [`filter_window_scalar`] of a wide window: its taps index 32 texels.
pub(super) fn filter_window_wide_scalar(w: &Window, row: &[u32]) -> [u8; 32] {
    filter_window_span(w, row, 32)
}

/// The window's `span` texels from its base (`vtbl` gives 0 for a tap
/// past them, which no window built by `Setup::fill` has: the twin panics).
fn filter_window_span(w: &Window, row: &[u32], span: usize) -> [u8; 32] {
    let texels = &row[w.base as usize..][..span];
    let mut out = [0; 32];
    for j in 0..8 {
        let a = texels[usize::from(w.a[j])].to_le_bytes();
        let b = texels[usize::from(w.b[j])].to_le_bytes();
        for c in 0..4 {
            out[c * 8 + j] = super::lerp_channel(a[c], b[c], w.w[j]);
        }
    }
    out
}

/// The second `GL_LINEAR` step and the blend of a quad's pixel row: each
/// pixel of `dst` gets the texel between the filtered rows `h0` and `h1`
/// ([`filter_windows`]'s planar groups, `dst[i]` from lane `i % 8` of
/// group `i / 8`) by `wy` ([`super::lerp_channel`]), modulated by `tint`
/// (blue, green, red, alpha factors: `mul255`) and blended over the pixel
/// ([`super::mix`] by its alpha, as [`over`]): the row filtered, tinted
/// and blended in one pass (NEON: eight pixels per iteration, the
/// destination preloaded ahead).
///
/// Panics when `h0` or `h1` hold fewer groups than `dst` needs.
#[inline]
pub(super) fn lerp_tint_over(
    dst: &mut [u32],
    h0: &[[u8; 32]],
    h1: &[[u8; 32]],
    wy: u8,
    tint: Option<[u8; 4]>,
) {
    lerp_rows(dst, h0, h1, wy, tint, false);
}

/// [`lerp_tint_over`] of opaque rows ([`filter_windows_opaque`]'s three
/// planes) tinted by an opaque color (`tint`'s alpha factor is 255): the
/// texels are the pixels, written without reading the destination.
#[inline]
pub(super) fn lerp_tint_store(
    dst: &mut [u32],
    h0: &[[u8; 32]],
    h1: &[[u8; 32]],
    wy: u8,
    tint: Option<[u8; 4]>,
) {
    assert!(tint.is_none_or(|k| k[3] == 255), "an opaque tint");
    lerp_rows(dst, h0, h1, wy, tint, true);
}

#[inline]
fn lerp_rows(
    dst: &mut [u32],
    h0: &[[u8; 32]],
    h1: &[[u8; 32]],
    wy: u8,
    tint: Option<[u8; 4]>,
    opaque: bool,
) {
    let groups = dst.len().div_ceil(LANES_LINEAR);
    assert!(h0.len() >= groups && h1.len() >= groups);
    #[cfg(neon_asm)]
    let (dst, h0, h1) = {
        let body = dst.len() / LANES_LINEAR;
        if body > 0 {
            neon::lerp_tint_rows(
                &mut dst[..body * LANES_LINEAR],
                &h0[..body],
                &h1[..body],
                wy,
                tint,
                opaque,
            );
        }
        (&mut dst[body * LANES_LINEAR..], &h0[body..], &h1[body..])
    };
    if opaque {
        lerp_tint_store_scalar(dst, h0, h1, wy, tint);
    } else {
        lerp_tint_over_scalar(dst, h0, h1, wy, tint);
    }
}

/// Pixels per planar group of [`filter_windows`] and [`lerp_tint_over`].
const LANES_LINEAR: usize = 8;

/// [`lerp_tint_store`] in Rust.
pub(super) fn lerp_tint_store_scalar(
    dst: &mut [u32],
    h0: &[[u8; 32]],
    h1: &[[u8; 32]],
    wy: u8,
    tint: Option<[u8; 4]>,
) {
    for (i, d) in dst.iter_mut().enumerate() {
        let (g, j) = (i / LANES_LINEAR, i % LANES_LINEAR);
        let mut s = [255; 4];
        for (c, s) in s.iter_mut().enumerate().take(3) {
            let x = super::lerp_channel(h0[g][c * 8 + j], h1[g][c * 8 + j], wy);
            *s = match tint {
                Some(k) => super::mul255_channel(x, k[c]),
                None => x,
            };
        }
        *d = u32::from_le_bytes(s);
    }
}

/// [`lerp_tint_over`] in Rust.
pub(super) fn lerp_tint_over_scalar(
    dst: &mut [u32],
    h0: &[[u8; 32]],
    h1: &[[u8; 32]],
    wy: u8,
    tint: Option<[u8; 4]>,
) {
    for (i, d) in dst.iter_mut().enumerate() {
        let (g, j) = (i / LANES_LINEAR, i % LANES_LINEAR);
        let mut s = [0; 4];
        for (c, s) in s.iter_mut().enumerate() {
            let x = super::lerp_channel(h0[g][c * 8 + j], h1[g][c * 8 + j], wy);
            *s = match tint {
                Some(k) => super::mul255_channel(x, k[c]),
                None => x,
            };
        }
        let s = u32::from_le_bytes(s);
        *d = mix(*d, s, s >> 24);
    }
}

#[cfg(neon_asm)]
mod neon {
    use std::arch::asm;

    use super::Windows;

    // The pieces of `lerp_tint_rows`' loops, as instruction strings. The
    // texels of the first row are in d0-d3 (blue, green, red, alpha), the
    // second row's in d4-d7, the weight in d8; each step leaves its result
    // in d0-d3.

    /// Between the rows: `a * 256 + b * w - a * w`, high byte
    /// (`super::super::lerp_channel`).
    macro_rules! lerp4 {
        () => {
            concat!(
                "vshll.u8 q8, d0, #8\n",
                "vshll.u8 q9, d1, #8\n",
                "vshll.u8 q12, d2, #8\n",
                "vshll.u8 q13, d3, #8\n",
                "vmlal.u8 q8, d4, d8\n",
                "vmlal.u8 q9, d5, d8\n",
                "vmlal.u8 q12, d6, d8\n",
                "vmlal.u8 q13, d7, d8\n",
                "vmlsl.u8 q8, d0, d8\n",
                "vmlsl.u8 q9, d1, d8\n",
                "vmlsl.u8 q12, d2, d8\n",
                "vmlsl.u8 q13, d3, d8\n",
                "vshrn.u16 d0, q8, #8\n",
                "vshrn.u16 d1, q9, #8\n",
                "vshrn.u16 d2, q12, #8\n",
                "vshrn.u16 d3, q13, #8\n"
            )
        };
    }

    /// [`lerp4!`] of the three colors (the alpha d3 untouched).
    macro_rules! lerp3 {
        () => {
            concat!(
                "vshll.u8 q8, d0, #8\n",
                "vshll.u8 q9, d1, #8\n",
                "vshll.u8 q12, d2, #8\n",
                "vmlal.u8 q8, d4, d8\n",
                "vmlal.u8 q9, d5, d8\n",
                "vmlal.u8 q12, d6, d8\n",
                "vmlsl.u8 q8, d0, d8\n",
                "vmlsl.u8 q9, d1, d8\n",
                "vmlsl.u8 q12, d2, d8\n",
                "vshrn.u16 d0, q8, #8\n",
                "vshrn.u16 d1, q9, #8\n",
                "vshrn.u16 d2, q12, #8\n"
            )
        };
    }

    /// [`lerp4!`] at the weight 128: `(a + b) >> 1`.
    macro_rules! average4 {
        () => {
            concat!(
                "vhadd.u8 d0, d0, d4\n",
                "vhadd.u8 d1, d1, d5\n",
                "vhadd.u8 d2, d2, d6\n",
                "vhadd.u8 d3, d3, d7\n"
            )
        };
    }

    /// [`lerp3!`] at the weight 128.
    macro_rules! average3 {
        () => {
            concat!(
                "vhadd.u8 d0, d0, d4\n",
                "vhadd.u8 d1, d1, d5\n",
                "vhadd.u8 d2, d2, d6\n"
            )
        };
    }

    /// `mul255(x, k)` of each plane by its factor (d9-d12).
    macro_rules! tint4 {
        () => {
            concat!(
                "vmull.u8 q8, d0, d9\n",
                "vmull.u8 q9, d1, d10\n",
                "vmull.u8 q12, d2, d11\n",
                "vmull.u8 q13, d3, d12\n",
                "vrshr.u16 q14, q8, #8\n",
                "vrshr.u16 q15, q9, #8\n",
                "vrshr.u16 q2, q12, #8\n",
                "vrshr.u16 q3, q13, #8\n",
                "vraddhn.u16 d0, q8, q14\n",
                "vraddhn.u16 d1, q9, q15\n",
                "vraddhn.u16 d2, q12, q2\n",
                "vraddhn.u16 d3, q13, q3\n"
            )
        };
    }

    /// [`tint4!`] of the three colors.
    macro_rules! tint3 {
        () => {
            concat!(
                "vmull.u8 q8, d0, d9\n",
                "vmull.u8 q9, d1, d10\n",
                "vmull.u8 q12, d2, d11\n",
                "vrshr.u16 q14, q8, #8\n",
                "vrshr.u16 q15, q9, #8\n",
                "vrshr.u16 q2, q12, #8\n",
                "vraddhn.u16 d0, q8, q14\n",
                "vraddhn.u16 d1, q9, q15\n",
                "vraddhn.u16 d2, q12, q2\n"
            )
        };
    }

    /// The pixels d0-d3 blended over the destination d20-d23, stored:
    /// `mul255(s, a) + mul255(d, 255 - a)`.
    macro_rules! over {
        () => {
            concat!(
                "vmvn d23, d3\n",
                "vmull.u8 q8, d0, d3\n",
                "vmull.u8 q9, d1, d3\n",
                "vmull.u8 q12, d2, d3\n",
                "vmull.u8 q13, d20, d23\n",
                "vmull.u8 q14, d21, d23\n",
                "vmull.u8 q15, d22, d23\n",
                "vrshr.u16 q2, q8, #8\n",
                "vrshr.u16 q3, q9, #8\n",
                "vraddhn.u16 d0, q8, q2\n",
                "vraddhn.u16 d1, q9, q3\n",
                "vrshr.u16 q2, q12, #8\n",
                "vrshr.u16 q3, q13, #8\n",
                "vraddhn.u16 d2, q12, q2\n",
                "vraddhn.u16 d20, q13, q3\n",
                "vrshr.u16 q2, q14, #8\n",
                "vrshr.u16 q3, q15, #8\n",
                "vraddhn.u16 d21, q14, q2\n",
                "vraddhn.u16 d22, q15, q3\n",
                "vadd.i8 d20, d20, d0\n",
                "vadd.i8 d21, d21, d1\n",
                "vadd.i8 d22, d22, d2\n",
                "vmov.i8 d23, #255\n",
                "vst4.8 {{d20, d21, d22, d23}}, [{d}]!\n"
            )
        };
    }

    /// The loop of eight pixels at a time over `n` groups: blended over the
    /// destination.
    macro_rules! over_asm {
        ($d:ident, $a:ident, $b:ident, $n:ident, $w:ident; $vertical:expr) => {
            asm!(
                "vdup.8 d8, {w}",
                "1:",
                "pld [{d}, #192]",
                "vld4.8 {{d20, d21, d22, d23}}, [{d}]",
                "vld1.8 {{d0, d1, d2, d3}}, [{a}]!",
                "vld1.8 {{d4, d5, d6, d7}}, [{b}]!",
                $vertical,
                over!(),
                "subs {n}, {n}, #1",
                "bne 1b",
                w = in(reg) $w,
                a = inout(reg) $a => _,
                b = inout(reg) $b => _,
                d = inout(reg) $d => _,
                n = inout(reg) $n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _, out("d8") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                options(nostack),
            )
        };
    }

    /// [`over_asm!`] with the tint `$k` (blue, green, red, alpha).
    macro_rules! over_tint_asm {
        ($d:ident, $a:ident, $b:ident, $n:ident, $w:ident, $k:ident; $vertical:expr) => {
            asm!(
                "vdup.8 d8, {w}",
                "vdup.8 d9, {kb}",
                "vdup.8 d10, {kg}",
                "vdup.8 d11, {kr}",
                "vdup.8 d12, {ka}",
                "1:",
                "pld [{d}, #192]",
                "vld4.8 {{d20, d21, d22, d23}}, [{d}]",
                "vld1.8 {{d0, d1, d2, d3}}, [{a}]!",
                "vld1.8 {{d4, d5, d6, d7}}, [{b}]!",
                $vertical,
                tint4!(),
                over!(),
                "subs {n}, {n}, #1",
                "bne 1b",
                w = in(reg) $w,
                kb = in(reg) $k[0],
                kg = in(reg) $k[1],
                kr = in(reg) $k[2],
                ka = in(reg) $k[3],
                a = inout(reg) $a => _,
                b = inout(reg) $b => _,
                d = inout(reg) $d => _,
                n = inout(reg) $n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                out("d8") _, out("d9") _, out("d10") _, out("d11") _, out("d12") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                options(nostack),
            )
        };
    }

    /// [`over_asm!`] for opaque rows (three planes at a time in 32-byte
    /// groups, the alpha constant d3 = 255 stored with the colors): the
    /// pixels are written, the destination is not read.
    macro_rules! store_asm {
        ($d:ident, $a:ident, $b:ident, $n:ident, $w:ident; $vertical:expr) => {
            asm!(
                "vdup.8 d8, {w}",
                "vmov.i8 d3, #255",
                "1:",
                "vld1.8 {{d0, d1, d2}}, [{a}], {s}",
                "vld1.8 {{d4, d5, d6}}, [{b}], {s}",
                $vertical,
                "vst4.8 {{d0, d1, d2, d3}}, [{d}]!",
                "subs {n}, {n}, #1",
                "bne 1b",
                w = in(reg) $w,
                s = in(reg) 32u32,
                a = inout(reg) $a => _,
                b = inout(reg) $b => _,
                d = inout(reg) $d => _,
                n = inout(reg) $n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _, out("d8") _,
                out("q8") _, out("q9") _, out("q12") _,
                options(nostack),
            )
        };
    }

    /// [`store_asm!`] with the tint `$k` (its alpha is 255).
    macro_rules! store_tint_asm {
        ($d:ident, $a:ident, $b:ident, $n:ident, $w:ident, $k:ident; $vertical:expr) => {
            asm!(
                "vdup.8 d8, {w}",
                "vdup.8 d9, {kb}",
                "vdup.8 d10, {kg}",
                "vdup.8 d11, {kr}",
                "vmov.i8 d3, #255",
                "1:",
                "vld1.8 {{d0, d1, d2}}, [{a}], {s}",
                "vld1.8 {{d4, d5, d6}}, [{b}], {s}",
                $vertical,
                tint3!(),
                "vst4.8 {{d0, d1, d2, d3}}, [{d}]!",
                "subs {n}, {n}, #1",
                "bne 1b",
                w = in(reg) $w,
                kb = in(reg) $k[0],
                kg = in(reg) $k[1],
                kr = in(reg) $k[2],
                s = in(reg) 32u32,
                a = inout(reg) $a => _,
                b = inout(reg) $b => _,
                d = inout(reg) $d => _,
                n = inout(reg) $n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                out("d8") _, out("d9") _, out("d10") _, out("d11") _,
                out("q8") _, out("q9") _, out("q12") _, out("q14") _, out("q15") _,
                options(nostack),
            )
        };
    }

    /// `out` (a non-zero multiple of 4 pixels) = the box averages of the
    /// texels of `r0` and `r1` (two per pixel).
    ///
    /// Panics unless `out` holds a non-zero multiple of 4 pixels and `r0`
    /// and `r1` twice as many texels.
    pub(super) fn average_rows(out: &mut [u32], r0: &[u32], r1: &[u32]) {
        let n = out.len() / 4;
        assert!(
            n > 0
                && out.len().is_multiple_of(4)
                && r0.len() == 2 * out.len()
                && r1.len() == 2 * out.len()
        );
        let (o, a, b) = (out.as_mut_ptr(), r0.as_ptr(), r1.as_ptr());
        // SAFETY: each iteration reads 8 texels of each row (`n` of them,
        // checked above: `r0` and `r1` hold `8 * n`) and writes 4 pixels
        // of `out` (`4 * n`); `vld2.32` and `vst1.32` without an
        // alignment hint take any alignment of normal memory; `&mut` and
        // `&` slices don't overlap; only the listed registers are written.
        //
        // No safe alternative: the 32-bit ARM NEON intrinsics are unstable,
        // and LLVM's loop for the same average (`average_rows_scalar`)
        // took 17 instructions a pixel (a byte-per-lane form 29) against
        // this loop's 2 (qemu-arm counts; to be measured on the board
        // against the build without `neon_asm`).
        unsafe {
            asm!(
                "1:",
                "vld2.32 {{d0, d1, d2, d3}}, [{a}]!",
                "vld2.32 {{d4, d5, d6, d7}}, [{b}]!",
                "vhadd.u8 q0, q0, q1",
                "vhadd.u8 q2, q2, q3",
                "vhadd.u8 q0, q0, q2",
                "vst1.32 {{d0, d1}}, [{o}]!",
                "subs {n}, {n}, #1",
                "bne 1b",
                a = inout(reg) a => _,
                b = inout(reg) b => _,
                o = inout(reg) o => _,
                n = inout(reg) n => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                options(nostack),
            );
        }
    }

    /// The blend of `n` pixels of `src` over `dst`.
    ///
    /// Panics unless both hold the same non-zero multiple of 8 pixels.
    pub(super) fn over(dst: &mut [u32], src: &[u32]) {
        let n = dst.len();
        assert!(n == src.len() && n > 0 && n.is_multiple_of(8));
        let (dst, src) = (dst.as_mut_ptr(), src.as_ptr());
        // SAFETY: the loop reads and writes `n` pixels from each slice
        // (checked above), 8 at a time; `pld` never faults; `&mut` and `&`
        // slices don't overlap; only the listed NEON registers are written.
        unsafe {
            asm!(
                "1:",
                "pld [{d}, #192]",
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
    /// Panics unless `dst` holds a non-zero multiple of 8 pixels.
    pub(super) fn over_const(dst: &mut [u32], k: [u32; 3], ia: u32) {
        let n = dst.len();
        assert!(n > 0 && n.is_multiple_of(8));
        let dst = dst.as_mut_ptr();
        // SAFETY: the loop reads and writes `n` pixels at `dst` (checked
        // above), 8 at a time; `pld` never faults; only the listed NEON
        // registers are written.
        unsafe {
            asm!(
                "vdup.8 d16, {kb}",
                "vdup.8 d17, {kg}",
                "vdup.8 d18, {kr}",
                "vdup.8 d19, {ia}",
                "1:",
                "pld [{d}, #192]",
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
    /// Panics unless `buf` holds a non-zero multiple of 8 pixels.
    pub(super) fn tint(buf: &mut [u32], k: [u32; 4]) {
        let n = buf.len();
        assert!(n > 0 && n.is_multiple_of(8));
        let buf = buf.as_mut_ptr();
        // SAFETY: the loop reads and writes `n` pixels at `buf` (checked
        // above), 8 at a time; only the listed NEON registers are written.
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

    // The window's texels in d0-d7 (blue d0-d1, green d2-d3, red d4-d5,
    // alpha d6-d7; a wide window's second 16 in d8-d15 the same way), the
    // first taps in d16, the second in d17, the weights in d18: each tap
    // picked by a table lookup (`pick*!`), then interpolated as
    // `lerp_channel` (`mix*!`: `a * 256 + b * w - a * w`, high byte) into
    // d28-d31 (d28-d30 without the alpha).
    macro_rules! pick4 {
        () => {
            concat!(
                "vtbl.8 d20, {{d0, d1}}, d16\n",
                "vtbl.8 d24, {{d0, d1}}, d17\n",
                "vtbl.8 d21, {{d2, d3}}, d16\n",
                "vtbl.8 d25, {{d2, d3}}, d17\n",
                "vtbl.8 d22, {{d4, d5}}, d16\n",
                "vtbl.8 d26, {{d4, d5}}, d17\n",
                "vtbl.8 d23, {{d6, d7}}, d16\n",
                "vtbl.8 d27, {{d6, d7}}, d17\n"
            )
        };
    }

    /// [`pick4!`] of the three colors.
    macro_rules! pick3 {
        () => {
            concat!(
                "vtbl.8 d20, {{d0, d1}}, d16\n",
                "vtbl.8 d24, {{d0, d1}}, d17\n",
                "vtbl.8 d21, {{d2, d3}}, d16\n",
                "vtbl.8 d25, {{d2, d3}}, d17\n",
                "vtbl.8 d22, {{d4, d5}}, d16\n",
                "vtbl.8 d26, {{d4, d5}}, d17\n"
            )
        };
    }

    /// [`pick4!`] of a wide window: the taps from 16 on (`vtbl` gives 0
    /// there) taken from the second 16 texels (`vtbx` leaves what a tap
    /// below 16 got), their offsets (d28, d29) less 16 (d19).
    macro_rules! pick4_wide {
        () => {
            concat!(
                "vsub.i8 d28, d16, d19\n",
                "vsub.i8 d29, d17, d19\n",
                "vtbl.8 d20, {{d0, d1}}, d16\n",
                "vtbx.8 d20, {{d8, d9}}, d28\n",
                "vtbl.8 d24, {{d0, d1}}, d17\n",
                "vtbx.8 d24, {{d8, d9}}, d29\n",
                "vtbl.8 d21, {{d2, d3}}, d16\n",
                "vtbx.8 d21, {{d10, d11}}, d28\n",
                "vtbl.8 d25, {{d2, d3}}, d17\n",
                "vtbx.8 d25, {{d10, d11}}, d29\n",
                "vtbl.8 d22, {{d4, d5}}, d16\n",
                "vtbx.8 d22, {{d12, d13}}, d28\n",
                "vtbl.8 d26, {{d4, d5}}, d17\n",
                "vtbx.8 d26, {{d12, d13}}, d29\n",
                "vtbl.8 d23, {{d6, d7}}, d16\n",
                "vtbx.8 d23, {{d14, d15}}, d28\n",
                "vtbl.8 d27, {{d6, d7}}, d17\n",
                "vtbx.8 d27, {{d14, d15}}, d29\n"
            )
        };
    }

    /// [`pick4_wide!`] of the three colors.
    macro_rules! pick3_wide {
        () => {
            concat!(
                "vsub.i8 d28, d16, d19\n",
                "vsub.i8 d29, d17, d19\n",
                "vtbl.8 d20, {{d0, d1}}, d16\n",
                "vtbx.8 d20, {{d8, d9}}, d28\n",
                "vtbl.8 d24, {{d0, d1}}, d17\n",
                "vtbx.8 d24, {{d8, d9}}, d29\n",
                "vtbl.8 d21, {{d2, d3}}, d16\n",
                "vtbx.8 d21, {{d10, d11}}, d28\n",
                "vtbl.8 d25, {{d2, d3}}, d17\n",
                "vtbx.8 d25, {{d10, d11}}, d29\n",
                "vtbl.8 d22, {{d4, d5}}, d16\n",
                "vtbx.8 d22, {{d12, d13}}, d28\n",
                "vtbl.8 d26, {{d4, d5}}, d17\n",
                "vtbx.8 d26, {{d12, d13}}, d29\n"
            )
        };
    }

    macro_rules! mix4 {
        () => {
            concat!(
                "vshll.u8 q0, d20, #8\n",
                "vshll.u8 q1, d21, #8\n",
                "vshll.u8 q2, d22, #8\n",
                "vshll.u8 q3, d23, #8\n",
                "vmlal.u8 q0, d24, d18\n",
                "vmlal.u8 q1, d25, d18\n",
                "vmlal.u8 q2, d26, d18\n",
                "vmlal.u8 q3, d27, d18\n",
                "vmlsl.u8 q0, d20, d18\n",
                "vmlsl.u8 q1, d21, d18\n",
                "vmlsl.u8 q2, d22, d18\n",
                "vmlsl.u8 q3, d23, d18\n",
                "vshrn.u16 d28, q0, #8\n",
                "vshrn.u16 d29, q1, #8\n",
                "vshrn.u16 d30, q2, #8\n",
                "vshrn.u16 d31, q3, #8\n"
            )
        };
    }

    /// [`mix4!`] of the three colors.
    macro_rules! mix3 {
        () => {
            concat!(
                "vshll.u8 q0, d20, #8\n",
                "vshll.u8 q1, d21, #8\n",
                "vshll.u8 q2, d22, #8\n",
                "vmlal.u8 q0, d24, d18\n",
                "vmlal.u8 q1, d25, d18\n",
                "vmlal.u8 q2, d26, d18\n",
                "vmlsl.u8 q0, d20, d18\n",
                "vmlsl.u8 q1, d21, d18\n",
                "vmlsl.u8 q2, d22, d18\n",
                "vshrn.u16 d28, q0, #8\n",
                "vshrn.u16 d29, q1, #8\n",
                "vshrn.u16 d30, q2, #8\n"
            )
        };
    }

    /// `out[i]` = the planar filtered texels of window `i` along `row`
    /// (`average`: along the average of `row` and `average`'s row, texel
    /// by texel, `(a + b) >> 1` per channel).
    ///
    /// Panics unless `out` holds as many entries as there are windows (at
    /// least one) and every window's texels (16 from its base, 32 for
    /// wide windows) are in `row` (and in `average`'s).
    ///
    /// `opaque`: only the three color planes are filtered and written (the
    /// first 24 bytes of each entry: the alpha plane is left as it is).
    pub(super) fn filter_windows(
        windows: &Windows,
        row: &[u32],
        average: Option<&[u32]>,
        out: &mut [[u8; 32]],
        opaque: bool,
    ) {
        let n = windows.windows.len();
        // (`reach`: the end of the furthest window, measured by `fill`)
        assert!(n > 0 && out.len() == n && windows.reach <= row.len());
        assert!(average.is_none_or(|r| windows.reach <= r.len()));
        let (w, o, r) = (windows.windows.as_ptr(), out.as_mut_ptr(), row.as_ptr());
        // SAFETY: each iteration reads one window (32 bytes, `n` of them),
        // the 16 texels from its base (32 for a wide window: `windows.wide`,
        // the arms with `vld4.8` of d8-d15) in `row` and in `average`,
        // checked above: `reach` is the furthest window's end (`base` + 16,
        // or `base` + 32 when wide, as `Windows::fill` measures it),
        // saturated, or `usize::MAX` after a `fill` that unwound, which no
        // row satisfies; it writes one entry of `out` (`n` of them); the
        // next window's base is read only while one is left; a tap past the
        // texels loaded picks 0 (`vtbl`) or keeps the register (`vtbx`),
        // reading nothing; `pld` never faults; `&mut` and `&` slices don't
        // overlap; only the listed registers are written (d8-d15 are saved
        // by the compiler).
        //
        // No safe alternative: the 32-bit ARM NEON intrinsics are unstable,
        // and the safe loop (`filter_window_scalar`, per window) is a gather
        // of two texels per column that LLVM does not vectorize (measured
        // 40 to 100 ns a pixel on the DE10-Nano against 14 for the nearest
        // loop, "`GL_LINEAR` with NEON" in `docs/porting/backend-native.md`).
        //
        // The loops: the three planes (`opaque`) or four, along one row or
        // the average of two (`vhadd` of the texels loaded, before the
        // table lookups: the rows of a half-size frame's image at two
        // texel rows per pixel row averaged first, one filter pass
        // instead of two).
        unsafe {
            match (opaque, average, windows.wide) {
                (false, None, false) => asm!(
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    pick4!(),
                    mix4!(),
                    "vst1.8 {{d28, d29, d30, d31}}, [{o}]!",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    n = inout(reg) n => _,
                    t = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
                // (the same without the alpha plane: six table lookups
                // and three interpolations instead of eight and four, the
                // three planes stored 24 bytes at a time, `s` = 32 apart)
                (true, None, false) => asm!(
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    pick3!(),
                    mix3!(),
                    "vst1.8 {{d28, d29, d30}}, [{o}], {s}",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    n = inout(reg) n => _,
                    s = in(reg) 32u32,
                    t = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
                // (a wide window: 32 texels loaded, the table lookups of the
                // taps from 16 on in the second 16, `vtbx`: a few more
                // instructions per eight pixels than a narrow window's,
                // against a gather of each tap in Rust)
                (false, None, true) => asm!(
                    "vmov.i8 d19, #16",
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "pld [{t}, #192]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]!",
                    "vld4.8 {{d8, d10, d12, d14}}, [{t}]!",
                    "vld4.8 {{d9, d11, d13, d15}}, [{t}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    pick4_wide!(),
                    mix4!(),
                    "vst1.8 {{d28, d29, d30, d31}}, [{o}]!",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    n = inout(reg) n => _,
                    t = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
                (true, None, true) => asm!(
                    "vmov.i8 d19, #16",
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "pld [{t}, #192]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]!",
                    "vld4.8 {{d8, d10, d12, d14}}, [{t}]!",
                    "vld4.8 {{d9, d11, d13, d15}}, [{t}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    pick3_wide!(),
                    mix3!(),
                    "vst1.8 {{d28, d29, d30}}, [{o}], {s}",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    n = inout(reg) n => _,
                    s = in(reg) 32u32,
                    t = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
                // (the rows averaged first: narrow windows only)
                (_, Some(_), true) => unreachable!("averaged rows take narrow windows"),
                (false, Some(row1), false) => asm!(
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {u}, {r1}, {t}, lsl #2",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "pld [{u}, #128]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]",
                    "vld4.8 {{d8, d10, d12, d14}}, [{u}]!",
                    "vld4.8 {{d9, d11, d13, d15}}, [{u}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    "vhadd.u8 q0, q0, q4",
                    "vhadd.u8 q1, q1, q5",
                    "vhadd.u8 q2, q2, q6",
                    "vhadd.u8 q3, q3, q7",
                    pick4!(),
                    mix4!(),
                    "vst1.8 {{d28, d29, d30, d31}}, [{o}]!",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    r1 = in(reg) row1.as_ptr(),
                    n = inout(reg) n => _,
                    t = out(reg) _,
                    u = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
                (true, Some(row1), false) => asm!(
                    "ldr {t}, [{w}, #24]",
                    "1:",
                    "add {u}, {r1}, {t}, lsl #2",
                    "add {t}, {r}, {t}, lsl #2",
                    "vld1.8 {{d16, d17, d18}}, [{w}]",
                    "pld [{t}, #128]",
                    "pld [{u}, #128]",
                    "vld4.8 {{d0, d2, d4, d6}}, [{t}]!",
                    "vld4.8 {{d1, d3, d5, d7}}, [{t}]",
                    "vld4.8 {{d8, d10, d12, d14}}, [{u}]!",
                    "vld4.8 {{d9, d11, d13, d15}}, [{u}]",
                    "subs {n}, {n}, #1",
                    "it ne",
                    "ldrne {t}, [{w}, #56]",
                    "add {w}, {w}, #32",
                    "vhadd.u8 q0, q0, q4",
                    "vhadd.u8 q1, q1, q5",
                    "vhadd.u8 q2, q2, q6",
                    pick3!(),
                    mix3!(),
                    "vst1.8 {{d28, d29, d30}}, [{o}], {s}",
                    "bne 1b",
                    w = inout(reg) w => _,
                    o = inout(reg) o => _,
                    r = in(reg) r,
                    r1 = in(reg) row1.as_ptr(),
                    n = inout(reg) n => _,
                    s = in(reg) 32u32,
                    t = out(reg) _,
                    u = out(reg) _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _,
                    out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                    out("q8") _, out("q9") _, out("q10") _, out("q11") _,
                    out("q12") _, out("q13") _, out("q14") _, out("q15") _,
                    options(nostack),
                ),
            }
        }
    }

    /// `dst` (a non-zero multiple of 8 pixels): the texels between the
    /// planar rows `h0` and `h1` by `wy`, tinted, then blended over it
    /// (`opaque` false: the rows' four planes, `tint` any) or stored
    /// (`opaque` true: the rows hold three planes, the texels and the
    /// tint's alpha are opaque).
    ///
    /// `wy` = 128 averages the rows (`vhadd.u8`: `(a + b) >> 1` per byte,
    /// [`super::super::lerp_channel`] at 128, bit for bit) instead of
    /// interpolating (`vshll`, `vmlal`, `vmlsl`, `vshrn` per eight bytes).
    ///
    /// Panics unless `dst` holds a non-zero multiple of 8 pixels and `h0`
    /// and `h1` a group for each 8.
    pub(super) fn lerp_tint_rows(
        dst: &mut [u32],
        h0: &[[u8; 32]],
        h1: &[[u8; 32]],
        wy: u8,
        tint: Option<[u8; 4]>,
        opaque: bool,
    ) {
        let n = dst.len() / 8;
        assert!(n > 0 && dst.len().is_multiple_of(8) && h0.len() == n && h1.len() == n);
        let (d, a, b) = (dst.as_mut_ptr(), h0.as_ptr(), h1.as_ptr());
        let (w, average) = (u32::from(wy), wy == 128);
        let k = tint.map(|k| k.map(u32::from));
        // Registers: h0 then the texels d0-d3, h1 d4-d7, the destination
        // d20-d23 (its alpha byte replaced by the inverse alpha), the
        // weight d8, the tint d9-d12; the opaque rows' groups are read
        // three planes at a time, `s` the stride (32 bytes) to the next.
        //
        // SAFETY: each iteration reads a group of `h0` and of `h1` (the
        // first 24 bytes of each with `opaque`) and reads and writes 8
        // pixels of `dst` (`n` of each, checked above; the opaque loops
        // only write them); `pld` never faults; `&mut` and `&` slices
        // don't overlap; only the listed registers are written (d8-d12
        // are saved by the compiler).
        //
        // No safe alternative: the 32-bit ARM NEON intrinsics are unstable,
        // and the safe loop (`lerp_tint_over_scalar`, `lerp_tint_store_scalar`,
        // the interleaved bytes' passes of `rect_spans`) measured 1.6 to 2
        // times the NEON loop's time on the DE10-Nano ("`GL_LINEAR` with
        // NEON" in `docs/porting/backend-native.md`: 53.9 to 89.7 ns a
        // pixel interleaved against 29.2 to 47.5 NEON); the stores and
        // averages added here are the same loop's arms, to be measured on
        // the board against the build without `neon_asm`.
        //
        // Loops rather than one with a white tint (`mul255(x, 255)` is x,
        // bit for bit): the tint's 12 instructions per 8 pixels cost 2.4 ns
        // per pixel on the DE10-Nano (12.7 against 15.1), about a tenth of
        // the whole `GL_LINEAR` loop, and most quads are white. The same
        // pieces (`lerp4!`...) make the loop of each combination of blend,
        // tint and average.
        unsafe {
            match (opaque, average, k) {
                (false, false, None) => over_asm!(d, a, b, n, w; lerp4!()),
                (false, true, None) => over_asm!(d, a, b, n, w; average4!()),
                (false, false, Some(k)) => over_tint_asm!(d, a, b, n, w, k; lerp4!()),
                (false, true, Some(k)) => over_tint_asm!(d, a, b, n, w, k; average4!()),
                (true, false, None) => store_asm!(d, a, b, n, w; lerp3!()),
                (true, true, None) => store_asm!(d, a, b, n, w; average3!()),
                (true, false, Some(k)) => store_tint_asm!(d, a, b, n, w, k; lerp3!()),
                (true, true, Some(k)) => store_tint_asm!(d, a, b, n, w, k; average3!()),
            }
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
    /// sources, then `over` and `over_const` over a band's rows (in the L2
    /// cache rather than the L1) (`cargo test --release bench_over --
    /// --ignored --nocapture`, on the board for NEON).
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
        // a band's rows (25 rows of 1920 pixels, as `super::Bands` draws
        // them): the destination in the L2 cache, not the L1
        let (width, band) = (1920, 25);
        let mut frame: Vec<u32> = rng
            .pixels(width * band)
            .iter()
            .map(|p| p | 0xFF00_0000)
            .collect();
        let translucent = &rows[2].1;
        let reps = 400;
        let t = std::time::Instant::now();
        for _ in 0..reps {
            for row in frame.chunks_exact_mut(width) {
                for part in row.chunks_mut(n) {
                    over(part, std::hint::black_box(&translucent[..part.len()]));
                }
            }
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (reps * width * band) as f64;
        println!("over translucent, band: {ns:.2} ns/pixel");
        let t = std::time::Instant::now();
        for _ in 0..reps {
            for row in frame.chunks_exact_mut(width) {
                over_const(row, std::hint::black_box(0x00C0_8040), 0xD8);
            }
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (reps * width * band) as f64;
        println!("over_const, band: {ns:.2} ns/pixel");
        std::hint::black_box((&dst, &frame));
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

    /// Random windows: bases anywhere in the row, taps anywhere in the
    /// window, any weights, 0 included.
    fn windows(rng: &mut Rng, count: usize, row_len: usize) -> Windows {
        windows_of(rng, count, row_len, false)
    }

    /// [`windows`], wide ones (taps 0 to 31) if `wide`.
    fn windows_of(rng: &mut Rng, count: usize, row_len: usize, wide: bool) -> Windows {
        let span: u8 = if wide { 32 } else { 16 };
        let mut windows = Windows::default();
        windows.fill(wide, |w| {
            for _ in 0..count {
                let base = rng.next() % (row_len as u32 - u32::from(span - 1));
                let mut lanes = [[0u8; 8]; 3];
                for lane in &mut lanes {
                    for x in lane.iter_mut() {
                        *x = rng.next() as u8;
                    }
                }
                let [a, b, mut weights] = lanes;
                if rng.next().is_multiple_of(4) {
                    weights = [0; 8];
                }
                w.push(Window::new(
                    base,
                    a.map(|x| x % span),
                    b.map(|x| x % span),
                    weights,
                ));
            }
        });
        windows
    }

    /// Wide windows (taps 0 to 31, `vtbl` then `vtbx`): the scalar twin,
    /// with and without the alpha plane, whatever the row's length.
    #[test]
    fn wide_filter_windows_are_filter_window_wide_scalar() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0009);
        for count in [1, 2, 7, 8, 9, 31, 240] {
            for row_len in [32, 33, 40, 961] {
                let row = rng.pixels(row_len);
                let windows = windows_of(&mut rng, count, row_len, true);
                assert!(windows.wide());
                for opaque in [false, true] {
                    let mut out = vec![[0xA5; 32]; count + 1];
                    filter(&windows, &row, None, &mut out, opaque);
                    let n = if opaque { 24 } else { 32 };
                    for (i, w) in windows.get().iter().enumerate() {
                        let want = filter_window_wide_scalar(w, &row);
                        assert_eq!(out[i][..n], want[..n], "{count} {row_len} {i} {opaque}");
                        assert_eq!(out[i][n..], [0xA5; 32][n..], "alpha {count} {row_len} {i}");
                    }
                    assert_eq!(out[count], [0xA5; 32], "written past the windows");
                }
            }
        }
    }

    /// A wide window reads 32 texels from its base: a row ending at base +
    /// 32 holds it, one texel less does not.
    #[test]
    fn wide_filter_windows_check_the_row() {
        let mut windows = Windows::default();
        windows.fill(true, |w| w.push(Window::new(5, [31; 8], [30; 8], [128; 8])));
        let row: Vec<u32> = (0..37).collect();
        let mut out = [[0; 32]; 1];
        filter_windows(&windows, &row, &mut out);
        assert_eq!(out[0], filter_window_wide_scalar(&windows.get()[0], &row));
        let short = std::panic::catch_unwind(|| {
            let mut windows = Windows::default();
            windows.fill(true, |w| w.push(Window::new(5, [31; 8], [30; 8], [128; 8])));
            filter_windows(&windows, &row[..36], &mut [[0; 32]; 1]);
        });
        assert!(short.is_err(), "a row of base + 31 texels was accepted");
    }

    /// The narrow twin indexes 16 texels only, as `vtbl` of two registers.
    #[test]
    #[should_panic(expected = "index out of bounds")]
    fn the_narrow_twin_does_not_read_past_16_texels() {
        let row: Vec<u32> = (0..64).collect();
        filter_window_scalar(&Window::new(0, [16; 8], [0; 8], [0; 8]), &row);
    }

    #[test]
    fn filter_windows_is_filter_window_scalar() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0001);
        for count in [1, 2, 7, 8, 9, 31, 240] {
            for row_len in [16, 17, 40, 961] {
                let row = rng.pixels(row_len);
                let windows = windows(&mut rng, count, row_len);
                let mut out = vec![[0xA5; 32]; count + 1];
                filter_windows(&windows, &row, &mut out);
                for (i, w) in windows.get().iter().enumerate() {
                    assert_eq!(
                        out[i],
                        filter_window_scalar(w, &row),
                        "{count} {row_len} {i}"
                    );
                }
                assert_eq!(out[count], [0xA5; 32], "written past the windows");
            }
        }
    }

    /// The scalar twin is `GL_LINEAR`'s first step: `lerp_texel` of the
    /// two taps, split into planar channels.
    #[test]
    fn filter_window_scalar_is_lerp_texel() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0002);
        let row = rng.pixels(64);
        let windows = windows(&mut rng, 200, 64);
        for w in windows.get() {
            let out = filter_window_scalar(w, &row);
            for j in 0..8 {
                let t = |k: u8| row[w.base as usize + usize::from(k)];
                let want = super::super::lerp_texel(t(w.a[j]), t(w.b[j]), u32::from(w.w[j]));
                let got = [out[j], out[8 + j], out[16 + j], out[24 + j]];
                assert_eq!(u32::from_le_bytes(got), want);
            }
        }
    }

    #[test]
    #[should_panic(expected = "assertion failed")]
    fn filter_windows_checks_the_row() {
        let mut rng = Rng(3);
        let windows = windows(&mut rng, 4, 64);
        let reach = windows.get().iter().map(|w| w.base as usize + 16).max();
        let row = rng.pixels(reach.unwrap() - 1);
        filter_windows(&windows, &row, &mut [[0; 32]; 4]);
    }

    /// A `fill` that panics after pushing windows (caught by an unwind)
    /// does not leave the previous reach: the windows it pushed are not
    /// read past a row that the previous ones fitted (the review's proof
    /// of concept: texel 31 of a 16-texel row).
    #[test]
    #[should_panic(expected = "assertion failed")]
    fn a_fill_that_unwinds_leaves_no_reach() {
        let big: Vec<u32> = (0..32).collect();
        let mut windows = Windows::default();
        windows.fill(false, |w| w.push(Window::new(0, [0; 8], [0; 8], [0; 8])));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            windows.fill(false, |w| {
                w.push(Window::new(16, [15; 8], [15; 8], [0; 8]));
                panic!("in fill");
            });
        }));
        assert!(unwound.is_err());
        filter_windows(&windows, &big[..16], &mut [[0; 32]; 1]);
    }

    /// A base near `u32::MAX` reaches no row (its end saturates rather
    /// than wrapping on 32 bits).
    #[test]
    #[should_panic(expected = "assertion failed")]
    fn a_window_near_the_end_of_the_address_space_reaches_no_row() {
        let row: Vec<u32> = (0..64).collect();
        let mut windows = Windows::default();
        windows.fill(false, |w| {
            w.push(Window::new(u32::MAX - 3, [0; 8], [1; 8], [128; 8]))
        });
        filter_windows(&windows, &row, &mut [[0; 32]; 1]);
    }

    /// Planar rows of random texels, alphas biased to 0 and 255.
    fn planar(rng: &mut Rng, groups: usize) -> Vec<[u8; 32]> {
        (0..groups)
            .map(|_| {
                let texels = rng.pixels(8);
                std::array::from_fn(|i| texels[i % 8].to_le_bytes()[i / 8])
            })
            .collect()
    }

    #[test]
    fn lerp_tint_over_is_lerp_tint_over_scalar() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0003);
        rows(&mut rng, &mut |rng, start, len| {
            let groups = len.div_ceil(8);
            let (h0, h1) = (planar(rng, groups), planar(rng, groups));
            let dst: Vec<u32> = rng
                .pixels(start + len)
                .iter()
                .map(|p| p | 0xFF00_0000)
                .collect();
            for wy in [0, 1, 127, 128, 255, rng.next() as u8] {
                for tint in [None, Some([255; 4]), Some(rng.next().to_le_bytes())] {
                    let (mut a, mut b) = (dst.clone(), dst.clone());
                    lerp_tint_over(&mut a[start..], &h0, &h1, wy, tint);
                    lerp_tint_over_scalar(&mut b[start..], &h0, &h1, wy, tint);
                    assert_eq!(a, b, "start {start} len {len} wy {wy} {tint:?}");
                }
            }
        });
    }

    /// Opaque texels: three planes filtered, the fourth left alone.
    #[test]
    fn filter_windows_opaque_is_filter_window_scalar_without_the_alpha() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0005);
        for count in [1, 2, 7, 8, 9, 31, 240] {
            for row_len in [16, 17, 40, 961] {
                let row = rng.pixels(row_len);
                let windows = windows(&mut rng, count, row_len);
                let mut out = vec![[0xA5; 32]; count + 1];
                filter_windows_opaque(&windows, &row, &mut out);
                for (i, w) in windows.get().iter().enumerate() {
                    let want = filter_window_scalar(w, &row);
                    assert_eq!(out[i][..24], want[..24], "{count} {row_len} {i}");
                    assert_eq!(out[i][24..], [0xA5; 8], "{count} {row_len} {i}: alpha");
                }
                assert_eq!(out[count], [0xA5; 32], "written past the windows");
            }
        }
    }

    /// The box average of four texels: the NEON loop is its scalar twin
    /// for every length, and the scalar twin is `lerp_texel` at 128 of
    /// the rows' `lerp_texel`s at 128.
    #[test]
    fn average_rows_is_average_rows_scalar() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0008);
        for len in [0, 1, 3, 4, 5, 8, 9, 31, 64, 97] {
            let (r0, r1) = (rng.pixels(2 * len + 3), rng.pixels(2 * len + 5));
            let (mut a, mut b) = (vec![0xA5A5_A5A5; len + 1], vec![0xA5A5_A5A5; len + 1]);
            average_rows(&mut a[..len], &r0, &r1);
            average_rows_scalar(&mut b[..len], &r0[..2 * len], &r1[..2 * len]);
            assert_eq!(a, b, "{len}");
            let lerp = super::super::lerp_texel;
            for (i, &t) in b[..len].iter().enumerate() {
                let top = lerp(r0[2 * i], r0[2 * i + 1], 128);
                let bottom = lerp(r1[2 * i], r1[2 * i + 1], 128);
                assert_eq!(t, lerp(top, bottom, 128), "{len} {i}");
            }
        }
    }

    /// Windows along the average of two rows: the scalar twin, with and
    /// without the alpha plane, and the average of a row with itself is
    /// the row.
    #[test]
    fn filter_windows_averaged_is_filter_window_averaged_scalar() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0007);
        for count in [1, 2, 7, 8, 9, 31, 240] {
            for row_len in [16, 17, 40, 961] {
                let (row0, row1) = (rng.pixels(row_len), rng.pixels(row_len));
                let windows = windows(&mut rng, count, row_len);
                for opaque in [false, true] {
                    let mut out = vec![[0xA5; 32]; count + 1];
                    filter_windows_averaged(&windows, [&row0, &row1], &mut out, opaque);
                    let n = if opaque { 24 } else { 32 };
                    for (i, w) in windows.get().iter().enumerate() {
                        let want = filter_window_averaged_scalar(w, &row0, &row1);
                        assert_eq!(out[i][..n], want[..n], "{count} {row_len} {i} {opaque}");
                        assert_eq!(out[i][n..], [0xA5; 32][n..], "{count} {row_len} {i}");
                    }
                    assert_eq!(out[count], [0xA5; 32], "written past the windows");
                    // the same row twice
                    filter_windows_averaged(&windows, [&row0, &row0], &mut out, opaque);
                    for (i, w) in windows.get().iter().enumerate() {
                        let want = filter_window_scalar(w, &row0);
                        assert_eq!(out[i][..n], want[..n], "{count} {row_len} {i} twice");
                    }
                }
            }
        }
    }

    /// Opaque rows (the alpha plane 255) under an opaque tint: the stored
    /// texels are what the blend over any pixel makes of them, and the
    /// NEON loop is its scalar twin (the average of the rows at the
    /// weight 128 included).
    #[test]
    fn lerp_tint_store_is_lerp_tint_over_of_opaque_rows() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0006);
        rows(&mut rng, &mut |rng, start, len| {
            let groups = len.div_ceil(8);
            let opaque = |mut h: Vec<[u8; 32]>| {
                for g in &mut h {
                    g[24..].fill(255);
                }
                h
            };
            let (h0, h1) = (opaque(planar(rng, groups)), opaque(planar(rng, groups)));
            let dst: Vec<u32> = rng
                .pixels(start + len)
                .iter()
                .map(|p| p | 0xFF00_0000)
                .collect();
            for wy in [0, 1, 127, 128, 255, rng.next() as u8] {
                let k = rng.next().to_le_bytes();
                for tint in [None, Some([255; 4]), Some([k[0], k[1], k[2], 255])] {
                    let (mut a, mut b, mut c) = (dst.clone(), dst.clone(), dst.clone());
                    lerp_tint_store(&mut a[start..], &h0, &h1, wy, tint);
                    lerp_tint_store_scalar(&mut b[start..], &h0, &h1, wy, tint);
                    lerp_tint_over(&mut c[start..], &h0, &h1, wy, tint);
                    assert_eq!(a, b, "start {start} len {len} wy {wy} {tint:?}");
                    assert_eq!(a, c, "start {start} len {len} wy {wy} {tint:?}: over");
                }
            }
        });
    }

    /// The scalar twin is the interleaved loop's: `lerp_texel` between
    /// the rows, `modulate`, then `over`.
    #[test]
    fn lerp_tint_over_scalar_is_lerp_modulate_over() {
        let mut rng = Rng(0x7AB1_E5ED_0000_0004);
        let (h0, h1) = (planar(&mut rng, 8), planar(&mut rng, 8));
        let texel = |h: &[[u8; 32]], i: usize| {
            let g = &h[i / 8];
            u32::from_le_bytes(std::array::from_fn(|c| g[c * 8 + i % 8]))
        };
        let unpack = |p: u32| [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF, p >> 24];
        for _ in 0..50 {
            let dst: Vec<u32> = rng.pixels(64).iter().map(|p| p | 0xFF00_0000).collect();
            let (wy, k) = (rng.next() as u8, rng.next());
            let mut got = dst.clone();
            lerp_tint_over_scalar(&mut got, &h0, &h1, wy, Some(k.to_le_bytes()));
            for (i, (&d, &g)) in dst.iter().zip(&got).enumerate() {
                let t = super::super::lerp_texel(texel(&h0, i), texel(&h1, i), u32::from(wy));
                let s = super::super::argb(super::super::modulate(unpack(t), unpack(k)));
                let mut want = d;
                super::super::over(&mut want, s);
                assert_eq!(g, want, "pixel {i}");
            }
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
