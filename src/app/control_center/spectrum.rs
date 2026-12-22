//! The levels of the music being heard, in five bands: the control
//! center's equaliser bars (the behavior of Batocera's `CcSpectrum`).
//!
//! Batocera records the sound server's output through libpulse; here its
//! own recorder does (`parec`, of the same package as the `pactl` its
//! scripts use), so nothing is linked. It runs, with the thread reading
//! it, only while [`Spectrum::start`]ed: a player is on screen and
//! playing. Without it there are no levels, and the bars dance by
//! themselves, as Batocera's do.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

pub const BANDS: usize = 5;

const RATE: usize = 16_000;
const FFT: usize = 512;
/// The limits of the bands in Hz: about an octave and a half each, so
/// that the falling highs of music still show.
const EDGES: [usize; BANDS + 1] = [40, 150, 400, 1000, 2500, 6000];
/// Quieter than this, no level.
const SILENCE: f32 = 0.01;
/// How fast a band's average follows it.
const AVERAGE_RATE: f32 = 0.03;
/// The decibels around its average a band moves in.
const SWING_DB: f32 = 8.0;

const RECORDER: &str = "parec";
const RECORDER_ARGS: [&str; 7] = [
    "--raw",
    "--format=float32le",
    "--rate=16000",
    "--channels=1",
    "--latency-msec=16",
    "--client-name=MiSTerStation control center",
    "--device=@DEFAULT_MONITOR@",
];

type Levels = [f32; BANDS];

/// The analysis of the newest [`FFT`] samples, half a window at a time.
struct Analyser {
    window: [f32; FFT],
    twiddles: [(f32, f32); FFT / 2],
    /// The last samples, and how many are there.
    samples: [f32; FFT],
    filled: usize,
    average: Option<Levels>,
}

impl Analyser {
    fn new() -> Self {
        use std::f32::consts::TAU;
        #[allow(clippy::cast_precision_loss)] // (small indices)
        Self {
            window: std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f32 / (FFT - 1) as f32).cos()),
            twiddles: std::array::from_fn(|k| {
                let (sin, cos) = (-TAU * k as f32 / FFT as f32).sin_cos();
                (cos, sin)
            }),
            samples: [0.0; FFT],
            filled: 0,
            average: None,
        }
    }

    /// Takes one sample; the levels each time half a window came.
    fn push(&mut self, sample: f32) -> Option<Levels> {
        self.samples[self.filled] = if sample.is_finite() { sample } else { 0.0 };
        self.filled += 1;
        if self.filled < FFT {
            return None;
        }
        let levels = self.levels();
        self.samples.copy_within(FFT / 2.., 0);
        self.filled = FFT / 2;
        Some(levels)
    }

    /// The power of each frequency of the window (a radix-2 FFT).
    fn power(&self) -> [f32; FFT / 2] {
        let bits = FFT.trailing_zeros();
        let mut f: [(f32, f32); FFT] = std::array::from_fn(|i| {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            (self.samples[j] * self.window[j], 0.0)
        });
        let mut half = 1;
        while half < FFT {
            let step = FFT / (2 * half);
            for block in f.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let w = self.twiddles[k * step];
                    let v = (b.0 * w.0 - b.1 * w.1, b.0 * w.1 + b.1 * w.0);
                    let u = *a;
                    *a = (u.0 + v.0, u.1 + v.1);
                    *b = (u.0 - v.0, u.1 - v.1);
                }
            }
            half *= 2;
        }
        std::array::from_fn(|i| f[i].0 * f[i].0 + f[i].1 * f[i].1)
    }

    /// Mastered music barely changes in loudness: each band is shown
    /// against its own recent average.
    fn levels(&mut self) -> Levels {
        let power = self.power();
        let energy: Levels = std::array::from_fn(|b| {
            let low = EDGES[b] * FFT / RATE;
            let high = (EDGES[b + 1] * FFT / RATE).max(low + 1);
            power[low..high].iter().sum()
        });
        let silent = energy.iter().all(|e| e.sqrt() < SILENCE);
        let decibels = energy.map(|e| 10.0 * e.max(1e-12).log10());
        let average = self.average.get_or_insert(decibels);
        std::array::from_fn(|b| {
            average[b] += (decibels[b] - average[b]) * AVERAGE_RATE;
            if silent {
                0.0
            } else {
                (0.5 + (decibels[b] - average[b]) / SWING_DB).clamp(0.0, 1.0)
            }
        })
    }
}

/// Reads the recorder's samples until it ends.
fn listen(mut recorder: impl Read, levels: &Mutex<Option<Levels>>) {
    let mut analyser = Box::new(Analyser::new());
    let mut buffer = [0_u8; 1024];
    let mut kept = 0;
    while let Ok(n) = recorder.read(&mut buffer[kept..]) {
        if n == 0 {
            break;
        }
        let end = kept + n;
        let whole = end - end % 4;
        for sample in buffer[..whole].as_chunks().0 {
            if let Some(new) = analyser.push(f32::from_le_bytes(*sample)) {
                *levels.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
            }
        }
        buffer.copy_within(whole..end, 0);
        kept = end - whole;
    }
}

/// What is heard, shared with the thread reading the recorder.
type Heard = Arc<Mutex<Option<Levels>>>;

/// See the [module](self).
#[derive(Default)]
pub struct Spectrum {
    /// The recorder and what is heard, while started.
    running: Option<(Option<Child>, Heard)>,
}

impl Drop for Spectrum {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Spectrum {
    /// Starts recording, once until [`stop`](Self::stop) (a recorder that
    /// cannot run is not tried again before).
    pub fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        let levels = Arc::new(Mutex::new(None));
        let mut command = Command::new(RECORDER);
        command
            .args(RECORDER_ARGS)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // (never the machine's sound in the tests)
        let spawned = if cfg!(test) {
            Err(std::io::ErrorKind::NotFound.into())
        } else {
            command.spawn()
        };
        let child = match spawned {
            Ok(mut child) => {
                if let Some(pipe) = child.stdout.take() {
                    let levels = levels.clone();
                    let thread = std::thread::Builder::new().name("cc-spectrum".to_owned());
                    if let Err(e) = thread.spawn(move || listen(pipe, &levels)) {
                        log::warn!("ControlCenter: no thread for {RECORDER}: {e}");
                    }
                }
                Some(child)
            }
            Err(e) => {
                log::info!("ControlCenter: {RECORDER}: {e}");
                None
            }
        };
        self.running = Some((child, levels));
    }

    /// Stops recording; the thread ends with the recorder.
    pub fn stop(&mut self) {
        if let Some((Some(mut child), _)) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The levels, 0 to 1, once something was recorded.
    #[must_use]
    pub fn levels(&self) -> Option<Levels> {
        let (_, levels) = self.running.as_ref()?;
        *levels.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::cast_precision_loss)]
    fn tone(hz: f32, samples: usize, volume: f32) -> Vec<f32> {
        let step = std::f32::consts::TAU * hz / RATE as f32;
        (0..samples)
            .map(|i| volume * (step * i as f32).sin())
            .collect()
    }

    fn run(analyser: &mut Analyser, samples: &[f32]) -> Vec<Levels> {
        samples.iter().filter_map(|&s| analyser.push(s)).collect()
    }

    #[test]
    fn a_tone_is_in_its_frequency() {
        let mut analyser = Analyser::new();
        run(&mut analyser, &tone(1000.0, FFT, 0.5));
        // (the window is kept until the next half)
        analyser.samples = tone(1000.0, FFT, 0.5).try_into().unwrap();
        let power = analyser.power();
        let loudest = (0..FFT / 2).max_by(|&a, &b| power[a].total_cmp(&power[b]));
        assert_eq!(loudest, Some(1000 * FFT / RATE));
    }

    #[test]
    fn levels_come_every_half_window() {
        let mut analyser = Analyser::new();
        assert_eq!(run(&mut analyser, &[0.0; FFT - 1]).len(), 0);
        assert_eq!(run(&mut analyser, &[0.0; 1]).len(), 1);
        assert_eq!(run(&mut analyser, &[0.0; FFT]).len(), 2);
    }

    #[test]
    fn a_band_moves_around_its_average() {
        let mut analyser = Analyser::new();
        let steady = run(&mut analyser, &tone(700.0, FFT * 40, 0.1));
        let resting = steady.last().unwrap()[2];
        assert!((resting - 0.5).abs() < 0.1, "{resting}");
        let louder = run(&mut analyser, &tone(700.0, FFT, 0.4));
        assert!(louder.last().unwrap()[2] > 0.9);
        let silence = run(&mut analyser, &[0.0; FFT * 2]);
        assert_eq!(*silence.last().unwrap(), [0.0; BANDS]);
    }

    #[test]
    fn samples_cut_by_a_read_are_joined() {
        struct Bits(Vec<u8>);
        impl Read for Bits {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(buf.len()).min(7);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0.drain(..n);
                Ok(n)
            }
        }
        let bytes = |s: &[f32]| s.iter().flat_map(|s| s.to_le_bytes()).collect();
        let samples = tone(300.0, FFT * 3, 0.3);
        let levels = Mutex::new(None);
        listen(Bits(bytes(&samples)), &levels);
        let direct = run(&mut Analyser::new(), &samples);
        assert_eq!(levels.into_inner().unwrap(), direct.last().copied());
    }

    #[test]
    fn without_a_recorder_there_are_no_levels() {
        let mut spectrum = Spectrum::default();
        assert_eq!(spectrum.levels(), None);
        spectrum.start();
        assert_eq!(spectrum.levels(), None);
        spectrum.stop();
        assert!(spectrum.running.is_none());
    }
}
