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
        if show_background(q) {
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
    assert!(!show_background(&wallpaper));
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
    assert!(!show_background(&q));
    let c = current().unwrap();
    assert!(lock(&c.state).bg.upload.is_none());
    assert!(lock(&c.state).bg.failed.is_some());
    applied(&mut file);
    assert!(!show_background(&q));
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
    assert!(!show_background(&quad(&tex, 255)));
    release();
}
