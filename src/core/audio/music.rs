//! Background music streams (not in ES): what Batocera's `AudioManager`
//! gets from SDL_mixer's `Mix_LoadMUS` and its music decoders, re-made for
//! the DE10-Nano.
//!
//! A [`MusicStream`] decodes its file packet by packet while it plays, on
//! the audio thread (as SDL_mixer does in its mixing callback): only one
//! packet (an MP3 frame, a Vorbis packet, a FLAC block, 4096 WAV frames)
//! and the samples of one device chunk are in memory, never the track.
//! Each packet is turned into interleaved stereo (mono duplicated, the
//! first two channels of a multichannel stream kept) and, when the file is
//! not at 44.1 kHz, resampled by linear interpolation (SDL_mixer uses
//! SDL's sinc `SDL_AudioStream`, too heavy for a Cortex-A9 next to the
//! UI).
//!
//! Formats, detected from the first bytes like `Mix_LoadMUS` (the `.mp3`
//! extension when the start is not recognized):
//!
//! * WAV (PCM 8/16/24/32 bits, IEEE float, A-law, mu-law): always built;
//! * MP3 (`nanomp3`), Ogg Vorbis (`lewton`), FLAC (`claxon`): feature
//!   `music` (pure Rust, about 230 KB on armv7);
//! * Opus and the tracker formats (MOD, XM, S3M, IT...) that SDL_mixer
//!   plays are not supported: they fail to open, and the playlist moves on
//!   to another song as with any file SDL_mixer cannot load.
//!
//! [`decode_all`] decodes a whole short file for `Sound` (Batocera's
//! `Mix_LoadWAV` also loads Ogg, MP3 and FLAC navigation sounds).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use super::linear_resampler::LinearResampler;

/// Rate of the samples a stream produces (the `AudioManager` device's).
pub const MUSIC_RATE: u32 = 44100;

/// The extensions Batocera counts as music (`Utils::FileSystem::isAudio`).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    ".mp3", ".wav", ".ogg", ".flac", ".mod", ".xm", ".stm", ".s3m", ".far", ".it", ".669", ".mtm",
    ".opus",
];

/// `Utils::FileSystem::isAudio`: the (case-insensitive) extension is one
/// of [`AUDIO_EXTENSIONS`].
pub fn is_audio(path: &str) -> bool {
    let ext = crate::core::utils::file_system_util::get_extension(path).to_ascii_lowercase();
    AUDIO_EXTENSIONS.contains(&ext.as_str())
}

/// A packet decoder: one compressed format.
pub trait PacketDecoder {
    /// Sample rate, in Hz (of the last packet: a radio may change it).
    fn rate(&self) -> u32;
    /// Interleaved channels (of the last packet).
    fn channels(&self) -> usize;
    /// Appends the next packet's interleaved samples to `out`; `false` at
    /// the end of the stream.
    fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String>;
}

/// A container recognized by [`detect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Mp3,
    Vorbis,
    Flac,
}

/// The format of a file starting with `head` (12 bytes or less), like
/// SDL_mixer's `detect_music_type`: magic numbers first, then the `.mp3`
/// extension (MP3 files may start with anything).
pub fn detect(head: &[u8], path: &str) -> Option<Format> {
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        return Some(Format::Wav);
    }
    if head.starts_with(b"OggS") {
        return Some(Format::Vorbis);
    }
    if head.starts_with(b"fLaC") {
        return Some(Format::Flac);
    }
    if head.starts_with(b"ID3") || (head.len() >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0) {
        return Some(Format::Mp3);
    }
    let ext = crate::core::utils::file_system_util::get_extension(path).to_ascii_lowercase();
    (ext == ".mp3").then_some(Format::Mp3)
}

/// A decoder the audio thread takes from the UI thread.
pub type FileDecoder = dyn PacketDecoder + Send;

/// Opens the decoder of `path`.
fn open_decoder(path: &str) -> Result<Box<FileDecoder>, String> {
    let mut file = File::open(path).map_err(|e| format!("Couldn't open '{path}': {e}"))?;
    let mut head = [0u8; 12];
    let n = read_up_to(&mut file, &mut head).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let Some(format) = detect(&head[..n], path) else {
        return Err("Unrecognized audio format".into());
    };
    match format {
        Format::Wav => Ok(Box::new(WavDecoder::open(file)?)),
        #[cfg(feature = "music")]
        Format::Mp3 => Ok(Box::new(codecs::Mp3Decoder::open(file)?)),
        #[cfg(feature = "music")]
        Format::Vorbis => Ok(Box::new(codecs::VorbisDecoder::open(file)?)),
        #[cfg(feature = "music")]
        Format::Flac => Ok(Box::new(codecs::FlacDecoder::open(file)?)),
        #[cfg(not(feature = "music"))]
        other => Err(format!("{other:?} support is not built in")),
    }
}

/// Reads until `buf` is full or the end of the file; returns the count.
fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// A song being played: packets decoded on demand into 44.1 kHz stereo.
///
/// `D` is the decoder: a file's by default; the network music's stay on
/// the thread that made them (see `core::streaming`).
pub struct MusicStream<D: PacketDecoder + ?Sized = FileDecoder> {
    decoder: Box<D>,
    /// The last packet, as decoded.
    packet: Vec<i16>,
    /// The last packet in stereo (when the stream is not).
    stereo: Vec<i16>,
    /// Samples ready to be played, from `ready_pos`.
    ready: Vec<i16>,
    ready_pos: usize,
    resampler: Option<LinearResampler>,
    /// The rate `resampler` converts from.
    rate: u32,
    ended: bool,
}

impl MusicStream {
    /// `Mix_LoadMUS`: opens `path` and reads its headers (no audio is
    /// decoded yet). The error is SDL_mixer's kind of message.
    pub fn open(path: &str) -> Result<Self, String> {
        Self::from_decoder(open_decoder(path)?)
    }
}

impl<D: PacketDecoder + ?Sized> MusicStream<D> {
    pub(crate) fn from_decoder(decoder: Box<D>) -> Result<Self, String> {
        let rate = decoder.rate();
        let channels = decoder.channels();
        if rate == 0 || channels == 0 {
            return Err("Invalid audio stream".into());
        }
        Ok(Self {
            decoder,
            packet: Vec::new(),
            stereo: Vec::new(),
            ready: Vec::new(),
            ready_pos: 0,
            resampler: Self::resampler(rate),
            rate,
            ended: false,
        })
    }

    fn resampler(rate: u32) -> Option<LinearResampler> {
        (rate != MUSIC_RATE).then(|| LinearResampler::new(rate, MUSIC_RATE, 4096))
    }

    /// Fills `out` with interleaved stereo samples at [`MUSIC_RATE`];
    /// returns how many were written, fewer than `out.len()` only once the
    /// stream ended (or failed: the error is logged and the song ends).
    pub fn fill(&mut self, out: &mut [i16]) -> usize {
        let mut written = 0;
        while written < out.len() {
            if self.ready_pos < self.ready.len() {
                let n = (out.len() - written).min(self.ready.len() - self.ready_pos);
                out[written..written + n]
                    .copy_from_slice(&self.ready[self.ready_pos..self.ready_pos + n]);
                written += n;
                self.ready_pos += n;
                continue;
            }
            if self.ended {
                break;
            }
            self.ready.clear();
            self.ready_pos = 0;
            self.packet.clear();
            match self.decoder.decode(&mut self.packet) {
                Ok(true) => {}
                Ok(false) => {
                    self.ended = true;
                    continue;
                }
                Err(e) => {
                    log::error!("Music decoding error: {e}");
                    self.ended = true;
                    continue;
                }
            }
            // a radio's next song may have another format
            let (rate, channels) = (self.decoder.rate(), self.decoder.channels());
            if rate == 0 || channels == 0 {
                self.ended = true;
                continue;
            }
            if rate != self.rate {
                self.resampler = Self::resampler(rate);
                self.rate = rate;
            }
            let stereo: &[i16] = if channels == 2 {
                &self.packet
            } else {
                self.stereo.clear();
                for frame in self.packet.chunks_exact(channels) {
                    let l = frame[0];
                    let r = if channels == 1 { l } else { frame[1] };
                    self.stereo.extend_from_slice(&[l, r]);
                }
                &self.stereo
            };
            match self.resampler.as_mut() {
                Some(r) => self.ready.extend_from_slice(r.process(stereo)),
                None => self.ready.extend_from_slice(stereo),
            }
        }
        written
    }

    /// Whether every sample was returned.
    pub fn is_ended(&self) -> bool {
        self.ended && self.ready_pos >= self.ready.len()
    }
}

/// A whole short file decoded (navigation sounds): interleaved S16LE
/// samples at the file's own rate and channel count.
pub struct Decoded {
    pub channels: u8,
    pub freq: i32,
    pub data: Vec<u8>,
}

/// Decodes every sample of `path` (any format [`MusicStream`] reads); an
/// error once they take more than `max_bytes`.
pub fn decode_all(path: &str, max_bytes: usize) -> Result<Decoded, String> {
    let mut decoder = open_decoder(path)?;
    let channels = decoder.channels();
    let rate = decoder.rate();
    if channels == 0 || channels > u8::MAX as usize || rate == 0 || rate > i32::MAX as u32 {
        return Err("Invalid audio stream".into());
    }
    let mut samples = Vec::new();
    loop {
        let more = decoder.decode(&mut samples)?;
        if samples.len() * 2 > max_bytes {
            return Err("Sound too large".into());
        }
        if !more {
            break;
        }
    }
    Ok(Decoded {
        channels: channels as u8,
        freq: rate as i32,
        data: samples.iter().flat_map(|s| s.to_le_bytes()).collect(),
    })
}

// WAV ------------------------------------------------------------------------

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_ALAW: u16 = 6;
const WAVE_FORMAT_MULAW: u16 = 7;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// Frames decoded per packet.
const WAV_PACKET_FRAMES: usize = 4096;

/// A WAV file read as it plays (SDL_mixer's `music_wav.c`; ES's
/// `SDL_LoadWAV` port reads whole files, fine for sounds, not for songs).
struct WavDecoder {
    file: File,
    tag: u16,
    bits: u16,
    channels: u16,
    rate: u32,
    /// Bytes of the data chunk not read yet.
    remaining: u64,
    buf: Vec<u8>,
}

impl WavDecoder {
    fn open(mut file: File) -> Result<Self, String> {
        let err = |e: io::Error| e.to_string();
        let mut riff = [0u8; 12];
        file.read_exact(&mut riff).map_err(err)?;
        if &riff[..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
            return Err("Unknown WAVE format".into());
        }
        let mut fmt: Option<(u16, u16, u32, u16)> = None;
        loop {
            let mut header = [0u8; 8];
            file.read_exact(&mut header)
                .map_err(|_| "Couldn't find data chunk".to_string())?;
            let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            match &header[..4] {
                b"fmt " => {
                    let mut f = vec![0u8; (size as usize).min(40)];
                    file.read_exact(&mut f).map_err(err)?;
                    if f.len() < 16 {
                        return Err("Unknown WAVE format".into());
                    }
                    let u16_at = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
                    let mut tag = u16_at(0);
                    if tag == WAVE_FORMAT_EXTENSIBLE && f.len() >= 26 {
                        // the sub-format GUID starts with the format tag
                        tag = u16_at(24);
                    }
                    let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                    fmt = Some((tag, u16_at(2), rate, u16_at(14)));
                    let rest = i64::from(size) - f.len() as i64 + i64::from(size & 1);
                    file.seek(SeekFrom::Current(rest)).map_err(err)?;
                }
                b"data" => {
                    let Some((tag, channels, rate, bits)) = fmt else {
                        return Err("Couldn't find fmt chunk".into());
                    };
                    let supported = match tag {
                        WAVE_FORMAT_PCM => matches!(bits, 8 | 16 | 24 | 32),
                        WAVE_FORMAT_IEEE_FLOAT => bits == 32,
                        WAVE_FORMAT_ALAW | WAVE_FORMAT_MULAW => bits == 8,
                        _ => false,
                    };
                    if !supported || channels == 0 || rate == 0 {
                        return Err(format!("Unknown WAVE data format: 0x{tag:04x}"));
                    }
                    // streamed WAVs leave the size at 0 or -1
                    let remaining = if size == 0 || size == u32::MAX {
                        u64::MAX
                    } else {
                        u64::from(size)
                    };
                    return Ok(Self {
                        file,
                        tag,
                        bits,
                        channels,
                        rate,
                        remaining,
                        buf: Vec::new(),
                    });
                }
                _ => {
                    let skip = i64::from(size) + i64::from(size & 1);
                    file.seek(SeekFrom::Current(skip)).map_err(err)?;
                }
            }
        }
    }

    fn frame_bytes(&self) -> usize {
        self.channels as usize * (self.bits as usize / 8)
    }
}

impl PacketDecoder for WavDecoder {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels as usize
    }

    fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String> {
        let frame = self.frame_bytes();
        let want = (WAV_PACKET_FRAMES * frame).min(self.remaining.min(usize::MAX as u64) as usize);
        let want = want - want % frame;
        if want == 0 {
            return Ok(false);
        }
        self.buf.resize(want, 0);
        let n = read_up_to(&mut self.file, &mut self.buf).map_err(|e| e.to_string())?;
        let n = n - n % frame;
        if n == 0 {
            return Ok(false);
        }
        if self.remaining != u64::MAX {
            self.remaining -= n as u64;
        }
        let data = &self.buf[..n];
        match (self.tag, self.bits) {
            (WAVE_FORMAT_PCM, 8) => out.extend(data.iter().map(|&b| ((b as i16) - 128) << 8)),
            (WAVE_FORMAT_PCM, 16) => out.extend(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes([c[0], c[1]])),
            ),
            (WAVE_FORMAT_PCM, 24) => out.extend(
                data.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes([c[1], c[2]])),
            ),
            (WAVE_FORMAT_PCM, _) => out.extend(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes([c[2], c[3]])),
            ),
            (WAVE_FORMAT_IEEE_FLOAT, _) => out.extend(data.as_chunks::<4>().0.iter().map(|c| {
                let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                (v.clamp(-1.0, 1.0) * 32767.0) as i16
            })),
            (WAVE_FORMAT_ALAW, _) => out.extend(data.iter().map(|&b| super::wave::alaw_to_s16(b))),
            _ => out.extend(data.iter().map(|&b| super::wave::mulaw_to_s16(b))),
        }
        Ok(true)
    }
}

// MP3, Ogg Vorbis, FLAC (feature `music`) -------------------------------------

#[cfg(feature = "music")]
pub(crate) use codecs::FlacDecoder;

#[cfg(feature = "music")]
mod codecs {
    use std::fs::File;
    use std::io::BufReader;

    use super::PacketDecoder;

    /// MP3 through `nanomp3` (minimp3's decoder): one frame per packet.
    /// The file is not scanned for its length at open (one read of the
    /// head only).
    pub(super) struct Mp3Decoder {
        reader: nanomp3::Reader<File, i16>,
        rate: u32,
        channels: usize,
    }

    impl Mp3Decoder {
        pub(super) fn open(file: File) -> Result<Self, String> {
            let reader = nanomp3::Reader::<_, i16>::with_options(
                file,
                nanomp3::Options::default().skip_scan(true),
            )
            .map_err(|e| e.to_string())?;
            let channels = reader
                .channels()
                .ok_or_else(|| "MP3 file has no audio".to_string())?
                .num() as usize;
            let rate = reader.sample_rate();
            Ok(Self {
                reader,
                rate,
                channels,
            })
        }
    }

    impl PacketDecoder for Mp3Decoder {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            self.channels
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String> {
            match self.reader.read_frame() {
                Ok(Some(samples)) => {
                    out.extend_from_slice(samples);
                    Ok(true)
                }
                Ok(None) => Ok(false),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    /// Ogg Vorbis through `lewton`: one Vorbis packet per packet.
    pub(super) struct VorbisDecoder {
        reader: lewton::inside_ogg::OggStreamReader<BufReader<File>>,
    }

    impl VorbisDecoder {
        pub(super) fn open(file: File) -> Result<Self, String> {
            let reader = lewton::inside_ogg::OggStreamReader::new(BufReader::new(file))
                .map_err(|e| format!("Not an Ogg Vorbis audio stream: {e:?}"))?;
            Ok(Self { reader })
        }
    }

    impl PacketDecoder for VorbisDecoder {
        fn rate(&self) -> u32 {
            self.reader.ident_hdr.audio_sample_rate
        }
        fn channels(&self) -> usize {
            self.reader.ident_hdr.audio_channels as usize
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String> {
            match self.reader.read_dec_packet_itl() {
                Ok(Some(samples)) => {
                    out.extend_from_slice(&samples);
                    Ok(true)
                }
                Ok(None) => Ok(false),
                Err(e) => Err(format!("{e:?}")),
            }
        }
    }

    /// FLAC through `claxon`: one block per packet, the block buffer
    /// reused.
    pub(crate) struct FlacDecoder<R: std::io::Read = File> {
        reader: claxon::FlacReader<R>,
        rate: u32,
        channels: usize,
        bits: u32,
        buffer: Vec<i32>,
    }

    impl<R: std::io::Read> FlacDecoder<R> {
        pub(crate) fn open(input: R) -> Result<Self, String> {
            let reader = claxon::FlacReader::new(input).map_err(|e| e.to_string())?;
            let info = reader.streaminfo();
            Ok(Self {
                reader,
                rate: info.sample_rate,
                channels: info.channels as usize,
                bits: info.bits_per_sample,
                buffer: Vec::new(),
            })
        }
    }

    impl<R: std::io::Read> PacketDecoder for FlacDecoder<R> {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            self.channels
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String> {
            let buffer = std::mem::take(&mut self.buffer);
            match self.reader.blocks().read_next_or_eof(buffer) {
                Ok(Some(block)) => {
                    let channels = (block.channels() as usize).min(self.channels);
                    let to_i16 = |v: i32| -> i16 {
                        if self.bits > 16 {
                            (v >> (self.bits - 16)) as i16
                        } else {
                            (v << (16 - self.bits)) as i16
                        }
                    };
                    for i in 0..block.duration() {
                        for ch in 0..self.channels {
                            let ch = ch.min(channels.saturating_sub(1)) as u32;
                            out.push(to_i16(block.sample(ch, i)));
                        }
                    }
                    self.buffer = block.into_buffer();
                    Ok(true)
                }
                Ok(None) => Ok(false),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::audio::wave::test_util::{s16, wav};

    /// A decoder of fixed packets (tests of the stream logic).
    pub(crate) struct Packets {
        pub rate: u32,
        pub channels: usize,
        pub packets: Vec<Vec<i16>>,
        pub fail_at_end: bool,
    }

    impl PacketDecoder for Packets {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            self.channels
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> Result<bool, String> {
            if self.packets.is_empty() {
                return if self.fail_at_end {
                    Err("broken".into())
                } else {
                    Ok(false)
                };
            }
            out.extend_from_slice(&self.packets.remove(0));
            Ok(true)
        }
    }

    fn stream(rate: u32, channels: usize, packets: Vec<Vec<i16>>) -> MusicStream {
        let decoder: Box<FileDecoder> = Box::new(Packets {
            rate,
            channels,
            packets,
            fail_at_end: false,
        });
        MusicStream::from_decoder(decoder).unwrap()
    }

    #[test]
    fn is_audio_matches_batocera_extensions() {
        assert!(is_audio("/m/a.MP3"));
        assert!(is_audio("/m/b.ogg"));
        assert!(is_audio("/m/c.669"));
        assert!(is_audio("/m/d.opus"));
        assert!(!is_audio("/m/favorites.m3u"));
        assert!(!is_audio("/m/cover.jpg"));
        assert!(!is_audio("/m/noext"));
    }

    #[test]
    fn formats_are_detected_by_magic_then_mp3_extension() {
        let mut riff = b"RIFF\0\0\0\0WAVE".to_vec();
        assert_eq!(detect(&riff, "x.ogg"), Some(Format::Wav));
        riff[8] = b'X';
        assert_eq!(detect(&riff, "x.wav"), None);
        assert_eq!(detect(b"OggS\0\x02", "x.mp3"), Some(Format::Vorbis));
        assert_eq!(detect(b"fLaC\0\0\0\x22", "x"), Some(Format::Flac));
        assert_eq!(detect(b"ID3\x04\0", "x.bin"), Some(Format::Mp3));
        assert_eq!(detect(&[0xFF, 0xFB, 0x90, 0x00], "x"), Some(Format::Mp3));
        assert_eq!(detect(b"junk junk", "song.MP3"), Some(Format::Mp3));
        assert_eq!(detect(b"junk junk", "song.mod"), None);
        assert_eq!(detect(b"", "song.xm"), None);
    }

    #[test]
    fn stereo_packets_are_split_across_fills() {
        let mut s = stream(44100, 2, vec![vec![1, 2, 3, 4], vec![5, 6]]);
        let mut out = [0i16; 4];
        assert_eq!(s.fill(&mut out[..2]), 2);
        assert_eq!(out[..2], [1, 2]);
        assert_eq!(s.fill(&mut out), 4);
        assert_eq!(out, [3, 4, 5, 6]);
        assert!(!s.is_ended());
        assert_eq!(s.fill(&mut out), 0);
        assert!(s.is_ended());
    }

    #[test]
    fn mono_is_duplicated_and_extra_channels_dropped() {
        let mut s = stream(44100, 1, vec![vec![10, -20]]);
        let mut out = [0i16; 6];
        assert_eq!(s.fill(&mut out), 4);
        assert_eq!(out[..4], [10, 10, -20, -20]);

        let mut s = stream(44100, 3, vec![vec![1, 2, 3, 4, 5, 6]]);
        assert_eq!(s.fill(&mut out), 4);
        assert_eq!(out[..4], [1, 2, 4, 5]);
    }

    #[test]
    fn other_rates_are_resampled_to_44100() {
        let packet = vec![1000i16; 2 * 4800];
        let mut s = stream(48000, 2, vec![packet.clone(), packet]);
        let mut out = vec![0i16; 2 * 20000];
        let n = s.fill(&mut out) / 2;
        // 9600 frames at 48 kHz -> 8820 at 44.1 kHz
        assert!((n as i64 - 8820).abs() <= 2, "{n}");
        assert!(out[4..n * 2].iter().all(|&v| v == 1000));
    }

    #[test]
    fn decoding_errors_end_the_song() {
        let mut s = MusicStream::from_decoder(Box::new(Packets {
            rate: 44100,
            channels: 2,
            packets: vec![vec![7, 7]],
            fail_at_end: true,
        }))
        .unwrap();
        let mut out = [0i16; 8];
        assert_eq!(s.fill(&mut out), 2);
        assert!(s.is_ended());
        assert!(
            MusicStream::from_decoder(Box::new(Packets {
                rate: 0,
                channels: 2,
                packets: vec![],
                fail_at_end: false,
            }))
            .is_err()
        );
    }

    fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn wav_files_are_streamed() {
        let dir = tempfile::tempdir().unwrap();
        // 16-bit stereo, 10000 frames: three packets
        let samples: Vec<i16> = (0..20000).map(|i| (i % 3000) as i16).collect();
        let path = write(&dir, "a.wav", &wav(1, 2, 44100, 16, 4, &s16(&samples)));
        let mut s = MusicStream::open(&path).unwrap();
        let mut out = vec![0i16; 30000];
        assert_eq!(s.fill(&mut out), 20000);
        assert_eq!(out[..20000], samples[..]);
        assert!(s.is_ended());

        // 8-bit mono
        let path = write(&dir, "b.wav", &wav(1, 1, 44100, 8, 1, &[128, 255, 0]));
        let mut s = MusicStream::open(&path).unwrap();
        let n = s.fill(&mut out);
        assert_eq!(out[..n], [0, 0, 127 << 8, 127 << 8, -128 << 8, -128 << 8]);

        // float, with clipping
        let f: Vec<u8> = [0.5f32, -2.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let path = write(&dir, "c.wav", &wav(3, 1, 44100, 32, 4, &f));
        let mut s = MusicStream::open(&path).unwrap();
        let n = s.fill(&mut out);
        assert_eq!(out[..n], [16383, 16383, -32767, -32767]);

        // 24-bit keeps the top 16 bits
        let path = write(&dir, "d.wav", &wav(1, 1, 44100, 24, 3, &[0x11, 0x22, 0x33]));
        let mut s = MusicStream::open(&path).unwrap();
        let n = s.fill(&mut out);
        assert_eq!(out[..n], [0x3322, 0x3322]);

        // MS ADPCM is not a music format here
        let path = write(&dir, "e.wav", &wav(2, 1, 44100, 4, 256, &[0; 256]));
        assert!(MusicStream::open(&path).is_err());
    }

    #[test]
    fn open_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            MusicStream::open("/nonexistent/x.mp3")
                .err()
                .unwrap()
                .starts_with("Couldn't open")
        );
        let path = write(&dir, "x.xm", b"Extended Module: title");
        assert_eq!(
            MusicStream::open(&path).err().unwrap(),
            "Unrecognized audio format"
        );
        // a broken stream of a known format
        let path = write(&dir, "y.ogg", b"OggS garbage");
        assert!(MusicStream::open(&path).is_err());
    }

    /// `tests/fixtures/audio/<name>`: 0.5 s of 440 Hz (left) and 660 Hz
    /// (right) at 44.1 kHz, or 440 Hz mono at 22.05 kHz (`mono22.mp3`).
    #[cfg(feature = "music")]
    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/audio/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// Plays a whole fixture in device-sized chunks: (frames, peak of the
    /// left channel, peak of the right channel).
    #[cfg(feature = "music")]
    fn play_fixture(name: &str) -> (usize, i16, i16) {
        let mut s = MusicStream::open(&fixture(name)).unwrap();
        let mut out = vec![0i16; 4096 * 2];
        let (mut frames, mut left, mut right) = (0, 0i16, 0i16);
        loop {
            let n = s.fill(&mut out);
            for f in out[..n].as_chunks::<2>().0 {
                left = left.max(f[0].saturating_abs());
                right = right.max(f[1].saturating_abs());
            }
            frames += n / 2;
            if n < out.len() {
                break;
            }
        }
        assert!(s.is_ended());
        (frames, left, right)
    }

    #[cfg(feature = "music")]
    #[test]
    fn compressed_formats_decode_to_44100_stereo() {
        for name in ["tone.mp3", "tone.ogg", "tone.flac", "mono22.mp3"] {
            let (frames, left, right) = play_fixture(name);
            // 0.5 s (MP3 encoders may pad a frame)
            assert!((22000..=26000).contains(&frames), "{name}: {frames}");
            assert!(left > 2000 && right > 2000, "{name}: {left} {right}");
        }
        let d = decode_all(&fixture("tone.ogg"), usize::MAX).unwrap();
        assert_eq!((d.channels, d.freq), (2, 44100));
        assert!(
            (22000 * 4..=23300 * 4).contains(&d.data.len()),
            "{}",
            d.data.len()
        );
        let d = decode_all(&fixture("mono22.mp3"), usize::MAX).unwrap();
        assert_eq!((d.channels, d.freq), (1, 22050));
    }

    #[cfg(feature = "music")]
    #[test]
    fn fixture_titles() {
        use super::super::song_title::song_name;
        assert_eq!(song_name(&fixture("tone.mp3")), "Tone Title - Tone Artist");
        assert_eq!(song_name(&fixture("mono22.mp3")), "mono22");
        assert_eq!(song_name(&fixture("tone.ogg")), "tone");
    }

    #[test]
    fn decode_all_keeps_the_file_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "s.wav", &wav(1, 1, 22050, 16, 2, &s16(&[5, 6, 7])));
        let d = decode_all(&path, 6).unwrap();
        assert_eq!((d.channels, d.freq), (1, 22050));
        assert_eq!(d.data, s16(&[5, 6, 7]));
        // decoding stops past the limit
        assert_eq!(decode_all(&path, 4).err().unwrap(), "Sound too large");
    }
}
