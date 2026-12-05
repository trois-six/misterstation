//! The background pictures against a sparse file standing in for
//! `/dev/mem`.

use std::io::{Read, Seek, SeekFrom};

use super::super::tests::{detect, dev_mem, put, status, table};
use super::super::{UiPages, install, release};
use super::*;
use crate::app::mister::compositor::video::Display;
use crate::core::renderer::{Rect, Texture, TextureRef, TextureType};

fn display() -> Display {
    Display {
        fb_width: 960,
        fb_height: 540,
        offset_x: 0,
        offset_y: 0,
        rotate: 0,
        alpha: true,
    }
}

/// An opaque texture of `w` x `h` texels, each `f(x, y)` (`0xRRGGBB`).
fn texture(w: u32, h: u32, f: impl Fn(u32, u32) -> u32) -> TextureRef {
    let mut bytes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let [blue, green, red, _] = f(x, y).to_le_bytes();
            bytes.extend_from_slice(&[red, green, blue, 255]);
        }
    }
    Texture::new(TextureType::Rgba, true, false, w, h, Some(&bytes))
}

fn quad(texture: &TextureRef, alpha: u8) -> BackgroundQuad<'_> {
    BackgroundQuad {
        texture,
        flipped: false,
        rect: [-48.0, -27.0, 1008.0, 567.0],
        tex: [0.0, 0.0, 1.0, 1.0],
        clip: Rect::new(0, 0, 960, 540),
        alpha,
        tint: WHITE,
        tile: None,
        stack: None,
    }
}

/// The core installed with two UI pages on a 960x540 framebuffer shown
/// 2x on a 1080p output, applying every table at once.
fn core(path: &std::path::Path, file: &mut std::fs::File) {
    put(file, abi::STAT_ADDR, &status(1, 0));
    let c = detect(path, file, true).unwrap();
    {
        let mut st = lock(&c.state);
        st.video.display = Some(display());
        st.pages = Some(UiPages {
            base: 0x2200_1000,
            page_bytes: 960 * 540 * 4,
            stride: 960 * 4,
        });
    }
    install(c);
}

/// What the core applied: the last table.
fn applied(file: &mut std::fs::File) {
    let seq = table(file).0.seq;
    put(file, abi::STAT_ADDR, &status(2, seq));
}

/// `show_background` until the picture is ready (the upload thread).
fn shown(file: &mut std::fs::File, q: &BackgroundQuad<'_>) -> bool {
    for _ in 0..500 {
        applied(file);
        if show_background(q, true) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

fn bytes(file: &mut std::fs::File, addr: u32, n: usize) -> Vec<u8> {
    file.seek(SeekFrom::Start(u64::from(addr))).unwrap();
    let mut b = vec![0u8; n];
    file.read_exact(&mut b).unwrap();
    b
}

#[test]
fn colors_come_back_through_the_layers_matrix() {
    let mut worst = 0;
    for r in (0..256).step_by(5) {
        for g in (0..256).step_by(7) {
            for b in (0..256).step_by(3) {
                let [y, u, v] = yuv(r, g, b);
                let back = abi::yuv_to_rgb(&abi::CSC_BT601_FULL, y, u, v);
                for (c, want) in back.iter().zip([r, g, b]) {
                    worst = worst.max((i32::from(*c) - want).abs());
                }
            }
        }
    }
    assert!(worst <= 2, "worst difference {worst}");
}

#[test]
fn a_moving_background_is_uploaded_then_shown_under_the_ui() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    assert!(background_possible());
    // left half red, right half blue; 66 x 38 (an odd chroma width)
    let tex = texture(66, 38, |x, _| if x < 33 { 0xFF_0000 } else { 0x00_00FF });
    let wallpaper = quad(&tex, 0xC0);
    // the first frames draw it themselves: the picture is being made
    assert!(!show_background(&wallpaper, true));
    assert!(shown(&mut file, &wallpaper));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    let slot = lock(&current().unwrap().state)
        .bg
        .pictures
        .iter()
        .position(Option::is_some)
        .unwrap();
    let base = slot_base(slot);
    assert!(desc.video.enable);
    assert_eq!(desc.ui.fmt, RgbFormat::Pargb8888);
    assert_eq!(
        (desc.video.base_y, desc.video.src_w, desc.video.src_h),
        (base, 66, 38)
    );
    assert_eq!(desc.video.opacity, 0xC0);
    assert_eq!(desc.video.csc, abi::CSC_BT601_FULL);
    // the quad starts off the screen: the layer at the output's corner,
    // the offsets moved; 1056 output pixels... at 2x: the whole output
    assert_eq!((desc.video.dst_x, desc.video.dst_y), (0, 0));
    assert_eq!((desc.video.dst_w, desc.video.dst_h), (1920, 1080));
    assert!(desc.video.offs_x > 0 && desc.video.offs_y > 0);
    // the planes: luma of red then blue, chroma of each side
    let layout = PlaneLayout::new(66, 38);
    let y = bytes(&mut file, base, 66);
    assert_eq!(y[0], yuv(255, 0, 0)[0]);
    assert_eq!(y[65], yuv(0, 0, 255)[0]);
    let u = bytes(&mut file, base + layout.off_u, 33);
    let v = bytes(&mut file, base + layout.off_v, 33);
    assert_eq!((u[0], v[0]), (yuv(255, 0, 0)[1], yuv(255, 0, 0)[2]));
    assert_eq!((u[32], v[32]), (yuv(0, 0, 255)[1], yuv(0, 0, 255)[2]));
    // the last row (an even height) and the last chroma row
    let last = bytes(&mut file, base + 37 * layout.stride_y, 66);
    assert_eq!(last, y);
    // a frame without it: the layer goes off, the UI opaque again
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    assert!(!desc.video.enable);
    assert_eq!(desc.ui.fmt, RgbFormat::Xrgb8888);
    // a new image goes into the other buffer
    let other = texture(16, 16, |_, _| 0x00_FF00);
    let q2 = quad(&other, 255);
    assert!(shown(&mut file, &q2));
    let c = current().unwrap();
    assert!(lock(&c.state).bg.pictures.iter().all(Option::is_some));
    release();
}

#[test]
fn a_picture_is_uploaded_only_when_asked() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    let tex = texture(16, 16, |_, _| 0x20_4060);
    let q = quad(&tex, 255);
    // (a held carousel's systems' pictures: shown when there, not made)
    for _ in 0..3 {
        applied(&mut file);
        assert!(!show_background(&q, false));
    }
    let c = current().unwrap();
    assert!(lock(&c.state).bg.upload.is_none());
    assert!(!lock(&c.state).bg.has_pictures());
    // asked: made, then shown with or without the upload asked
    assert!(shown(&mut file, &q));
    assert!(show_background(&q, false));
    release();
}

#[test]
fn a_video_keeps_the_layer() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    let c = current().unwrap();
    assert!(c.claim_video(4));
    assert!(!background_possible());
    c.release_video(4);
    assert!(background_possible());
    // no two pages: no layer
    lock(&c.state).pages = None;
    assert!(!background_possible());
    release();
    assert!(!background_possible());
}

#[test]
fn pictures_too_large_for_the_layer_are_not_tried_again() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    let wide = texture(abi::MAX_VIDEO_W + 2, 2, |_, _| 0);
    let q = quad(&wide, 255);
    assert!(!show_background(&q, true));
    let c = current().unwrap();
    assert!(lock(&c.state).bg.upload.is_none());
    assert!(lock(&c.state).bg.failed.is_some());
    applied(&mut file);
    assert!(!show_background(&q, true));
    release();
}

#[test]
fn an_images_texels_are_uploaded_top_row_first() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    // stored bottom row first (an image): the first rows are its bottom
    let tex = texture(32, 20, |_, y| if y < 10 { 0x00_00FF } else { 0xFF_0000 });
    let q = BackgroundQuad {
        flipped: true,
        ..quad(&tex, 255)
    };
    assert!(shown(&mut file, &q));
    let c = current().unwrap();
    let slot = lock(&c.state)
        .bg
        .pictures
        .iter()
        .position(Option::is_some)
        .unwrap();
    let layout = PlaneLayout::new(32, 20);
    let base = slot_base(slot);
    let red = yuv(255, 0, 0);
    let blue = yuv(0, 0, 255);
    assert_eq!(bytes(&mut file, base, 1)[0], red[0]);
    assert_eq!(bytes(&mut file, base + 19 * layout.stride_y, 1)[0], blue[0]);
    assert_eq!(bytes(&mut file, base + layout.off_u, 1)[0], red[1]);
    assert_eq!(
        bytes(&mut file, base + layout.off_u + 9 * layout.stride_c, 1)[0],
        blue[1]
    );
    // the same texels the other way are another picture
    assert!(!show_background(&quad(&tex, 255), true));
    release();
}

#[test]
fn a_tinted_picture_is_the_texels_modulated_and_another_picture() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    // left half white, right half a grey-blue
    let tex = texture(32, 16, |x, _| if x < 16 { 0xFF_FFFF } else { 0x40_80C0 });
    let q = BackgroundQuad {
        tint: 0x80_C0FF,
        ..quad(&tex, 255)
    };
    assert!(shown(&mut file, &q));
    let c = current().unwrap();
    let slot = lock(&c.state)
        .bg
        .pictures
        .iter()
        .position(Option::is_some)
        .unwrap();
    let base = slot_base(slot);
    let layout = PlaneLayout::new(32, 16);
    // the renderer's modulation of each channel
    let modulated = |texel: u32, tint: u32| i32::try_from(mul255(texel, tint)).unwrap();
    let left = yuv(
        modulated(0xFF, 0x80),
        modulated(0xFF, 0xC0),
        modulated(0xFF, 0xFF),
    );
    let right = yuv(
        modulated(0x40, 0x80),
        modulated(0x80, 0xC0),
        modulated(0xC0, 0xFF),
    );
    let luma = bytes(&mut file, base, 32);
    assert_eq!((luma[0], luma[31]), (left[0], right[0]));
    let blue = bytes(&mut file, base + layout.off_u, 16);
    let red = bytes(&mut file, base + layout.off_v, 16);
    assert_eq!((blue[0], red[0]), (left[1], left[2]));
    assert_eq!((blue[15], red[15]), (right[1], right[2]));
    // white leaves the texels as they are
    let mut texels = vec![0xFF12_3456, 0x0089_ABCD];
    super::tint(&mut texels, WHITE);
    assert_eq!(texels, [0xFF12_3456, 0x0089_ABCD]);
    super::tint(&mut texels, 0x00_80FF);
    assert_eq!(
        texels,
        [
            0xFF00_0000 | mul255(0x34, 0x80) << 8 | 0x56,
            mul255(0xAB, 0x80) << 8 | 0xCD
        ]
    );
    // the same texels untinted are another picture
    assert!(!show_background(&quad(&tex, 255), true));
    release();
}

/// The texel position (texel centres at integers) output pixel `x` of a
/// layer's table samples along an axis.
fn sampled(offs: i32, step: u32, x: u32) -> f64 {
    (f64::from(offs) + f64::from(x) * f64::from(step)) / 65536.0
}

#[test]
fn a_scaled_cropped_picture_shows_the_part_the_frame_shows() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    // carbon-batocera's background: `<scale>1.10</scale>` from the
    // screen's corner (the quad 10 % larger than the 960x540 screen,
    // shown 2x), here also with its top rows cropped away (`v` from 0.05)
    let tex = texture(128, 72, |x, y| x << 16 | y);
    let rect = [0.0, 0.0, 960.0 * 1.1, 540.0 * 1.1];
    let q = BackgroundQuad {
        rect,
        tex: [0.0, 0.05, 1.0, 1.0],
        tint: 0x30_60C0,
        ..quad(&tex, 255)
    };
    assert!(shown(&mut file, &q));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    let l = desc.video;
    assert!(l.enable);
    // the whole output: what lies past the screen is not shown
    assert_eq!((l.dst_x, l.dst_y, l.dst_w, l.dst_h), (0, 0, 1920, 1080));
    // each output pixel's centre samples the texel the frame samples
    // there: the screen point (x + 0.5) / 2, the texel `u * 128 - 0.5`
    for x in [0, 1, 960, 1919] {
        // (the centre of output pixel `x` on the 2x scaled screen)
        let at = f64::midpoint(f64::from(x), 0.5);
        let want = at / f64::from(rect[2]) * 128.0 - 0.5;
        let got = sampled(l.offs_x, l.step_x, x);
        assert!((got - want).abs() < 0.01, "column {x}: {got} for {want}");
    }
    for y in [0, 539, 1079] {
        let at = f64::midpoint(f64::from(y), 0.5);
        let want = (0.05 + at / f64::from(rect[3]) * 0.95) * 72.0 - 0.5;
        let got = sampled(l.offs_y, l.step_y, y);
        assert!((got - want).abs() < 0.01, "row {y}: {got} for {want}");
    }
    // (the last column samples 1 / 1.1 of the picture's width)
    assert!(sampled(l.offs_x, l.step_x, 1919) < 128.0 / 1.1);
    release();
}

#[test]
fn a_color_stacks_picture_is_made_from_its_numbers() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    // knulli's base color under a gradient of its main color, 64x40
    let stack = ColorStack::vertical(64, 40, 0xFF12_1212, 0x4E97_D100, 0x4E97_D1C0);
    // (the texture names the first command: not the picture)
    let tex = texture(24, 24, |_, _| 0xFF_F1E8);
    let q = BackgroundQuad {
        rect: [0.0, 0.0, 960.0, 540.0],
        stack: Some(stack),
        ..quad(&tex, 255)
    };
    assert!(shown(&mut file, &q));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    let l = desc.video;
    assert_eq!((l.src_w, l.src_h), (64, 40));
    let layout = PlaneLayout::new(64, 40);
    let mut row = vec![0; 64];
    for y in [0, 13, 39] {
        stack.row(y, &mut row);
        let [blue, green, red, _] = row[5].to_le_bytes();
        let want = yuv(i32::from(red), i32::from(green), i32::from(blue))[0];
        assert_eq!(
            bytes(&mut file, l.base_y + y * layout.stride_y + 5, 1)[0],
            want,
            "row {y}"
        );
    }
    // (the rows differ: a gradient)
    assert_ne!(
        bytes(&mut file, l.base_y, 1),
        bytes(&mut file, l.base_y + 39 * layout.stride_y, 1)
    );
    // the texture's own picture is another one
    assert!(!show_background(&quad(&tex, 255), true));
    release();
}

#[test]
fn a_tiled_picture_is_the_tile_repeated_shown_one_to_one() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    // a 4x3 tile, each texel its own gray (stored rows: row r, column c)
    let gray = |c: u32, r: u32| 20 * (r * 4 + c) + 10;
    let tex = texture(4, 3, |c, r| gray(c, r) * 0x01_0101);
    let tile = Tile {
        width: 960 + 4,
        height: 540 + 3,
        col: 1,
        row: 2,
        down: false,
    };
    let q = BackgroundQuad {
        rect: [-2.0, -1.0, 962.0, 542.0],
        tex: [0.0, 0.0, 1.0, 1.0],
        tile: Some(tile),
        ..quad(&tex, 255)
    };
    assert!(shown(&mut file, &q));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    let l = desc.video;
    let base = l.base_y;
    // the picture's size, shown one texel per framebuffer pixel (2x on
    // this output)
    assert_eq!((l.src_w, l.src_h), (964, 543));
    assert_eq!((l.step_x, l.step_y), (0x8000, 0x8000));
    // pixel (x, y): column (1 + x) % 4, row (2 - y) % 3
    let layout = PlaneLayout::new(964, 543);
    for (x, y) in [(0, 0), (1, 0), (3, 0), (0, 1), (5, 2), (963, 542)] {
        let want = gray((1 + x) % 4, (2 + 3 - y % 3) % 3);
        let got = bytes(&mut file, base + y * layout.stride_y + x, 1)[0];
        let level = i32::try_from(want).expect("a gray level");
        let luma = yuv(level, level, level)[0];
        assert_eq!(got, luma, "pixel {x}, {y}");
    }
    // another phase is another picture
    let other = BackgroundQuad {
        tile: Some(Tile { col: 2, ..tile }),
        ..q
    };
    assert!(!show_background(&other, true));
    release();
}

/// The luma converted alone is [`yuv`]'s, for every color on a grid.
#[test]
fn luma_alone_is_yuvs() {
    for red in (0..=255).step_by(3) {
        for green in (0..=255).step_by(5) {
            for blue in (0..=255).step_by(7) {
                assert_eq!(luma(red, green, blue), yuv(red, green, blue)[0]);
            }
        }
    }
}
