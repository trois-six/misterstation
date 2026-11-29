//! Animated `.gif` and `.apng` images of batocera themes.
//!
//! Batocera's `ImageComponent::setImage` turns a `.gif` / `.apng` path of
//! more than one frame into an `AnimatedGifPlaylist`: every frame is a
//! texture of its own (`"file.gif,<index>"`, decoded by FreeImage from the
//! whole file each time), cached by the component, the next one set every
//! `FrameTime` milliseconds while the image is shown, looping forever.
//!
//! Here one texture shows the animation: the file's bytes are kept in
//! memory and decoded one frame at a time, when it is due, into a canvas
//! that is copied into the texture ([`TextureResource::set_frame_pixels`],
//! `Texture::update` once uploaded). Memory is bounded whatever the number
//! of frames: the file, the canvas, one decoded frame and the area saved
//! for "restore to previous" disposals, counted in `MaxVRAM`
//! ([`texture_resource::add_animation_mem`]) along with the texture. While
//! the image is hidden (the system view's other systems), the texture's
//! pixels and the frame's buffer are released ([`AnimatedImage::release`]):
//! half of that memory or more, for a copy of the canvas when it shows.
//!
//! Deliberate differences from Batocera (bugs fixed):
//! * each frame shows for its own delay (Batocera shows every frame for
//!   the delay of the first one);
//! * `.apng` files animate (FreeImage has no APNG support: Batocera shows
//!   their default image);
//! * frames are composited as the formats define (disposal, APNG blending).
//!
//! Kept from Batocera: a delay of 0 is 100 ms, the animation loops forever
//! (the files' loop counts are ignored), only `.gif` / `.apng` extensions
//! are tried, a file of one frame is an ordinary image.

use std::io::Cursor;
use std::rc::Rc;

use super::resource_manager;
use super::texture_resource::{self, TextureResource};
use crate::core::image_io::MAX_IMAGE_BYTES;

/// Batocera's frame time when the file gives none (`frameTime == 0`).
const DEFAULT_DELAY_MS: i32 = 100;

/// Whether `path` names a file Batocera tries as an animation (`.gif` or
/// `.apng`, any case).
pub fn is_animated_extension(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some(dot) = name.rfind('.') else {
        return false;
    };
    let ext = &name[dot..];
    ext.eq_ignore_ascii_case(".gif") || ext.eq_ignore_ascii_case(".apng")
}

/// A rectangle of the canvas (top-down rows).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// What happens to a frame's area before the next frame is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dispose {
    Keep,
    Clear,
    Restore,
}

/// How a frame's pixels are combined with the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blend {
    /// GIF: transparent pixels leave the canvas, others replace it.
    Mask,
    /// APNG `APNG_BLEND_OP_SOURCE`: every pixel replaces the canvas.
    Source,
    /// APNG `APNG_BLEND_OP_OVER`: alpha compositing.
    Over,
}

/// The layout of the decoded frame's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Layout {
    fn bytes(self) -> usize {
        match self {
            Layout::Gray => 1,
            Layout::GrayAlpha => 2,
            Layout::Rgb => 3,
            Layout::Rgba => 4,
        }
    }
}

/// A decoded frame waiting to be composited.
#[derive(Debug, Clone, Copy)]
struct FrameInfo {
    rect: Rect,
    delay: i32,
    dispose: Dispose,
    blend: Blend,
    layout: Layout,
    /// Bytes between the decoded rows.
    stride: usize,
}

/// The format decoder, reading from the file's bytes.
enum Decoder {
    Gif(Box<gif::Decoder<Cursor<Rc<[u8]>>>>),
    Png(Box<png::Reader<Cursor<Rc<[u8]>>>>),
}

impl std::fmt::Debug for Decoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Decoder::Gif(_) => "Gif",
            Decoder::Png(_) => "Png",
        })
    }
}

/// The file format, from its signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Gif,
    Png,
}

fn format_of(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else {
        None
    }
}

/// A frame decoder positioned on the first frame of the animation, with
/// the canvas size; `None` for files that don't decode or have one frame.
fn open_decoder(format: Format, bytes: &Rc<[u8]>) -> Option<(Decoder, usize, usize)> {
    match format {
        Format::Gif => {
            let mut options = gif::DecodeOptions::new();
            options.set_color_output(gif::ColorOutput::RGBA);
            let decoder = options.read_info(Cursor::new(bytes.clone())).ok()?;
            let (w, h) = (usize::from(decoder.width()), usize::from(decoder.height()));
            Some((Decoder::Gif(Box::new(decoder)), w, h))
        }
        Format::Png => {
            let mut decoder = png::Decoder::new(Cursor::new(bytes.clone()));
            decoder.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = decoder.read_info().ok()?;
            let info = reader.info();
            let frames = info.animation_control.map_or(0, |a| a.num_frames);
            if frames < 2 {
                return None;
            }
            let (w, h) = (info.width as usize, info.height as usize);
            // the default image is not part of the animation without an
            // `fcTL` before it: skip it
            if info.frame_control.is_none() {
                reader.next_frame_info().ok()?;
            }
            Some((Decoder::Png(Box::new(reader)), w, h))
        }
    }
}

/// An animated image: the texture showing its current frame and the
/// decoding state.
#[derive(Debug)]
pub struct AnimatedImage {
    texture: Rc<TextureResource>,
    format: Format,
    bytes: Rc<[u8]>,
    decoder: Decoder,
    width: usize,
    height: usize,
    /// The composited image, RGBA, rows bottom-up (the textures' order).
    canvas: Vec<u8>,
    /// The decoded frame (its rectangle, rows top-down, packed).
    frame: Vec<u8>,
    /// The area saved for a "restore to previous" disposal.
    saved: Vec<u8>,
    /// The disposal of the frame shown, applied before the next one.
    pending: Option<(Dispose, Rect)>,
    /// GIF: the next frame's header was read (to know there is one).
    peeked: bool,
    /// The frame shown is the first of the animation.
    first: bool,
    /// How long the frame shown stays, in ms.
    delay: i32,
    /// Batocera's `mPlaylistTimer`: time the frame has been shown.
    timer: i32,
    /// Bytes counted in `MaxVRAM` besides the texture.
    counted: usize,
    /// The image was drawn since the last update: the animation runs only
    /// while it is (nothing is decoded nor woken for a hidden image).
    drawn: bool,
    /// The main loop was asked for the frame of the next change.
    scheduled: bool,
}

impl AnimatedImage {
    /// Opens `path` as an animation: `None` when it can't be read or
    /// decoded, or has a single frame (an ordinary image then; Batocera's
    /// `getMultiBitmapInformation` with `totalFrames > 1`). The first frame
    /// is decoded and set in the texture.
    pub fn open(path: &str) -> Option<Self> {
        let data = resource_manager::get_file_data(path);
        let bytes: Rc<[u8]> = Rc::from(data.ptr?);
        Self::from_bytes(bytes)
    }

    /// [`Self::open`] on a file's bytes.
    fn from_bytes(bytes: Rc<[u8]>) -> Option<Self> {
        let format = format_of(&bytes)?;
        let (decoder, width, height) = open_decoder(format, &bytes)?;
        if width == 0 || height == 0 || rgba_bytes(width, height) > MAX_IMAGE_BYTES {
            return None;
        }
        let mut anim = AnimatedImage {
            texture: TextureResource::get("", false, false, true, true),
            format,
            bytes,
            decoder,
            width,
            height,
            canvas: vec![0; width * height * 4],
            frame: Vec::new(),
            saved: Vec::new(),
            pending: None,
            peeked: false,
            first: true,
            delay: DEFAULT_DELAY_MS,
            timer: 0,
            counted: 0,
            drawn: false,
            scheduled: false,
        };
        anim.next_frame()?;
        // a GIF of one frame is an ordinary image
        if anim.format == Format::Gif {
            let Decoder::Gif(d) = &mut anim.decoder else {
                return None;
            };
            if !matches!(d.next_frame_info(), Ok(Some(_))) {
                return None;
            }
            anim.peeked = true;
        }
        anim.upload();
        Some(anim)
    }

    /// The texture showing the current frame.
    pub fn texture(&self) -> &Rc<TextureResource> {
        &self.texture
    }

    /// The canvas size.
    #[cfg(test)]
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// How long the current frame shows, in ms.
    #[cfg(test)]
    pub fn delay(&self) -> i32 {
        self.delay
    }

    /// Restarts the current frame's time (Batocera's `onShow`:
    /// `mPlaylistTimer = 0`).
    pub fn reset_timer(&mut self) {
        self.timer = 0;
    }

    /// Called when the image is drawn: the texture gets the canvas back if
    /// it was released (`Window::deinit`), and the main loop is woken at
    /// the next frame change if the animation was not running.
    pub fn on_draw(&mut self) {
        if !self.texture.has_pixels() {
            self.upload();
        }
        self.drawn = true;
        if !self.scheduled {
            self.scheduled = true;
            crate::core::power_saver::wake_in(self.delay - self.timer);
        }
    }

    /// The image is hidden (`onHide`: its system left the system view, its
    /// view closed): the texture's pixels and the decoded frame's buffer
    /// are released until it is drawn again. The canvas, the decoder and
    /// the saved area stay: the animation goes on from the same frame, its
    /// texture set again from the canvas at the next draw (the same
    /// pixels, a copy of the canvas instead of a decode).
    pub fn release(&mut self) {
        self.texture.release_frame_pixels();
        self.frame = Vec::new();
        self.count_memory();
    }

    /// Batocera's playlist `update`: while the image is drawn, advances the
    /// time and shows the next frame once the current one's delay is over
    /// (the time left over is dropped, as Batocera's timer reset). Returns
    /// true when the frame changed.
    pub fn update(&mut self, delta_time: i32) -> bool {
        if !std::mem::take(&mut self.drawn) {
            // not drawn since the last update: paused, nothing woken
            self.scheduled = false;
            return false;
        }
        self.timer += delta_time.max(0);
        let mut changed = false;
        if self.timer >= self.delay {
            self.timer = 0;
            if self.next_frame().is_some() {
                self.upload();
                changed = true;
            }
        }
        self.scheduled = true;
        crate::core::power_saver::wake_in(self.delay - self.timer);
        changed
    }

    /// Copies the canvas into the texture.
    fn upload(&mut self) {
        self.texture
            .set_frame_pixels(&self.canvas, self.width, self.height);
    }

    /// Decodes and composites the next frame, looping at the end; `None`
    /// when the file can't be decoded any more (the frame shown stays).
    fn next_frame(&mut self) -> Option<()> {
        let info = match self.decode() {
            Some(info) => info,
            None if !self.first => {
                // end of the animation: start over on a cleared canvas
                let (decoder, _, _) = open_decoder(self.format, &self.bytes)?;
                self.decoder = decoder;
                self.peeked = false;
                self.first = true;
                self.pending = None;
                self.canvas.fill(0);
                self.decode()?
            }
            None => return None,
        };
        self.composite(info);
        self.count_memory();
        Some(())
    }

    /// Decodes the next frame of the file into `frame`.
    fn decode(&mut self) -> Option<FrameInfo> {
        let first = std::mem::replace(&mut self.first, false);
        match &mut self.decoder {
            Decoder::Gif(d) => {
                if !std::mem::take(&mut self.peeked) && !matches!(d.next_frame_info(), Ok(Some(_)))
                {
                    self.first = first;
                    return None;
                }
                let f = d.current_frame_info()?;
                let info = FrameInfo {
                    rect: Rect {
                        x: usize::from(f.left),
                        y: usize::from(f.top),
                        w: usize::from(f.width),
                        h: usize::from(f.height),
                    },
                    delay: delay_ms(u32::from(f.delay) * 10, 1),
                    dispose: match f.dispose {
                        gif::DisposalMethod::Background => Dispose::Clear,
                        gif::DisposalMethod::Previous => Dispose::Restore,
                        _ => Dispose::Keep,
                    },
                    blend: Blend::Mask,
                    layout: Layout::Rgba,
                    stride: usize::from(f.width) * 4,
                };
                // the frame's size comes from its own header, up to
                // 65535x65535 whatever the canvas: 17 GB, a size the gif
                // crate panics on with 32-bit targets. A frame larger than
                // an image may be (`MAX_IMAGE_BYTES`) ends the animation,
                // like a corrupt one (it starts over).
                if rgba_bytes(info.rect.w, info.rect.h) > MAX_IMAGE_BYTES {
                    self.first = first;
                    return None;
                }
                let len = d.buffer_size();
                if self.frame.len() < len {
                    self.frame.resize(len, 0);
                }
                d.read_into_buffer(&mut self.frame[..len]).ok()?;
                Some(info)
            }
            Decoder::Png(r) => {
                let len = r.output_buffer_size()?;
                if self.frame.len() < len {
                    self.frame.resize(len, 0);
                }
                let out = match r.next_frame(&mut self.frame) {
                    Ok(out) => out,
                    Err(_) => {
                        self.first = first;
                        return None;
                    }
                };
                let fc = r.info().frame_control?;
                let layout = match out.color_type {
                    png::ColorType::Grayscale => Layout::Gray,
                    png::ColorType::GrayscaleAlpha => Layout::GrayAlpha,
                    png::ColorType::Rgb => Layout::Rgb,
                    png::ColorType::Rgba => Layout::Rgba,
                    png::ColorType::Indexed => return None,
                };
                // interlaced frames are expanded at the image's row length
                let stride = if r.info().interlaced {
                    r.info().width as usize * layout.bytes()
                } else {
                    out.line_size
                };
                Some(FrameInfo {
                    rect: Rect {
                        x: fc.x_offset as usize,
                        y: fc.y_offset as usize,
                        w: out.width as usize,
                        h: out.height as usize,
                    },
                    delay: delay_ms(
                        u32::from(fc.delay_num) * 1000,
                        u32::from(if fc.delay_den == 0 { 100 } else { fc.delay_den }),
                    ),
                    dispose: match fc.dispose_op {
                        png::DisposeOp::None => Dispose::Keep,
                        png::DisposeOp::Background => Dispose::Clear,
                        // the first frame restores to the cleared canvas
                        png::DisposeOp::Previous if first => Dispose::Clear,
                        png::DisposeOp::Previous => Dispose::Restore,
                    },
                    blend: match fc.blend_op {
                        png::BlendOp::Source => Blend::Source,
                        png::BlendOp::Over => Blend::Over,
                    },
                    layout,
                    stride,
                })
            }
        }
    }

    /// Applies the previous frame's disposal, then draws `info`'s frame on
    /// the canvas.
    fn composite(&mut self, info: FrameInfo) {
        let rect = self.clip(info.rect);
        match self.pending.take() {
            Some((Dispose::Clear, r)) => self.clear(r),
            Some((Dispose::Restore, r)) => self.restore(r),
            _ => {}
        }
        if info.dispose == Dispose::Restore {
            self.save(rect);
        }
        self.pending = Some((info.dispose, rect));
        self.delay = info.delay;

        let (w, h) = (self.width, self.height);
        let bpp = info.layout.bytes();
        let stride = info.stride;
        for row in 0..rect.h {
            let src = &self.frame[row * stride..row * stride + rect.w * bpp];
            let y = rect.y + row;
            let start = ((h - 1 - y) * w + rect.x) * 4;
            let dst = &mut self.canvas[start..start + rect.w * 4];
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.chunks_exact(bpp))
            {
                let px = match info.layout {
                    Layout::Gray => [s[0], s[0], s[0], 255],
                    Layout::GrayAlpha => [s[0], s[0], s[0], s[1]],
                    Layout::Rgb => [s[0], s[1], s[2], 255],
                    Layout::Rgba => [s[0], s[1], s[2], s[3]],
                };
                match info.blend {
                    Blend::Mask => {
                        if px[3] != 0 {
                            d.copy_from_slice(&px);
                        }
                    }
                    Blend::Source => d.copy_from_slice(&px),
                    Blend::Over => over(d, px),
                }
            }
        }
    }

    /// `r` limited to the canvas (frames may extend past it).
    fn clip(&self, r: Rect) -> Rect {
        let x = r.x.min(self.width);
        let y = r.y.min(self.height);
        Rect {
            x,
            y,
            w: r.w.min(self.width - x),
            h: r.h.min(self.height - y),
        }
    }

    /// The canvas bytes of row `y` (top-down) of `r`.
    fn row_range(&self, r: Rect, y: usize) -> std::ops::Range<usize> {
        let start = ((self.height - 1 - (r.y + y)) * self.width + r.x) * 4;
        start..start + r.w * 4
    }

    fn clear(&mut self, r: Rect) {
        for y in 0..r.h {
            let range = self.row_range(r, y);
            self.canvas[range].fill(0);
        }
    }

    fn save(&mut self, r: Rect) {
        let len = r.w * r.h * 4;
        if self.saved.len() < len {
            self.saved.resize(len, 0);
        }
        for y in 0..r.h {
            let range = self.row_range(r, y);
            self.saved[y * r.w * 4..(y + 1) * r.w * 4].copy_from_slice(&self.canvas[range]);
        }
    }

    fn restore(&mut self, r: Rect) {
        for y in 0..r.h {
            let range = self.row_range(r, y);
            self.canvas[range].copy_from_slice(&self.saved[y * r.w * 4..(y + 1) * r.w * 4]);
        }
    }

    /// Keeps the `MaxVRAM` count of the file and the buffers up to date
    /// (they grow while the image is shown; [`Self::release`] drops the
    /// frame's).
    fn count_memory(&mut self) {
        let bytes = self.bytes.len() + self.canvas.len() + self.frame.len() + self.saved.len();
        if bytes != self.counted {
            texture_resource::add_animation_mem(bytes as isize - self.counted as isize);
            self.counted = bytes;
        }
    }
}

impl Drop for AnimatedImage {
    fn drop(&mut self) {
        texture_resource::add_animation_mem(-(self.counted as isize));
    }
}

/// The bytes of a `width` x `height` RGBA picture (without overflow).
fn rgba_bytes(width: usize, height: usize) -> u64 {
    (width as u64)
        .saturating_mul(height as u64)
        .saturating_mul(4)
}

/// A frame delay of `num / den` seconds in ms; 0 is Batocera's 100 ms.
fn delay_ms(num: u32, den: u32) -> i32 {
    let ms = i32::try_from(num / den.max(1)).unwrap_or(i32::MAX);
    if ms == 0 { DEFAULT_DELAY_MS } else { ms }
}

/// `src` over `dst` (straight alpha).
fn over(dst: &mut [u8], src: [u8; 4]) {
    let sa = u32::from(src[3]);
    if sa == 255 {
        dst.copy_from_slice(&src);
        return;
    }
    if sa == 0 {
        return;
    }
    let da = u32::from(dst[3]) * (255 - sa) / 255;
    let a = sa + da;
    for i in 0..3 {
        dst[i] = ((u32::from(src[i]) * sa + u32::from(dst[i]) * da) / a) as u8;
    }
    dst[3] = a as u8;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::test_lock;

    /// A frame of a test GIF: rectangle, color, delay in cs, disposal.
    pub(crate) type TestFrame = ((u16, u16, u16, u16), [u8; 4], u16, gif::DisposalMethod);

    /// A GIF of `frames` (rect, color, delay in cs, disposal) on a
    /// `w x h` canvas.
    pub(crate) fn gif_bytes(w: u16, h: u16, frames: &[TestFrame]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut out, w, h, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Infinite).unwrap();
            for &((x, y, fw, fh), color, delay, dispose) in frames {
                let mut rgba = Vec::new();
                for _ in 0..usize::from(fw) * usize::from(fh) {
                    rgba.extend_from_slice(&color);
                }
                let mut f = gif::Frame::from_rgba_speed(fw, fh, &mut rgba, 30);
                f.left = x;
                f.top = y;
                f.delay = delay;
                f.dispose = dispose;
                enc.write_frame(&f).unwrap();
            }
        }
        out
    }

    fn pixel(a: &AnimatedImage, x: usize, y: usize) -> [u8; 4] {
        let i = ((a.height - 1 - y) * a.width + x) * 4;
        a.canvas[i..i + 4].try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];

    #[test]
    fn extensions() {
        assert!(is_animated_extension("/a/b.gif"));
        assert!(is_animated_extension("/a/b.GIF"));
        assert!(is_animated_extension("x.apng"));
        assert!(!is_animated_extension("x.png"));
        assert!(!is_animated_extension("/a.gif/b"));
        assert!(!is_animated_extension("gif"));
    }

    #[test]
    fn single_frame_gifs_are_ordinary_images() {
        let _g = test_lock::lock();
        let bytes = gif_bytes(4, 4, &[((0, 0, 4, 4), RED, 10, gif::DisposalMethod::Keep)]);
        assert!(AnimatedImage::from_bytes(Rc::from(bytes)).is_none());
        assert!(AnimatedImage::from_bytes(Rc::from(&b"not an image"[..])).is_none());
    }

    #[test]
    fn frames_follow_their_delays_and_loop() {
        let _g = test_lock::lock();
        let bytes = gif_bytes(
            4,
            2,
            &[
                ((0, 0, 4, 2), RED, 5, gif::DisposalMethod::Keep),
                ((2, 0, 2, 2), BLUE, 0, gif::DisposalMethod::Keep),
            ],
        );
        let mut a = AnimatedImage::from_bytes(Rc::from(bytes)).unwrap();
        assert_eq!(a.size(), (4, 2));
        assert_eq!(a.delay(), 50);
        assert_eq!(a.texture().get_size(), crate::core::math::Vec2i::new(4, 2));
        assert_eq!(
            a.texture().get_source_image_size(),
            crate::core::math::Vec2::new(4.0, 2.0)
        );
        assert_eq!(pixel(&a, 3, 0), RED);

        // not drawn: paused
        assert!(!a.update(1000));
        a.on_draw();
        assert!(!a.update(49));
        a.on_draw();
        assert!(a.update(1));
        assert_eq!(pixel(&a, 0, 0), RED);
        assert_eq!(pixel(&a, 3, 1), BLUE);
        // delay 0 is Batocera's 100 ms
        assert_eq!(a.delay(), 100);
        a.on_draw();
        assert!(!a.update(99));
        a.on_draw();
        // the loop starts over from the first frame on a cleared canvas
        assert!(a.update(1));
        assert_eq!(pixel(&a, 3, 1), RED);
        assert_eq!(a.delay(), 50);
    }

    #[test]
    fn frames_larger_than_an_image_end_the_animation() {
        let _g = test_lock::lock();
        let mut bytes = gif_bytes(
            4,
            2,
            &[
                ((0, 0, 4, 2), RED, 5, gif::DisposalMethod::Keep),
                ((2, 0, 2, 2), BLUE, 5, gif::DisposalMethod::Keep),
            ],
        );
        // the second frame's descriptor says 65535x65535 (17 GB of RGBA)
        let descriptor = [0x2C, 2, 0, 0, 0, 2, 0, 2, 0];
        let at = bytes
            .windows(descriptor.len())
            .rposition(|w| w == descriptor)
            .unwrap();
        bytes[at + 5..at + 9].copy_from_slice(&[0xFF; 4]);
        let mut a = AnimatedImage::from_bytes(Rc::from(bytes)).unwrap();
        assert_eq!(pixel(&a, 3, 0), RED);
        // the frame is skipped: the animation starts over
        a.on_draw();
        assert!(a.update(50));
        assert_eq!(pixel(&a, 3, 0), RED);
        assert_eq!(a.delay(), 50);

        // a canvas larger than an image may be is not an animation
        let mut big = gif_bytes(
            4,
            2,
            &[
                ((0, 0, 4, 2), RED, 5, gif::DisposalMethod::Keep),
                ((0, 0, 4, 2), BLUE, 5, gif::DisposalMethod::Keep),
            ],
        );
        // the logical screen descriptor follows "GIF89a"
        big[6..10].copy_from_slice(&[0xFF; 4]);
        assert!(AnimatedImage::from_bytes(Rc::from(big)).is_none());
    }

    #[test]
    fn disposals() {
        let _g = test_lock::lock();
        let bytes = gif_bytes(
            4,
            1,
            &[
                ((0, 0, 4, 1), RED, 1, gif::DisposalMethod::Keep),
                ((0, 0, 2, 1), BLUE, 1, gif::DisposalMethod::Previous),
                ((2, 0, 1, 1), BLUE, 1, gif::DisposalMethod::Background),
                ((3, 0, 1, 1), BLUE, 1, gif::DisposalMethod::Keep),
            ],
        );
        let mut a = AnimatedImage::from_bytes(Rc::from(bytes)).unwrap();
        let step = |a: &mut AnimatedImage| {
            a.on_draw();
            assert!(a.update(10));
        };
        step(&mut a);
        assert_eq!(pixel(&a, 0, 0), BLUE);
        step(&mut a);
        // frame 2 restored what frame 2 covered
        assert_eq!(pixel(&a, 0, 0), RED);
        assert_eq!(pixel(&a, 2, 0), BLUE);
        step(&mut a);
        // frame 3 cleared its area
        assert_eq!(pixel(&a, 2, 0), CLEAR);
        assert_eq!(pixel(&a, 3, 0), BLUE);
    }

    #[test]
    fn memory_is_counted_while_alive() {
        let _g = test_lock::lock();
        let before = texture_resource::get_total_mem_usage();
        let bytes = gif_bytes(
            8,
            8,
            &[
                ((0, 0, 8, 8), RED, 1, gif::DisposalMethod::Keep),
                ((0, 0, 8, 8), BLUE, 1, gif::DisposalMethod::Keep),
            ],
        );
        let len = bytes.len();
        let a = AnimatedImage::from_bytes(Rc::from(bytes)).unwrap();
        // the file, the canvas and the frame buffer (and the texture's
        // pixels, waiting for their upload)
        assert!(texture_resource::get_total_mem_usage() >= before + len + 2 * 8 * 8 * 4);
        drop(a);
        assert_eq!(texture_resource::get_total_mem_usage(), before);
    }

    /// Hidden, an animation releases its texture's pixels and its frame
    /// buffer, then goes on from the same frame when drawn again: the
    /// same canvas, step by step, as an animation never hidden (the
    /// "restore to previous" area included).
    #[test]
    fn released_while_hidden_and_resumed_unchanged() {
        let _g = test_lock::lock();
        let bytes = gif_bytes(
            8,
            8,
            &[
                ((0, 0, 8, 8), RED, 1, gif::DisposalMethod::Keep),
                ((0, 0, 4, 8), BLUE, 1, gif::DisposalMethod::Previous),
                ((4, 0, 4, 8), BLUE, 1, gif::DisposalMethod::Background),
                ((2, 2, 2, 2), BLUE, 1, gif::DisposalMethod::Keep),
            ],
        );
        let mut hidden = AnimatedImage::from_bytes(Rc::from(bytes.clone())).unwrap();
        let mut shown = AnimatedImage::from_bytes(Rc::from(bytes)).unwrap();
        for step in 0..9 {
            let before = texture_resource::get_total_mem_usage();
            hidden.release();
            assert!(!hidden.texture().has_pixels(), "step {step}");
            let released = before - texture_resource::get_total_mem_usage();
            // the 8x8 texture's pixels (the first frame's buffer too, once
            // decoded)
            assert!(released >= 8 * 8 * 4, "step {step}: {released}");
            hidden.on_draw();
            assert!(hidden.texture().has_pixels());
            shown.on_draw();
            assert!(hidden.update(10));
            assert!(shown.update(10));
            assert_eq!(hidden.canvas, shown.canvas, "step {step}");
        }
    }

    /// An APNG of two frames: a red 2x2 default image that is frame 0, a
    /// half-transparent blue pixel blended over it.
    fn apng_bytes() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_animated(2, 0).unwrap();
            enc.set_frame_delay(1, 4).unwrap();
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&RED.repeat(4)).unwrap();
            w.set_frame_dimension(1, 1).unwrap();
            w.set_frame_position(1, 1).unwrap();
            w.set_blend_op(png::BlendOp::Over).unwrap();
            w.set_frame_delay(0, 0).unwrap();
            w.write_image_data(&[0, 0, 255, 128]).unwrap();
            w.finish().unwrap();
        }
        out
    }

    #[test]
    fn apng_frames_blend() {
        let _g = test_lock::lock();
        let mut a = AnimatedImage::from_bytes(Rc::from(apng_bytes())).unwrap();
        assert_eq!(a.delay(), 250);
        assert_eq!(pixel(&a, 1, 1), RED);
        a.on_draw();
        assert!(a.update(250));
        assert_eq!(a.delay(), 100);
        let p = pixel(&a, 1, 1);
        assert_eq!(p[3], 255);
        assert!(
            p[0] > 100 && p[0] < 140 && p[2] > 120 && p[2] < 140,
            "{p:?}"
        );
        assert_eq!(pixel(&a, 0, 0), RED);
    }
}
