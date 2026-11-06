//! `SDL_BuildAudioCVT` + `SDL_ConvertAudio` of SDL 2.26
//! (`src/audio/SDL_audiocvt.c`, `SDL_audiotypecvt.c`,
//! `SDL_audio_channel_converters.h`), translated filter by filter (zlib
//! license, see `LICENSES/SDL2.txt`).
//!
//! SDL converts in place in one buffer of `len * len_mult` bytes; here each
//! filter writes a new vector, but the arithmetic, the order of operations,
//! the buffer-size bookkeeping (`len_cvt`, `len_mult`, which bounds the
//! resampler's output) and the resampler's quirks are SDL's, so the output
//! samples are the same.
//!
//! SIMD: SDL picks SSE2 (x86-64) or NEON (ARM) converters at run time.
//! They give the same floats as the scalar code, except `F32 -> S16`, whose
//! 8-sample blocks clamp to [-1, 1] before scaling and then round to
//! nearest (SSE2, `cvtps2dq`) or toward zero (NEON, `vcvtq_s32_f32`); the
//! scalar tail truncates and maps <= -1.0 to -32768. The block/tail split
//! follows SDL's buffer, which is 16-byte aligned as `new Uint8[]`
//! returns it, so all whole 8-sample blocks take the SIMD path. Both
//! behaviors are reproduced per target architecture.
//!
//! Channel conversion: only `N -> 2` (and `2 -> 2`, none) is ported, the
//! only destination ES uses; other destination channel counts return SDL's
//! "Invalid channel combination" error.

// SDL's float literals are kept verbatim.
#![allow(clippy::excessive_precision)]

use super::resampler_filter::{
    RESAMPLER_FILTER, RESAMPLER_FILTER_DIFFERENCE, RESAMPLER_FILTER_SIZE,
    RESAMPLER_SAMPLES_PER_ZERO_CROSSING,
};
use super::{
    AUDIO_F32LSB, AUDIO_F32MSB, AUDIO_MASK_ENDIAN, AUDIO_S8, AUDIO_S16, AUDIO_S16LSB, AUDIO_S16MSB,
    AUDIO_S32, AUDIO_S32LSB, AUDIO_S32MSB, AUDIO_U8, AUDIO_U16, AUDIO_U16LSB, AUDIO_U16MSB,
    AudioFormat, audio_bitsize, audio_is_big_endian, audio_is_float,
};

const DIVBY128: f32 = 0.0078125;
const DIVBY32768: f32 = 0.000030517578125;
const DIVBY8388607: f32 = 0.00000011920930376163766;

/// `SDL_AUDIOCVT_MAX_FILTERS`.
const AUDIOCVT_MAX_FILTERS: usize = 9;

/// One entry of `SDL_AudioCVT::filters`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    /// `SDL_Convert_Byteswap`.
    Byteswap,
    /// `SDL_Convert_*_to_F32` for this (native-endian) source format.
    ToF32(AudioFormat),
    /// `SDL_Convert{Mono,21,Quad,41,51,61,71}ToStereo` from this many
    /// channels.
    ToStereo(u8),
    /// `SDL_ResampleCVT_c<chans>`.
    Resample(u8),
    /// `SDL_Convert_F32_to_*` for this (native-endian) destination format.
    FromF32(AudioFormat),
}

/// `SDL_AudioCVT`.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioCvt {
    /// Set to true if conversion possible.
    pub needed: bool,
    /// Source audio format.
    pub src_format: AudioFormat,
    /// Target audio format.
    pub dst_format: AudioFormat,
    /// Rate conversion increment.
    pub rate_incr: f64,
    /// buffer must be len*len_mult big
    pub len_mult: i32,
    /// Given len, final size is len*len_ratio.
    pub len_ratio: f64,
    filters: Vec<Filter>,
    /// The rates SDL stores in its last two filter slots.
    src_rate: i32,
    dst_rate: i32,
}

/// `SDL_SupportedAudioFormat`.
fn supported_audio_format(fmt: AudioFormat) -> bool {
    matches!(
        fmt,
        AUDIO_U8
            | AUDIO_S8
            | AUDIO_U16LSB
            | AUDIO_S16LSB
            | AUDIO_U16MSB
            | AUDIO_S16MSB
            | AUDIO_S32LSB
            | AUDIO_S32MSB
            | AUDIO_F32LSB
            | AUDIO_F32MSB
    )
}

/// `SDL_SupportedChannelCount`.
fn supported_channel_count(channels: u8) -> bool {
    (1..=8).contains(&channels)
}

/// Byteswap needed for this format on a little-endian CPU.
fn needs_byteswap(fmt: AudioFormat) -> bool {
    audio_is_big_endian(fmt) && audio_bitsize(fmt) > 8
}

impl AudioCvt {
    /// `SDL_AddAudioCVTFilter`.
    fn add_filter(&mut self, filter: Filter) -> Result<(), String> {
        if self.filters.len() >= AUDIOCVT_MAX_FILTERS {
            return Err(format!(
                "Too many filters needed for conversion, exceeded maximum of {AUDIOCVT_MAX_FILTERS}"
            ));
        }
        self.filters.push(filter);
        Ok(())
    }

    /// `SDL_BuildAudioTypeCVTToFloat`.
    fn build_type_to_float(&mut self, src_fmt: AudioFormat) -> Result<bool, String> {
        let mut retval = false; // 0 == no conversion necessary.

        if needs_byteswap(src_fmt) {
            self.add_filter(Filter::Byteswap)?;
            retval = true; // added a converter.
        }

        if !audio_is_float(src_fmt) {
            let src_bitsize = audio_bitsize(src_fmt) as i32;
            let dst_bitsize = 32;
            let fmt = src_fmt & !AUDIO_MASK_ENDIAN;
            if !matches!(fmt, AUDIO_S8 | AUDIO_U8 | AUDIO_S16 | AUDIO_U16 | AUDIO_S32) {
                return Err("No conversion from source format to float available".into());
            }
            self.add_filter(Filter::ToF32(fmt))?;
            if src_bitsize < dst_bitsize {
                let mult = dst_bitsize / src_bitsize;
                self.len_mult *= mult;
                self.len_ratio *= mult as f64;
            } else if src_bitsize > dst_bitsize {
                self.len_ratio /= (src_bitsize / dst_bitsize) as f64;
            }

            retval = true; // added a converter.
        }

        Ok(retval)
    }

    /// `SDL_BuildAudioTypeCVTFromFloat`.
    fn build_type_from_float(&mut self, dst_fmt: AudioFormat) -> Result<bool, String> {
        let mut retval = false; // 0 == no conversion necessary.

        if !audio_is_float(dst_fmt) {
            let dst_bitsize = audio_bitsize(dst_fmt) as i32;
            let src_bitsize = 32;
            let fmt = dst_fmt & !AUDIO_MASK_ENDIAN;
            if !matches!(fmt, AUDIO_S8 | AUDIO_U8 | AUDIO_S16 | AUDIO_U16 | AUDIO_S32) {
                return Err(format!(
                    "No conversion from float to format 0x{dst_fmt:04x} available"
                ));
            }
            self.add_filter(Filter::FromF32(fmt))?;
            if src_bitsize < dst_bitsize {
                let mult = dst_bitsize / src_bitsize;
                self.len_mult *= mult;
                self.len_ratio *= mult as f64;
            } else if src_bitsize > dst_bitsize {
                let div = src_bitsize / dst_bitsize;
                self.len_ratio /= div as f64;
            }
            retval = true; // added a converter.
        }

        if needs_byteswap(dst_fmt) {
            self.add_filter(Filter::Byteswap)?;
            retval = true; // added a converter.
        }

        Ok(retval)
    }

    /// `SDL_BuildAudioResampleCVT`.
    fn build_resample(
        &mut self,
        dst_channels: u8,
        src_rate: i32,
        dst_rate: i32,
    ) -> Result<bool, String> {
        if src_rate == dst_rate {
            return Ok(false); // no conversion necessary.
        }

        if !matches!(dst_channels, 1 | 2 | 4 | 6 | 8) {
            return Err("No conversion available for these rates".into());
        }

        // Update (cvt) with filter details...
        self.add_filter(Filter::Resample(dst_channels))?;

        // !!! FIXME in 2.1: there are ten slots in the filter list, and the
        // theoretical maximum we use is six (seven with NULL terminator).
        // We need to store data for this resampler, because the cvt
        // structure doesn't store the original sample rates, so we steal
        // the ninth and tenth slot. :(
        if self.filters.len() >= AUDIOCVT_MAX_FILTERS - 2 {
            return Err(format!(
                "Too many filters needed for conversion, exceeded maximum of {}",
                AUDIOCVT_MAX_FILTERS - 2
            ));
        }
        self.src_rate = src_rate;
        self.dst_rate = dst_rate;

        if src_rate < dst_rate {
            let mult = dst_rate as f64 / src_rate as f64;
            self.len_mult *= mult.ceil() as i32;
            self.len_ratio *= mult;
        } else {
            self.len_ratio /= src_rate as f64 / dst_rate as f64;
        }

        // !!! FIXME: remove this if we can get the resampler to work
        // in-place again. The buffer is big enough to hold the destination
        // now, but we need it large enough to hold a separate scratch buffer.
        self.len_mult *= 2;

        Ok(true) // added a converter.
    }

    /// The filters added, in order (for tests).
    #[cfg(test)]
    fn filter_count(&self) -> usize {
        self.filters.len()
    }
}

/// `SDL_BuildAudioCVT`: `Ok((cvt, needed))` where `needed` is SDL's return
/// value 1 (conversion set up) or 0 (none necessary); `Err` is SDL's -1
/// with its error text.
pub fn build_audio_cvt(
    src_fmt: AudioFormat,
    mut src_channels: u8,
    src_rate: i32,
    dst_fmt: AudioFormat,
    dst_channels: u8,
    dst_rate: i32,
) -> Result<AudioCvt, String> {
    if !supported_audio_format(src_fmt) {
        return Err("Invalid source format".into());
    }
    if !supported_audio_format(dst_fmt) {
        return Err("Invalid destination format".into());
    }
    if !supported_channel_count(src_channels) {
        return Err("Invalid source channels".into());
    }
    if !supported_channel_count(dst_channels) {
        return Err("Invalid destination channels".into());
    }
    if src_rate <= 0 {
        return Err("Source rate is equal to or less than zero".into());
    }
    if dst_rate <= 0 {
        return Err("Destination rate is equal to or less than zero".into());
    }
    if src_rate >= i32::MAX / RESAMPLER_SAMPLES_PER_ZERO_CROSSING as i32 {
        return Err("Source rate is too high".into());
    }
    if dst_rate >= i32::MAX / RESAMPLER_SAMPLES_PER_ZERO_CROSSING as i32 {
        return Err("Destination rate is too high".into());
    }

    // Start off with no conversion necessary
    let mut cvt = AudioCvt {
        needed: false,
        src_format: src_fmt,
        dst_format: dst_fmt,
        rate_incr: dst_rate as f64 / src_rate as f64,
        len_mult: 1,
        len_ratio: 1.0,
        filters: Vec::new(),
        src_rate: 0,
        dst_rate: 0,
    };

    // Type conversion goes like this now:
    //  - byteswap to CPU native format first if necessary.
    //  - convert to native Float32 if necessary.
    //  - resample and change channel count if necessary.
    //  - convert to final data format.
    //  - byteswap back to foreign format if necessary.

    // see if we can skip float conversion entirely.
    if src_rate == dst_rate && src_channels == dst_channels {
        if src_fmt == dst_fmt {
            return Ok(cvt);
        }

        // just a byteswap needed?
        if (src_fmt & !AUDIO_MASK_ENDIAN) == (dst_fmt & !AUDIO_MASK_ENDIAN) {
            if audio_bitsize(dst_fmt) == 8 {
                return Ok(cvt);
            }
            cvt.add_filter(Filter::Byteswap)?;
            cvt.needed = true;
            return Ok(cvt);
        }
    }

    // Convert data types, if necessary. Updates (cvt).
    cvt.build_type_to_float(src_fmt)?;

    // Channel conversion
    if src_channels != dst_channels {
        if dst_channels != 2 {
            // not ported: ES only converts to stereo
            return Err("Invalid channel combination".into());
        }
        cvt.add_filter(Filter::ToStereo(src_channels))?;

        if src_channels < dst_channels {
            cvt.len_mult = ((cvt.len_mult * dst_channels as i32) + (src_channels as i32 - 1))
                / src_channels as i32;
        }

        cvt.len_ratio = (cvt.len_ratio * dst_channels as f64) / src_channels as f64;
        src_channels = dst_channels;
    }
    let _ = src_channels;

    // Do rate conversion, if necessary. Updates (cvt).
    cvt.build_resample(dst_channels, src_rate, dst_rate)?;

    // Move to final data type.
    cvt.build_type_from_float(dst_fmt)?;

    cvt.needed = !cvt.filters.is_empty();
    Ok(cvt)
}

/// How the `F32 -> integer` 8-sample SIMD blocks round on this target.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SimdBlocks {
    /// No SIMD converter: scalar code everywhere.
    None,
    /// SSE2 `_mm_cvtps_epi32`: round to nearest even.
    Nearest,
    /// NEON `vcvtq_s32_f32`: toward zero.
    TowardZero,
}

const SIMD_BLOCKS: SimdBlocks = if cfg!(target_arch = "x86_64") {
    SimdBlocks::Nearest
} else if cfg!(any(target_arch = "arm", target_arch = "aarch64")) {
    SimdBlocks::TowardZero
} else {
    SimdBlocks::None
};

/// The working buffer between filters: SDL's `cvt->buf` with `len_cvt`.
enum Buf {
    Bytes(Vec<u8>),
    F32(Vec<f32>),
}

impl AudioCvt {
    /// `SDL_ConvertAudio` of `input` (`cvt->len = input.len()`): returns
    /// the converted data (`cvt->buf`, `cvt->len_cvt` bytes).
    pub fn convert(&self, input: &[u8]) -> Vec<u8> {
        let len = input.len() as i64;
        // Return okay if no conversion is necessary
        if self.filters.is_empty() {
            return input.to_vec();
        }

        let mut len_cvt = input.len();
        let mut buf = Buf::Bytes(input.to_vec());
        let mut format = self.src_format;
        for filter in &self.filters {
            // A float source (or a float buffer after a byteswap) enters the
            // float filters as raw bytes.
            if !matches!(filter, Filter::Byteswap | Filter::ToF32(_))
                && let Buf::Bytes(b) = &buf
            {
                let f: Vec<f32> = b[..len_cvt / 4 * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                buf = Buf::F32(f);
            }
            buf = match (*filter, buf) {
                (Filter::Byteswap, Buf::Bytes(mut b)) => {
                    let size = (audio_bitsize(format) / 8) as usize;
                    let n = len_cvt / size;
                    for chunk in b[..n * size].chunks_exact_mut(size) {
                        chunk.reverse();
                    }
                    // flip endian flag for data.
                    format ^= AUDIO_MASK_ENDIAN;
                    Buf::Bytes(b)
                }
                (Filter::ToF32(fmt), Buf::Bytes(b)) => {
                    let (out, new_len) = to_f32(fmt, &b, len_cvt);
                    len_cvt = new_len;
                    format = AUDIO_F32LSB;
                    Buf::F32(out)
                }
                (Filter::ToStereo(chans), Buf::F32(f)) => {
                    let (out, new_len) = to_stereo(chans, &f, len_cvt);
                    len_cvt = new_len;
                    Buf::F32(out)
                }
                (Filter::Resample(chans), Buf::F32(f)) => {
                    let srclen = len_cvt as i64;
                    let dstlen = len * self.len_mult as i64 - srclen;
                    let (out, new_len) = resample_cvt(
                        chans as usize,
                        self.src_rate,
                        self.dst_rate,
                        &f,
                        srclen as i32,
                        dstlen.clamp(0, i32::MAX as i64) as i32,
                    );
                    len_cvt = new_len;
                    Buf::F32(out)
                }
                (Filter::FromF32(fmt), Buf::F32(f)) => {
                    let (out, new_len) = from_f32(fmt, &f, len_cvt);
                    len_cvt = new_len;
                    format = fmt;
                    Buf::Bytes(out)
                }
                // The input of every filter is float except the type
                // converters and byteswaps, as SDL chains them.
                (Filter::Byteswap, Buf::F32(f)) => {
                    let mut b: Vec<u8> = f.iter().flat_map(|v| v.to_le_bytes()).collect();
                    for chunk in b.as_chunks_mut::<4>().0 {
                        chunk.reverse();
                    }
                    format ^= AUDIO_MASK_ENDIAN;
                    Buf::Bytes(b)
                }
                (_, other) => other,
            };
        }

        match buf {
            Buf::Bytes(mut b) => {
                b.truncate(len_cvt);
                b
            }
            Buf::F32(f) => {
                let mut b: Vec<u8> = f.iter().flat_map(|v| v.to_le_bytes()).collect();
                b.truncate(len_cvt);
                b
            }
        }
    }
}

/// `SDL_Convert_{S8,U8,S16,U16,S32}_to_F32`: (floats, new `len_cvt`).
fn to_f32(fmt: AudioFormat, b: &[u8], len_cvt: usize) -> (Vec<f32>, usize) {
    match fmt {
        AUDIO_S8 => (
            b[..len_cvt]
                .iter()
                .map(|&v| (v as i8) as f32 * DIVBY128)
                .collect(),
            len_cvt * 4,
        ),
        AUDIO_U8 => (
            b[..len_cvt]
                .iter()
                .map(|&v| (v as f32 * DIVBY128) - 1.0)
                .collect(),
            len_cvt * 4,
        ),
        AUDIO_S16 => (
            b[..len_cvt / 2 * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 * DIVBY32768)
                .collect(),
            len_cvt * 2,
        ),
        AUDIO_U16 => (
            b[..len_cvt / 2 * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| (u16::from_le_bytes([c[0], c[1]]) as f32 * DIVBY32768) - 1.0)
                .collect(),
            len_cvt * 2,
        ),
        // AUDIO_S32
        _ => (
            b[..len_cvt / 4 * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], c[3]]) >> 8) as f32 * DIVBY8388607)
                .collect(),
            len_cvt,
        ),
    }
}

/// `SDL_Convert_F32_to_{S8,U8,S16,U16,S32}`: (bytes, new `len_cvt`).
fn from_f32(fmt: AudioFormat, f: &[f32], len_cvt: usize) -> (Vec<u8>, usize) {
    let n = len_cvt / 4;
    let src = &f[..n.min(f.len())];
    match fmt {
        AUDIO_S8 => (
            src.iter()
                .map(|&s| {
                    (if s >= 1.0 {
                        127
                    } else if s <= -1.0 {
                        -128
                    } else {
                        (s * 127.0) as i8
                    }) as u8
                })
                .collect(),
            len_cvt / 4,
        ),
        AUDIO_U8 => (
            src.iter()
                .map(|&s| {
                    if s >= 1.0 {
                        255
                    } else if s <= -1.0 {
                        0
                    } else {
                        ((s + 1.0) * 127.0) as u8
                    }
                })
                .collect(),
            len_cvt / 4,
        ),
        AUDIO_S16 => {
            let mut out = Vec::with_capacity(n * 2);
            let blocks = if SIMD_BLOCKS == SimdBlocks::None {
                0
            } else {
                n / 8 * 8
            };
            for (i, &s) in src.iter().enumerate() {
                let v = if i < blocks {
                    f32_to_s16_simd(s)
                } else {
                    f32_to_s16_scalar(s)
                };
                out.extend_from_slice(&v.to_le_bytes());
            }
            (out, len_cvt / 2)
        }
        AUDIO_U16 => (
            src.iter()
                .flat_map(|&s| {
                    let v: u16 = if s >= 1.0 {
                        65535
                    } else if s <= -1.0 {
                        0
                    } else {
                        ((s + 1.0) * 32767.0) as u16
                    };
                    v.to_le_bytes()
                })
                .collect(),
            len_cvt / 2,
        ),
        // AUDIO_S32
        _ => (
            src.iter()
                .flat_map(|&s| {
                    let v: i32 = if s >= 1.0 {
                        2147483647
                    } else if s <= -1.0 {
                        i32::MIN
                    } else {
                        ((s * 8388607.0) as i32) << 8
                    };
                    v.to_le_bytes()
                })
                .collect(),
            len_cvt,
        ),
    }
}

/// Scalar `F32 -> S16` (`SDL_Convert_F32_to_S16_Scalar` and the SIMD
/// converters' unaligned head/tail).
fn f32_to_s16_scalar(sample: f32) -> i16 {
    if sample >= 1.0 {
        32767
    } else if sample <= -1.0 {
        -32768
    } else {
        (sample * 32767.0) as i16
    }
}

/// One lane of the SSE2 / NEON `F32 -> S16` block:
/// `cvt(min(max(-1, x), 1) * 32767)`, then saturating pack.
fn f32_to_s16_simd(x: f32) -> i16 {
    // _mm_max_ps(negone, x) / vmaxq: negone > x ? negone : x
    let m = if -1.0 > x { -1.0 } else { x };
    // _mm_min_ps(m, one): m < one ? m : one
    let c = if m < 1.0 { m } else { 1.0 };
    let v = c * 32767.0;
    let i = match SIMD_BLOCKS {
        SimdBlocks::Nearest => v.round_ties_even() as i32,
        _ => v as i32,
    };
    i.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// The channel converters to stereo: (floats, new `len_cvt`).
fn to_stereo(chans: u8, f: &[f32], len_cvt: usize) -> (Vec<f32>, usize) {
    let c = chans as usize;
    let frames = len_cvt / (4 * c);
    let mut out = Vec::with_capacity(frames * 2);
    for src in f.chunks_exact(c).take(frames) {
        let (l, r) = match chans {
            1 => {
                // SDL_ConvertMonoToStereo
                let src_fc = src[0];
                (src_fc, src_fc)
            }
            3 => {
                // SDL_Convert21ToStereo
                let src_lfe = src[2];
                (
                    (src[0] * 0.800000012) + (src_lfe * 0.200000003),
                    (src[1] * 0.800000012) + (src_lfe * 0.200000003),
                )
            }
            4 => {
                // SDL_ConvertQuadToStereo
                let (src_bl, src_br) = (src[2], src[3]);
                (
                    (src[0] * 0.421000004) + (src_bl * 0.358999997) + (src_br * 0.219999999),
                    (src[1] * 0.421000004) + (src_bl * 0.219999999) + (src_br * 0.358999997),
                )
            }
            5 => {
                // SDL_Convert41ToStereo
                let (src_lfe, src_bl, src_br) = (src[2], src[3], src[4]);
                (
                    (src[0] * 0.374222219)
                        + (src_lfe * 0.111111112)
                        + (src_bl * 0.319111109)
                        + (src_br * 0.195555553),
                    (src[1] * 0.374222219)
                        + (src_lfe * 0.111111112)
                        + (src_bl * 0.195555553)
                        + (src_br * 0.319111109),
                )
            }
            6 => {
                // SDL_Convert51ToStereo
                let (src_fc, src_lfe, src_bl, src_br) = (src[2], src[3], src[4], src[5]);
                (
                    (src[0] * 0.294545442)
                        + (src_fc * 0.208181813)
                        + (src_lfe * 0.090909094)
                        + (src_bl * 0.251818180)
                        + (src_br * 0.154545456),
                    (src[1] * 0.294545442)
                        + (src_fc * 0.208181813)
                        + (src_lfe * 0.090909094)
                        + (src_bl * 0.154545456)
                        + (src_br * 0.251818180),
                )
            }
            7 => {
                // SDL_Convert61ToStereo
                let (src_fc, src_lfe, src_bc, src_sl, src_sr) =
                    (src[2], src[3], src[4], src[5], src[6]);
                (
                    (src[0] * 0.247384623)
                        + (src_fc * 0.174461529)
                        + (src_lfe * 0.076923080)
                        + (src_bc * 0.174461529)
                        + (src_sl * 0.226153851)
                        + (src_sr * 0.100615382),
                    (src[1] * 0.247384623)
                        + (src_fc * 0.174461529)
                        + (src_lfe * 0.076923080)
                        + (src_bc * 0.174461529)
                        + (src_sl * 0.100615382)
                        + (src_sr * 0.226153851),
                )
            }
            _ => {
                // SDL_Convert71ToStereo
                let (src_fc, src_lfe, src_bl, src_br, src_sl, src_sr) =
                    (src[2], src[3], src[4], src[5], src[6], src[7]);
                (
                    (src[0] * 0.211866662)
                        + (src_fc * 0.150266662)
                        + (src_lfe * 0.066666670)
                        + (src_bl * 0.181066677)
                        + (src_br * 0.111066669)
                        + (src_sl * 0.194133341)
                        + (src_sr * 0.085866667),
                    (src[1] * 0.211866662)
                        + (src_fc * 0.150266662)
                        + (src_lfe * 0.066666670)
                        + (src_bl * 0.111066669)
                        + (src_br * 0.181066677)
                        + (src_sl * 0.085866667)
                        + (src_sr * 0.194133341),
                )
            }
        };
        out.push(l);
        out.push(r);
    }
    let new_len = if chans == 1 {
        len_cvt * 2
    } else {
        (len_cvt / c) * 2
    };
    (out, new_len)
}

/// `ResamplerPadding`.
fn resampler_padding(inrate: i32, outrate: i32) -> i32 {
    if inrate == outrate {
        return 0;
    }
    if inrate > outrate {
        return ((RESAMPLER_SAMPLES_PER_ZERO_CROSSING as i32 * inrate) as f32 / outrate as f32)
            .ceil() as i32;
    }
    RESAMPLER_SAMPLES_PER_ZERO_CROSSING as i32
}

/// `SDL_ResampleCVT`: pads with silence on both ends (no streaming state)
/// and resamples into the `dstlen` bytes left in SDL's buffer.
fn resample_cvt(
    chans: usize,
    inrate: i32,
    outrate: i32,
    src: &[f32],
    srclen: i32,
    dstlen: i32,
) -> (Vec<f32>, usize) {
    let mut out = Vec::new();
    let len = resample_audio(chans, inrate, outrate, src, srclen, dstlen, &mut out);
    (out, len as usize)
}

/// `SDL_ResampleAudio` with zero padding (`lpadding` / `rpadding` are the
/// calloc'ed silence of `SDL_ResampleCVT`). Appends the output frames to
/// `outbuf`; returns the output length in bytes.
fn resample_audio(
    chans: usize,
    inrate: i32,
    outrate: i32,
    inbuf: &[f32],
    inbuflen: i32,
    outbuflen: i32,
    outbuf: &mut Vec<f32>,
) -> i32 {
    // Note that this used to be double, but it looks like we can get by
    // with float in most cases at almost twice the speed on Intel
    // processors, and orders of magnitude more on CPUs that need a software
    // fallback for double calculations.
    let finrate = inrate as f32;
    let ratio = outrate as f32 / inrate as f32;
    let _paddinglen = resampler_padding(inrate, outrate);
    let framelen = chans as i32 * 4;
    let inframes = inbuflen / framelen;
    // outbuflen isn't total to write, it's total available.
    let wantedoutframes = ((inbuflen / framelen) as f32 * ratio) as i32;
    let maxoutframes = outbuflen / framelen;
    let outframes = wantedoutframes.min(maxoutframes);
    let mut outtime = 0.0f32;
    let spzc = RESAMPLER_SAMPLES_PER_ZERO_CROSSING as i32;
    let filter_size = RESAMPLER_FILTER_SIZE as i32;

    let filter = |k: i32| RESAMPLER_FILTER.get(k as usize).copied().unwrap_or(0.0);
    let diff = |k: i32| {
        RESAMPLER_FILTER_DIFFERENCE
            .get(k as usize)
            .copied()
            .unwrap_or(0.0)
    };
    // silence padding on both sides
    let sample = |frame: i32, chan: usize| -> f32 {
        if frame < 0 || frame >= inframes {
            0.0
        } else {
            inbuf
                .get(frame as usize * chans + chan)
                .copied()
                .unwrap_or(0.0)
        }
    };

    outbuf.reserve(outframes.max(0) as usize * chans);
    for i in 0..outframes {
        let srcindex = (outtime * inrate as f32) as i32;
        let intime = srcindex as f32 / finrate;
        let innexttime = (srcindex + 1) as f32 / finrate;
        let indeltatime = innexttime - intime;
        let interpolation1 = if indeltatime == 0.0 {
            1.0
        } else {
            1.0 - ((innexttime - outtime) / indeltatime)
        };
        let filterindex1 = (interpolation1 * spzc as f32) as i32;
        let interpolation2 = 1.0 - interpolation1;
        let filterindex2 = (interpolation2 * spzc as f32) as i32;

        for chan in 0..chans {
            let mut outsample = 0.0f32;

            // do this twice to calculate the sample, once for the "left
            // wing" and then same for the right.
            let mut j = 0;
            while filterindex1 + (j * spzc) < filter_size {
                let srcframe = srcindex - j;
                let insample = sample(srcframe, chan);
                let k = filterindex1 + (j * spzc);
                outsample += insample * (filter(k) + (interpolation1 * diff(k)));
                j += 1;
            }

            // Do the right wing!
            let mut j = 0;
            while filterindex2 + (j * spzc) < filter_size {
                let jsamples = j * spzc;
                let srcframe = srcindex + 1 + j;
                let insample = sample(srcframe, chan);
                outsample += insample
                    * (filter(filterindex2 + jsamples)
                        + (interpolation2 * diff(filterindex2 + jsamples)));
                j += 1;
            }

            outbuf.push(outsample);
        }

        // ES-visible SDL quirk: the time of frame i + 1 is i / outrate, so
        // frames 0 and 1 both sample time 0.
        // SDL 2.26.0 computed `outtimeincr * i` with `outtimeincr = 1.0f /
        // outrate`; 2.26.4 (the bundled SDL these results are checked
        // against) divides, which rounds differently.
        outtime = i as f32 / outrate as f32;
    }

    outframes.max(0) * chans as i32 * 4
}

#[cfg(test)]
mod tests {
    use super::super::{AUDIO_S16SYS, AUDIO_U16LSB};
    use super::*;

    fn s16(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
    fn to_i16(b: &[u8]) -> Vec<i16> {
        b.as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn identical_formats_need_no_conversion() {
        let cvt = build_audio_cvt(AUDIO_S16, 2, 44100, AUDIO_S16, 2, 44100).unwrap();
        assert!(!cvt.needed);
        assert_eq!(cvt.len_mult, 1);
        let data = s16(&[1, 2, 3]);
        assert_eq!(cvt.convert(&data), data);
    }

    #[test]
    fn len_mult_bookkeeping_matches_sdl() {
        // U8 mono 22050 -> S16 stereo 44100:
        // to float *4, mono->stereo *2, resample *ceil(2) then *2
        let cvt = build_audio_cvt(AUDIO_U8, 1, 22050, AUDIO_S16, 2, 44100).unwrap();
        assert!(cvt.needed);
        assert_eq!(cvt.filter_count(), 4);
        assert_eq!(cvt.len_mult, 4 * 2 * 2 * 2);
        assert!((cvt.len_ratio - 4.0 * 2.0 * 2.0 / 2.0).abs() < 1e-12);
        assert_eq!(cvt.rate_incr, 2.0);
        // S16 stereo 48000 -> S16 stereo 44100: to float *2, resample *2
        let cvt = build_audio_cvt(AUDIO_S16, 2, 48000, AUDIO_S16, 2, 44100).unwrap();
        assert_eq!(cvt.len_mult, 4);
    }

    #[test]
    fn errors_are_sdl_messages() {
        assert_eq!(
            build_audio_cvt(0x1234, 2, 1, AUDIO_S16, 2, 1).unwrap_err(),
            "Invalid source format"
        );
        assert_eq!(
            build_audio_cvt(AUDIO_S16, 9, 1, AUDIO_S16, 2, 1).unwrap_err(),
            "Invalid source channels"
        );
        assert_eq!(
            build_audio_cvt(AUDIO_S16, 2, 0, AUDIO_S16, 2, 1).unwrap_err(),
            "Source rate is equal to or less than zero"
        );
        assert_eq!(
            build_audio_cvt(AUDIO_S16, 2, i32::MAX / 512, AUDIO_S16, 2, 1).unwrap_err(),
            "Source rate is too high"
        );
    }

    #[test]
    fn u8_mono_to_s16_stereo_same_rate() {
        // U8 -> float: x/128 - 1; float -> S16: (s * 32767) truncated
        let cvt = build_audio_cvt(AUDIO_U8, 1, 44100, AUDIO_S16, 2, 44100).unwrap();
        let out = to_i16(&cvt.convert(&[0, 128, 255]));
        // 0 -> -1.0 -> -32768 (scalar tail: fewer than 8 samples)
        assert_eq!(out, [-32768, -32768, 0, 0, 32511, 32511]);
    }

    #[test]
    fn s16_mono_round_trip_loses_one_lsb_like_sdl() {
        let cvt = build_audio_cvt(AUDIO_S16, 1, 44100, AUDIO_S16, 2, 44100).unwrap();
        let out = to_i16(&cvt.convert(&s16(&[32767, -32768, 1000])));
        assert_eq!(out, [32766, 32766, -32768, -32768, 999, 999]);
    }

    #[test]
    fn simd_blocks_follow_the_target() {
        // 16 mono samples -> 32 stereo floats: 4 full SIMD blocks
        let cvt = build_audio_cvt(AUDIO_S16, 1, 44100, AUDIO_S16, 2, 44100).unwrap();
        let input: Vec<i16> = vec![-32768; 16];
        let out = to_i16(&cvt.convert(&s16(&input)));
        let expected = match SIMD_BLOCKS {
            SimdBlocks::None => -32768,
            // clamp to -1.0 first, then * 32767
            _ => -32767,
        };
        assert!(out.iter().all(|&v| v == expected));
        // 0.5 LSB rounding: 1001 / 32768 * 32767 = 1000.97 -> 1001 (SSE2) / 1000
        let out = to_i16(&cvt.convert(&s16(&[1001; 16])));
        let expected = if SIMD_BLOCKS == SimdBlocks::Nearest {
            1001
        } else {
            1000
        };
        assert!(out.iter().all(|&v| v == expected), "{out:?}");
    }

    #[test]
    fn s32_and_f32_sources() {
        let cvt = build_audio_cvt(AUDIO_S32LSB, 2, 44100, AUDIO_S16, 2, 44100).unwrap();
        let input: Vec<u8> = [0x4000_0000i32, -0x4000_0000]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        // (x >> 8) * 1/8388607 = 0.50000006 -> 16383
        assert_eq!(to_i16(&cvt.convert(&input)), [16383, -16383]);
        let cvt = build_audio_cvt(AUDIO_F32LSB, 2, 44100, AUDIO_S16, 2, 44100).unwrap();
        let input: Vec<u8> = [1.5f32, -0.25]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(to_i16(&cvt.convert(&input)), [32767, -8191]);
    }

    #[test]
    fn byteswap_only() {
        let cvt = build_audio_cvt(AUDIO_S16MSB, 2, 44100, AUDIO_S16SYS, 2, 44100).unwrap();
        assert!(cvt.needed);
        assert_eq!(
            cvt.convert(&[0x12, 0x34, 0xab, 0xcd]),
            [0x34, 0x12, 0xcd, 0xab]
        );
        let cvt = build_audio_cvt(AUDIO_U16LSB, 2, 44100, AUDIO_S16, 2, 44100).unwrap();
        assert_eq!(
            to_i16(&cvt.convert(&s16(&[0x8000u16 as i16, 0]))),
            [0, -32768]
        );
    }

    #[test]
    fn quad_to_stereo_mix() {
        let cvt = build_audio_cvt(AUDIO_F32LSB, 4, 44100, AUDIO_F32LSB, 2, 44100).unwrap();
        let input: Vec<u8> = [0.5f32, 0.0, 0.25, 0.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let out: Vec<f32> = cvt
            .convert(&input)
            .chunks(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(
            out,
            [
                (0.5f32 * 0.421000004) + (0.25 * 0.358999997) + (0.0 * 0.219999999),
                (0.0f32 * 0.421000004) + (0.25 * 0.219999999) + (0.0 * 0.358999997)
            ]
        );
    }

    #[test]
    fn resampler_frame_count_and_time_quirk() {
        // 22050 -> 44100 doubles the frame count
        let cvt = build_audio_cvt(AUDIO_F32LSB, 2, 22050, AUDIO_F32LSB, 2, 44100).unwrap();
        let input: Vec<u8> = (0..200)
            .flat_map(|i| ((i % 7) as f32 / 10.0).to_le_bytes())
            .collect();
        let out = cvt.convert(&input);
        assert_eq!(out.len(), 200 * 2 * 4);
        // frames 0 and 1 are computed for the same time (SDL quirk)
        assert_eq!(out[0..8], out[8..16]);
        // downsampling 48000 -> 44100 keeps (frames * ratio) truncated
        let cvt = build_audio_cvt(AUDIO_F32LSB, 1, 48000, AUDIO_F32LSB, 2, 44100).unwrap();
        let input = vec![0u8; 480 * 4];
        assert_eq!(
            cvt.convert(&input).len(),
            (480.0f32 * (44100.0f32 / 48000.0)) as usize * 8
        );
    }

    #[test]
    fn resampling_a_constant_is_close_to_the_constant() {
        let cvt = build_audio_cvt(AUDIO_S16, 2, 22050, AUDIO_S16, 2, 44100).unwrap();
        let input = s16(&vec![8000; 2000]);
        let out = to_i16(&cvt.convert(&input));
        assert_eq!(out.len(), 4000);
        // away from the zero-padded edges the sinc reproduces DC
        for &v in &out[1000..3000] {
            assert!((v - 8000).abs() <= 80, "{v}");
        }
    }
}
