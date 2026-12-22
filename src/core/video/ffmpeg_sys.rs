//! The C interface of `ffmpeg_shim.c` (compiled by `build.rs`), and a safe
//! owner of its handle.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::ffi::{CString, c_char, c_int};

#[repr(C)]
struct MsVideo {
    _private: [u8; 0],
}

#[repr(C)]
struct MsAudio {
    _private: [u8; 0],
}

/// `ms_video_info`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: c_int,
    pub height: c_int,
    pub has_audio: c_int,
    pub duration_us: i64,
}

unsafe extern "C" {
    fn ms_video_open(
        path: *const c_char,
        threads: c_int,
        skip_loop_filter: c_int,
        sws_flags: c_int,
        info: *mut VideoInfo,
    ) -> *mut MsVideo;
    fn ms_video_enable_audio(v: *mut MsVideo, out_rate: c_int) -> c_int;
    fn ms_video_next(
        v: *mut MsVideo,
        pts_us: *mut i64,
        duration_us: *mut i64,
        want_video: c_int,
    ) -> c_int;
    fn ms_video_convert(
        v: *mut MsVideo,
        dst: *mut u8,
        stride: c_int,
        out_w: c_int,
        out_h: c_int,
        flags: c_int,
    ) -> c_int;
    fn ms_video_yuv420(
        v: *mut MsVideo,
        planes: *mut *const u8,
        linesizes: *mut c_int,
        w: *mut c_int,
        h: *mut c_int,
    ) -> c_int;
    fn ms_video_convert_yuv420(
        v: *mut MsVideo,
        y: *mut u8,
        ys: c_int,
        u: *mut u8,
        vv: *mut u8,
        cs: c_int,
        out_w: c_int,
        out_h: c_int,
    ) -> c_int;
    fn ms_video_audio(v: *mut MsVideo, out: *mut i16, capacity: c_int, fresh: c_int) -> c_int;
    fn ms_video_rewind(v: *mut MsVideo) -> c_int;
    fn ms_video_close(v: *mut MsVideo);
    fn ms_audio_open(codec: c_int, extra: *const u8, extra_size: c_int) -> *mut MsAudio;
    fn ms_audio_send(a: *mut MsAudio, data: *const u8, size: c_int) -> c_int;
    fn ms_audio_receive(a: *mut MsAudio, out: *mut i16, capacity: c_int, rate: *mut c_int)
    -> c_int;
    fn ms_audio_close(a: *mut MsAudio);
}

/// libswscale's `SWS_FAST_BILINEAR`.
#[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
pub const SWS_FAST_BILINEAR: c_int = 1;
/// libswscale's `SWS_BILINEAR`.
#[cfg_attr(target_arch = "arm", allow(dead_code))]
pub const SWS_BILINEAR: c_int = 2;

/// The spare bytes kept after a converted frame for swscale's vector
/// writes past the last row (AVX-512 writes 64 bytes at a time; 256
/// covers a whole vector of every converter with room to spare).
pub const SWS_TAIL: usize = 256;

/// What [`Media::next`] produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoded {
    /// A video frame, with its PTS (negative when unknown) and duration
    /// (0 when unknown), in microseconds.
    Video { pts_us: i64, duration_us: i64 },
    /// An audio frame (see [`Media::audio`]), with its PTS (negative when
    /// unknown) in microseconds.
    Audio { pts_us: i64 },
    /// The end of the file.
    Eof,
    /// Nothing more without decoding a picture (asked for sound only: the
    /// video packets read ahead fill their queue, or the file ended).
    Blocked,
    /// A decoding error (FFmpeg error code).
    Error(i32),
}

/// The last video frame's planes, as the decoder left them (8-bit 4:2:0),
/// borrowed from the [`Media`] until its next call.
#[derive(Debug)]
pub struct Yuv420<'a> {
    pub width: u32,
    pub height: u32,
    /// `yuvj420p` (full range).
    pub full_range: bool,
    /// Y, U, V, each with its bytes per row.
    pub planes: [(&'a [u8], usize); 3],
}

/// The 4:2:0 planes [`Media::convert_yuv420`] writes: `width` x `height`
/// luma (`stride_y` bytes per row), half-size chroma (`stride_c`), one
/// after the other in `data`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Yuv420Layout {
    pub width: u32,
    pub height: u32,
    pub stride_y: usize,
    pub stride_c: usize,
}

impl Yuv420Layout {
    /// Bytes of the luma plane, then of each chroma plane; `None` when the
    /// three planes' bytes overflow `usize` (32-bit targets).
    pub fn plane_bytes(&self) -> Option<(usize, usize)> {
        let luma = self.stride_y.checked_mul(self.height as usize)?;
        let chroma = self
            .stride_c
            .checked_mul(self.height.div_ceil(2) as usize)?;
        // (all three, as `convert_yuv420` lays them out)
        luma.checked_add(chroma.checked_mul(2)?)?;
        Some((luma, chroma))
    }
}

/// An opened media file with its decoders.
pub struct Media {
    raw: *mut MsVideo,
    info: VideoInfo,
    /// [`convert`](Self::convert) scales and converts 4:2:0 planes in one
    /// pass ([`set_one_pass`](Self::set_one_pass)).
    one_pass: bool,
}

/// `ms_video_convert`'s flags: `0xAARRGGBB` texels, one pass.
const CONVERT_ARGB: c_int = 1;
const CONVERT_ONE_PASS: c_int = 2;

// SAFETY: the handle is only used by one thread at a time (it is moved to
// the decoder thread).
unsafe impl Send for Media {}

impl Media {
    /// Opens `path` and its best video stream (the parsing step: probing
    /// may read the file for a while). `None` without a video stream.
    pub fn open(path: &str, threads: i32, skip_loop_filter: bool, sws_flags: i32) -> Option<Self> {
        let c_path = CString::new(path).ok()?;
        let mut info = VideoInfo::default();
        // SAFETY: valid C string and out pointer.
        let raw = unsafe {
            ms_video_open(
                c_path.as_ptr(),
                threads,
                c_int::from(skip_loop_filter),
                sws_flags,
                &raw mut info,
            )
        };
        (!raw.is_null()).then_some(Self {
            raw,
            info,
            one_pass: false,
        })
    }

    pub fn info(&self) -> VideoInfo {
        self.info
    }

    /// Opens the audio decoder, resampling to stereo S16 at `rate`.
    pub fn enable_audio(&mut self, rate: i32) -> bool {
        // SAFETY: live handle.
        unsafe { ms_video_enable_audio(self.raw, rate) == 0 }
    }

    /// Decodes up to the next frame; without `want_video`, up to the next
    /// sound only, reading the file ahead (its video packets are queued
    /// for later, up to 128).
    pub fn next(&mut self, want_video: bool) -> Decoded {
        let (mut pts, mut dur) = (-1i64, 0i64);
        // SAFETY: live handle and out pointers.
        match unsafe {
            ms_video_next(
                self.raw,
                &raw mut pts,
                &raw mut dur,
                c_int::from(want_video),
            )
        } {
            0 => Decoded::Eof,
            1 => Decoded::Video {
                pts_us: pts,
                duration_us: dur,
            },
            2 => Decoded::Audio { pts_us: pts },
            3 => Decoded::Blocked,
            e => Decoded::Error(e),
        }
    }

    /// Scales the last video frame to `w`x`h` RGBA bytes into `dst`
    /// (`w * h * 4` bytes, as bytes or as words), or with `argb` to
    /// native-endian `0xAARRGGBB` texels (the renderer's). 8-bit 4:2:0 planes of another size are
    /// scaled first, then converted at the new size (libswscale's one pass
    /// that scales into packed RGB is about three times slower on the
    /// DE10-Nano), unless [`set_one_pass`](Self::set_one_pass) said so.
    ///
    /// swscale's SIMD converters write whole vectors: a row whose size is
    /// not a multiple of theirs is written past its end (into the next
    /// row, which is written after it). The last row's excess goes to
    /// [`SWS_TAIL`] bytes of spare capacity kept after the frame (never
    /// read); without them a 618-pixel wide frame corrupted the heap on
    /// x86-64.
    pub fn convert<T: bytemuck::Pod>(
        &mut self,
        dst: &mut Vec<T>,
        w: u32,
        h: u32,
        argb: bool,
    ) -> bool {
        // a size in bytes that wraps (32-bit targets) would pass the check
        // below with a small buffer
        let stride = w.checked_mul(4).and_then(|s| c_int::try_from(s).ok());
        let (Some(len), Some(stride)) = (super::rgba_bytes(w, h), stride) else {
            return false;
        };
        let size = std::mem::size_of::<T>().max(1);
        if dst.len().saturating_mul(size) < len || c_int::try_from(h).is_err() {
            return false;
        }
        // only grows: no allocation once the buffer has its tail
        dst.reserve((len + SWS_TAIL).div_ceil(size).saturating_sub(dst.len()));
        // SAFETY: dst holds h rows of w*4 bytes followed by at least
        // SWS_TAIL bytes of capacity, the most swscale writes past them
        // (bytes of plain data: any bit pattern is a valid `T`).
        unsafe {
            ms_video_convert(
                self.raw,
                dst.as_mut_ptr().cast::<u8>(),
                stride,
                w as c_int,
                h as c_int,
                if argb { CONVERT_ARGB } else { 0 }
                    | if self.one_pass { CONVERT_ONE_PASS } else { 0 },
            ) == 0
        }
    }

    /// [`convert`](Self::convert) scales and converts in one pass, as
    /// libswscale does (the tests' reference, the benches).
    #[cfg(test)]
    pub fn set_one_pass(&mut self, one_pass: bool) {
        self.one_pass = one_pass;
    }

    /// The last video frame's planes when they are 8-bit 4:2:0 (`yuv420p`,
    /// `yuvj420p`), else `None`.
    pub fn yuv420(&mut self) -> Option<Yuv420<'_>> {
        let mut planes = [std::ptr::null::<u8>(); 3];
        let mut lines: [c_int; 3] = [0; 3];
        let (mut w, mut h): (c_int, c_int) = (0, 0);
        // SAFETY: live handle and out pointers of the sizes the shim
        // writes (three planes).
        let full = unsafe {
            ms_video_yuv420(
                self.raw,
                planes.as_mut_ptr(),
                lines.as_mut_ptr(),
                &raw mut w,
                &raw mut h,
            )
        };
        if full < 0 || w <= 0 || h <= 0 {
            return None;
        }
        let (w, h) = (w as u32, h as u32);
        let mut out = [(&[][..], 0usize); 3];
        for (i, o) in out.iter_mut().enumerate() {
            let rows = if i == 0 { h } else { h.div_ceil(2) } as usize;
            let line = usize::try_from(lines[i]).ok().filter(|&l| l > 0)?;
            if planes[i].is_null() {
                return None;
            }
            // SAFETY: the frame's plane `i` holds `rows` rows of
            // `linesize` bytes (FFmpeg's layout of a decoded 4:2:0
            // picture, positive line sizes checked above); it stays
            // allocated until the next decoding call, which needs
            // `&mut self` while this borrow lives.
            *o = (
                unsafe { std::slice::from_raw_parts(planes[i], line * rows) },
                line,
            );
        }
        Some(Yuv420 {
            width: w,
            height: h,
            full_range: full == 1,
            planes: out,
        })
    }

    /// Scales and converts the last video frame to limited-range 4:2:0
    /// planes laid out as `layout` says, into `dst` (Y, then U, then V);
    /// `dst` keeps [`SWS_TAIL`] spare bytes after them for swscale's vector
    /// writes. False when it fails, or when the layout's size overflows
    /// `usize`.
    pub fn convert_yuv420(&mut self, dst: &mut Vec<u8>, layout: Yuv420Layout) -> bool {
        let Some((luma, chroma)) = layout.plane_bytes() else {
            return false;
        };
        // (`plane_bytes` checked this sum)
        let len = luma + 2 * chroma;
        if len.checked_add(SWS_TAIL).is_none() {
            return false;
        }
        let (Ok(ys), Ok(cs), Ok(w), Ok(h)) = (
            c_int::try_from(layout.stride_y),
            c_int::try_from(layout.stride_c),
            c_int::try_from(layout.width),
            c_int::try_from(layout.height),
        ) else {
            return false;
        };
        if layout.stride_y < layout.width as usize
            || layout.stride_c < layout.width.div_ceil(2) as usize
        {
            return false;
        }
        dst.clear();
        dst.resize(len, 0);
        dst.reserve(SWS_TAIL);
        let y = dst.as_mut_ptr();
        let (u, v) = (y.wrapping_add(luma), y.wrapping_add(luma + chroma));
        // SAFETY: dst holds the three planes back to back, followed by at
        // least SWS_TAIL bytes of capacity (the most swscale writes past
        // the last row); the strides cover the widths (checked above).
        unsafe { ms_video_convert_yuv420(self.raw, y, ys, u, v, cs, w, h) == 0 }
    }

    /// Resamples the last audio frame (`fresh`) or what the resampler kept
    /// into `out` (interleaved stereo); returns the number of frames.
    pub fn audio(&mut self, out: &mut [i16], fresh: bool) -> usize {
        let capacity = (out.len() / 2) as c_int;
        // SAFETY: out holds capacity stereo frames.
        let n = unsafe { ms_video_audio(self.raw, out.as_mut_ptr(), capacity, c_int::from(fresh)) };
        n.max(0) as usize
    }

    /// Goes back to the start of the file.
    pub fn rewind(&mut self) -> bool {
        // SAFETY: live handle.
        unsafe { ms_video_rewind(self.raw) == 0 }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by ms_video_open.
        unsafe { ms_video_close(self.raw) };
    }
}

/// The codecs of [`AudioCodec`] (`ms_audio_open`'s numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodecId {
    /// AAC-LC, HE-AAC and HE-AAC v2, in ADTS frames.
    Aac = 1,
    /// Opus, with its `OpusHead` as header.
    Opus = 2,
}

/// An audio decoder fed with packets, for streams cut in packets by safe
/// code (the network music). It stays on the thread that made it (no
/// `Send`).
pub struct AudioCodec {
    raw: *mut MsAudio,
}

impl AudioCodec {
    /// The most stereo frames a packet decodes to (an Opus packet: 120 ms
    /// at 48 kHz; an HE-AAC frame: 2048).
    pub const MAX_FRAMES: usize = 5760;

    /// `None` when this FFmpeg has no such decoder, or it refuses the
    /// `header`.
    pub fn open(codec: AudioCodecId, header: &[u8]) -> Option<Self> {
        let size = c_int::try_from(header.len()).ok()?;
        // SAFETY: `header` holds `size` bytes, copied by the shim.
        let raw = unsafe { ms_audio_open(codec as c_int, header.as_ptr(), size) };
        (!raw.is_null()).then_some(Self { raw })
    }

    /// Gives one packet; false when it does not decode.
    pub fn send(&mut self, packet: &[u8]) -> bool {
        let Ok(size) = c_int::try_from(packet.len()) else {
            return false;
        };
        // SAFETY: live handle; `packet` holds `size` bytes, copied by the
        // shim.
        unsafe { ms_audio_send(self.raw, packet.as_ptr(), size) == 0 }
    }

    /// Appends the next decoded sound to `out` (interleaved stereo) and
    /// returns its rate; `None` when another packet is needed (or the last
    /// one was broken).
    pub fn receive(&mut self, out: &mut Vec<i16>) -> Option<u32> {
        let start = out.len();
        out.resize(start + Self::MAX_FRAMES * 2, 0);
        let mut rate: c_int = 0;
        // SAFETY: live handle; `out` holds MAX_FRAMES stereo frames from
        // `start`.
        let n = unsafe {
            ms_audio_receive(
                self.raw,
                out[start..].as_mut_ptr(),
                Self::MAX_FRAMES as c_int,
                &raw mut rate,
            )
        };
        let frames = usize::try_from(n).unwrap_or(0);
        out.truncate(start + frames * 2);
        (frames > 0).then(|| u32::try_from(rate).unwrap_or(0))
    }
}

impl Drop for AudioCodec {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by ms_audio_open.
        unsafe { ms_audio_close(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuv420_sizes_are_checked() {
        let l = Yuv420Layout {
            width: 321,
            height: 241,
            stride_y: 336,
            stride_c: 176,
        };
        assert_eq!(l.plane_bytes(), Some((336 * 241, 176 * 121)));
        // a size whose planes overflow `usize` (on 32-bit targets, strides
        // and heights that each pass `c_int`) is refused, not wrapped
        let huge = Yuv420Layout {
            stride_y: usize::MAX / 2,
            stride_c: usize::MAX / 4,
            ..l
        };
        assert_eq!(huge.plane_bytes(), None);
        let sum = Yuv420Layout {
            height: 2,
            stride_y: usize::MAX / 2,
            stride_c: usize::MAX / 4,
            ..l
        };
        assert_eq!(sum.plane_bytes(), None);
    }
}
