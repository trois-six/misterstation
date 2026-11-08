//! Port of `es-core/src/ImageIO.{h,cpp}`.
//!
//! ES decodes with FreeImage, whose scanline 0 is the **bottom** row of the
//! image, and copies the scanlines in that order: the RGBA buffer it returns
//! is bottom-up. ES's texture coordinates (`ImageComponent` samples `v = 1`
//! at the top of the quad) rely on that, so [`load_from_memory_rgba32`]
//! returns the same bottom-up rows.
//!
//! Decoding uses the `image` crate: PNG, JPEG, GIF (first frame), BMP, WebP,
//! TGA and ICO, the FreeImage formats themes and scraped media use.
//!
//! Batocera's additions: `MaxSizeInfo`, `adjustPictureSize` and the
//! load-time rescale of bitmaps larger than they are drawn
//! ([`batocera_load_size`], [`rescale_box`]: FreeImage's `FILTER_BOX`
//! resampling, re-implemented from FreeImage 3.18's behavior and checked
//! against it).

use std::borrow::Cow;

use image::{ImageError, ImageFormat, ImageReader, Limits};

/// The most memory one decoded image may take, in bytes (decoder buffer
/// and RGBA result alike).
///
/// ES bug fixed: FreeImage decodes any size, and a large image (a
/// 10000x10000 scan is 400 MB of RGBA) exhausts the memory of a small
/// board, where the kernel's OOM killer may pick Main_MiSTer or ES. Larger
/// images fail to load like corrupt ones. 128 MiB (a 5800x5800 RGBA image)
/// on 32-bit targets such as the DE10-Nano, the `image` crate's default
/// 512 MiB elsewhere.
#[cfg(target_pointer_width = "32")]
pub const MAX_IMAGE_BYTES: u64 = 128 << 20;
#[cfg(not(target_pointer_width = "32"))]
pub const MAX_IMAGE_BYTES: u64 = 512 << 20;

/// `ImageIO::loadFromMemoryRGBA32`: decodes `data` into straight-alpha RGBA
/// bytes, rows bottom-up (FreeImage order). Returns the pixels, the width
/// and the height; an empty vector (and `0 x 0`) on failure.
pub fn load_from_memory_rgba32(data: &[u8]) -> (Vec<u8>, usize, usize) {
    //detect the filetype from data
    let format = match image::guess_format(data) {
        Ok(format) => Some(format),
        // TGA has no magic number; FreeImage recognizes it from its header.
        Err(_) if looks_like_tga(data) => Some(ImageFormat::Tga),
        Err(_) => None,
    };
    let Some(format) = format else {
        log::error!("Error - File type unknown!");
        return (Vec::new(), 0, 0);
    };

    //file type is supported. load image
    let mut reader = ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_BYTES);
    reader.limits(limits);
    let image = match reader.decode() {
        Ok(image) if u64::from(image.width()) * u64::from(image.height()) * 4 > MAX_IMAGE_BYTES => {
            log::error!("Error - Failed to load image from memory!");
            return (Vec::new(), 0, 0);
        }
        Ok(image) => image,
        Err(ImageError::Unsupported(_)) => {
            log::error!("Error - File type unsupported!");
            return (Vec::new(), 0, 0);
        }
        Err(_) => {
            log::error!("Error - Failed to load image from memory!");
            return (Vec::new(), 0, 0);
        }
    };

    //loaded. convert to 32bit if necessary (no copy when it already is)
    let rgba = image.into_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    let mut raw_data = rgba.into_raw();

    // FreeImage scanlines are bottom-up: reproduce its row order in place.
    flip_pixels_vert(&mut raw_data, width, height);

    (raw_data, width, height)
}

/// FreeImage's TGA validation: a known image type, color map type and pixel
/// depth in the 18 byte header.
fn looks_like_tga(data: &[u8]) -> bool {
    if data.len() < 18 {
        return false;
    }
    let color_map_type = data[1];
    let image_type = data[2];
    let depth = data[16];
    matches!(color_map_type, 0 | 1)
        && matches!(image_type, 1 | 2 | 3 | 9 | 10 | 11)
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
}

/// `ImageIO::flipPixelsVert`: swaps rows `y` and `height - 1 - y` of a
/// 4 bytes per pixel buffer.
pub fn flip_pixels_vert(image_px: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    if stride == 0 || image_px.len() < stride * height {
        return;
    }
    for y in 0..height / 2 {
        let (top, bottom) = image_px.split_at_mut((height - 1 - y) * stride);
        top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
    }
}

/// Batocera's `MaxSizeInfo`: the size an image is drawn at most, and
/// whether it covers that box (`externalZoom`, a `minSize` image, cropped)
/// rather than fitting in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaxSizeInfo {
    pub width: f32,
    pub height: f32,
    pub external_zoom: bool,
}

impl MaxSizeInfo {
    pub fn new(width: f32, height: f32, external_zoom: bool) -> Self {
        Self {
            width,
            height,
            external_zoom,
        }
    }

    /// `empty`: one pixel or less both ways.
    pub fn is_empty(&self) -> bool {
        self.width <= 1.0 && self.height <= 1.0
    }
}

/// Batocera's `ImageIO::getPictureMinSize`: `image` scaled to cover `max`
/// (one side equal, the other larger or equal).
pub fn get_picture_min_size(image: (f32, f32), max: (f32, f32)) -> (f32, f32) {
    if image.0 == 0.0 || image.1 == 0.0 {
        return image;
    }
    let (mut cx, mut cy) = max;
    let x_coef = max.0 / image.0;
    let y_coef = max.1 / image.1;
    if image.0 * y_coef < max.0 {
        cy = image.1 * x_coef;
    } else {
        cx = image.0 * y_coef;
    }
    (cx, cy)
}

/// Batocera's `ImageIO::adjustPictureSizeF`: `image` scaled to fit in
/// `max` keeping its aspect ratio (to cover it with `external_zoom`).
pub fn adjust_picture_size_f(
    image: (f32, f32),
    max: (f32, f32),
    external_zoom: bool,
) -> (f32, f32) {
    if external_zoom {
        return get_picture_min_size(image, max);
    }
    let (mut cx, mut cy) = image;
    if cx == 0.0 || cy == 0.0 {
        return image;
    }
    let x_coef = max.0 / cx;
    let y_coef = max.1 / cy;
    cy *= x_coef.max(y_coef);
    cx *= x_coef.max(y_coef);
    if cx > max.0 {
        cy = cy * max.0 / cx;
        cx = max.0;
    }
    if cy > max.1 {
        cx = cx * max.1 / cy;
        cy = max.1;
    }
    (cx, cy)
}

/// Batocera's `ImageIO::adjustPictureSize` on whole pixels: `image`
/// scaled to fit in `max` keeping its aspect ratio, truncated (to cover it
/// with `external_zoom`).
pub fn adjust_picture_size(image: (i32, i32), max: (i32, i32), external_zoom: bool) -> (i32, i32) {
    if external_zoom {
        let (x, y) = get_picture_min_size(
            (image.0 as f32, image.1 as f32),
            (max.0 as f32, max.1 as f32),
        );
        return (x as i32, y as i32);
    }
    let (mut cx, mut cy) = image;
    if cx == 0 || cy == 0 {
        return image;
    }
    let x_coef = f64::from(max.0) / f64::from(cx);
    let y_coef = f64::from(max.1) / f64::from(cy);
    cy = (f64::from(cy) * x_coef.max(y_coef)) as i32;
    cx = (f64::from(cx) * x_coef.max(y_coef)) as i32;
    if cx > max.0 {
        cy = (f64::from(cy) * f64::from(max.0) / f64::from(cx)) as i32;
        cx = max.0;
    }
    if cy > max.1 {
        cx = (f64::from(cx) * f64::from(max.1) / f64::from(cy)) as i32;
        cy = max.1;
    }
    (cx, cy)
}

/// The size Batocera's `loadFromMemoryRGBA32` gives a `width` x `height`
/// bitmap drawn at most `max` on a `screen` (`TextureData`'s bound: the
/// screen, or the component's maximum size when smaller both ways): a
/// bitmap larger than the bound either way is fitted to it (covers it with
/// `external_zoom`), then into the screen; `None` when it keeps its size.
pub fn batocera_load_size(
    width: usize,
    height: usize,
    max: Option<MaxSizeInfo>,
    screen: (i32, i32),
) -> Option<(usize, usize)> {
    // Don't load images greater than screen resolution
    let mut bound = MaxSizeInfo::new(screen.0 as f32, screen.1 as f32, false);
    if let Some(max) = max.filter(|m| !m.is_empty())
        && max.width < bound.width
        && max.height < bound.height
    {
        bound = max;
    }
    let max_x = crate::core::math::round(bound.width) as i64;
    let max_y = crate::core::math::round(bound.height) as i64;
    let (w, h) = (width as i64, height as i64);
    if max_x <= 0 || max_y <= 0 || (w <= max_x && h <= max_y) {
        return None;
    }
    let mut size = adjust_picture_size(
        (width as i32, height as i32),
        (max_x as i32, max_y as i32),
        bound.external_zoom,
    );
    if size.0 > screen.0 || size.1 > screen.1 {
        size = adjust_picture_size(size, screen, false);
    }
    let size = (size.0.max(0) as usize, size.1.max(0) as usize);
    // (an empty result would be an empty texture: kept whole)
    (size != (width, height) && size.0 > 0 && size.1 > 0).then_some(size)
}

/// FreeImage's `CWeightsTable`: for each destination texel, the first
/// source texel it averages and its weights (`weights[range]`), all the
/// lines' weights in one buffer (two allocations per table).
struct WeightsTable {
    lines: Vec<(usize, std::ops::Range<usize>)>,
    weights: Vec<f64>,
}

impl WeightsTable {
    /// The first source texel of line `u` and its weights.
    fn line(&self, u: usize) -> (usize, &[f64]) {
        let (left, range) = &self.lines[u];
        (*left, &self.weights[range.clone()])
    }
}

/// FreeImage's `CWeightsTable` for its box filter (`FILTER_BOX`, half a
/// texel wide), from `src` texels to `dst`: each destination texel
/// averages the source texels its footprint covers, the weights
/// normalized, the null ones at the right dropped.
fn box_weights(dst: usize, src: usize) -> WeightsTable {
    const FILTER_WIDTH: f64 = 0.5;
    let scale = dst as f64 / src as f64;
    let (width, f_scale) = if scale < 1.0 {
        // minification
        (FILTER_WIDTH / scale, scale)
    } else {
        // magnification
        (FILTER_WIDTH, 1.0)
    };
    // window size is the number of sampled pixels
    let window = 2 * width.ceil() as usize + 1;
    let mut table = WeightsTable {
        lines: Vec::with_capacity(dst),
        weights: Vec::with_capacity(dst * window),
    };
    // offset for discrete to continuous coordinate conversion
    let offset = 0.5 / scale;
    for u in 0..dst {
        // inverse mapping (discrete dst 'u' to continous source 'center')
        let center = u as f64 / scale + offset;
        // find the significant edge points that affect the pixel
        let left = ((center - width + 0.5) as i64).max(0);
        let right = ((center + width + 0.5) as i64).min(src as i64);
        let first = table.weights.len();
        let mut total = 0.0;
        for i in left..right {
            let x = f_scale * (i as f64 + 0.5 - center);
            let weight = f_scale * if x.abs() <= FILTER_WIDTH { 1.0 } else { 0.0 };
            table.weights.push(weight);
            total += weight;
        }
        if total > 0.0 && total != 1.0 {
            // normalize weight of neighbouring points
            for w in &mut table.weights[first..] {
                *w /= total;
            }
        }
        // simplify the filter, discarding null weights at the right
        while table.weights.len() > first && table.weights.last() == Some(&0.0) {
            table.weights.pop();
        }
        table
            .lines
            .push((left as usize, first..table.weights.len()));
    }
    table
}

/// One weighted sum of FreeImage's filters, rounded and clamped to a byte.
fn filtered(sum: f64) -> u8 {
    ((sum + 0.5) as i32).clamp(0, 255) as u8
}

/// FreeImage's `horizontalFilter`: each of the `height` rows of `src`
/// (`sw` RGBA texels) resampled to `dw` texels.
fn horizontal_filter(src: &[u8], sw: usize, height: usize, dw: usize) -> Vec<u8> {
    let table = box_weights(dw, sw);
    let mut dst = vec![0u8; dw * height * 4];
    for (src_row, dst_row) in src.chunks_exact(sw * 4).zip(dst.chunks_exact_mut(dw * 4)) {
        for (x, out) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (left, weights) = table.line(x);
            let mut sum = [0f64; 4];
            for (i, w) in weights.iter().enumerate() {
                let p = &src_row[(left + i) * 4..(left + i) * 4 + 4];
                for k in 0..4 {
                    sum[k] += w * f64::from(p[k]);
                }
            }
            for k in 0..4 {
                out[k] = filtered(sum[k]);
            }
        }
    }
    dst
}

/// FreeImage's `verticalFilter`: each of the `width` columns of `src`
/// (`sh` rows) resampled to `dh` rows.
fn vertical_filter(src: &[u8], width: usize, sh: usize, dh: usize) -> Vec<u8> {
    let table = box_weights(dh, sh);
    let stride = width * 4;
    let mut dst = vec![0u8; stride * dh];
    for y in 0..dh {
        let (left, weights) = table.line(y);
        let out_row = &mut dst[y * stride..(y + 1) * stride];
        for x in 0..width {
            let mut sum = [0f64; 4];
            for (i, w) in weights.iter().enumerate() {
                let at = (left + i) * stride + x * 4;
                let p = &src[at..at + 4];
                for k in 0..4 {
                    sum[k] += w * f64::from(p[k]);
                }
            }
            for k in 0..4 {
                out_row[x * 4 + k] = filtered(sum[k]);
            }
        }
    }
    dst
}

/// Batocera's `FreeImage_Rescale(bitmap, dw, dh, FILTER_BOX)` of RGBA
/// texels (`sw` x `sh`, rows in FreeImage's bottom-up order): FreeImage
/// 3.18's two-pass resampling, straight alpha, each pass rounded to bytes;
/// horizontal first when the width shrinks or stays, else vertical first.
pub fn rescale_box(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    if (sw, sh) == (dw, dh) {
        return src.to_vec();
    }
    if dw <= sw {
        let tmp = if sw != dw {
            Cow::Owned(horizontal_filter(src, sw, sh, dw))
        } else {
            Cow::Borrowed(src)
        };
        if sh != dh {
            vertical_filter(&tmp, dw, sh, dh)
        } else {
            tmp.into_owned()
        }
    } else {
        let tmp = if sh != dh {
            Cow::Owned(vertical_filter(src, sw, sh, dh))
        } else {
            Cow::Borrowed(src)
        };
        horizontal_filter(&tmp, sw, dh, dw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x3 PNG whose rows are red, green, blue from top to bottom; the
    /// right column is half transparent.
    fn png_2x3() -> Vec<u8> {
        let mut img = image::RgbaImage::new(2, 3);
        let rows = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        for (y, c) in rows.iter().enumerate() {
            img.put_pixel(0, y as u32, image::Rgba([c[0], c[1], c[2], 255]));
            img.put_pixel(1, y as u32, image::Rgba([c[0], c[1], c[2], 128]));
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn rows_come_out_bottom_up_like_freeimage() {
        let (px, w, h) = load_from_memory_rgba32(&png_2x3());
        assert_eq!((w, h), (2, 3));
        assert_eq!(px.len(), 2 * 3 * 4);
        // Row 0 is the bottom (blue) row, row 2 the top (red) row.
        assert_eq!(&px[0..8], &[0, 0, 255, 255, 0, 0, 255, 128]);
        assert_eq!(&px[8..16], &[0, 255, 0, 255, 0, 255, 0, 128]);
        assert_eq!(&px[16..24], &[255, 0, 0, 255, 255, 0, 0, 128]);
    }

    #[test]
    fn palette_and_grey_images_become_rgba() {
        let img = image::GrayImage::from_raw(1, 2, vec![10, 200]).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        let (px, w, h) = load_from_memory_rgba32(&out.into_inner());
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![200, 200, 200, 255, 10, 10, 10, 255]);
    }

    #[test]
    fn tga_without_magic_is_recognized() {
        let img = image::RgbaImage::from_raw(1, 2, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Tga).unwrap();
        let (px, w, h) = load_from_memory_rgba32(&out.into_inner());
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![5, 6, 7, 8, 1, 2, 3, 4]);
    }

    #[test]
    fn unknown_and_corrupt_data_give_nothing() {
        assert_eq!(load_from_memory_rgba32(b"not an image"), (Vec::new(), 0, 0));
        assert_eq!(load_from_memory_rgba32(&[]), (Vec::new(), 0, 0));
        let mut png = png_2x3();
        png.truncate(40);
        assert_eq!(load_from_memory_rgba32(&png), (Vec::new(), 0, 0));
    }

    /// zlib's CRC-32 (PNG chunks).
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn images_above_the_memory_limit_are_rejected() {
        // ES bug fixed: a 30000x30000 PNG (3.6 GB of RGBA) is not
        // allocated; its header is patched, its data is a 2x3 image's
        let mut png = png_2x3();
        png[16..20].copy_from_slice(&30000u32.to_be_bytes());
        png[20..24].copy_from_slice(&30000u32.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(load_from_memory_rgba32(&png), (Vec::new(), 0, 0));
    }

    #[test]
    fn flip_swaps_rows() {
        let mut px: Vec<u8> = (0..24).collect();
        flip_pixels_vert(&mut px, 2, 3);
        let expected: Vec<u8> = (16..24).chain(8..16).chain(0..8).collect();
        assert_eq!(px, expected);
        // Odd middle row stays; a single row is unchanged.
        let mut one: Vec<u8> = (0..8).collect();
        flip_pixels_vert(&mut one, 2, 1);
        assert_eq!(one, (0..8).collect::<Vec<u8>>());
    }
    /// The pattern of the FreeImage reference: `(x * 37 + y * 91 + c * 53)
    /// & 255` (rows bottom-up, as FreeImage's scanlines).
    fn pattern(w: usize, h: usize) -> Vec<u8> {
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                for c in 0..4 {
                    px.push(((x * 37 + y * 91 + c * 53) & 255) as u8);
                }
            }
        }
        px
    }

    #[test]
    fn box_rescale_is_freeimage_s() {
        // FreeImage 3.18's FreeImage_Rescale(..., FILTER_BOX) of the same
        // 32-bit bitmaps (60 random cases, magnified ones included, matched
        // it byte for byte too)
        assert_eq!(
            rescale_box(&pattern(9, 7), 9, 7, 4, 3),
            [
                65, 118, 171, 160, 157, 167, 135, 102, 122, 111, 100, 153, 68, 121, 174,
                163, //
                121, 132, 142, 110, 100, 124, 120, 145, 136, 146, 156, 124, 124, 135, 145,
                113, //
                136, 125, 114, 167, 100, 153, 163, 131, 129, 118, 107, 96, 139, 128, 117, 170,
            ]
        );
        assert_eq!(
            rescale_box(&pattern(3, 2), 3, 2, 5, 4),
            [
                0, 53, 106, 159, 0, 53, 106, 159, 37, 90, 143, 196, 74, 127, 180, 233, 74, 127,
                180, 233, //
                0, 53, 106, 159, 0, 53, 106, 159, 37, 90, 143, 196, 74, 127, 180, 233, 74, 127,
                180, 233, //
                91, 144, 197, 250, 91, 144, 197, 250, 128, 181, 234, 31, 165, 218, 15, 68, 165,
                218, 15, 68, //
                91, 144, 197, 250, 91, 144, 197, 250, 128, 181, 234, 31, 165, 218, 15, 68, 165,
                218, 15, 68,
            ]
        );
        // same size: unchanged
        assert_eq!(rescale_box(&pattern(3, 2), 3, 2, 3, 2), pattern(3, 2));
    }

    #[test]
    fn picture_sizes_fit_or_cover() {
        assert_eq!(
            adjust_picture_size((640, 480), (320, 320), false),
            (320, 240)
        );
        assert_eq!(
            adjust_picture_size((480, 640), (320, 320), false),
            (240, 320)
        );
        // truncated
        assert_eq!(
            adjust_picture_size((640, 479), (187, 140), false),
            (187, 140)
        );
        assert_eq!(
            adjust_picture_size((641, 479), (100, 100), false),
            (100, 75)
        );
        // cover (minSize)
        assert_eq!(
            adjust_picture_size((640, 480), (320, 320), true),
            (426, 320)
        );
        assert_eq!(adjust_picture_size((0, 480), (320, 320), false), (0, 480));
        assert_eq!(
            adjust_picture_size_f((640.0, 480.0), (100.0, 100.0), false),
            (100.0, 75.0)
        );
    }

    #[test]
    fn batocera_rescales_bitmaps_larger_than_drawn_or_than_the_screen() {
        let screen = (1280, 720);
        // smaller than the screen and no maximum size: kept
        assert_eq!(batocera_load_size(640, 480, None, screen), None);
        // larger than the screen: fitted into it
        assert_eq!(
            batocera_load_size(1920, 1080, None, screen),
            Some((1280, 720))
        );
        assert_eq!(
            batocera_load_size(1000, 1000, None, screen),
            Some((720, 720))
        );
        // the component's maximum size, when smaller than the screen both
        // ways
        let max = MaxSizeInfo::new(320.0, 240.0, false);
        assert_eq!(
            batocera_load_size(640, 480, Some(max), screen),
            Some((320, 240))
        );
        assert_eq!(batocera_load_size(300, 200, Some(max), screen), None);
        let wide = MaxSizeInfo::new(1500.0, 240.0, false);
        assert_eq!(batocera_load_size(640, 480, Some(wide), screen), None);
        // cover: scaled to cover the box, then fitted into the screen
        let cover = MaxSizeInfo::new(200.0, 200.0, true);
        assert_eq!(
            batocera_load_size(640, 480, Some(cover), screen),
            Some((266, 200))
        );
        assert_eq!(
            batocera_load_size(100, 1000, Some(cover), screen),
            Some((72, 720))
        );
        // empty maximum size: the screen's
        let empty = MaxSizeInfo::new(1.0, 1.0, false);
        assert_eq!(batocera_load_size(640, 480, Some(empty), screen), None);
    }
}
