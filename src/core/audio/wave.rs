//! `SDL_LoadWAV` of SDL 2.26 (`src/audio/SDL_wave.c`, `SDL_wave.h`),
//! translated function by function (zlib license, see `LICENSES/SDL2.txt`).
//!
//! Supported like SDL: PCM 8/16/24/32-bit (24-bit is widened to 32), IEEE
//! float 32-bit, A-law, mu-law, MS ADPCM and IMA ADPCM (4-bit), plain or
//! `WAVE_FORMAT_EXTENSIBLE` headers, and SDL's `SDL_WAVE_RIFF_CHUNK_SIZE`,
//! `SDL_WAVE_TRUNCATION`, `SDL_WAVE_FACT_CHUNK` hints and
//! `SDL_WAVE_CHUNK_LIMIT` variable (read from the environment, as
//! `SDL_GetHint` does when no hint was set programmatically). Error texts
//! are SDL's (`SDL_GetError()`).
//!
//! Differences that cannot change a successful result:
//! * the data chunk buffer grows with what can actually be read instead of
//!   being allocated at the declared chunk length up front (a corrupt
//!   length no longer fails with "Out of memory");
//! * where SDL reads uninitialized or out-of-bounds memory on corrupt files
//!   (MS ADPCM coefficient index equal to the count, IMA ADPCM sub-blocks
//!   running past the block, 24-bit data shorter than its frame count), the
//!   missing bytes read as 0, and the header write past the output buffer
//!   of a one-frame MS ADPCM tail is dropped.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use super::{
    AUDIO_F32LSB, AUDIO_S16LSB, AUDIO_S16SYS, AUDIO_S32LSB, AUDIO_U8, AudioSpec,
    silence_value_for_format,
};

/// "RIFF"
const RIFF: u32 = 0x4646_4952;
/// "WAVE"
const WAVE: u32 = 0x4556_4157;
/// "fact"
const FACT: u32 = 0x7463_6166;
/// "fmt "
const FMT: u32 = 0x2074_6D66;
/// "data"
const DATA: u32 = 0x6174_6164;

const UNKNOWN_CODE: u16 = 0x0000;
const PCM_CODE: u16 = 0x0001;
const MS_ADPCM_CODE: u16 = 0x0002;
const IEEE_FLOAT_CODE: u16 = 0x0003;
const ALAW_CODE: u16 = 0x0006;
const MULAW_CODE: u16 = 0x0007;
const IMA_ADPCM_CODE: u16 = 0x0011;
const MPEG_CODE: u16 = 0x0050;
const MPEGLAYER3_CODE: u16 = 0x0055;
const EXTENSIBLE_CODE: u16 = 0xFFFE;

type WaveResult<T> = Result<T, String>;

/// Stores the WAVE format information.
#[derive(Debug, Clone, Default)]
struct WaveFormat {
    /// Raw value of the first field in the fmt chunk data.
    formattag: u16,
    /// Actual encoding, possibly from the extensible header.
    encoding: u16,
    /// Number of channels.
    channels: u16,
    /// Sampling rate in Hz.
    frequency: u32,
    /// Average bytes per second.
    #[allow(dead_code)]
    byterate: u32,
    /// Bytes per block.
    blockalign: u16,
    /// Currently supported are 8, 16, 24, 32, and 4 for ADPCM.
    bitspersample: u16,
    /// Extra information size. Number of extra bytes starting at byte 18 in
    /// the fmt chunk data. This is at least 22 for the extensible header.
    extsize: u16,
    /// Extensible WAVE header fields
    validsamplebits: u16,
    /// For compressed formats. Can be zero. Actually 16 bits in the header.
    samplesperblock: u32,
    #[allow(dead_code)]
    channelmask: u32,
    /// A format GUID.
    subformat: [u8; 16],
}

/// Stores information on the fact chunk.
#[derive(Debug, Clone, Copy, Default)]
struct WaveFact {
    /// -1 invalid, 0 not present, 1 present and valid, 2 samplelength is
    /// going to be used as the number of sample frames.
    status: i32,
    /// Raw sample length value from the fact chunk.
    samplelength: u32,
}

/// Generic struct for the chunks in the WAVE file.
#[derive(Debug, Clone, Default)]
struct WaveChunk {
    /// FOURCC of the chunk.
    fourcc: u32,
    /// Size of the chunk data.
    length: u32,
    /// Position of the data in the stream.
    position: i64,
    /// When allocated, the chunk data; its length is what could be read
    /// from the stream (`size` in SDL), which can be smaller than `length`.
    data: Vec<u8>,
}

impl WaveChunk {
    fn size(&self) -> usize {
        self.data.len()
    }

    /// A copy of the header fields only (SDL copies the struct while its
    /// data pointer is NULL).
    fn header(&self) -> Self {
        Self {
            fourcc: self.fourcc,
            length: self.length,
            position: self.position,
            data: Vec::new(),
        }
    }
}

/// Controls how the size of the RIFF chunk affects the loading of a WAVE
/// file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaveRiffSizeHint {
    NoHint,
    Force,
    IgnoreZero,
    Ignore,
    Maximum,
}

/// Controls how a truncated WAVE file is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaveTruncationHint {
    NoHint,
    VeryStrict,
    Strict,
    DropFrame,
    DropBlock,
}

/// Controls how the fact chunk affects the loading of a WAVE file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaveFactChunkHint {
    NoHint,
    Truncate,
    Strict,
    IgnoreZero,
    Ignore,
}

/// Decoder data from initialization (`MS_ADPCM_CoeffData`).
#[derive(Debug, Clone, Default)]
struct MsAdpcmCoeffData {
    coeffcount: u16,
    coeff: Vec<i16>,
}

struct WaveFile {
    chunk: WaveChunk,
    format: WaveFormat,
    fact: WaveFact,
    /// Number of sample frames that will be decoded.
    sampleframes: i64,
    /// Some decoders require extra data for a state.
    decoderdata: MsAdpcmCoeffData,
    riffhint: WaveRiffSizeHint,
    trunchint: WaveTruncationHint,
    facthint: WaveFactChunkHint,
}

/// A decoded WAVE file: `SDL_LoadWAV`'s spec and audio buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wav {
    pub spec: AudioSpec,
    /// `audio_buf` / `audio_len`.
    pub data: Vec<u8>,
}

/// `SafeMult`: multiplies, failing on overflow (`size_t` arithmetic).
fn safe_mult(f1: usize, f2: usize) -> Option<usize> {
    f1.checked_mul(f2)
}

fn out_of_memory() -> String {
    "Out of memory".to_string()
}

fn wave_adjust_to_fact_value(file: &WaveFile, sampleframes: i64) -> WaveResult<i64> {
    if file.fact.status == 2 {
        if file.facthint == WaveFactChunkHint::Strict
            && sampleframes < file.fact.samplelength as i64
        {
            return Err("Invalid number of sample frames in WAVE fact chunk (too many)".into());
        } else if sampleframes > file.fact.samplelength as i64 {
            return Ok(file.fact.samplelength as i64);
        }
    }
    Ok(sampleframes)
}

fn ms_adpcm_calculate_sample_frames(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;
    let blockheadersize = format.channels as usize * 7;
    let availableblocks = datalength / format.blockalign as usize;
    let blockframebitsize = format.bitspersample as usize * format.channels as usize;
    let trailingdata = datalength % format.blockalign as usize;

    if matches!(
        file.trunchint,
        WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
    ) {
        // The size of the data chunk must be a multiple of the block size.
        if datalength < blockheadersize || trailingdata > 0 {
            return Err("Truncated MS ADPCM block".into());
        }
    }

    // Calculate number of sample frames that will be decoded.
    let mut sampleframes = availableblocks as i64 * format.samplesperblock as i64;
    if trailingdata > 0 {
        // The last block is truncated. Check if we can get any samples out of it.
        if file.trunchint == WaveTruncationHint::DropFrame {
            // Drop incomplete sample frame.
            if trailingdata >= blockheadersize {
                let mut trailingsamples =
                    2 + (trailingdata - blockheadersize) * 8 / blockframebitsize;
                if trailingsamples > format.samplesperblock as usize {
                    trailingsamples = format.samplesperblock as usize;
                }
                sampleframes += trailingsamples as i64;
            }
        }
    }

    file.sampleframes = wave_adjust_to_fact_value(file, sampleframes)?;
    Ok(())
}

fn ms_adpcm_init(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;
    let chunk = &file.chunk;
    let blockheadersize = format.channels as usize * 7;
    let blockdatasize = (format.blockalign as usize).wrapping_sub(blockheadersize);
    let blockframebitsize = format.bitspersample as usize * format.channels as usize;
    let blockdatasamples = (blockdatasize.wrapping_mul(8)) / blockframebitsize.max(1);
    const PRESETCOEFFS: [i16; 14] = [
        256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232,
    ];

    // Sanity checks.

    // While it's clear how IMA ADPCM handles more than two channels, the
    // nibble order of MS ADPCM makes it awkward. The Standards Update does
    // not talk about supporting more than stereo anyway.
    if format.channels > 2 {
        return Err("Invalid number of channels".into());
    }

    if format.bitspersample != 4 {
        return Err(format!(
            "Invalid MS ADPCM bits per sample of {}",
            format.bitspersample
        ));
    }

    // The block size must be big enough to contain the block header.
    if (format.blockalign as usize) < blockheadersize {
        return Err("Invalid MS ADPCM block size (nBlockAlign)".into());
    }

    if format.formattag == EXTENSIBLE_CODE {
        // Does have a GUID (like all format tags), but there's no
        // specification for how the data is packed into the extensible
        // header. Making assumptions here could lead to new formats nobody
        // wants to support.
        return Err("MS ADPCM with the extensible header is not supported".into());
    }

    // There are wSamplesPerBlock, wNumCoef, and at least 7 coefficient pairs
    // in the extended part of the header.
    if chunk.size() < 22 {
        return Err("Could not read MS ADPCM format header".into());
    }

    let mut samplesperblock = chunk.data[18] as u32 | ((chunk.data[19] as u32) << 8);
    // Number of coefficient pairs. A pair has two 16-bit integers.
    let mut coeffcount = chunk.data[20] as usize | ((chunk.data[21] as usize) << 8);
    // bPredictor, the integer offset into the coefficients array, is only 8
    // bits. It can only address the first 256 coefficients. Let's limit the
    // count number here.
    if coeffcount > 256 {
        coeffcount = 256;
    }

    if chunk.size() < 22 + coeffcount * 4 {
        return Err("Could not read custom coefficients in MS ADPCM format header".into());
    } else if (format.extsize as usize) < 4 + coeffcount * 4 {
        return Err("Invalid MS ADPCM format header (too small)".into());
    } else if coeffcount < 7 {
        return Err("Missing required coefficients in MS ADPCM format header".into());
    }

    let mut coeff = Vec::with_capacity(coeffcount * 2);
    // Copy the 16-bit pairs.
    #[allow(clippy::needless_range_loop)]
    for i in 0..coeffcount * 2 {
        let mut c = chunk.data[22 + i * 2] as i32 | ((chunk.data[23 + i * 2] as i32) << 8);
        if c >= 0x8000 {
            c -= 0x10000;
        }
        if i < 14 && c != PRESETCOEFFS[i] as i32 {
            return Err("Wrong preset coefficients in MS ADPCM format header".into());
        }
        coeff.push(c as i16);
    }

    // Technically, wSamplesPerBlock is required, but we have all the
    // information in the other fields to calculate it, if it's zero.
    if samplesperblock == 0 {
        // Let's be nice to the encoders that didn't know how to fill this.
        // The Standards Update calculates it this way:
        //
        //   x = Block size (in bits) minus header size (in bits)
        //   y = Bit depth multiplied by channel count
        //   z = Number of samples per channel in block header
        //   wSamplesPerBlock = x / y + z
        samplesperblock = blockdatasamples as u32 + 2;
    }

    // nBlockAlign can be in conflict with wSamplesPerBlock. For example, if
    // the number of samples doesn't fit into the block. The Standards Update
    // also describes wSamplesPerBlock with a formula that makes it necessary
    // to always fill the block with the maximum amount of samples, but this
    // is not enforced here as there are no compatibility issues.
    // A truncated block header with just one sample is not supported.
    if samplesperblock == 1 || blockdatasamples < samplesperblock as usize - 2 {
        return Err("Invalid number of samples per MS ADPCM block (wSamplesPerBlock)".into());
    }

    file.format.samplesperblock = samplesperblock;
    file.decoderdata = MsAdpcmCoeffData {
        coeffcount: coeffcount as u16,
        coeff,
    };

    ms_adpcm_calculate_sample_frames(file, datalength)
}

#[derive(Debug, Clone, Copy, Default)]
struct MsAdpcmChannelState {
    delta: u16,
    coeff1: i16,
    coeff2: i16,
}

fn ms_adpcm_process_nibble(
    cstate: &mut MsAdpcmChannelState,
    sample1: i32,
    sample2: i32,
    nybble: u8,
) -> i16 {
    const MAX_AUDIOVAL: i32 = 32767;
    const MIN_AUDIOVAL: i32 = -32768;
    const MAX_DELTAVAL: u32 = 65535;
    const ADAPTIVE: [u16; 16] = [
        230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
    ];
    let mut delta = cstate.delta as u32;

    let mut new_sample = (sample1 * cstate.coeff1 as i32 + sample2 * cstate.coeff2 as i32) / 256;
    // The nibble is a signed 4-bit error delta.
    let errordelta = nybble as i32 - if nybble >= 0x08 { 0x10 } else { 0 };
    new_sample += delta as i32 * errordelta;
    new_sample = new_sample.clamp(MIN_AUDIOVAL, MAX_AUDIOVAL);
    delta = (delta * ADAPTIVE[nybble as usize] as u32) / 256;
    // (SDL: values above the maximum are not described in the Standards
    // Update and therefore undefined. It seems sensible to prevent
    // overflows with a limit.)
    delta = delta.clamp(16, MAX_DELTAVAL);

    cstate.delta = delta as u16;
    new_sample as i16
}

/// `ADPCM_DecoderState`; the current block is `input[block_start..]`.
struct AdpcmDecoderState<'a> {
    /// Number of channels.
    channels: u32,
    /// Size of an ADPCM block in bytes.
    blocksize: usize,
    /// Size of an ADPCM block header in bytes.
    blockheadersize: usize,
    /// Number of samples per channel in an ADPCM block.
    samplesperblock: usize,
    /// Number of sample frames still to be decoded.
    framesleft: i64,
    input: &'a [u8],
    input_pos: usize,
    block_start: usize,
    block_size: usize,
    block_pos: usize,
    /// Decoded 16-bit PCM data.
    output: Vec<i16>,
    output_pos: usize,
}

impl AdpcmDecoderState<'_> {
    /// `state->block.data[i]`; past the input (corrupt files) reads 0.
    fn block_byte(&self, i: usize) -> u8 {
        self.input.get(self.block_start + i).copied().unwrap_or(0)
    }

    fn put(&mut self, i: usize, v: i16) {
        if let Some(o) = self.output.get_mut(i) {
            *o = v;
        }
    }
}

fn ms_adpcm_decode_block_header(
    state: &mut AdpcmDecoderState<'_>,
    cstate: &mut [MsAdpcmChannelState; 2],
    ddata: &MsAdpcmCoeffData,
) -> WaveResult<()> {
    let channels = state.channels as usize;

    for (c, cs) in cstate.iter_mut().enumerate().take(channels) {
        let mut o = c;

        // Load the coefficient pair into the channel state.
        let coeffindex = state.block_byte(o);
        if coeffindex as u16 > ddata.coeffcount {
            return Err("Invalid MS ADPCM coefficient index in block header".into());
        }
        cs.coeff1 = ddata
            .coeff
            .get(coeffindex as usize * 2)
            .copied()
            .unwrap_or(0);
        cs.coeff2 = ddata
            .coeff
            .get(coeffindex as usize * 2 + 1)
            .copied()
            .unwrap_or(0);

        // Initial delta value.
        o = channels + c * 2;
        cs.delta = state.block_byte(o) as u16 | ((state.block_byte(o + 1) as u16) << 8);

        // Load the samples from the header. Interestingly, the sample later
        // in the output stream comes first.
        o = channels * 3 + c * 2;
        let mut sample = state.block_byte(o) as i32 | ((state.block_byte(o + 1) as i32) << 8);
        if sample >= 0x8000 {
            sample -= 0x10000;
        }
        state.put(state.output_pos + channels, sample as i16);

        o = channels * 5 + c * 2;
        let mut sample = state.block_byte(o) as i32 | ((state.block_byte(o + 1) as i32) << 8);
        if sample >= 0x8000 {
            sample -= 0x10000;
        }
        state.put(state.output_pos, sample as i16);

        state.output_pos += 1;
    }

    state.block_pos += state.blockheadersize;

    // Skip second sample frame that came from the header.
    state.output_pos += channels;

    // Header provided two sample frames.
    state.framesleft -= 2;

    Ok(())
}

/// Decodes the data of the MS ADPCM block. Decoding will stop if a block is
/// too short, returning with none or partially decoded data. The partial
/// data will always contain full sample frames (same sample count for each
/// channel). Incomplete sample frames are discarded.
fn ms_adpcm_decode_block_data(
    state: &mut AdpcmDecoderState<'_>,
    cstate: &mut [MsAdpcmChannelState; 2],
) -> bool {
    let mut nybble: u16 = 0;
    let channels = state.channels as usize;

    let mut blockpos = state.block_pos;
    let blocksize = state.block_size;

    let mut outpos = state.output_pos;

    let mut blockframesleft = state.samplesperblock as i64 - 2;
    if blockframesleft > state.framesleft {
        blockframesleft = state.framesleft;
    }

    while blockframesleft > 0 {
        for (c, cs) in cstate.iter_mut().enumerate().take(channels) {
            if nybble & 0x4000 != 0 {
                nybble <<= 4;
            } else if blockpos < blocksize {
                nybble = state.block_byte(blockpos) as u16 | 0x4000;
                blockpos += 1;
            } else {
                // Out of input data. Drop the incomplete frame and return.
                state.output_pos = outpos - c;
                return false;
            }

            // Load previous samples which may come from the block header.
            let sample1 = state.output[outpos - channels];
            let sample2 = state.output[outpos - channels * 2];

            let sample1 = ms_adpcm_process_nibble(
                cs,
                sample1 as i32,
                sample2 as i32,
                ((nybble >> 4) & 0x0f) as u8,
            );
            state.put(outpos, sample1);
            outpos += 1;
        }

        state.framesleft -= 1;
        blockframesleft -= 1;
    }

    state.output_pos = outpos;

    true
}

fn ms_adpcm_decode(file: &mut WaveFile) -> WaveResult<Vec<u8>> {
    let mut cstate = [MsAdpcmChannelState::default(); 2];

    if file.chunk.size() != file.chunk.length as usize {
        // Could not read everything. Recalculate number of sample frames.
        let size = file.chunk.size();
        ms_adpcm_calculate_sample_frames(file, size)?;
    }

    // Nothing to decode, nothing to return.
    if file.sampleframes == 0 {
        return Ok(Vec::new());
    }

    let channels = file.format.channels as u32;
    let framesize = channels as usize * 2;
    let framestotal = file.sampleframes;

    // The output size in bytes. May get modified if data is truncated.
    let mut outputsize = safe_mult(framestotal as usize, framesize).ok_or_else(out_of_memory)?;
    if outputsize > u32::MAX as usize {
        return Err("WAVE file too big".into());
    }

    let mut state = AdpcmDecoderState {
        channels,
        blocksize: file.format.blockalign as usize,
        blockheadersize: channels as usize * 7,
        samplesperblock: file.format.samplesperblock as usize,
        framesleft: framestotal,
        input: &file.chunk.data,
        input_pos: 0,
        block_start: 0,
        block_size: 0,
        block_pos: 0,
        output: vec![0i16; outputsize / 2],
        output_pos: 0,
    };

    // Decode block by block. A truncated block will stop the decoding.
    let mut bytesleft = state.input.len() - state.input_pos;
    while state.framesleft > 0 && bytesleft >= state.blockheadersize {
        state.block_start = state.input_pos;
        state.block_size = bytesleft.min(state.blocksize);
        state.block_pos = 0;

        if ((state.output.len() - state.output_pos) as u64)
            < state.framesleft as u64 * state.channels as u64
        {
            // Somehow didn't allocate enough space for the output.
            return Err("Unexpected overflow in MS ADPCM decoder".into());
        }

        // Initialize decoder with the values from the block header.
        ms_adpcm_decode_block_header(&mut state, &mut cstate, &file.decoderdata)?;

        // Decode the block data. It stores the samples directly in the output.
        if !ms_adpcm_decode_block_data(&mut state, &mut cstate) {
            // Unexpected end. Stop decoding and return partial data if necessary.
            if matches!(
                file.trunchint,
                WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
            ) {
                return Err("Truncated data chunk".into());
            } else if file.trunchint != WaveTruncationHint::DropFrame {
                state.output_pos -=
                    state.output_pos % (state.samplesperblock * state.channels as usize);
            }
            // Can't overflow, is always smaller.
            outputsize = state.output_pos * 2;
            break;
        }

        state.input_pos += state.block_size;
        bytesleft = state.input.len() - state.input_pos;
    }

    Ok(samples_to_bytes(&state.output, outputsize))
}

fn samples_to_bytes(samples: &[i16], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    for s in samples {
        if out.len() >= len {
            break;
        }
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn ima_adpcm_calculate_sample_frames(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;
    let blockheadersize = format.channels as usize * 4;
    let subblockframesize = format.channels as usize * 4;
    let availableblocks = datalength / format.blockalign as usize;
    let trailingdata = datalength % format.blockalign as usize;

    if matches!(
        file.trunchint,
        WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
    ) {
        // The size of the data chunk must be a multiple of the block size.
        if datalength < blockheadersize || trailingdata > 0 {
            return Err("Truncated IMA ADPCM block".into());
        }
    }

    // Calculate number of sample frames that will be decoded.
    let mut sampleframes = availableblocks as u64 as i64 * format.samplesperblock as i64;
    if trailingdata > 0 {
        // The last block is truncated. Check if we can get any samples out of it.
        if file.trunchint == WaveTruncationHint::DropFrame && trailingdata > blockheadersize - 2 {
            // The sample frame in the header of the truncated block is
            // present. Drop incomplete sample frames.
            let mut trailingsamples = 1usize;

            if trailingdata > blockheadersize {
                // More data following after the header.
                let trailingblockdata = trailingdata - blockheadersize;
                let trailingsubblockdata = trailingblockdata % subblockframesize;
                trailingsamples += (trailingblockdata / subblockframesize) * 8;
                // Due to the interleaved sub-blocks, the last 4 bytes
                // determine how many samples of the truncated sub-block are
                // lost.
                if trailingsubblockdata > subblockframesize - 4 {
                    trailingsamples += (trailingsubblockdata % 4) * 2;
                }
            }

            if trailingsamples > format.samplesperblock as usize {
                trailingsamples = format.samplesperblock as usize;
            }
            sampleframes += trailingsamples as i64;
        }
    }

    file.sampleframes = wave_adjust_to_fact_value(file, sampleframes)?;
    Ok(())
}

fn ima_adpcm_init(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &mut file.format;
    let chunk = &file.chunk;
    let blockheadersize = format.channels as usize * 4;
    let blockdatasize = (format.blockalign as usize).wrapping_sub(blockheadersize);
    let blockframebitsize = format.bitspersample as usize * format.channels as usize;
    let blockdatasamples = (blockdatasize.wrapping_mul(8)) / blockframebitsize.max(1);

    // Sanity checks.

    // IMA ADPCM can also have 3-bit samples, but it's not supported by SDL
    // at this time.
    if format.bitspersample == 3 {
        return Err("3-bit IMA ADPCM currently not supported".into());
    } else if format.bitspersample != 4 {
        return Err(format!(
            "Invalid IMA ADPCM bits per sample of {}",
            format.bitspersample
        ));
    }

    // The block size is required to be a multiple of 4 and it must be able
    // to hold a block header.
    if (format.blockalign as usize) < blockheadersize || !format.blockalign.is_multiple_of(4) {
        return Err("Invalid IMA ADPCM block size (nBlockAlign)".into());
    }

    if format.formattag == EXTENSIBLE_CODE {
        // There's no specification for this, but it's basically the same
        // format because the extensible header has wSampePerBlocks too.
    } else {
        // The Standards Update says there 'should' be 2 bytes for
        // wSamplesPerBlock.
        if chunk.size() >= 20 && format.extsize >= 2 {
            format.samplesperblock = chunk.data[18] as u32 | ((chunk.data[19] as u32) << 8);
        }
    }

    if format.samplesperblock == 0 {
        // Field zero? No problem. We just assume the encoder packed the
        // block. The specification calculates it this way:
        //
        //   x = Block size (in bits) minus header size (in bits)
        //   y = Bit depth multiplied by channel count
        //   z = Number of samples per channel in header
        //   wSamplesPerBlock = x / y + z
        format.samplesperblock = blockdatasamples as u32 + 1;
    }

    // nBlockAlign can be in conflict with wSamplesPerBlock. For example, if
    // the number of samples doesn't fit into the block. The Standards Update
    // also describes wSamplesPerBlock with a formula that makes it necessary
    // to always fill the block with the maximum amount of samples, but this
    // is not enforced here as there are no compatibility issues.
    if blockdatasamples < (format.samplesperblock as usize).wrapping_sub(1) {
        return Err("Invalid number of samples per IMA ADPCM block (wSamplesPerBlock)".into());
    }

    ima_adpcm_calculate_sample_frames(file, datalength)
}

fn ima_adpcm_process_nibble(cindex: &mut i8, lastsample: i16, nybble: u8) -> i16 {
    const MAX_AUDIOVAL: i32 = 32767;
    const MIN_AUDIOVAL: i32 = -32768;
    const INDEX_TABLE_4B: [i8; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
    const STEP_TABLE: [u16; 89] = [
        7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60,
        66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371,
        408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878,
        2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845,
        8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086,
        29794, 32767,
    ];
    let mut index = *cindex;

    // Clamp index into valid range.
    index = index.clamp(0, 88);

    let step = STEP_TABLE[index as usize] as u32;

    // Update index value
    *cindex = index + INDEX_TABLE_4B[nybble as usize];

    // This calculation uses shifts and additions because multiplications
    // were much slower back then. Sadly, this can't just be replaced with an
    // actual multiplication now as the old algorithm drops some bits.
    let mut delta = (step >> 3) as i32;
    if nybble & 0x04 != 0 {
        delta += step as i32;
    }
    if nybble & 0x02 != 0 {
        delta += (step >> 1) as i32;
    }
    if nybble & 0x01 != 0 {
        delta += (step >> 2) as i32;
    }
    if nybble & 0x08 != 0 {
        delta = -delta;
    }

    // Clamp output sample
    (lastsample as i32 + delta).clamp(MIN_AUDIOVAL, MAX_AUDIOVAL) as i16
}

fn ima_adpcm_decode_block_header(state: &mut AdpcmDecoderState<'_>, cstate: &mut [i8]) {
    for (c, cs) in cstate.iter_mut().enumerate().take(state.channels as usize) {
        let o = state.block_pos + c * 4;

        // Extract the sample from the header.
        let mut sample = state.block_byte(o) as i32 | ((state.block_byte(o + 1) as i32) << 8);
        if sample >= 0x8000 {
            sample -= 0x10000;
        }
        state.put(state.output_pos, sample as i16);
        state.output_pos += 1;

        // Channel step index: (Sint8)(step > 0x80 ? step - 0x100 : step)
        *cs = state.block_byte(o + 2) as i8;

        // Reserved byte in block header, should be 0.
    }

    state.block_pos += state.blockheadersize;

    // Header provided one sample frame.
    state.framesleft -= 1;
}

/// Decodes the data of the IMA ADPCM block. Decoding will stop if a block
/// is too short, returning with none or partially decoded data. The partial
/// data always contains full sample frames (same sample count for each
/// channel). Incomplete sample frames are discarded.
fn ima_adpcm_decode_block_data(state: &mut AdpcmDecoderState<'_>, cstate: &mut [i8]) -> bool {
    let mut retval = true;
    let channels = state.channels as usize;
    let subblockframesize = channels * 4;

    let mut blockpos = state.block_pos;
    let blocksize = state.block_size;
    let blockleft = blocksize - blockpos;

    let mut outpos = state.output_pos;

    let mut blockframesleft = state.samplesperblock as i64 - 1;
    if blockframesleft > state.framesleft {
        blockframesleft = state.framesleft;
    }

    let bytesrequired = (blockframesleft + 7) as u64 / 8 * subblockframesize as u64;
    if (blockleft as u64) < bytesrequired {
        // Data truncated. Calculate how many samples we can get out if it.
        let guaranteedframes = blockleft / subblockframesize;
        let remainingbytes = blockleft % subblockframesize;
        blockframesleft = guaranteedframes as i64;
        if remainingbytes > subblockframesize - 4 {
            blockframesleft += (remainingbytes % 4) as i64 * 2;
        }
        // Signal the truncation.
        retval = false;
    }

    // Each channel has their nibbles packed into 32-bit blocks. These blocks
    // are interleaved and make up the data part of the ADPCM block. This
    // loop decodes the samples as they come from the input data and puts
    // them at the appropriate places in the output data.
    while blockframesleft > 0 {
        let subblocksamples = blockframesleft.min(8) as usize;

        for (c, cs) in cstate.iter_mut().enumerate().take(channels) {
            let mut nybble: u8 = 0;
            // Load previous sample which may come from the block header.
            let mut sample = state.output[outpos + c - channels];

            for i in 0..subblocksamples {
                if i & 1 != 0 {
                    nybble >>= 4;
                } else {
                    nybble = state.block_byte(blockpos);
                    blockpos += 1;
                }

                sample = ima_adpcm_process_nibble(cs, sample, nybble & 0x0f);
                state.put(outpos + c + i * channels, sample);
            }
        }

        outpos += channels * subblocksamples;
        state.framesleft -= subblocksamples as i64;
        blockframesleft -= subblocksamples as i64;
    }

    state.block_pos = blockpos;
    state.output_pos = outpos;

    retval
}

fn ima_adpcm_decode(file: &mut WaveFile) -> WaveResult<Vec<u8>> {
    if file.chunk.size() != file.chunk.length as usize {
        // Could not read everything. Recalculate number of sample frames.
        let size = file.chunk.size();
        ima_adpcm_calculate_sample_frames(file, size)?;
    }

    // Nothing to decode, nothing to return.
    if file.sampleframes == 0 {
        return Ok(Vec::new());
    }

    let channels = file.format.channels as u32;
    let framesize = channels as usize * 2;
    let framestotal = file.sampleframes;

    // The output size in bytes. May get modified if data is truncated.
    let mut outputsize = safe_mult(framestotal as usize, framesize).ok_or_else(out_of_memory)?;
    if outputsize > u32::MAX as usize {
        return Err("WAVE file too big".into());
    }

    let mut cstate = vec![0i8; channels as usize];
    let mut state = AdpcmDecoderState {
        channels,
        blocksize: file.format.blockalign as usize,
        blockheadersize: channels as usize * 4,
        samplesperblock: file.format.samplesperblock as usize,
        framesleft: framestotal,
        input: &file.chunk.data,
        input_pos: 0,
        block_start: 0,
        block_size: 0,
        block_pos: 0,
        // SDL_malloc: never read before written for valid streams
        output: vec![0i16; outputsize / 2],
        output_pos: 0,
    };

    // Decode block by block. A truncated block will stop the decoding.
    let mut bytesleft = state.input.len() - state.input_pos;
    while state.framesleft > 0 && bytesleft >= state.blockheadersize {
        state.block_start = state.input_pos;
        state.block_size = bytesleft.min(state.blocksize);
        state.block_pos = 0;

        if ((state.output.len() - state.output_pos) as u64)
            < state.framesleft as u64 * state.channels as u64
        {
            // Somehow didn't allocate enough space for the output.
            return Err("Unexpected overflow in IMA ADPCM decoder".into());
        }

        // Initialize decoder with the values from the block header.
        ima_adpcm_decode_block_header(&mut state, &mut cstate);
        // Decode the block data. It stores the samples directly in the output.
        if !ima_adpcm_decode_block_data(&mut state, &mut cstate) {
            // Unexpected end. Stop decoding and return partial data if necessary.
            if matches!(
                file.trunchint,
                WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
            ) {
                return Err("Truncated data chunk".into());
            } else if file.trunchint != WaveTruncationHint::DropFrame {
                state.output_pos -=
                    state.output_pos % (state.samplesperblock * state.channels as usize);
            }
            // Can't overflow, is always smaller.
            outputsize = state.output_pos * 2;
            break;
        }

        state.input_pos += state.block_size;
        bytesleft = state.input.len() - state.input_pos;
    }

    Ok(samples_to_bytes(&state.output, outputsize))
}

fn law_init(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;

    // Standards Update requires this to be 8.
    if format.bitspersample != 8 {
        return Err(format!(
            "Invalid companded bits per sample of {}",
            format.bitspersample
        ));
    }

    // Not going to bother with weird padding.
    if format.blockalign != format.channels {
        return Err("Unsupported block alignment".into());
    }

    if matches!(
        file.trunchint,
        WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
    ) && format.blockalign > 1
        && !datalength.is_multiple_of(format.blockalign as usize)
    {
        return Err("Truncated data chunk in WAVE file".into());
    }

    file.sampleframes =
        wave_adjust_to_fact_value(file, (datalength / format.blockalign as usize) as i64)?;
    Ok(())
}

pub(super) fn alaw_to_s16(nibble: u8) -> i16 {
    let mut exponent = (nibble & 0x7f) ^ 0x55;
    let mut mantissa = (exponent & 0xf) as i16;

    exponent >>= 4;
    if exponent > 0 {
        mantissa |= 0x10;
    }
    mantissa = (mantissa << 4) | 0x8;
    if exponent > 1 {
        mantissa <<= exponent - 1;
    }

    if nibble & 0x80 != 0 {
        mantissa
    } else {
        -mantissa
    }
}

pub(super) fn mulaw_to_s16(byte: u8) -> i16 {
    let nibble = !byte;
    let mut mantissa = (nibble & 0xf) as i16;
    let exponent = (nibble >> 4) & 0x7;
    let step = (4i16) << (exponent + 1);

    mantissa = (0x80i16 << exponent) + step * mantissa + step / 2 - 132;

    if nibble & 0x80 != 0 {
        -mantissa
    } else {
        mantissa
    }
}

fn law_decode(file: &mut WaveFile) -> WaveResult<Vec<u8>> {
    if file.chunk.length as usize != file.chunk.size() {
        file.sampleframes = wave_adjust_to_fact_value(
            file,
            (file.chunk.size() / file.format.blockalign as usize) as i64,
        )?;
    }

    // Nothing to decode, nothing to return.
    if file.sampleframes == 0 {
        return Ok(Vec::new());
    }

    let sample_count = safe_mult(file.sampleframes as usize, file.format.channels as usize)
        .ok_or_else(out_of_memory)?;
    let expanded_len = safe_mult(sample_count, 2).ok_or_else(out_of_memory)?;
    if expanded_len > u32::MAX as usize {
        return Err("WAVE file too big".into());
    }

    let src = std::mem::take(&mut file.chunk.data);
    let decode: fn(u8) -> i16 = match file.format.encoding {
        ALAW_CODE => alaw_to_s16,
        MULAW_CODE => mulaw_to_s16,
        _ => return Err("Unknown companded encoding".into()),
    };
    let mut dst = Vec::with_capacity(expanded_len);
    for i in 0..sample_count {
        let b = src.get(i).copied().unwrap_or(0);
        dst.extend_from_slice(&decode(b).to_le_bytes());
    }
    Ok(dst)
}

fn pcm_init(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;

    if format.encoding == PCM_CODE {
        match format.bitspersample {
            8 | 16 | 24 | 32 => {
                // These are supported.
            }
            _ => {
                return Err(format!(
                    "{}-bit PCM format not supported",
                    format.bitspersample
                ));
            }
        }
    } else if format.encoding == IEEE_FLOAT_CODE && format.bitspersample != 32 {
        return Err(format!(
            "{}-bit IEEE floating-point format not supported",
            format.bitspersample
        ));
    }

    // It wouldn't be that hard to support more exotic block sizes, but the
    // most common formats should do for now.
    // Make sure we're a multiple of the blockalign, at least.
    if !(format.channels as u32 * format.bitspersample as u32)
        .is_multiple_of(format.blockalign as u32 * 8)
    {
        return Err("Unsupported block alignment".into());
    }

    if matches!(
        file.trunchint,
        WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
    ) && format.blockalign > 1
        && !datalength.is_multiple_of(format.blockalign as usize)
    {
        return Err("Truncated data chunk in WAVE file".into());
    }

    file.sampleframes =
        wave_adjust_to_fact_value(file, (datalength / format.blockalign as usize) as i64)?;
    Ok(())
}

fn pcm_convert_sint24_to_sint32(file: &mut WaveFile) -> WaveResult<Vec<u8>> {
    let sample_count = safe_mult(file.sampleframes as usize, file.format.channels as usize)
        .ok_or_else(out_of_memory)?;
    let expanded_len = safe_mult(sample_count, 4).ok_or_else(out_of_memory)?;
    if expanded_len > u32::MAX as usize {
        return Err("WAVE file too big".into());
    }

    let ptr = std::mem::take(&mut file.chunk.data);
    let byte = |i: usize| ptr.get(i).copied().unwrap_or(0);
    let mut out = Vec::with_capacity(expanded_len);
    for o in 0..sample_count {
        out.extend_from_slice(&[0, byte(o * 3), byte(o * 3 + 1), byte(o * 3 + 2)]);
    }
    Ok(out)
}

fn pcm_decode(file: &mut WaveFile) -> WaveResult<Vec<u8>> {
    if file.chunk.length as usize != file.chunk.size() {
        file.sampleframes = wave_adjust_to_fact_value(
            file,
            (file.chunk.size() / file.format.blockalign as usize) as i64,
        )?;
    }

    // Nothing to decode, nothing to return.
    if file.sampleframes == 0 {
        return Ok(Vec::new());
    }

    // 24-bit samples get shifted to 32 bits.
    if file.format.encoding == PCM_CODE && file.format.bitspersample == 24 {
        return pcm_convert_sint24_to_sint32(file);
    }

    let outputsize = safe_mult(file.sampleframes as usize, file.format.blockalign as usize)
        .ok_or_else(out_of_memory)?;
    if outputsize > u32::MAX as usize {
        return Err("WAVE file too big".into());
    }

    // This buffer is going to be returned to the caller.
    let mut data = std::mem::take(&mut file.chunk.data);
    data.truncate(outputsize);
    Ok(data)
}

fn hint(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn wave_get_riff_size_hint() -> WaveRiffSizeHint {
    match hint("SDL_WAVE_RIFF_CHUNK_SIZE").as_deref() {
        Some("force") => WaveRiffSizeHint::Force,
        Some("ignore") => WaveRiffSizeHint::Ignore,
        Some("ignorezero") => WaveRiffSizeHint::IgnoreZero,
        Some("maximum") => WaveRiffSizeHint::Maximum,
        _ => WaveRiffSizeHint::NoHint,
    }
}

fn wave_get_truncation_hint() -> WaveTruncationHint {
    match hint("SDL_WAVE_TRUNCATION").as_deref() {
        Some("verystrict") => WaveTruncationHint::VeryStrict,
        Some("strict") => WaveTruncationHint::Strict,
        Some("dropframe") => WaveTruncationHint::DropFrame,
        Some("dropblock") => WaveTruncationHint::DropBlock,
        _ => WaveTruncationHint::NoHint,
    }
}

fn wave_get_fact_chunk_hint() -> WaveFactChunkHint {
    match hint("SDL_WAVE_FACT_CHUNK").as_deref() {
        Some("truncate") => WaveFactChunkHint::Truncate,
        Some("strict") => WaveFactChunkHint::Strict,
        Some("ignorezero") => WaveFactChunkHint::IgnoreZero,
        Some("ignore") => WaveFactChunkHint::Ignore,
        _ => WaveFactChunkHint::NoHint,
    }
}

/// `SDL_RWops` over a seekable stream: `SDL_RWseek` / `SDL_RWread` with
/// stdio semantics.
struct RwOps<R: Read + Seek> {
    src: R,
}

impl<R: Read + Seek> RwOps<R> {
    fn tell(&mut self) -> i64 {
        self.src.stream_position().map(|p| p as i64).unwrap_or(-1)
    }

    fn seek(&mut self, pos: i64) -> i64 {
        if pos < 0 {
            return -1;
        }
        self.src
            .seek(SeekFrom::Start(pos as u64))
            .map(|p| p as i64)
            .unwrap_or(-1)
    }

    /// Reads as much of `buf` as possible; returns the byte count.
    fn read_bytes(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            match self.src.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        n
    }

    /// `SDL_RWread(src, &v, 4, 1) == 1`.
    fn read_u32(&mut self) -> Option<u32> {
        let mut b = [0u8; 4];
        (self.read_bytes(&mut b) == 4).then(|| u32::from_le_bytes(b))
    }
}

/// `WaveNextChunk`: 0, -1 (EOF / overflow) or -2 (seek failure).
fn wave_next_chunk<R: Read + Seek>(src: &mut RwOps<R>, chunk: &mut WaveChunk) -> i32 {
    let mut nextposition = chunk.position.wrapping_add(chunk.length as i64);

    // Data is no longer valid after this function returns.
    chunk.data = Vec::new();

    // Error on overflows.
    if i64::MAX - (chunk.length as i64) < chunk.position || i64::MAX - 8 < nextposition {
        return -1;
    }

    // RIFF chunks have a 2-byte alignment. Skip padding byte.
    if chunk.length & 1 != 0 {
        nextposition += 1;
    }

    if src.seek(nextposition) != nextposition {
        // Not sure how we ended up here. Just abort.
        return -2;
    }
    let mut header = [0u8; 8];
    if src.read_bytes(&mut header) != 8 {
        return -1;
    }

    chunk.fourcc = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    chunk.length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    chunk.position = nextposition + 8;

    0
}

/// `WaveReadPartialChunkData`: 0 or -2 (seek failure).
fn wave_read_partial_chunk_data<R: Read + Seek>(
    src: &mut RwOps<R>,
    chunk: &mut WaveChunk,
    mut length: usize,
) -> i32 {
    chunk.data = Vec::new();

    if length > chunk.length as usize {
        length = chunk.length as usize;
    }

    if length > 0 {
        if src.seek(chunk.position) != chunk.position {
            // Not sure how we ended up here. Just abort.
            return -2;
        }

        // Grows with what can be read (SDL allocates `length` up front).
        let mut data = Vec::new();
        let _ = (&mut src.src).take(length as u64).read_to_end(&mut data);
        // A short read is expected to be handled by the caller.
        chunk.data = data;
    }

    0
}

/// Some of the GUIDs that are used by WAVEFORMATEXTENSIBLE.
const fn wave_formattag_guid(tag: u16) -> [u8; 16] {
    [
        (tag & 0xff) as u8,
        (tag >> 8) as u8,
        0,
        0,
        0,
        0,
        16,
        0,
        128,
        0,
        0,
        170,
        0,
        56,
        155,
        113,
    ]
}

const EXTENSIBLE_GUIDS: [(u16, [u8; 16]); 6] = [
    (PCM_CODE, wave_formattag_guid(PCM_CODE)),
    (MS_ADPCM_CODE, wave_formattag_guid(MS_ADPCM_CODE)),
    (IEEE_FLOAT_CODE, wave_formattag_guid(IEEE_FLOAT_CODE)),
    (ALAW_CODE, wave_formattag_guid(ALAW_CODE)),
    (MULAW_CODE, wave_formattag_guid(MULAW_CODE)),
    (IMA_ADPCM_CODE, wave_formattag_guid(IMA_ADPCM_CODE)),
];

fn wave_get_format_guid_encoding(format: &WaveFormat) -> u16 {
    EXTENSIBLE_GUIDS
        .iter()
        .find(|(_, guid)| *guid == format.subformat)
        .map_or(UNKNOWN_CODE, |(encoding, _)| *encoding)
}

/// `SDL_RWFromConstMem` reader of the fmt chunk: `SDL_ReadLE16/32` yield 0
/// when not enough bytes are left.
struct MemReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl MemReader<'_> {
    fn read<const N: usize>(&mut self) -> [u8; N] {
        let mut b = [0u8; N];
        if self.data.len() - self.pos >= N {
            b.copy_from_slice(&self.data[self.pos..self.pos + N]);
            self.pos += N;
        }
        b
    }
    fn le16(&mut self) -> u16 {
        u16::from_le_bytes(self.read::<2>())
    }
    fn le32(&mut self) -> u32 {
        u32::from_le_bytes(self.read::<4>())
    }
}

fn wave_read_format(file: &mut WaveFile) -> WaveResult<()> {
    let chunk = &file.chunk;
    let format = &mut file.format;
    let fmtlen = chunk.size();

    if fmtlen > i32::MAX as usize {
        // Limit given by SDL_RWFromConstMem.
        return Err("Data of WAVE fmt chunk too big".into());
    }
    let mut fmtsrc = MemReader {
        data: &chunk.data,
        pos: 0,
    };

    format.formattag = fmtsrc.le16();
    format.encoding = format.formattag;
    format.channels = fmtsrc.le16();
    format.frequency = fmtsrc.le32();
    format.byterate = fmtsrc.le32();
    format.blockalign = fmtsrc.le16();

    // This is PCM specific in the first version of the specification.
    if fmtlen >= 16 {
        format.bitspersample = fmtsrc.le16();
    } else if format.encoding == PCM_CODE {
        return Err("Missing wBitsPerSample field in WAVE fmt chunk".into());
    }

    // The earlier versions also don't have this field.
    if fmtlen >= 18 {
        format.extsize = fmtsrc.le16();
    }

    if format.formattag == EXTENSIBLE_CODE {
        // note that this ignores channel masks, smaller valid bit counts
        // inside a larger container, and most subtypes. This is just enough
        // to get things that didn't really _need_ WAVE_FORMAT_EXTENSIBLE to
        // be useful working when they use this format flag.

        // Extensible header must be at least 22 bytes.
        if fmtlen < 40 || format.extsize < 22 {
            return Err("Extensible WAVE header too small".into());
        }

        format.validsamplebits = fmtsrc.le16();
        format.samplesperblock = format.validsamplebits as u32;
        format.channelmask = fmtsrc.le32();
        format.subformat = fmtsrc.read::<16>();
        format.encoding = wave_get_format_guid_encoding(format);
    }

    Ok(())
}

fn wave_check_format(file: &mut WaveFile, datalength: usize) -> WaveResult<()> {
    let format = &file.format;

    // Check for some obvious issues.

    if format.channels == 0 {
        return Err("Invalid number of channels".into());
    } else if format.channels > 255 {
        // Limit given by SDL_AudioSpec.channels.
        return Err("Number of channels exceeds limit of 255".into());
    }

    if format.frequency == 0 {
        return Err("Invalid sample rate".into());
    } else if format.frequency > i32::MAX as u32 {
        // Limit given by SDL_AudioSpec.freq.
        return Err(format!("Sample rate exceeds limit of {}", i32::MAX));
    }

    // Reject invalid fact chunks in strict mode.
    if file.facthint == WaveFactChunkHint::Strict && file.fact.status == -1 {
        return Err("Invalid fact chunk in WAVE file".into());
    }

    // Check for issues common to all encodings. Some unsupported formats set
    // the bits per sample to zero. These fall through to the 'unsupported
    // format' error.
    match format.encoding {
        IEEE_FLOAT_CODE | ALAW_CODE | MULAW_CODE | MS_ADPCM_CODE | IMA_ADPCM_CODE | PCM_CODE => {
            if format.encoding != PCM_CODE {
                // These formats require a fact chunk.
                if file.facthint == WaveFactChunkHint::Strict && file.fact.status <= 0 {
                    return Err("Missing fact chunk in WAVE file".into());
                }
            }
            // All supported formats require a non-zero bit depth.
            if file.chunk.size() < 16 {
                return Err("Missing wBitsPerSample field in WAVE fmt chunk".into());
            } else if format.bitspersample == 0 {
                return Err("Invalid bits per sample".into());
            }

            // All supported formats must have a proper block size.
            if format.blockalign == 0 {
                return Err("Invalid block alignment".into());
            }

            // If the fact chunk is valid and the appropriate hint is set, the
            // decoders will use the number of sample frames from the fact
            // chunk.
            if file.fact.status == 1 {
                let hint = file.facthint;
                let samples = file.fact.samplelength;
                if hint == WaveFactChunkHint::Truncate
                    || hint == WaveFactChunkHint::Strict
                    || (hint == WaveFactChunkHint::IgnoreZero && samples > 0)
                {
                    file.fact.status = 2;
                }
            }
        }
        _ => {}
    }

    // Check the format for encoding specific issues and initialize decoders.
    match file.format.encoding {
        PCM_CODE | IEEE_FLOAT_CODE => pcm_init(file, datalength),
        ALAW_CODE | MULAW_CODE => law_init(file, datalength),
        MS_ADPCM_CODE => ms_adpcm_init(file, datalength),
        IMA_ADPCM_CODE => ima_adpcm_init(file, datalength),
        MPEG_CODE | MPEGLAYER3_CODE => Err("MPEG formats not supported".into()),
        _ => {
            let format = &file.format;
            if format.formattag == EXTENSIBLE_CODE {
                let g = &format.subformat;
                let g1 = g[0] as u32
                    | ((g[1] as u32) << 8)
                    | ((g[2] as u32) << 16)
                    | ((g[3] as u32) << 24);
                let g2 = g[4] as u32 | ((g[5] as u32) << 8);
                let g3 = g[6] as u32 | ((g[7] as u32) << 8);
                return Err(format!(
                    "Unknown WAVE format GUID: {g1:08x}-{g2:04x}-{g3:04x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
                ));
            }
            Err(format!(
                "Unknown WAVE format tag: 0x{:04x}",
                format.encoding
            ))
        }
    }
}

fn wave_load<R: Read + Seek>(src: &mut RwOps<R>, file: &mut WaveFile) -> WaveResult<Wav> {
    let mut chunkcount: u32 = 0;
    let mut chunkcountlimit: u32 = 10000;
    let mut riffchunk = WaveChunk::default();
    let mut fmtchunk = WaveChunk::default();
    let mut datachunk = WaveChunk::default();

    if let Ok(env) = std::env::var("SDL_WAVE_CHUNK_LIMIT") {
        // sscanf("%u")
        let digits: String = env
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(count) = digits.parse::<u64>() {
            chunkcountlimit = count.min(u32::MAX as u64) as u32;
        }
    }

    let riffstart = src.tell();
    if riffstart < 0 {
        return Err("Could not seek in file".into());
    }

    riffchunk.position = riffstart;
    if wave_next_chunk(src, &mut riffchunk) < 0 {
        return Err("Could not read RIFF header".into());
    }

    // Check main WAVE file identifiers.
    if riffchunk.fourcc == RIFF {
        // Read the form type. "WAVE" expected.
        match src.read_u32() {
            None => return Err("Could not read RIFF form type".into()),
            Some(formtype) if formtype != WAVE => {
                return Err("RIFF form type is not WAVE (not a Waveform file)".into());
            }
            Some(_) => {}
        }
    } else if riffchunk.fourcc == WAVE {
        // RIFF chunk missing or skipped. Length unknown.
        riffchunk.position = 0;
        riffchunk.length = 0;
    } else {
        return Err("Could not find RIFF or WAVE identifiers (not a Waveform file)".into());
    }

    // The 4-byte form type is immediately followed by the first chunk.
    file.chunk.position = riffchunk.position + 4;

    // Use the RIFF chunk size to limit the search for the chunks. This is
    // not always reliable and the hint can be used to tune the behavior. By
    // default, it will never search past 4 GiB.
    let riffend: i64 = match file.riffhint {
        WaveRiffSizeHint::Ignore => riffchunk.position + u32::MAX as i64,
        WaveRiffSizeHint::NoHint | WaveRiffSizeHint::IgnoreZero if riffchunk.length == 0 => {
            riffchunk.position + u32::MAX as i64
        }
        WaveRiffSizeHint::NoHint | WaveRiffSizeHint::IgnoreZero | WaveRiffSizeHint::Force => {
            riffchunk.position + riffchunk.length as i64
        }
        WaveRiffSizeHint::Maximum => i64::MAX,
    };

    // Step through all chunks and save information on the fmt, data, and
    // fact chunks. Ignore the chunks we don't know as per specification.
    // This currently also ignores cue, list, and slnt chunks.
    while (riffend as u64)
        > (file.chunk.position as u64)
            .wrapping_add(file.chunk.length as u64)
            .wrapping_add((file.chunk.length & 1) as u64)
    {
        // Abort after too many chunks or else corrupt files may waste time.
        let count = chunkcount;
        chunkcount = chunkcount.wrapping_add(1);
        if count >= chunkcountlimit {
            return Err(format!(
                "Chunk count in WAVE file exceeds limit of {chunkcountlimit}"
            ));
        }

        let result = wave_next_chunk(src, &mut file.chunk);
        if result == -1 {
            // Unexpected EOF. Corrupt file or I/O issues.
            if file.trunchint == WaveTruncationHint::VeryStrict {
                return Err("Unexpected end of WAVE file".into());
            }
            // Let the checks after this loop sort this issue out.
            break;
        } else if result == -2 {
            return Err("Could not seek to WAVE chunk header".into());
        }

        let chunk = &file.chunk;
        if chunk.fourcc == FMT {
            if fmtchunk.fourcc == FMT {
                // Multiple fmt chunks. Ignore or error?
            } else {
                // The fmt chunk must occur before the data chunk.
                if datachunk.fourcc == DATA {
                    return Err("fmt chunk after data chunk in WAVE file".into());
                }
                fmtchunk = chunk.header();
            }
        } else if chunk.fourcc == DATA {
            // Only use the first data chunk. Handling the wavl list madness
            // may require a different approach.
            if datachunk.fourcc != DATA {
                datachunk = chunk.header();
            }
        } else if chunk.fourcc == FACT {
            // The fact chunk data must be at least 4 bytes for the
            // dwSampleLength field. Ignore all fact chunks after the first
            // one.
            if file.fact.status == 0 {
                if chunk.length < 4 {
                    file.fact.status = -1;
                } else {
                    // Let's use src directly, it's just too convenient.
                    let position = src.seek(chunk.position);
                    let samplelength = if position == chunk.position {
                        src.read_u32()
                    } else {
                        None
                    };
                    match samplelength {
                        Some(samplelength) => {
                            file.fact.status = 1;
                            file.fact.samplelength = samplelength;
                        }
                        None => file.fact.status = -1,
                    }
                }
            }
        }

        // Go through all chunks in verystrict mode or stop the search early
        // if all required chunks were found.
        if file.trunchint == WaveTruncationHint::VeryStrict {
            if (riffend as u64)
                < (file.chunk.position as u64).wrapping_add(file.chunk.length as u64)
            {
                return Err("RIFF size truncates chunk".into());
            }
        } else if fmtchunk.fourcc == FMT
            && datachunk.fourcc == DATA
            && (file.fact.status == 1
                || file.facthint == WaveFactChunkHint::Ignore
                || file.facthint == WaveFactChunkHint::NoHint)
        {
            break;
        }
    }

    // (SDL saves the position after the last chunk here, to seek the stream
    // there when the caller keeps it open; the file is always closed.)

    // The fmt chunk is mandatory.
    if fmtchunk.fourcc != FMT {
        return Err("Missing fmt chunk in WAVE file".into());
    }
    // A data chunk must be present.
    if datachunk.fourcc != DATA {
        return Err("Missing data chunk in WAVE file".into());
    }
    // Check if the last chunk has all of its data in verystrict mode.
    if file.trunchint == WaveTruncationHint::VeryStrict {
        // data chunk is handled later.
        let chunk = &file.chunk;
        if chunk.fourcc != DATA && chunk.length > 0 {
            let position = (chunk.position as u64)
                .wrapping_add(chunk.length as u64)
                .wrapping_sub(1);
            if position > i64::MAX as u64 || src.seek(position as i64) != position as i64 {
                return Err("Could not seek to WAVE chunk data".into());
            }
            let mut tmp = [0u8; 1];
            if src.read_bytes(&mut tmp) != 1 {
                return Err("RIFF size truncates chunk".into());
            }
        }
    }

    // Process fmt chunk.
    file.chunk = fmtchunk.header();

    // No need to read more than 1046 bytes of the fmt chunk data with the
    // formats that are currently supported. (1046 because of MS ADPCM
    // coefficients)
    if wave_read_partial_chunk_data(src, &mut file.chunk, 1046) < 0 {
        return Err("Could not read data of WAVE fmt chunk".into());
    }

    // The fmt chunk data must be at least 14 bytes to include all common
    // fields. It usually is 16 and larger depending on the header and
    // encoding.
    if file.chunk.length < 14 {
        return Err("Invalid WAVE fmt chunk length (too small)".into());
    } else if file.chunk.size() < 14 {
        return Err("Could not read data of WAVE fmt chunk".into());
    }
    wave_read_format(file)?;
    wave_check_format(file, datachunk.length as usize)?;

    // Process data chunk.
    file.chunk = datachunk.header();

    if file.chunk.length > 0 {
        let length = file.chunk.length as usize;
        let result = wave_read_partial_chunk_data(src, &mut file.chunk, length);
        if result == -2 {
            return Err("Could not seek data of WAVE data chunk".into());
        }
    }

    if file.chunk.length as usize != file.chunk.size() {
        // I/O issues or corrupt file.
        if matches!(
            file.trunchint,
            WaveTruncationHint::VeryStrict | WaveTruncationHint::Strict
        ) {
            return Err("Could not read data of WAVE data chunk".into());
        }
        // The decoders handle this truncation.
    }

    // Decode or convert the data if necessary.
    let data = match file.format.encoding {
        PCM_CODE | IEEE_FLOAT_CODE => pcm_decode(file)?,
        ALAW_CODE | MULAW_CODE => law_decode(file)?,
        MS_ADPCM_CODE => ms_adpcm_decode(file)?,
        IMA_ADPCM_CODE => ima_adpcm_decode(file)?,
        _ => Vec::new(),
    };

    // Setting up the SDL_AudioSpec. All unsupported formats were filtered
    // out by checks earlier in this function.
    let format = &file.format;
    let mut spec = AudioSpec {
        freq: format.frequency as i32,
        channels: format.channels as u8,
        // Good default buffer size
        samples: 4096,
        ..AudioSpec::default()
    };

    spec.format = match format.encoding {
        // These can be easily stored in the byte order of the system.
        MS_ADPCM_CODE | IMA_ADPCM_CODE | ALAW_CODE | MULAW_CODE => AUDIO_S16SYS,
        IEEE_FLOAT_CODE => AUDIO_F32LSB,
        _ => match format.bitspersample {
            8 => AUDIO_U8,
            16 => AUDIO_S16LSB,
            // 24 has been shifted to 32 bits.
            24 | 32 => AUDIO_S32LSB,
            // Just in case something unexpected happened in the checks.
            b => return Err(format!("Unexpected {b}-bit PCM data format")),
        },
    };

    spec.silence = silence_value_for_format(spec.format);

    Ok(Wav { spec, data })
}

/// `SDL_LoadWAV_RW(src, freesrc, ...)`: loads a WAVE stream from its
/// current position.
pub fn load_wav_rw<R: Read + Seek>(src: R) -> Result<Wav, String> {
    let mut file = WaveFile {
        chunk: WaveChunk::default(),
        format: WaveFormat::default(),
        fact: WaveFact::default(),
        sampleframes: 0,
        decoderdata: MsAdpcmCoeffData::default(),
        riffhint: wave_get_riff_size_hint(),
        trunchint: wave_get_truncation_hint(),
        facthint: wave_get_fact_chunk_hint(),
    };
    let mut rw = RwOps { src };
    wave_load(&mut rw, &mut file)
}

/// `SDL_LoadWAV(file, ...)`: `SDL_LoadWAV_RW(SDL_RWFromFile(file, "rb"), 1,
/// ...)`. The error is `SDL_GetError()`'s text.
pub fn load_wav(path: &str) -> Result<Wav, String> {
    match File::open(path) {
        Ok(f) => load_wav_rw(std::io::BufReader::new(f)),
        Err(_) => Err(format!("Couldn't open {path}")),
    }
}

/// Test helpers: building WAVE files.
#[cfg(test)]
pub(crate) mod test_util {
    /// A RIFF/WAVE file with a plain `fmt ` chunk.
    pub fn wav(
        tag: u16,
        channels: u16,
        rate: u32,
        bits: u16,
        block_align: u16,
        data: &[u8],
    ) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * block_align as u32).to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        riff(&[(b"fmt ", fmt), (b"data", data.to_vec())])
    }

    /// A RIFF/WAVE file made of the given chunks.
    pub fn riff(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut body = b"WAVE".to_vec();
        for (id, data) in chunks {
            body.extend_from_slice(*id);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            if data.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    pub fn s16(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;
    use std::io::Cursor;

    fn load(bytes: Vec<u8>) -> Result<Wav, String> {
        load_wav_rw(Cursor::new(bytes))
    }

    #[test]
    fn pcm16_stereo_is_returned_as_is() {
        let data = s16(&[1, -1, 1000, -1000, 32767, -32768]);
        let w = load(wav(PCM_CODE, 2, 22050, 16, 4, &data)).unwrap();
        assert_eq!(w.spec.format, AUDIO_S16LSB);
        assert_eq!(
            (w.spec.freq, w.spec.channels, w.spec.samples, w.spec.silence),
            (22050, 2, 4096, 0)
        );
        assert_eq!(w.data, data);
    }

    #[test]
    fn pcm8_is_u8_and_partial_frames_are_dropped() {
        let w = load(wav(PCM_CODE, 2, 8000, 8, 2, &[0, 255, 128, 1, 7])).unwrap();
        assert_eq!(w.spec.format, AUDIO_U8);
        assert_eq!(w.spec.silence, 0x80);
        // 5 bytes / blockalign 2 = 2 frames; the pad byte is not data
        assert_eq!(w.data, [0, 255, 128, 1]);
    }

    #[test]
    fn pcm24_is_widened_to_s32() {
        let w = load(wav(
            PCM_CODE,
            1,
            44100,
            24,
            3,
            &[0x01, 0x02, 0x03, 0xff, 0xff, 0x80],
        ))
        .unwrap();
        assert_eq!(w.spec.format, AUDIO_S32LSB);
        assert_eq!(w.data, [0, 1, 2, 3, 0, 0xff, 0xff, 0x80]);
    }

    #[test]
    fn pcm32_and_float() {
        let w = load(wav(PCM_CODE, 1, 48000, 32, 4, &7i32.to_le_bytes())).unwrap();
        assert_eq!(w.spec.format, AUDIO_S32LSB);
        let f: Vec<u8> = [0.5f32, -1.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let w = load(wav(IEEE_FLOAT_CODE, 1, 48000, 32, 4, &f)).unwrap();
        assert_eq!(w.spec.format, AUDIO_F32LSB);
        assert_eq!(w.data, f);
        assert_eq!(
            load(wav(IEEE_FLOAT_CODE, 1, 48000, 64, 8, &[0; 8])).unwrap_err(),
            "64-bit IEEE floating-point format not supported"
        );
    }

    #[test]
    fn extensible_header_uses_the_subformat_guid() {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&EXTENSIBLE_CODE.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&(44100u32 * 4).to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        fmt.extend_from_slice(&22u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        fmt.extend_from_slice(&3u32.to_le_bytes());
        fmt.extend_from_slice(&wave_formattag_guid(PCM_CODE));
        let data = s16(&[5, 6]);
        let w = load(riff(&[(b"fmt ", fmt.clone()), (b"data", data.clone())])).unwrap();
        assert_eq!(w.spec.format, AUDIO_S16LSB);
        assert_eq!(w.data, data);

        fmt[24] = 0x99;
        assert_eq!(
            load(riff(&[(b"fmt ", fmt), (b"data", data)])).unwrap_err(),
            "Unknown WAVE format GUID: 00000099-0000-0010-800000aa00389b71"
        );
    }

    #[test]
    fn law_decoding_matches_sdl_tables() {
        // values from SDL's alaw_lut / mulaw_lut
        assert_eq!(alaw_to_s16(0), -5504);
        assert_eq!(alaw_to_s16(0x55), -8);
        assert_eq!(alaw_to_s16(0x80), 5504);
        assert_eq!(alaw_to_s16(0xff), 848);
        assert_eq!(mulaw_to_s16(0), -32124);
        assert_eq!(mulaw_to_s16(0x7f), 0);
        assert_eq!(mulaw_to_s16(0x80), 32124);
        assert_eq!(mulaw_to_s16(0xff), 0);
        assert_eq!(mulaw_to_s16(0x10), -15996);
        let w = load(wav(MULAW_CODE, 1, 8000, 8, 1, &[0x80, 0x00])).unwrap();
        assert_eq!(w.spec.format, AUDIO_S16LSB);
        assert_eq!(w.data, s16(&[32124, -32124]));
    }

    #[test]
    fn ima_adpcm_decodes_header_and_nibbles() {
        // mono, blockalign 8: header (sample 100, index 0) + 4 data bytes = 9 samples
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&IMA_ADPCM_CODE.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&8000u32.to_le_bytes());
        fmt.extend_from_slice(&4000u32.to_le_bytes());
        fmt.extend_from_slice(&8u16.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&9u16.to_le_bytes());
        let block = [100, 0, 0, 0, 0x74, 0x00, 0x00, 0x00];
        let w = load(riff(&[(b"fmt ", fmt), (b"data", block.to_vec())])).unwrap();
        assert_eq!(w.spec.format, AUDIO_S16LSB);
        let samples: Vec<i16> = w
            .data
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        // nibble 4: step 7 -> delta 0 + 7 = 7, index 0 + 2
        // nibble 7: step 9 (index 2) -> 1 + 9 + 4 + 2 = 16
        assert_eq!(samples[..3], [100, 107, 123]);
        assert_eq!(samples.len(), 9);
    }

    #[test]
    fn ms_adpcm_decodes_header_samples() {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&MS_ADPCM_CODE.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&8000u32.to_le_bytes());
        fmt.extend_from_slice(&4000u32.to_le_bytes());
        fmt.extend_from_slice(&8u16.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&32u16.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes()); // samples per block
        fmt.extend_from_slice(&7u16.to_le_bytes());
        for c in [
            256i16, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232,
        ] {
            fmt.extend_from_slice(&c.to_le_bytes());
        }
        // predictor 0, delta 16, sample1 200, sample2 100, data 0x10
        let block = [0, 16, 0, 200, 0, 100, 0, 0x10];
        let w = load(riff(&[(b"fmt ", fmt), (b"data", block.to_vec())])).unwrap();
        let samples: Vec<i16> = w
            .data
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        // sample2 comes first; then (200*256 + 100*0)/256 + 16*1 = 216, then 200*... + 0
        assert_eq!(samples, [100, 200, 216, 216]);
    }

    #[test]
    fn errors_are_sdl_messages() {
        assert_eq!(
            load(b"RIFX\0\0\0\0WAVE".to_vec()).unwrap_err(),
            "Could not find RIFF or WAVE identifiers (not a Waveform file)"
        );
        assert_eq!(
            load(b"RIF".to_vec()).unwrap_err(),
            "Could not read RIFF header"
        );
        assert_eq!(
            load(riff(&[(b"data", vec![0; 4])])).unwrap_err(),
            "Missing fmt chunk in WAVE file"
        );
        let w = wav(PCM_CODE, 1, 8000, 12, 2, &[0; 4]);
        assert_eq!(load(w).unwrap_err(), "12-bit PCM format not supported");
        let w = wav(PCM_CODE, 0, 8000, 16, 2, &[0; 4]);
        assert_eq!(load(w).unwrap_err(), "Invalid number of channels");
        assert_eq!(
            load_wav("/nonexistent/x.wav").unwrap_err(),
            "Couldn't open /nonexistent/x.wav"
        );
    }

    #[test]
    fn truncated_data_chunk_keeps_whole_frames() {
        let mut f = wav(PCM_CODE, 2, 8000, 16, 4, &s16(&[1, 2, 3, 4]));
        f.truncate(f.len() - 3);
        let w = load(f).unwrap();
        assert_eq!(w.data, s16(&[1, 2]));
    }

    #[test]
    fn unknown_chunks_are_skipped_with_padding() {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&PCM_CODE.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&8000u32.to_le_bytes());
        fmt.extend_from_slice(&16000u32.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        let f = riff(&[
            (b"LIST", vec![1, 2, 3]),
            (b"fmt ", fmt),
            (b"data", s16(&[9])),
        ]);
        assert_eq!(load(f).unwrap().data, s16(&[9]));
    }
}
