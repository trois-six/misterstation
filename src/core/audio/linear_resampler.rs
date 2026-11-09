//! The linear resampler of the music streams and of the threaded output
//! devices (`threaded`), out of `threaded` because the music needs it in
//! SDL builds too.

/// Stateful linear-interpolation resampler for interleaved stereo S16
/// (device-side rate adaptation and music streams; sounds themselves are
/// converted with SDL's resampler, see `cvt`).
pub(crate) struct LinearResampler {
    /// Input frames per output frame, 32.32 fixed point.
    step: u64,
    /// Position in the virtual sequence `[prev, input...]`, 32.32.
    pos: u64,
    prev: [i16; 2],
    out: Vec<i16>,
}

impl LinearResampler {
    pub(crate) fn new(in_rate: u32, out_rate: u32, max_in_frames: usize) -> Self {
        let step = ((in_rate as u64) << 32) / out_rate.max(1) as u64;
        let cap = max_in_frames * out_rate as usize / in_rate.max(1) as usize + 4;
        Self {
            step: step.max(1),
            pos: 1 << 32,
            prev: [0, 0],
            out: Vec::with_capacity(cap * 2),
        }
    }

    /// Resamples `input` (interleaved stereo); the result stays valid until
    /// the next call.
    pub(crate) fn process(&mut self, input: &[i16]) -> &[i16] {
        self.out.clear();
        let n = (input.len() / 2) as u64;
        if n == 0 {
            return &self.out;
        }
        let frame = |i: u64, c: usize| -> i32 {
            if i == 0 {
                self.prev[c] as i32
            } else {
                input[(i as usize - 1) * 2 + c] as i32
            }
        };
        while (self.pos >> 32) < n {
            let idx = self.pos >> 32;
            let frac = (self.pos & 0xFFFF_FFFF) as i64;
            for c in 0..2 {
                let a = frame(idx, c) as i64;
                let b = frame(idx + 1, c) as i64;
                self.out.push((a + (((b - a) * frac) >> 32)) as i16);
            }
            self.pos += self.step;
        }
        self.pos -= n << 32;
        self.prev = [input[input.len() - 2], input[input.len() - 1]];
        &self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_resampler_is_continuous_across_chunks() {
        let mut r = LinearResampler::new(1, 2, 4);
        let a: Vec<i16> = r.process(&[100, -100, 200, -200]).to_vec();
        // virtual [prev 0, 100, 200]: starts at 100, halfway points
        assert_eq!(a, [100, -100, 150, -150]);
        let b: Vec<i16> = r.process(&[400, -400]).to_vec();
        assert_eq!(b, [200, -200, 300, -300]);
    }

    #[test]
    fn linear_resampler_output_length_tracks_the_ratio() {
        let mut r = LinearResampler::new(44100, 48000, 4096);
        let input = vec![0i16; 4096 * 2];
        let mut total = 0;
        for _ in 0..100 {
            total += r.process(&input).len() / 2;
        }
        let expected = 409600.0 * 48000.0 / 44100.0;
        assert!((total as f64 - expected).abs() < 2.0, "{total}");
    }
}
