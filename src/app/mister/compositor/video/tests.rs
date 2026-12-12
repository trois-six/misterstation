//! The video layer against a sparse file standing in for `/dev/mem`.

use super::super::tests::{detect, dev_mem, get, put, status, table};
use super::*;
use crate::app::mister::compositor::abi;

fn picture(w: u32, h: u32) -> PictureInfo {
    PictureInfo {
        layout: PlaneLayout::new(w, h),
        full_range: false,
    }
}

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

fn whole(rect: [f32; 4]) -> Placement {
    Placement {
        rect,
        tex: [0.0, 0.0, 1.0, 1.0],
        clip: Rect::new(0, 0, 960, 540),
        saturation: abi::SATURATION_ONE,
    }
}

#[test]
fn buffers_cycle_through_the_tables_the_core_applies() {
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let c = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    lock(&c.state).video.display = Some(display());
    c.publish();
    let seq0 = table(&mut file).0.seq;

    // only the owner gets buffers
    assert!(c.acquire_slot(7).is_none());
    assert!(c.claim_video(7));
    assert!(!c.claim_video(8));
    let slots: Vec<Slot> = (0..SLOTS).map(|_| c.acquire_slot(7).unwrap()).collect();
    assert!(c.acquire_slot(7).is_none());
    // dropping an unshown buffer frees it at once
    drop(slots);
    let pic = picture(320, 240);
    let a = c.acquire_slot(7).unwrap();
    // the picture's planes land in the buffer
    let luma: Vec<u8> = (0..320 * 240).map(|i| i as u8).collect();
    assert!(a.write_plane(&pic.layout, 0, &luma, 320));
    let u = vec![0x80u8; 160 * 120];
    assert!(a.write_plane(&pic.layout, 1, &u, 160));
    let base = RING_ADDR + a.index as u32 * SLOT_BYTES;
    assert_eq!(get(&mut file, base, 1)[0], u32::from_le_bytes([0, 1, 2, 3]));
    assert_eq!(get(&mut file, base + pic.layout.off_u, 1)[0], 0x8080_8080);
    let ia = a.index;
    c.show(7, a, pic);
    assert!(c.has_picture(7));
    // not placed this frame: the layer stays off
    c.publish();
    assert!(!table(&mut file).0.video.enable);
    c.place(7, whole([0.0, 0.0, 960.0, 540.0]));
    c.publish();
    let (d, _) = table(&mut file);
    assert!(d.video.enable);
    assert_eq!(d.ui.fmt, RgbFormat::Pargb8888);
    assert_eq!(d.video.base_y, RING_ADDR + ia as u32 * SLOT_BYTES);
    assert_eq!(d.seq, seq0 + 2);

    // the next picture replaces it: the first retires with the next table
    let b = c.acquire_slot(7).unwrap();
    c.show(7, b, pic);
    c.publish();
    let seq2 = table(&mut file).0.seq;
    assert_eq!(lock(&c.state).video.slots[ia], SlotState::Retired(seq2));
    // the core still shows the older table: not free yet
    let held: Vec<Slot> = std::iter::from_fn(|| c.acquire_slot(7)).collect();
    assert_eq!(held.len(), SLOTS - 2);
    drop(held);
    put(&mut file, abi::STAT_ADDR + abi::S_SEQ as u32, &[seq2]);
    let held: Vec<Slot> = std::iter::from_fn(|| c.acquire_slot(7)).collect();
    assert_eq!(held.len(), SLOTS - 1);
    drop(held);

    // released: the layer goes off, the UI opaque again
    c.release_video(7);
    c.publish();
    let (d, _) = table(&mut file);
    assert!(!d.video.enable);
    assert_eq!(d.ui.fmt, RgbFormat::Xrgb8888);
    assert!(c.claim_video(8));
}

#[test]
fn main_s_window_is_the_largest_integer_scale_centred() {
    assert_eq!(
        Window::new(960, 540, 1920, 1080),
        Window {
            x: 0,
            y: 0,
            scale: 2,
            width: 1920,
            height: 1080
        }
    );
    assert_eq!(Window::new(640, 360, 1920, 1080).scale, 3);
    let w = Window::new(1280, 720, 1920, 1080);
    assert_eq!((w.x, w.y, w.scale), (320, 180, 1));
    let w = Window::new(640, 480, 1920, 1080);
    assert_eq!((w.x, w.y, w.scale), (320, 60, 2));
}

#[test]
fn a_whole_picture_scales_like_the_model() {
    let pic = picture(320, 240);
    let win = Window::new(960, 540, 1920, 1080);
    let l = video_layer(
        &pic,
        &whole([100.0, 50.0, 420.0, 290.0]),
        &display(),
        &win,
        (1920, 1080),
        RING_ADDR,
    )
    .unwrap();
    assert_eq!((l.dst_x, l.dst_y, l.dst_w, l.dst_h), (200, 100, 640, 480));
    assert_eq!((l.step_x, l.offs_x), {
        let (s, o) = abi::scale_centered(320, 640);
        (s, o)
    });
    assert_eq!((l.step_y, l.offs_y), {
        let (s, o) = abi::scale_centered(240, 480);
        (s, o)
    });
    assert_eq!((l.cstep_x, l.coffs_x), (l.step_x / 2, l.offs_x / 2));
    assert_eq!(
        (l.cstep_y, l.coffs_y),
        (l.step_y / 2, l.offs_y / 2 - 0x4000)
    );
    assert_eq!(l.csc, abi::CSC_BT601_LIMITED);
    assert_eq!(
        (l.base_y, l.base_u, l.base_v, l.stride_y, l.stride_c),
        (
            RING_ADDR,
            RING_ADDR + 320 * 240,
            RING_ADDR + 320 * 240 + 160 * 120,
            320,
            160
        )
    );
    assert_eq!((l.opacity, l.fmt, l.enable), (255, 0, true));

    // full range: JPEG matrix and centred chroma
    let full = PictureInfo {
        full_range: true,
        ..pic
    };
    let l = video_layer(
        &full,
        &whole([0.0, 0.0, 960.0, 540.0]),
        &display(),
        &win,
        (1920, 1080),
        0,
    )
    .unwrap();
    assert_eq!(l.csc, abi::CSC_BT601_FULL);
    assert_eq!(l.coffs_x, l.offs_x / 2 - 0x4000);
}

#[test]
fn the_layer_is_clipped_where_the_ui_is() {
    let pic = picture(320, 240);
    let win = Window::new(960, 540, 1920, 1080);
    let unclipped = video_layer(
        &pic,
        &whole([-160.0, 0.0, 160.0, 240.0]),
        &display(),
        &win,
        (1920, 1080),
        0,
    )
    .unwrap();
    // half of it left of the output: the offset moves instead
    assert_eq!((unclipped.dst_x, unclipped.dst_w), (0, 320));
    let (step, offs) = abi::scale_centered(320, 640);
    assert_eq!(unclipped.step_x, step);
    assert_eq!(unclipped.offs_x, offs + 320 * step as i32);

    // the scissor
    let mut p = whole([100.0, 50.0, 420.0, 290.0]);
    p.clip = Rect::new(200, 100, 50, 60);
    let l = video_layer(&pic, &p, &display(), &win, (1920, 1080), 0).unwrap();
    assert_eq!((l.dst_x, l.dst_y, l.dst_w, l.dst_h), (400, 200, 100, 120));
    // a crop (the texture coordinates) and a screen offset
    let mut p = whole([0.0, 0.0, 320.0, 240.0]);
    p.tex = [0.25, 0.0, 0.75, 1.0];
    let d = Display {
        offset_x: 10,
        ..display()
    };
    let l = video_layer(&pic, &p, &d, &win, (1920, 1080), 0).unwrap();
    assert_eq!((l.dst_x, l.dst_w), (20, 640));
    let (step, offs) = abi::scale_centered(160, 640);
    assert_eq!(l.step_x, step);
    assert_eq!(l.offs_x, offs + 80 * 65536);
    // outside the window, mirrored or empty: nothing
    let small = Window::new(640, 480, 1920, 1080);
    assert!(
        video_layer(
            &pic,
            &whole([700.0, 0.0, 900.0, 100.0]),
            &display(),
            &small,
            (1920, 1080),
            0
        )
        .is_none()
    );
    let mut flipped = whole([0.0, 0.0, 100.0, 100.0]);
    flipped.tex = [1.0, 0.0, 0.0, 1.0];
    assert!(video_layer(&pic, &flipped, &display(), &win, (1920, 1080), 0).is_none());
}

#[test]
fn pictures_fit_the_buffers() {
    let l = PlaneLayout::new(321, 241);
    assert_eq!((l.stride_y, l.stride_c), (336, 176));
    assert_eq!(l.off_u, 336 * 241);
    assert_eq!(l.off_v, l.off_u + 176 * 121);
    assert_eq!(l.plane(2), (l.off_v, 176, 121));
    assert_eq!(fit_picture(640, 480), Some((640, 480)));
    assert_eq!(fit_picture(320, 240), Some((320, 240)));
    for (w, h) in [
        (1280, 720),
        (1920, 1080),
        (4096, 64),
        (64, 4096),
        (800, 600),
    ] {
        let (fw, fh) = fit_picture(w, h).unwrap();
        assert!(PlaneLayout::new(fw, fh).fits(), "{w}x{h} -> {fw}x{fh}");
        let aspect = |a: u32, b: u32| f64::from(a) / f64::from(b);
        assert!(
            (aspect(fw, fh) / aspect(w, h) - 1.0).abs() < 0.1,
            "{w}x{h} -> {fw}x{fh}"
        );
        // not much smaller than a buffer allows (unless the line memories
        // limit the width)
        assert!(
            fw == abi::MAX_VIDEO_W || PlaneLayout::new(fw, fh).bytes() > SLOT_BYTES / 2,
            "{w}x{h}"
        );
    }
}

#[test]
fn pictures_no_buffer_holds_go_to_the_software_path() {
    // 2 pixels wide, still past the core's 4095 lines and, at 20000 lines,
    // past a buffer (640,000 bytes): no size of that aspect fits
    for (w, h) in [(2, 20000), (1, 65535), (2, 65534), (3, 6000), (2, 4096)] {
        assert_eq!(fit_picture(w, h), None, "{w}x{h}");
        assert_eq!(layer_picture_size(w, h, None), None, "{w}x{h}");
    }
    assert_eq!(fit_picture(2, 4094), Some((2, 4094)));
    // placed: copied at the drawn size, which fits
    assert_eq!(
        layer_picture_size(2, 20000, Some((100, 600))),
        Some((2, 600))
    );
    assert_eq!(layer_picture_size(2, 20000, Some((100, 8000))), None);

    // a layout no buffer holds is never copied (it would overwrite the
    // next buffers, or run past the ring in the last ones)
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let c = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    lock(&c.state).video.display = Some(display());
    assert!(c.claim_video(7));
    assert_eq!(c.picture_size(7, 2, 20000), None);
    let slots: Vec<Slot> = (0..SLOTS).map(|_| c.acquire_slot(7).unwrap()).collect();
    let last = slots.last().unwrap();
    let tall = PlaneLayout::new(2, 20000);
    assert!(tall.bytes() > SLOT_BYTES);
    let luma = vec![0xAAu8; 16 * 20000];
    assert!(!last.write_plane(&tall, 0, &luma, 16));
    assert!(!slots[0].write_plane(&tall, 0, &luma, 16));
    // the next buffer is untouched
    assert_eq!(get(&mut file, RING_ADDR + SLOT_BYTES, 1)[0], 0);
}

/// `mul255` of the software renderer.
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// The software renderer's source over: `s * a + d * (255 - a)`.
fn over(d: u32, s: u32, a: u32) -> u32 {
    mul255(s, a) + mul255(d, 255 - a)
}

#[test]
fn a_premultiplied_hole_composes_what_the_software_draws() {
    // The renderer draws the video's key black then white; the UI keeps
    // the black pass with alpha 255 - (white - black); the core blends it
    // over the video with the premultiplied formula. That is the software
    // picture (the video drawn, then the layers over it) within rounding.
    let mut rng = 0x1234_5678u32;
    let mut next = |n: u32| {
        rng = rng.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (rng >> 8) % n
    };
    let mut worst = 0;
    for _ in 0..20_000 {
        let under = next(256);
        // the video quad's colour (ES's fade from black) and alpha
        let (fade, alpha) = (next(256), if next(3) == 0 { next(256) } else { 255 });
        // up to three layers over it
        let layers: Vec<(u32, u32)> = (0..next(4)).map(|_| (next(256), next(256))).collect();
        let draw = |v: u32| {
            let mut d = over(under, mul255(v, fade), alpha);
            for &(c, a) in &layers {
                d = over(d, c, a);
            }
            d
        };
        let (black, white) = (draw(0), draw(255));
        let a = 255 - (white - black);
        for v in [0, 1, 16, 100, 128, 200, 235, 254, 255] {
            let fpga = u32::from(abi::blend(black as u8, v as u8, a as u8, 255, true));
            let diff = fpga.abs_diff(draw(v));
            worst = worst.max(diff);
        }
    }
    assert!(worst <= 3, "worst difference {worst}");
}

#[test]
fn pictures_shown_while_the_layer_is_off_still_retire() {
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let c = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    lock(&c.state).video.display = Some(display());
    assert!(c.claim_video(3));
    let pic = picture(64, 48);
    let a = c.acquire_slot(3).unwrap();
    let ia = a.index;
    c.show(3, a, pic);
    c.place(3, whole([0.0, 0.0, 64.0, 48.0]));
    c.publish();
    assert!(table(&mut file).0.video.enable);
    // a frame without the video drawn: the layer goes off
    lock(&c.state).video.placement = None;
    c.publish();
    let (d, _) = table(&mut file);
    assert!(!d.video.enable);
    // the next picture, still not drawn: no new table, but the first
    // picture is in no table any more
    let b = c.acquire_slot(3).unwrap();
    c.show(3, b, pic);
    c.publish();
    assert_eq!(table(&mut file).0.seq, d.seq);
    assert_eq!(lock(&c.state).video.slots[ia], SlotState::Retired(d.seq));
    // the core is not composing yet: a zero output size places nothing
    lock(&c.state).out = (0, 0);
    assert!(!c.video_possible());
}

#[test]
fn pictures_shrunk_more_than_the_core_can_are_copied_at_the_drawn_size() {
    // pixel-metadata's video view on the DE10-Nano: a 640x480 video drawn
    // 309x232 (1280x720 framebuffer on 1080p) underran the core's fetcher
    assert_eq!(
        layer_picture_size(640, 480, Some((309, 232))),
        Some((308, 232))
    );
    // up to 2x the core shrinks the picture itself
    assert_eq!(
        layer_picture_size(640, 480, Some((356, 267))),
        Some((640, 480))
    );
    assert_eq!(
        layer_picture_size(640, 480, Some((320, 240))),
        Some((640, 480))
    );
    assert_eq!(layer_picture_size(640, 480, None), Some((640, 480)));
    // magnified: as is; too large for a buffer: fitted as before
    assert_eq!(
        layer_picture_size(320, 240, Some((960, 720))),
        Some((320, 240))
    );
    assert_eq!(
        layer_picture_size(1920, 1080, None),
        fit_picture(1920, 1080)
    );
    assert_eq!(
        layer_picture_size(1920, 1080, Some((1280, 720))),
        fit_picture(1920, 1080)
    );
    assert_eq!(
        layer_picture_size(1920, 1080, Some((320, 180))),
        Some((320, 180))
    );

    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let c = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    lock(&c.state).video.display = Some(display());
    assert!(c.claim_video(5));
    assert_eq!(c.picture_size(5, 640, 480), Some((640, 480)));
    // 960x540 on 1080p (scale 2): a 160x116 quad is 320x232 output pixels
    let small = whole([10.0, 20.0, 170.0, 136.0]);
    c.place(5, small);
    assert_eq!(c.picture_size(5, 640, 480), Some((320, 232)));
    // another player gets no limit
    assert_eq!(c.picture_size(6, 640, 480), Some((640, 480)));
    // the copied picture keeps the layer's vertical step within 2x
    let (w, h) = c.picture_size(5, 640, 480).unwrap();
    let win = Window::new(960, 540, 1920, 1080);
    let l = video_layer(&picture(w, h), &small, &display(), &win, (1920, 1080), 0).unwrap();
    assert!(l.step_y <= MAX_DOWNSCALE_Y << 16, "step {:#x}", l.step_y);
    // a crop (`minSize`): the whole picture is larger than the quad
    let mut cropped = small;
    cropped.tex = [0.0, 0.25, 1.0, 0.75];
    c.place(5, cropped);
    assert_eq!(c.picture_size(5, 640, 480), Some((640, 480)));
    // larger: the core shrinks it
    c.place(5, whole([0.0, 0.0, 200.0, 150.0]));
    assert_eq!(c.picture_size(5, 640, 480), Some((640, 480)));
    // given up: no limit while another player may take the layer
    c.place(5, small);
    c.release_video(5);
    assert_eq!(c.picture_size(5, 640, 480), Some((640, 480)));
    assert!(c.claim_video(6));
    assert_eq!(c.picture_size(6, 640, 480), Some((640, 480)));
    c.release_video(6);
    // the same player's next video (a game list's next game): its first
    // pictures already fit, before it is placed again
    assert!(c.claim_video(5));
    assert_eq!(c.picture_size(5, 640, 480), Some((320, 232)));
}

/// Between rendered frames, a new picture is published where the last
/// frame placed the video; never for another owner, before a frame placed
/// it, or through a released compositor.
#[test]
fn pictures_between_frames_go_where_the_last_frame_placed_the_video() {
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let c = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    lock(&c.state).video.display = Some(display());
    assert!(c.claim_video(7));
    let pic = picture(320, 240);
    c.show(7, c.acquire_slot(7).unwrap(), pic);
    // no frame placed it yet
    assert!(!c.publish_unrendered(7));
    // a rendered frame places it (`frame_end`'s steps)
    c.place(7, whole([0.0, 0.0, 480.0, 270.0]));
    {
        let mut st = lock(&c.state);
        c.publish_locked(&mut st);
        st.video.last_placement = st.video.placement.take().zip(st.video.owner);
    }
    let placed = table(&mut file).0;
    assert!(placed.video.enable);
    // the next picture, no frame rendered: same place, new buffer
    let b = c.acquire_slot(7).unwrap();
    let ib = b.index;
    c.show(7, b, pic);
    assert!(!c.publish_unrendered(8), "another owner");
    assert!(c.publish_unrendered(7));
    let d = table(&mut file).0;
    assert_eq!(d.video.base_y, RING_ADDR + ib as u32 * SLOT_BYTES);
    assert_eq!(
        (d.video.dst_w, d.video.dst_h),
        (placed.video.dst_w, placed.video.dst_h)
    );
    assert!(lock(&c.state).video.placement.is_none(), "between frames");
    // released (a core loaded meanwhile): nothing written any more
    c.deactivate();
    let off = table(&mut file).0;
    assert_eq!(off.flags, 0);
    assert!(!c.publish_unrendered(7));
    assert_eq!(table(&mut file).0, off);
}

/// A picture the decoder thread shows itself is the last written table
/// again with only its video layer's buffer changed; refused (the slot
/// given back) for another owner, before a table showed the video, and
/// through a released compositor. The picture it replaces retires.
#[test]
fn a_picture_presented_at_once_changes_only_the_video_buffer() {
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::STAT_ADDR, &status(1, 0));
    let comp = Arc::new(detect(tmp.path(), &mut file, true).unwrap());
    let c = &comp;
    lock(&c.state).video.display = Some(display());
    assert!(c.claim_video(7));
    let pic = picture(320, 240);
    // no table shows the video yet
    let first = c.acquire_slot(7).unwrap();
    let first = c.present(7, first, pic).expect_err("not placed yet");
    let i_first = first.index;
    c.show(7, first, pic);
    // a rendered frame places it (`frame_end`'s steps)
    c.place(7, whole([0.0, 0.0, 480.0, 270.0]));
    {
        let mut st = lock(&c.state);
        c.publish_locked(&mut st);
        st.video.last_placement = st.video.placement.take().zip(st.video.owner);
    }
    let (placed, _) = table(&mut file);
    assert!(placed.video.enable);
    // a frame being drawn places it elsewhere: the table written keeps the
    // published place until that frame ends
    c.place(7, whole([100.0, 100.0, 200.0, 200.0]));
    let next = c.acquire_slot(7).unwrap();
    let i_next = next.index;
    let next = c.present(8, next, pic).expect_err("another owner");
    assert!(c.present(7, next, pic).is_ok());
    let (shown, _) = table(&mut file);
    assert_eq!(shown.seq, placed.seq + 2);
    assert_eq!(shown.video.base_y, slot_base(i_next));
    assert_eq!(
        Descriptor {
            seq: 0,
            video: VideoLayer {
                base_y: 0,
                base_u: 0,
                base_v: 0,
                ..shown.video
            },
            ..shown
        },
        Descriptor {
            seq: 0,
            video: VideoLayer {
                base_y: 0,
                base_u: 0,
                base_v: 0,
                ..placed.video
            },
            ..placed
        },
        "only the buffer changed"
    );
    assert_eq!(
        lock(&c.state).video.slots[i_first],
        SlotState::Retired(shown.seq)
    );
    assert!(c.has_picture(7));
    // that frame ends: its place, with the picture presented
    c.publish();
    let (moved, _) = table(&mut file);
    assert_eq!(moved.video.base_y, slot_base(i_next));
    assert_ne!(moved.video.dst_x, placed.video.dst_x);
    // released (a core loaded meanwhile): nothing written any more
    let last = c.acquire_slot(7).unwrap();
    c.deactivate();
    let off = table(&mut file).0;
    assert!(c.present(7, last, pic).is_err());
    assert_eq!(table(&mut file).0, off);
}
