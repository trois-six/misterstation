//! The decoders of the network streams: an endless, unseekable [`Read`]
//! turned into packets of samples ([`PacketDecoder`]), on the music
//! thread.
//!
//! | format | decoder | build |
//! |---|---|---|
//! | MP3 (MPEG layer III) | `nanomp3` | feature `music` |
//! | FLAC | `claxon` | feature `music` |
//! | Ogg Vorbis | `lewton`, packets cut by [`OggPackets`] | feature `music` |
//! | AAC, HE-AAC (ADTS) | FFmpeg's `aac`, frames cut by [`AdtsDecoder`] | feature `ffmpeg` |
//! | Ogg Opus | FFmpeg's `opus`, packets cut by [`OggPackets`] | feature `ffmpeg` |
//!
//! No pure-Rust AAC or Opus decoder under a permissive license plays
//! HE-AAC; the FFmpeg the video player links (the DE10-Nano's static
//! build included) already holds both, so they cost no new dependency.
//! HLS playlists, MP4 files and AAC in LATM are not played: a station
//! that has only that is skipped, and Plex and Jellyfin convert.
//!
//! The format is found from the first bytes, then from the
//! `Content-Type` (a radio is joined in the middle of a frame). All input
//! is untrusted: every length is checked against what was read and
//! bounded ([`MAX_JUNK`], [`MAX_OGG_PACKET`]).

use std::io::{self, Read};

use super::icy::Titles;
use super::net::{Result, StreamError};
use crate::core::audio::music::PacketDecoder;

/// Bytes read ahead by a decoder.
const WINDOW: usize = 16 * 1024;
/// Bytes skipped looking for a frame before the stream is given up.
#[cfg(any(feature = "music", feature = "ffmpeg"))]
const MAX_JUNK: usize = 256 * 1024;
/// The largest Ogg packet (a Vorbis setup header is a few KB; one with a
/// cover in its comments is larger).
#[cfg(any(feature = "music", feature = "ffmpeg"))]
const MAX_OGG_PACKET: usize = 1024 * 1024;

/// Whether AAC and Opus are played.
pub const HAS_AAC: bool = cfg!(feature = "ffmpeg");

/// A stream with a window of its next bytes.
pub struct Input {
    source: Box<dyn Read>,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
}

impl Input {
    pub fn new(source: Box<dyn Read>) -> Self {
        Self {
            source,
            buf: Vec::with_capacity(WINDOW),
            pos: 0,
            eof: false,
        }
    }

    /// The bytes read and not consumed.
    fn window(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    #[cfg(any(feature = "music", feature = "ffmpeg"))]
    fn consume(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.buf.len());
    }

    /// Reads until the window holds `want` bytes ([`WINDOW`] at most) or
    /// the stream ends; returns how many it holds.
    fn need(&mut self, want: usize) -> io::Result<usize> {
        let want = want.min(WINDOW);
        while self.buf.len() - self.pos < want && !self.eof {
            if self.pos > 0 {
                self.buf.drain(..self.pos);
                self.pos = 0;
            }
            let start = self.buf.len();
            self.buf.resize(WINDOW, 0);
            let read = loop {
                match self.source.read(&mut self.buf[start..]) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    r => break r,
                }
            };
            self.buf.truncate(start + *read.as_ref().unwrap_or(&0));
            self.eof = read? == 0;
        }
        Ok(self.buf.len() - self.pos)
    }
}

/// The rest of the stream, the window first.
impl Read for Input {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.need(1)? == 0 {
            return Ok(0);
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// What a stream starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mp3,
    Flac,
    Ogg,
    Aac,
    /// `.m3u` or `.pls`: the address of the stream.
    Playlist,
    Hls,
    /// Something known and not played.
    Other(&'static str),
}

/// The kind of a stream starting with `head`.
pub fn detect(head: &[u8], content_type: &str) -> Kind {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if head.starts_with(b"OggS") {
        return Kind::Ogg;
    }
    if head.starts_with(b"fLaC") {
        return Kind::Flac;
    }
    let text = head.trim_ascii_start();
    if text.starts_with(b"#EXTM3U") || text.starts_with(b"\xEF\xBB\xBF#EXTM3U") {
        let hls = text.windows(7).any(|w| w == b"#EXT-X-");
        return if hls { Kind::Hls } else { Kind::Playlist };
    }
    if text
        .get(..10)
        .is_some_and(|t| t.eq_ignore_ascii_case(b"[playlist]"))
    {
        return Kind::Playlist;
    }
    if head.get(4..8) == Some(b"ftyp") {
        return Kind::Other("MP4");
    }
    if text.starts_with(b"<") {
        return Kind::Other("a web page");
    }
    match mime.as_str() {
        "audio/aac" | "audio/aacp" | "audio/x-aac" | "audio/aac-adts" => return Kind::Aac,
        "application/vnd.apple.mpegurl" => return Kind::Hls,
        "audio/x-mpegurl"
        | "audio/mpegurl"
        | "application/x-mpegurl"
        | "audio/x-scpls"
        | "application/pls+xml" => return Kind::Playlist,
        "audio/mpeg" | "audio/mp3" | "audio/x-mpeg" | "audio/mpeg3" => return Kind::Mp3,
        "video/mp2t" => return Kind::Other("MPEG-TS"),
        _ => {}
    }
    if adts_frame(head).is_some() {
        Kind::Aac
    } else {
        Kind::Mp3
    }
}

/// The first address of an `.m3u` or `.pls` playlist.
pub fn playlist_url(text: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(text);
    text.lines().map(str::trim).find_map(|line| {
        let address = match line.split_once('=') {
            Some((key, value)) if key.trim().to_ascii_lowercase().starts_with("file") => {
                value.trim()
            }
            _ => line,
        };
        is_http(address).then(|| address.to_owned())
    })
}

/// Whether `url` is an HTTP address (a playlist can hold anything: a
/// `file://` never reads the card).
pub fn is_http(url: &str) -> bool {
    let scheme = |s: &str| {
        url.get(..s.len())
            .is_some_and(|u| u.eq_ignore_ascii_case(s))
    };
    scheme("http://") || scheme("https://")
}

/// An open stream.
pub enum Opened {
    Audio(Box<dyn PacketDecoder>, Kind),
    /// The stream is at this address.
    Moved(String),
}

/// Finds the format of `input` and opens its decoder. `titles` gets the
/// titles the stream itself holds (Ogg comments).
pub fn open(mut input: Input, content_type: &str, titles: &Titles) -> Result<Opened> {
    let offline = |e: io::Error| StreamError::Offline(e.kind().to_string());
    input.need(1024).map_err(offline)?;
    let kind = detect(input.window(), content_type);
    let decoder: std::result::Result<Box<dyn PacketDecoder>, String> = match kind {
        Kind::Playlist => {
            let mut text = Vec::new();
            input
                .take(64 * 1024)
                .read_to_end(&mut text)
                .map_err(offline)?;
            return playlist_url(&text)
                .map(Opened::Moved)
                .ok_or_else(|| StreamError::BadReply("empty playlist".to_owned()));
        }
        Kind::Hls => return Err(StreamError::Unsupported("HLS".to_owned())),
        Kind::Other(what) => return Err(StreamError::Unsupported(what.to_owned())),
        #[cfg(feature = "music")]
        Kind::Mp3 => native::Mp3Stream::open(input).map(|d| Box::new(d) as _),
        #[cfg(feature = "music")]
        Kind::Flac => native::FlacStream::open(input).map(|d| Box::new(d) as _),
        #[cfg(any(feature = "music", feature = "ffmpeg"))]
        Kind::Ogg => ogg::open(input, titles),
        #[cfg(feature = "ffmpeg")]
        Kind::Aac => ff::AdtsDecoder::open(input).map(|d| Box::new(d) as _),
        #[allow(unreachable_patterns)]
        _ => Err(format!("{kind:?} is not built in")),
    };
    let _ = titles;
    decoder
        .map(|d| Opened::Audio(d, kind))
        .map_err(StreamError::Unsupported)
}

/// The length and header size of the ADTS frame `data` starts with.
fn adts_frame(data: &[u8]) -> Option<usize> {
    let h = data.get(..7)?;
    // sync word, layer 0; a sampling index that exists
    if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 || (h[2] >> 2) & 15 > 12 {
        return None;
    }
    let len = usize::from(h[3] & 3) << 11 | usize::from(h[4]) << 3 | usize::from(h[5]) >> 5;
    let header = if h[1] & 1 == 0 { 9 } else { 7 };
    (len > header).then_some(len)
}

#[cfg(feature = "music")]
mod native {
    use super::{Input, MAX_JUNK, PacketDecoder, Read, io};
    use crate::core::audio::music::FlacDecoder;

    /// The bytes the MP3 decoder is given at least: it recognizes a frame
    /// by the ones after it, and takes a frame cut by the end of its
    /// input for junk (the largest frame is 1441 bytes).
    const MP3_AHEAD: usize = 6 * 1024;

    pub(super) struct Mp3Stream {
        input: Input,
        decoder: Box<nanomp3::Decoder>,
        pcm: Box<[i16; nanomp3::MAX_SAMPLES_PER_FRAME]>,
        /// The samples of `pcm` decoded by `open`, not returned yet.
        first: usize,
        rate: u32,
        channels: usize,
    }

    impl Mp3Stream {
        pub(super) fn open(mut input: Input) -> std::result::Result<Self, String> {
            skip_id3(&mut input)?;
            let mut this = Self {
                input,
                decoder: Box::new(nanomp3::Decoder::new()),
                pcm: Box::new([0; nanomp3::MAX_SAMPLES_PER_FRAME]),
                first: 0,
                rate: 0,
                channels: 0,
            };
            this.first = this.next_frame()?;
            if this.first == 0 {
                return Err("no MP3 frame".to_owned());
            }
            Ok(this)
        }

        /// Decodes the next frame into `pcm`: its samples, 0 at the end.
        fn next_frame(&mut self) -> std::result::Result<usize, String> {
            let mut junk = 0;
            loop {
                let have = self.input.need(MP3_AHEAD).map_err(|e| e.to_string())?;
                if have == 0 {
                    return Ok(0);
                }
                let (used, result) = self.decoder.decode(self.input.window(), &mut self.pcm[..]);
                self.input.consume(used);
                match result {
                    Ok(info) if info.samples_produced > 0 => {
                        self.rate = info.sample_rate;
                        self.channels = usize::from(info.channels.num());
                        return Ok(info.samples_produced * self.channels);
                    }
                    // the first frames of a stream joined on the way
                    Ok(_) | Err(nanomp3::DecodeError::ReservoirUnavailable(_)) if used > 0 => {}
                    _ => {
                        junk += used.max(1);
                        if used == 0 {
                            self.input.consume(1);
                        }
                        if junk > MAX_JUNK {
                            return Err("no MP3 frame".to_owned());
                        }
                    }
                }
            }
        }
    }

    impl PacketDecoder for Mp3Stream {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            self.channels
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
            let n = match std::mem::take(&mut self.first) {
                0 => self.next_frame()?,
                n => n,
            };
            out.extend_from_slice(&self.pcm[..n]);
            Ok(n > 0)
        }
    }

    /// Skips an ID3v2 tag (cover art included) without keeping it.
    fn skip_id3(input: &mut Input) -> std::result::Result<(), String> {
        let have = input.need(10).map_err(|e| e.to_string())?;
        let head = input.window();
        if have < 10 || !head.starts_with(b"ID3") {
            return Ok(());
        }
        let size = head[6..10]
            .iter()
            .fold(0u64, |n, b| n << 7 | u64::from(b & 0x7F));
        io::copy(&mut input.by_ref().take(10 + size), &mut io::sink())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// FLAC, as the local files' decoder reads it.
    pub(super) struct FlacStream(FlacDecoder<Input>);

    impl FlacStream {
        pub(super) fn open(input: Input) -> std::result::Result<Self, String> {
            FlacDecoder::open(input).map(Self)
        }
    }

    impl PacketDecoder for FlacStream {
        fn rate(&self) -> u32 {
            self.0.rate()
        }
        fn channels(&self) -> usize {
            self.0.channels()
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
            self.0.decode(out)
        }
    }
}

#[cfg(any(feature = "music", feature = "ffmpeg"))]
mod ogg {
    use super::super::net::clean_text;
    use super::{Input, MAX_JUNK, MAX_OGG_PACKET, PacketDecoder, Titles};

    /// A packet of the stream followed.
    pub(super) struct Packet {
        pub data: Vec<u8>,
        /// The first packet of a logical stream: a radio's next song.
        pub first: bool,
    }

    /// Cuts an Ogg stream in packets: one logical stream at a time, the
    /// next one when it starts (chained streams). The pages' checksums
    /// are not computed: TCP carries them.
    pub(super) struct OggPackets {
        input: Input,
        serial: Option<u32>,
        /// The segment sizes of the page being read, from `segment`.
        segments: Vec<u8>,
        segment: usize,
        /// The page belongs to the stream followed.
        ours: bool,
        starts_stream: bool,
        partial: Vec<u8>,
    }

    impl OggPackets {
        pub(super) fn new(input: Input) -> Self {
            Self {
                input,
                serial: None,
                segments: Vec::new(),
                segment: 0,
                ours: false,
                starts_stream: false,
                partial: Vec::new(),
            }
        }

        /// Reads the next page's header; false at the end.
        fn next_page(&mut self) -> std::result::Result<bool, String> {
            let mut junk = 0;
            loop {
                let have = self.input.need(27).map_err(|e| e.to_string())?;
                if have < 27 {
                    return Ok(false);
                }
                let window = self.input.window();
                if window.starts_with(b"OggS") && window[4] == 0 {
                    break;
                }
                let skip = window[1..]
                    .iter()
                    .position(|&c| c == b'O')
                    .map_or(window.len(), |i| i + 1);
                junk += skip;
                self.input.consume(skip);
                if junk > MAX_JUNK {
                    return Err("no Ogg page".to_owned());
                }
            }
            let header: [u8; 27] = self.input.window()[..27]
                .try_into()
                .map_err(|_| "no Ogg page".to_owned())?;
            let count = usize::from(header[26]);
            if self.input.need(27 + count).map_err(|e| e.to_string())? < 27 + count {
                return Ok(false);
            }
            self.segments.clear();
            self.segments
                .extend_from_slice(&self.input.window()[27..27 + count]);
            self.segment = 0;
            self.input.consume(27 + count);
            let continued = header[5] & 1 != 0;
            let starts = header[5] & 2 != 0;
            let serial = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
            if starts || self.serial.is_none() {
                self.serial = Some(serial);
                self.partial.clear();
            }
            self.ours = self.serial == Some(serial);
            if self.ours {
                self.starts_stream = starts;
                if !continued {
                    self.partial.clear();
                }
            }
            Ok(true)
        }

        /// The next packet, `None` at the end of the stream.
        pub(super) fn next(&mut self) -> std::result::Result<Option<Packet>, String> {
            loop {
                while let Some(&size) = self.segments.get(self.segment) {
                    self.segment += 1;
                    let len = usize::from(size);
                    if self.input.need(len).map_err(|e| e.to_string())? < len {
                        return Ok(None);
                    }
                    if self.ours {
                        if self.partial.len() + len > MAX_OGG_PACKET {
                            return Err("Ogg packet too large".to_owned());
                        }
                        self.partial.extend_from_slice(&self.input.window()[..len]);
                    }
                    self.input.consume(len);
                    if self.ours && size < 255 {
                        return Ok(Some(Packet {
                            data: std::mem::take(&mut self.partial),
                            first: std::mem::take(&mut self.starts_stream),
                        }));
                    }
                }
                if !self.next_page()? {
                    return Ok(None);
                }
            }
        }
    }

    /// `TITLE` and `ARTIST` of Vorbis comments, as the song's title.
    pub(super) fn comment_title<'a>(
        comments: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Option<String> {
        let (mut title, mut artist) = (String::new(), String::new());
        for (key, value) in comments {
            if key.eq_ignore_ascii_case("title") {
                title = clean_text(value);
            } else if key.eq_ignore_ascii_case("artist") {
                artist = clean_text(value);
            }
        }
        match (title.is_empty(), artist.is_empty()) {
            (true, _) => None,
            (false, true) => Some(title),
            (false, false) => Some(format!("{artist} - {title}")),
        }
    }

    /// Opens the decoder of an Ogg stream from its first packet.
    pub(super) fn open(
        input: Input,
        titles: &Titles,
    ) -> std::result::Result<Box<dyn PacketDecoder>, String> {
        let mut packets = OggPackets::new(input);
        let first = packets.next()?.ok_or("empty Ogg stream")?.data;
        if first.starts_with(b"\x01vorbis") {
            #[cfg(feature = "music")]
            return Ok(Box::new(vorbis::VorbisStream::open(
                packets,
                &first,
                titles.clone(),
            )?));
        }
        if first.starts_with(b"OpusHead") {
            #[cfg(feature = "ffmpeg")]
            return Ok(Box::new(super::ff::OpusStream::open(
                packets,
                &first,
                titles.clone(),
            )?));
        }
        let _ = titles;
        Err("this Ogg stream".to_owned())
    }

    #[cfg(feature = "music")]
    mod vorbis {
        use lewton::audio::{PreviousWindowRight, read_audio_packet_generic};
        use lewton::header::{
            IdentHeader, SetupHeader, read_header_comment, read_header_ident, read_header_setup,
        };
        use lewton::samples::InterleavedSamples;

        use super::{OggPackets, PacketDecoder, Titles, comment_title};

        pub(in super::super) struct VorbisStream {
            packets: OggPackets,
            ident: IdentHeader,
            setup: SetupHeader,
            previous: PreviousWindowRight,
            titles: Titles,
        }

        /// The three headers of a logical stream, the first one read.
        fn headers(
            packets: &mut OggPackets,
            first: &[u8],
            titles: &Titles,
        ) -> std::result::Result<(IdentHeader, SetupHeader), String> {
            let mut next = || {
                packets
                    .next()?
                    .ok_or_else(|| "cut Vorbis header".to_owned())
            };
            let ident = read_header_ident(first).map_err(|e| format!("{e:?}"))?;
            if ident.audio_channels == 0 || ident.audio_sample_rate == 0 {
                return Err("bad Vorbis header".to_owned());
            }
            if let Ok(comments) = read_header_comment(&next()?.data)
                && let Some(title) = comment_title(
                    comments
                        .comment_list
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str())),
                )
            {
                titles.set(title);
            }
            let setup = read_header_setup(
                &next()?.data,
                ident.audio_channels,
                (ident.blocksize_0, ident.blocksize_1),
            )
            .map_err(|e| format!("{e:?}"))?;
            Ok((ident, setup))
        }

        impl VorbisStream {
            pub(super) fn open(
                mut packets: OggPackets,
                first: &[u8],
                titles: Titles,
            ) -> std::result::Result<Self, String> {
                let (ident, setup) = headers(&mut packets, first, &titles)?;
                Ok(Self {
                    packets,
                    ident,
                    setup,
                    previous: PreviousWindowRight::new(),
                    titles,
                })
            }
        }

        impl PacketDecoder for VorbisStream {
            fn rate(&self) -> u32 {
                self.ident.audio_sample_rate
            }
            fn channels(&self) -> usize {
                usize::from(self.ident.audio_channels)
            }
            fn decode(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
                let Some(packet) = self.packets.next()? else {
                    return Ok(false);
                };
                if packet.first {
                    let (ident, setup) = headers(&mut self.packets, &packet.data, &self.titles)?;
                    self.ident = ident;
                    self.setup = setup;
                    self.previous = PreviousWindowRight::new();
                    return Ok(true);
                }
                // a broken packet is a gap, as in the other formats
                if let Ok(samples) = read_audio_packet_generic::<InterleavedSamples<i16>>(
                    &self.ident,
                    &self.setup,
                    &packet.data,
                    &mut self.previous,
                ) {
                    out.extend_from_slice(&samples.samples);
                }
                Ok(true)
            }
        }
    }
}

#[cfg(feature = "ffmpeg")]
mod ff {
    use super::ogg::{OggPackets, comment_title};
    use super::{Input, MAX_JUNK, PacketDecoder, Titles, adts_frame};
    use crate::core::video::ffmpeg_sys::{AudioCodec, AudioCodecId};

    /// Broken frames in a row before the stream is given up.
    const MAX_BROKEN: u32 = 200;

    pub(super) struct AdtsDecoder {
        input: Input,
        codec: AudioCodec,
        rate: u32,
        /// The samples decoded by `open`.
        first: Vec<i16>,
    }

    impl AdtsDecoder {
        pub(super) fn open(input: Input) -> std::result::Result<Self, String> {
            let codec = AudioCodec::open(AudioCodecId::Aac, &[]).ok_or("no AAC decoder")?;
            let mut this = Self {
                input,
                codec,
                rate: 0,
                first: Vec::new(),
            };
            // the rate of HE-AAC is only known once it is decoded
            let mut first = Vec::new();
            while first.is_empty() {
                if !this.decode_frame(&mut first)? {
                    return Err("no AAC frame".to_owned());
                }
            }
            this.first = first;
            Ok(this)
        }

        /// Decodes the next ADTS frame; false at the end.
        fn decode_frame(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
            let (mut junk, mut broken) = (0, 0);
            loop {
                let have = self.input.need(7).map_err(|e| e.to_string())?;
                if have < 7 {
                    return Ok(false);
                }
                let frame = adts_frame(self.input.window());
                // a frame is followed by another one (or by the end)
                let frame = match frame {
                    Some(len) => {
                        let have = self.input.need(len + 7).map_err(|e| e.to_string())?;
                        let window = self.input.window();
                        if have < len {
                            return Ok(false);
                        }
                        (have < len + 7 || adts_frame(&window[len..]).is_some()).then_some(len)
                    }
                    None => None,
                };
                let Some(len) = frame else {
                    let window = self.input.window();
                    let skip = window[1..]
                        .iter()
                        .position(|&c| c == 0xFF)
                        .map_or(window.len(), |i| i + 1);
                    junk += skip;
                    self.input.consume(skip);
                    if junk > MAX_JUNK {
                        return Err("no AAC frame".to_owned());
                    }
                    continue;
                };
                let sent = self.codec.send(&self.input.window()[..len]);
                self.input.consume(len);
                if sent {
                    while let Some(rate) = self.codec.receive(out) {
                        self.rate = rate;
                    }
                    return Ok(true);
                }
                broken += 1;
                if broken > MAX_BROKEN {
                    return Err("broken AAC stream".to_owned());
                }
            }
        }
    }

    impl PacketDecoder for AdtsDecoder {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            2
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
            if !self.first.is_empty() {
                out.append(&mut self.first);
                return Ok(true);
            }
            self.decode_frame(out)
        }
    }

    pub(super) struct OpusStream {
        packets: OggPackets,
        codec: AudioCodec,
        rate: u32,
        titles: Titles,
    }

    /// Opens the decoder of a logical stream (its header read), and reads
    /// its comments.
    fn start(
        packets: &mut OggPackets,
        head: &[u8],
        titles: &Titles,
    ) -> std::result::Result<AudioCodec, String> {
        if head.len() < 19 {
            return Err("bad Opus header".to_owned());
        }
        let codec = AudioCodec::open(AudioCodecId::Opus, head).ok_or("no Opus decoder")?;
        let tags = packets.next()?.ok_or("cut Opus header")?.data;
        if let Some(title) =
            comment_title(opus_tags(&tags).iter().filter_map(|c| c.split_once('=')))
        {
            titles.set(title);
        }
        Ok(codec)
    }

    /// The comments of an `OpusTags` packet (64 at most).
    pub(super) fn opus_tags(packet: &[u8]) -> Vec<String> {
        fn chunk<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
            let len = number(data)?;
            let (value, rest) = data.split_at_checked(len)?;
            *data = rest;
            Some(value)
        }
        fn number(data: &mut &[u8]) -> Option<usize> {
            let (len, rest) = data.split_first_chunk::<4>()?;
            *data = rest;
            usize::try_from(u32::from_le_bytes(*len)).ok()
        }
        let mut out = Vec::new();
        let Some(mut data) = packet.strip_prefix(b"OpusTags") else {
            return out;
        };
        if chunk(&mut data).is_none() {
            return out;
        }
        let count = number(&mut data).unwrap_or(0).min(64);
        for _ in 0..count {
            let Some(comment) = chunk(&mut data) else {
                break;
            };
            // (a cover is not text)
            if comment.len() <= 4096 {
                out.push(String::from_utf8_lossy(comment).into_owned());
            }
        }
        out
    }

    impl OpusStream {
        pub(super) fn open(
            mut packets: OggPackets,
            head: &[u8],
            titles: Titles,
        ) -> std::result::Result<Self, String> {
            let codec = start(&mut packets, head, &titles)?;
            Ok(Self {
                packets,
                codec,
                rate: 48000,
                titles,
            })
        }
    }

    impl PacketDecoder for OpusStream {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> usize {
            2
        }
        fn decode(&mut self, out: &mut Vec<i16>) -> std::result::Result<bool, String> {
            let Some(packet) = self.packets.next()? else {
                return Ok(false);
            };
            if packet.first {
                self.codec = start(&mut self.packets, &packet.data, &self.titles)?;
            } else if self.codec.send(&packet.data) {
                while let Some(rate) = self.codec.receive(out) {
                    self.rate = rate;
                }
            }
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests;
