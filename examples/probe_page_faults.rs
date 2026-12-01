//! Board probe M4 of the performance study (S4, no first-touch page faults
//! in a motion): what a fresh 8.3 MB buffer (a 1920x1080 frame, the layer
//! cache's size) costs the thread that first writes it, made the ways the
//! renderer can make it:
//!
//! * `vec![0; n]` (the C library's `calloc`: zig's musl writes the block
//!   again) then written whole, as the layer cache's first save did;
//! * an anonymous mapping (`AnonMap`, zeroed by the kernel) written whole:
//!   the page faults alone;
//! * an anonymous mapping populated ahead (`MADV_POPULATE_WRITE`, the
//!   time it takes the thread that populates it), then written whole;
//! * a block written before (reused from the pool).
//!
//! Prints the median of 9 runs of each case in milliseconds, and the minor
//! page faults the writing thread took. Touches no device; run it on the
//! DE10-Nano with MiSTerStation stopped or idle:
//!
//! ```sh
//! CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
//!   --target armv7-unknown-linux-musleabihf --no-default-features \
//!   --example probe_page_faults
//! ```

use std::time::Instant;

use misterstation::core::sys::mmap::AnonMap;

const PIXELS: usize = 1920 * 1080;
const RUNS: usize = 9;

/// Writes every pixel (as a frame-sized repaint or a save into the layer
/// cache does).
fn write_all(px: &mut [u32], seed: u32) {
    for (p, i) in px.iter_mut().zip(0u32..) {
        *p = i ^ seed;
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Runs `f` (which returns its own times in ms and its faults) `RUNS`
/// times and prints the medians.
fn case(name: &str, mut f: impl FnMut(u32) -> (f64, f64, i64)) {
    let (mut ahead, mut writing, mut faults) = (Vec::new(), Vec::new(), Vec::new());
    for seed in (0u32..).take(RUNS) {
        let (ahead_ms, writing_ms, writing_faults) = f(seed);
        ahead.push(ahead_ms);
        writing.push(writing_ms);
        #[allow(
            clippy::cast_precision_loss,
            reason = "the page faults of one buffer: about 2,000, far below 2^52"
        )]
        faults.push(writing_faults as f64);
    }
    println!(
        "{name:<40} {:7.2} ms ahead  {:7.2} ms writing  {:6.0} faults writing",
        median(ahead),
        median(writing),
        median(faults)
    );
}

/// The time `f` takes in ms, and the minor faults during it.
/// The minor page faults of the process so far: `minflt`, the tenth field
/// of `/proc/self/stat` (the eighth after the command's closing
/// parenthesis).
fn minor_page_faults() -> i64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(7))
        .and_then(|f| f.parse().ok())
        .unwrap_or(0)
}

fn timed(f: impl FnOnce()) -> (f64, i64) {
    let faults = minor_page_faults();
    let start = Instant::now();
    f();
    (
        start.elapsed().as_secs_f64() * 1000.0,
        minor_page_faults() - faults,
    )
}

fn main() {
    println!("{} MB buffers, {RUNS} runs each", PIXELS * 4 / 1_000_000);
    case("calloc (vec![0; n]), then written", |seed| {
        let (ms, faults) = timed(|| {
            let mut v = vec![0u32; PIXELS];
            write_all(&mut v, seed);
            std::hint::black_box(&v);
        });
        (0.0, ms, faults)
    });
    case("anonymous mapping, written", |seed| {
        let (ms, faults) = timed(|| {
            let mut map = AnonMap::new(PIXELS * 4).expect("mmap");
            write_all(bytemuck::cast_slice_mut(map.as_mut_slice()), seed);
            std::hint::black_box(&map);
        });
        (0.0, ms, faults)
    });
    case("anonymous mapping populated, written", |seed| {
        let mut map = AnonMap::new(PIXELS * 4).expect("mmap");
        let (ahead, _) = timed(|| {
            if let Err(e) = map.populate() {
                println!("MADV_POPULATE_WRITE: {e} (kernel older than 5.14?)");
            }
        });
        let (ms, faults) = timed(|| write_all(bytemuck::cast_slice_mut(map.as_mut_slice()), seed));
        (ahead, ms, faults)
    });
    case("populated on another thread, written", |seed| {
        let (ahead, map) = std::thread::spawn(|| {
            let map = AnonMap::new(PIXELS * 4).expect("mmap");
            let start = Instant::now();
            let _ = map.populate();
            (start.elapsed().as_secs_f64() * 1000.0, map)
        })
        .join()
        .expect("populating thread");
        let mut map = map;
        let (ms, faults) = timed(|| write_all(bytemuck::cast_slice_mut(map.as_mut_slice()), seed));
        (ahead, ms, faults)
    });
    let mut reused = AnonMap::new(PIXELS * 4).expect("mmap");
    write_all(bytemuck::cast_slice_mut(reused.as_mut_slice()), 0);
    case("a block written before (reused)", |seed| {
        let (ms, faults) =
            timed(|| write_all(bytemuck::cast_slice_mut(reused.as_mut_slice()), seed));
        (0.0, ms, faults)
    });
    case("munmap of a written mapping", |seed| {
        let mut map = AnonMap::new(PIXELS * 4).expect("mmap");
        write_all(bytemuck::cast_slice_mut(map.as_mut_slice()), seed);
        let (ms, _) = timed(|| drop(map));
        (0.0, ms, 0)
    });
}
