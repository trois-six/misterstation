//! The ABI port against the C reference model's own outputs
//! (`tests/fixtures/mister/compositor_model.txt`, recorded by
//! `compositor_model_gen.c` from the menu core's `model/mst_ref.c`).

use super::*;

fn model() -> Vec<Vec<String>> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mister/compositor_model.txt"
    );
    std::fs::read_to_string(path)
        .expect("fixture")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_whitespace().map(str::to_owned).collect())
        .collect()
}

fn lines(kind: &str) -> Vec<Vec<i64>> {
    let all = model();
    let v: Vec<Vec<i64>> = all
        .iter()
        .filter(|l| l[0] == kind)
        .map(|l| l[1..].iter().map(|x| x.parse().unwrap()).collect())
        .collect();
    assert!(!v.is_empty(), "no {kind} lines");
    v
}

#[test]
fn scale_steps_and_offsets_match_the_model() {
    for l in lines("centered") {
        let (step, offs) = scale_centered(l[0] as u32, l[1] as u32);
        assert_eq!((i64::from(step), i64::from(offs)), (l[2], l[3]), "{l:?}");
    }
    for l in lines("nearest") {
        let (step, offs) = scale_nearest(l[0] as u32, l[1] as u32);
        assert_eq!((i64::from(step), i64::from(offs)), (l[2], l[3]), "{l:?}");
    }
}

#[test]
fn blending_matches_the_model() {
    for l in lines("blend") {
        let [s, d, a, op] = [l[0], l[1], l[2], l[3]].map(|x| x as u8);
        assert_eq!(i64::from(blend(s, d, a, op, false)), l[4], "{l:?}");
        assert_eq!(i64::from(blend(s, d, a, op, true)), l[5], "{l:?} premul");
    }
    // the identities the ABI promises
    for v in 0..=255u8 {
        assert_eq!(blend(v, 255 - v, 255, 255, false), v);
        assert_eq!(blend(v, 255 - v, 0, 255, false), 255 - v);
        assert_eq!(blend(v, 255 - v, 255, 255, true), v);
        assert_eq!(blend(0, v, 0, 255, true), v);
    }
}

#[test]
fn bilinear_samples_match_the_model() {
    for l in lines("bilinear") {
        let [a, b, c, d, fx, fy] = [l[0], l[1], l[2], l[3], l[4], l[5]].map(|x| x as u8);
        assert_eq!(i64::from(bilinear(a, b, c, d, fx, fy)), l[6], "{l:?}");
    }
}

#[test]
fn colour_matrices_match_the_model() {
    let presets = [CSC_BT601_LIMITED, CSC_BT709_LIMITED, CSC_BT601_FULL];
    for l in lines("yuv") {
        let m = &presets[l[0] as usize];
        let rgb = yuv_to_rgb(m, l[1] as u8, l[2] as u8, l[3] as u8);
        assert_eq!(rgb.map(i64::from), [l[4], l[5], l[6]], "{l:?}");
    }
}

#[test]
fn source_indices_match_the_model() {
    for l in lines("index") {
        let (acc, n) = (l[0] as i32, l[1] as u32);
        assert_eq!(i64::from(nearest_index(acc, n)), l[2], "{l:?}");
        let (i0, i1, f) = bilinear_index(acc, n);
        assert_eq!(
            [i64::from(i0), i64::from(i1), i64::from(f)],
            [l[3], l[4], l[5]],
            "{l:?}"
        );
    }
}

fn model_desc(name: &str) -> [u32; DESC_WORDS] {
    let all = model();
    let l = all
        .iter()
        .find(|l| l[0] == "desc" && l[1] == name)
        .expect("descriptor line");
    let mut w = [0u32; DESC_WORDS];
    for (w, x) in w.iter_mut().zip(&l[2..]) {
        *w = u32::from_str_radix(x, 16).unwrap();
    }
    assert_eq!(l.len() - 2, DESC_WORDS);
    w
}

/// The descriptors `compositor_model_gen.c` packs.
fn ui_only() -> Descriptor {
    Descriptor {
        seq: 2,
        flags: FLAG_ENABLE,
        lfb_guard: 960 | 540 << 16,
        ui: RgbLayer {
            enable: true,
            follow_lfb: true,
            fmt: RgbFormat::Xrgb8888,
            opacity: 255,
            ..RgbLayer::default()
        },
        ..Descriptor::default()
    }
}

fn all_layers() -> Descriptor {
    let (bsx, box_) = scale_nearest(480, 1920);
    let (bsy, boy) = scale_nearest(270, 1080);
    let (vsx, vox) = scale_centered(320, 960);
    let (vsy, voy) = scale_centered(240, 720);
    Descriptor {
        seq: 0x1234,
        flags: FLAG_ENABLE | FLAG_VIDEO_ABOVE_UI,
        bg_color: 0xFF20_2040,
        lfb_guard: 1920 | 1080 << 16,
        ui: RgbLayer {
            enable: true,
            follow_lfb: true,
            fmt: RgbFormat::Pargb8888,
            opacity: 200,
            swap_rb: true,
            bilinear: false,
            base: 0x2200_1000,
            stride: 7680,
            src_w: 1920,
            src_h: 1080,
            dst_x: 10,
            dst_y: 20,
            dst_w: 1900,
            dst_h: 1060,
            step_x: 0x10000,
            step_y: 0x10000,
            offs_x: -0x8000,
            offs_y: 0x12345,
        },
        bg: RgbLayer {
            enable: true,
            fmt: RgbFormat::Rgb565,
            opacity: 255,
            base: BUF0_ADDR,
            stride: 960,
            src_w: 480,
            src_h: 270,
            dst_w: 1920,
            dst_h: 1080,
            step_x: bsx,
            step_y: bsy,
            offs_x: box_,
            offs_y: boy,
            ..RgbLayer::default()
        },
        video: VideoLayer {
            enable: true,
            opacity: 160,
            base_y: BUF1_ADDR,
            base_u: BUF1_ADDR + 0x20000,
            base_v: BUF1_ADDR + 0x30000,
            stride_y: 320,
            stride_c: 160,
            src_w: 320,
            src_h: 240,
            dst_x: 200,
            dst_y: 150,
            dst_w: 960,
            dst_h: 720,
            step_x: vsx,
            step_y: vsy,
            offs_x: vox,
            offs_y: voy,
            cstep_x: vsx / 2,
            cstep_y: vsy / 2,
            coffs_x: vox / 2,
            coffs_y: voy / 2 - 16384,
            csc: CSC_BT709_LIMITED,
            fmt: 0,
        },
        ..Descriptor::default()
    }
}

#[test]
fn descriptors_pack_like_the_model() {
    assert_eq!(ui_only().pack(), model_desc("ui"));
    let mut d = all_layers();
    assert_eq!(d.pack(), model_desc("all"));
    d.video.csc = CSC_BT601_FULL;
    d.flags = 0;
    d.seq = 0xFFFF_FFFE;
    assert_eq!(d.pack(), model_desc("full"));
}

#[test]
fn descriptors_unpack_to_what_was_packed() {
    for d in [ui_only(), all_layers()] {
        let mut want = d;
        // the colour's top byte is not part of the table
        want.bg_color &= 0x00FF_FFFF;
        assert_eq!(Descriptor::unpack(&d.pack()), want);
    }
}

/// The bytes of a `kind name hex` line of the fixture.
fn hex_line(kind: &str, name: &str) -> Vec<u8> {
    let all = model();
    let l = all
        .iter()
        .find(|l| l[0] == kind && l[1] == name)
        .unwrap_or_else(|| panic!("no {kind} {name} line"));
    (0..l[2].len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&l[2][i..i + 2], 16).unwrap())
        .collect()
}

/// The fixture's frames of the background layer (`compositor_model_gen.c`'s
/// `bg_frames`): the table packed by the model.
const BG_FRAMES: [&str; 10] = [
    "bl_xrgb",
    "bl_whole",
    "nr_whole",
    "nr_xrgb",
    "bl_565",
    "bl_1555",
    "bl_argb",
    "bl_pargb",
    "bl_zoom",
    "bl_centered",
];

/// Where the generator's source picture lies, and the output's size.
const SRC_ADDR: u32 = 0x2400_0100;
const OUT: (u32, u32) = (12, 8);

#[test]
fn background_frames_match_the_model_nearest_and_bilinear() {
    let src = hex_line("src", "ddr3");
    let rd = |addr: u32| {
        addr.checked_sub(SRC_ADDR)
            .and_then(|i| src.get(i as usize).copied())
            .unwrap_or(0)
    };
    for name in BG_FRAMES {
        let words = model_desc(name);
        let d = Descriptor::unpack(&words);
        // the table packs back to the model's, `BILINEAR` included
        assert_eq!(d.pack(), words, "{name}");
        assert_eq!(
            d.bg.bilinear,
            words[(OFF_BG + L_CTRL) / 4] & CTRL_BILINEAR != 0
        );
        let got = compose_background(&rd, &d, OUT.0, OUT.1);
        assert_eq!(got, hex_line("frame", name), "{name}");
    }
    // the ABI's promise: whole-pixel positions give the nearest picture
    assert_eq!(hex_line("frame", "bl_whole"), hex_line("frame", "nr_whole"));
    assert_ne!(hex_line("frame", "bl_xrgb"), hex_line("frame", "nr_xrgb"));
}

#[test]
fn the_bilinear_bit_is_the_background_layers_bit_9() {
    let mut d = Descriptor::default();
    d.bg.bilinear = true;
    let w = d.pack();
    assert_eq!(w[(OFF_BG + L_CTRL) / 4], 1 << 9);
    assert_eq!(w[(OFF_UI + L_CTRL) / 4], 0);
    assert!(Descriptor::unpack(&w).bg.bilinear);
}

#[test]
fn status_block_fields() {
    let w = [
        STAT_MAGIC,
        VERSION,
        1234,
        42,
        0x26,
        0,
        1920 | 1080 << 16,
        960 | 540 << 16,
        0xDEAD_BEEF,
    ];
    let s = Status::from_words(&w);
    assert!(s.is_valid());
    assert_eq!((s.frame, s.applied_seq, s.state), (1234, 42, 0x26));
    assert_eq!((s.out_w, s.out_h, s.lfb_w, s.lfb_h), (1920, 1080, 960, 540));
    assert!(!Status::from_words(&[0; 9]).is_valid());
    // a later minor of major 1 is this ABI, no other major is
    for (version, valid) in [
        (0x0001_0001, true),
        (0x0001_FFFF, true),
        (0, false),
        (0x0000_0009, false),
        (0x0002_0000, false),
        (0x0002_0002, false),
        (0x0003_0000, false),
    ] {
        let mut other = w;
        other[1] = version;
        assert_eq!(Status::from_words(&other).is_valid(), valid, "{version:#x}");
    }
}

#[test]
fn underrun_events_decode_as_the_core_packs_them() {
    // model/mst_abi.h's MST_EV_*: line 812, 37 lines, the video late of
    // the UI and the video; frame 9876; waits 7000 and 12 clocks;
    // fetching line 815 in state 13, the half page, the rasterizer
    let w = [
        0x32C | 0x25 << 12 | 0x8 << 24 | 0x9 << 28,
        9876,
        0x1B58 | 0xC << 16,
        0x32F | 0xD << 12 | 1 << 17 | 1 << 18,
    ];
    let e = UnderrunEvent::from_words(w);
    assert_eq!(
        e,
        UnderrunEvent {
            line: 812,
            lines: 37,
            late: 0x8,
            shown: 0x9,
            frame: 9876,
            wait1: 7000,
            wait2: 12,
            fetch: 815,
            state: 13,
            half: true,
            raster: true,
        }
    );
    let e = UnderrunEvent::from_words([0, 0, 0, 0]);
    assert!(!e.half && !e.raster);
    // the events fit the status block before the rasterizer's status
    const { assert!(S_EVENTS + EV_SLOTS as usize * EV_BYTES <= 0x80 && S_EV_COUNT < S_EVENTS) };
}

#[test]
fn sequence_order_wraps() {
    assert!(seq_reached(4, 4));
    assert!(seq_reached(6, 4));
    assert!(!seq_reached(2, 4));
    assert!(seq_reached(2, 0xFFFF_FFFE));
    assert!(!seq_reached(0xFFFF_FFFC, 2));
}

// ---- the four layers -----------------------------------------------------

/// Where `compositor_model_gen.c`'s `layer_frames` puts its pictures, its
/// UI picture and its video planes; the output's size.
const PICTURES: u32 = 0x2A00_0000;
const L_OUT: (u32, u32) = (32, 12);

/// The fixture's frames of the UI, the background and the video
/// (`layer_frames`).
const LAYER_FRAMES: [&str; 3] = ["layers", "video_above", "empty"];

/// The DDR of frame `name`: its table, layer 2's descriptor, the pictures,
/// the UI picture and the video planes.
fn frame_ddr(name: &str) -> std::collections::BTreeMap<u32, Vec<u8>> {
    let mut mem = std::collections::BTreeMap::new();
    let table: Vec<u8> = model_desc(name)
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    mem.insert(DESC_ADDR, table);
    // (when the frame has one)
    if model().iter().any(|l| l[0] == "l2" && l[1] == name) {
        mem.insert(L2_ADDR, hex_line("l2", name));
    }
    mem.insert(PICTURES, hex_line("mem", "pictures"));
    mem.insert(BUF1_ADDR, hex_line("mem", "ui"));
    for (k, plane) in (0u32..).zip(["video_y", "video_u", "video_v"]) {
        mem.insert(BUF1_ADDR + 0x1000 + 0x100 * k, hex_line("mem", plane));
    }
    mem
}

/// Reads a byte of `mem` (0 outside its regions).
fn read(mem: &std::collections::BTreeMap<u32, Vec<u8>>, addr: u32) -> u8 {
    mem.range(..=addr)
        .next_back()
        .and_then(|(base, b)| b.get((addr - base) as usize).copied())
        .unwrap_or(0)
}

/// Main's 32x12 framebuffer of the generator, shown.
fn frame_lfb() -> Lfb {
    Lfb {
        en: true,
        fmt: 6,
        base: 0x2200_0000,
        width: L_OUT.0,
        height: L_OUT.1,
        stride: L_OUT.0 * 4,
        hmax: L_OUT.0 - 1,
        vmax: L_OUT.1 - 1,
        ..Lfb::default()
    }
}

/// The state and the frame of `name` are the model's.
fn check_frame(name: &str) {
    let mem = frame_ddr(name);
    let rd = |a| read(&mem, a);
    let cfg = config(&rd, &frame_lfb(), true);
    assert_eq!(
        cfg.state.to_be_bytes().as_slice(),
        hex_line("state", name).as_slice(),
        "{name} state"
    );
    assert_eq!(
        compose(&rd, &cfg, L_OUT.0, L_OUT.1),
        hex_line("frame", name),
        "{name}"
    );
}

#[test]
fn layer_frames_match_the_model_in_both_orders() {
    for name in LAYER_FRAMES {
        check_frame(name);
    }
    // the video over the UI is another order; without a layer, the
    // table's colour
    assert_ne!(
        hex_line("frame", "layers"),
        hex_line("frame", "video_above")
    );
    assert!(
        hex_line("frame", "empty")
            .chunks(3)
            .all(|p| p == [0x40, 0x50, 0x60])
    );
}

/// The fixture's frames of layer 2 (`layer2_frames`).
const LAYER2_FRAMES: [&str; 5] = ["l2_fade", "l2_under", "l2_swapped", "l2_noflag", "l2_out"];

#[test]
fn layer2_frames_match_the_model_and_pack_alike() {
    for name in LAYER2_FRAMES {
        check_frame(name);
    }
    // the port packs layer 2 as the model does
    for l in model().iter().filter(|l| l[0] == "l2") {
        let bytes = hex_line("l2", &l[1]);
        let w: [u32; L2_WORDS] = std::array::from_fn(|i| {
            u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
        });
        let d = Descriptor {
            layer2: unpack_rgb(&w),
            ..Descriptor::default()
        };
        assert_eq!(d.pack_layer2(), w, "{}", l[1]);
    }
    // the ABI's promises: without its flag, or outside the regions, the
    // frame of the background alone; a cross-fade differs from it
    let state = |name| u32::from_be_bytes(hex_line("state", name).try_into().unwrap());
    assert_ne!(state("l2_out") & ST_REJ_LAYER2, 0);
    assert_eq!(state("l2_noflag") & ST_REJ_LAYER2, 0);
    assert_ne!(
        hex_line("frame", "l2_under"),
        hex_line("frame", "l2_noflag")
    );
    assert_eq!(hex_line("frame", "l2_out"), hex_line("frame", "l2_noflag"));
}

#[test]
fn the_reserved_words_are_written_zero() {
    let w = all_layers().pack();
    assert_eq!(w[0x018 / 4..0x020 / 4], [0, 0]);
}

#[test]
fn the_four_layers_model_draws_the_background_alone_alike() {
    let src = hex_line("src", "ddr3");
    for name in BG_FRAMES {
        let words = model_desc(name);
        let mut mem = std::collections::BTreeMap::new();
        mem.insert(SRC_ADDR, src.clone());
        mem.insert(
            DESC_ADDR,
            words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        );
        let lfb = Lfb {
            width: OUT.0,
            height: OUT.1,
            stride: OUT.0 * 4,
            hmax: OUT.0 - 1,
            vmax: OUT.1 - 1,
            ..frame_lfb()
        };
        let cfg = config(&|a| read(&mem, a), &lfb, true);
        assert_eq!(
            compose(&|a| read(&mem, a), &cfg, OUT.0, OUT.1),
            hex_line("frame", name),
            "{name}"
        );
    }
}

/// A `saturation` folded into the colour matrix gives the software path's
/// colour (converted, then mixed) to rounding inside the RGB cube.
#[test]
fn a_saturated_matrix_mixes_the_color_like_the_software_path() {
    use crate::core::math::Vec2;
    use crate::core::renderer::effects::{ImageTint, PictureEffects};
    for base in [CSC_BT601_LIMITED, CSC_BT601_FULL] {
        assert_eq!(base.saturated(SATURATION_ONE), Some(base));
        for (s256, saturation) in [
            (0, 0.0),
            (64, 0.25),
            (192, 0.75),
            (255, 0.996_093_75),
            (320, 1.25),
        ] {
            let matrix = base.saturated(s256).unwrap();
            assert_eq!(matrix.y_off, base.y_off);
            let fx = PictureEffects {
                saturation,
                corner: Vec2::ZERO,
                corner_outset: crate::core::math::Vec4::ZERO,
                tint: ImageTint::None,
                crop: Vec2::ZERO,
                pixelate: Vec2::ZERO,
            };
            for luma in (16..=235).step_by(17) {
                for cb in (16..=240).step_by(28) {
                    for cr in (16..=240).step_by(28) {
                        // inside the cube only: the software path clamps first
                        let unclamped = |channel: usize| {
                            let coef = |k: usize| i32::from(base.c[3 * channel + k]);
                            (coef(0) * (i32::from(luma) - i32::from(base.y_off))
                                + coef(1) * (i32::from(cb) - 128)
                                + coef(2) * (i32::from(cr) - 128)
                                + 4096)
                                >> 13
                        };
                        if (0..3).any(|channel| !(0..=255).contains(&unclamped(channel))) {
                            continue;
                        }
                        let [red, green, blue] = yuv_to_rgb(&base, luma, cb, cr);
                        let mut software = [red, green, blue, 255];
                        fx.apply(&mut software, 1, 1);
                        let core = yuv_to_rgb(&matrix, luma, cb, cr);
                        for (a, b) in core.iter().zip(software) {
                            assert!(
                                a.abs_diff(b) <= 2,
                                "{s256} {luma} {cb} {cr}: {core:?} vs {software:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    // an over-saturation beyond the coefficients' range
    assert_eq!(CSC_BT601_LIMITED.saturated(512), None);
}
