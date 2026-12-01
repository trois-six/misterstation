//! Board probe M2 of the performance study (S1, streamed motion frames):
//! how fast a frame reaches the write-combined framebuffer page when it is
//! copied after the frame from RAM (today), and when each 192 KB band is
//! copied right after it is written, while it is in the L2 cache, by one
//! and by two threads.
//!
//! Run on the DE10-Nano with the framebuffer at 1920x1080 32 bpp (the
//! menu core loaded, MiSTerStation stopped): it writes test patterns into
//! the visible page of `/dev/fb0` (or the device given as the first
//! argument). Prints the median of 15 runs of each case, in milliseconds
//! for the whole screen, and the MB/s that gives.
//!
//! Built with the renderer's own copy kernel (`copy_pixels`, NEON on the
//! board):
//!
//! ```sh
//! CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
//!   --target armv7-unknown-linux-musleabihf --no-default-features \
//!   --example probe_band_copy
//! ```

use std::time::Instant;

use misterstation::core::renderer::software::copy_pixels;
use misterstation::core::sys::fb;
use misterstation::core::sys::mmap::DeviceMap;

/// The renderer's band: 48 K pixels (`BAND_PIXELS`).
const BAND_PIXELS: usize = 48 * 1024;
const RUNS: usize = 15;

/// A pattern written into a band as the renderer's last layer would be
/// (the band then sits in the L2 cache).
fn draw(band: &mut [u32], seed: u32) {
    for (p, i) in band.iter_mut().zip(0u32..) {
        *p = 0xFF00_0000 | i.wrapping_mul(2_654_435_761) ^ seed;
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Bands of `rows` rows of a `width` x `height` page at `page` (`stride`
/// pixels a row), drawn then copied by `threads` threads taking every
/// other band. Returns (draw and copy, draw alone) in ms.
fn bands(
    page: &mut [u32],
    stride: usize,
    (width, height): (usize, usize),
    rows: usize,
    threads: usize,
) -> (f64, f64) {
    let run = |page: &mut [u32], copy: bool| {
        let start = Instant::now();
        // the page's bands, dealt to the threads in turn
        let mut parts: Vec<Vec<(usize, &mut [u32])>> = (0..threads).map(|_| Vec::new()).collect();
        let mut rest = page;
        let mut y = 0;
        let mut k = 0;
        while y < height {
            let h = rows.min(height - y);
            let take = (h * stride).min(rest.len());
            let (head, tail) = std::mem::take(&mut rest).split_at_mut(take);
            parts[k % threads].push((h, head));
            rest = tail;
            y += h;
            k += 1;
        }
        std::thread::scope(|s| {
            for part in parts {
                s.spawn(move || {
                    let mut buf = vec![0u32; rows * width];
                    for (n, (h, dst)) in (0u32..).zip(part) {
                        let band = &mut buf[..h * width];
                        draw(band, n);
                        if copy {
                            for r in 0..h {
                                copy_pixels(
                                    &mut dst[r * stride..r * stride + width],
                                    &band[r * width..(r + 1) * width],
                                );
                            }
                        }
                    }
                });
            }
        });
        start.elapsed().as_secs_f64() * 1000.0
    };
    let both = median((0..RUNS).map(|_| run(page, true)).collect());
    let alone = median((0..RUNS).map(|_| run(page, false)).collect());
    (both, alone)
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/dev/fb0".to_owned());
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let var = fb::get_var_screeninfo(&file).expect("FBIOGET_VSCREENINFO");
    let fix = fb::get_fix_screeninfo(&file).expect("FBIOGET_FSCREENINFO");
    assert_eq!(var.bits_per_pixel, 32, "a 32 bpp framebuffer is needed");
    let (width, height) = (var.xres as usize, var.yres as usize);
    let stride = fix.line_length as usize / 4;
    let origin = var.yoffset as usize * fix.line_length as usize + var.xoffset as usize * 4;
    let len = origin + fix.line_length as usize * height;
    println!("{path}: {width}x{height}, {stride} pixels a row (write-combined mapping)");
    if (width, height) != (1920, 1080) {
        println!("note: the study's figures are for 1920x1080");
    }
    let mut map = DeviceMap::map(&file, len, 0, true).expect("mmap");
    let bytes = &mut map.as_mut_slice()[origin..len];
    let page: &mut [u32] = bytemuck::cast_slice_mut(bytes);
    let mb = f64::from(var.xres) * f64::from(var.yres) * 4.0 / 1e6;
    let report =
        |name: &str, ms: f64| println!("{name:<44} {ms:7.2} ms  {:6.0} MB/s", mb / ms * 1000.0);

    // today: the whole frame drawn into RAM (larger than the L2 cache),
    // then copied row by row by the main thread
    let mut frame = vec![0u32; width * height];
    let mut copies = Vec::new();
    for n in (0u32..).take(RUNS) {
        draw(&mut frame, n);
        let start = Instant::now();
        for y in 0..height {
            copy_pixels(
                &mut page[y * stride..y * stride + width],
                &frame[y * width..(y + 1) * width],
            );
        }
        copies.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    report("frame from RAM, 1 thread (today)", median(copies));

    // the same copy from RAM shared by two threads
    let mut copies = Vec::new();
    for n in (0u32..).take(RUNS) {
        draw(&mut frame, n);
        let start = Instant::now();
        let half = height / 2;
        let (top, bottom) = page.split_at_mut(half * stride);
        let (ftop, fbottom) = frame.split_at(half * width);
        std::thread::scope(|s| {
            for (dst, src, rows) in [(top, ftop, half), (bottom, fbottom, height - half)] {
                s.spawn(move || {
                    for y in 0..rows {
                        copy_pixels(
                            &mut dst[y * stride..y * stride + width],
                            &src[y * width..(y + 1) * width],
                        );
                    }
                });
            }
        });
        copies.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    report("frame from RAM, 2 threads", median(copies));

    // S1: each band copied after it is drawn, from the L2 cache
    let rows = BAND_PIXELS / width.max(1);
    for threads in [1, 2] {
        let (both, alone) = bands(page, stride, (width, height), rows, threads);
        report(
            &format!("bands of {rows} rows from L2, {threads} thread(s): copy"),
            both - alone,
        );
        println!(
            "{:<44} {both:7.2} ms drawn and copied, {alone:.2} drawn alone",
            ""
        );
    }
}
