//! The sprite layer against a sparse file standing in for `/dev/mem`: the
//! version and the clear, the sources in the arena, the blocks used in
//! turn, the table, and what the core's model reads from them.

#![allow(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::decimal_bitwise_operands
)] // (small test sizes and the ABI's short names)

use std::os::unix::fs::FileExt;

use super::super::tests::{detect, dev_mem, get, put, status, table};
use super::super::{UiPages, install, release};
use super::*;
use crate::app::mister::compositor::video::Display;

/// The status of a core of ABI `minor`, `applied` the sequence in use,
/// `cleared` its clear of the cores' DDR3 over.
fn status_of(minor: u32, applied: u32, cleared: bool) -> [u32; 8] {
    let mut s = status(2, applied);
    s[1] = 0x0001_0000 | minor;
    if cleared {
        s[4] |= abi::ST_DDR3_CLEARED;
    }
    s
}

/// The core of ABI `minor` installed with two UI pages on a 1080p
/// framebuffer at 1:1, applying every table at once.
fn core(path: &std::path::Path, file: &mut std::fs::File, minor: u32, cleared: bool) {
    file.set_len(u64::from(SPRITES_ADDR + ARENA_OFF + ARENA_BYTES))
        .unwrap();
    put(file, abi::STAT_ADDR, &status(1, 0));
    let c = detect(path, file, true).unwrap();
    {
        let mut st = lock(&c.state);
        st.fb = (1920, 1080);
        st.want.lfb_guard = 1920 | 1080 << 16;
        st.video.display = Some(Display {
            fb_width: 1920,
            fb_height: 1080,
            offset_x: 0,
            offset_y: 0,
            rotate: 0,
            alpha: true,
        });
        st.pages = Some(UiPages {
            base: 0x2200_1000,
            page_bytes: 1920 * 1080 * 4,
            stride: 1920 * 4,
        });
    }
    install(c);
    put(file, abi::STAT_ADDR, &status_of(minor, 0, cleared));
}

/// What the core applied: the last table (its version and state kept).
fn applied(file: &mut std::fs::File) {
    let seq = table(file).0.seq;
    let now = get(file, abi::STAT_ADDR, 8);
    let mut s = status(2, seq);
    (s[1], s[4]) = (now[1], now[4]);
    put(file, abi::STAT_ADDR, &s);
}

/// A `w` x `h` palettized source: pixel (`x`, `y`) index `x + 3y`, entry
/// `i` premultiplied grey `i` at alpha `i`.
fn pal_source(id: u64, w: u32, h: u32) -> SpriteSource {
    let stride = w.next_multiple_of(8);
    let mut bytes = vec![0u8; (stride * h) as usize];
    for y in 0..h {
        for x in 0..w {
            bytes[(y * stride + x) as usize] = ((x + 3 * y) & 0xFF) as u8;
        }
    }
    let palette = Box::new(std::array::from_fn(|i| {
        let v = i as u32;
        v << 24 | v << 16 | v << 8 | v
    }));
    SpriteSource {
        id,
        width: w,
        height: h,
        stride,
        format: SpriteFormat::PPal8,
        bytes,
        palette: Some(palette),
    }
}

/// A `w` x `h` ARGB4444 source of `fill`.
fn argb_source(id: u64, w: u32, h: u32, fill: u16) -> SpriteSource {
    let stride = (2 * w).next_multiple_of(8);
    let mut bytes = vec![0u8; (stride * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let at = (y * stride + 2 * x) as usize;
            bytes[at..at + 2].copy_from_slice(&fill.to_le_bytes());
        }
    }
    SpriteSource {
        id,
        width: w,
        height: h,
        stride,
        format: SpriteFormat::Argb4444,
        bytes,
        palette: None,
    }
}

/// Source `src`'s sprite at (`x`, `y`) of the output, at 1:1.
fn at(src: &SpriteSource, x: u32, y: u32) -> Sprite {
    Sprite {
        enable: true,
        fmt: src.format,
        opacity: 255,
        stride: src.stride,
        src_w: src.width,
        src_h: src.height,
        dst_x: x,
        dst_y: y,
        dst_w: src.width,
        dst_h: src.height,
        step_x: 0x10000,
        step_y: 0x10000,
        offs_x: 0x8000,
        offs_y: 0x8000,
        ..Sprite::default()
    }
}

#[test]
fn sprites_wait_for_abi_1_6_and_the_clear() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 5, true);
    assert_eq!(sprite_window(), None);
    assert!(!upload_sprite_source(&pal_source(1, 8, 2)));
    // a 1.5 table: the words 1.5 reserves stay zero
    super::super::frame_end();
    let (_, w) = table(&mut file);
    assert_eq!((w[abi::OFF_SPR_LIST / 4], w[abi::OFF_SPR_CTRL / 4]), (0, 0));
    release();

    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, false);
    assert_eq!(sprite_window(), None);
    put(&mut file, abi::STAT_ADDR, &status_of(6, 0, true));
    assert_eq!(
        sprite_window(),
        Some(SpriteWindow {
            x: 0,
            y: 0,
            scale: 1,
            out_w: 1920,
            out_h: 1080
        })
    );
    // nothing mapped before the first source
    assert!(super::super::current().unwrap().mem.sprites.get().is_none());
    release();
    assert_eq!(sprite_window(), None);
}

#[test]
fn a_1_5_table_on_a_1_6_core_draws_as_before() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 5, true);
    super::super::frame_end();
    let (_, before) = table(&mut file);
    release();
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    super::super::frame_end();
    let (_, after) = table(&mut file);
    // the same table, word for word (but its sequence)
    let seq = abi::OFF_SEQ / 4;
    assert_eq!(
        before
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != seq)
            .collect::<Vec<_>>(),
        after
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != seq)
            .collect::<Vec<_>>()
    );
    release();
}

#[test]
fn sources_are_shown_from_a_block_the_table_points_to() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    let a = pal_source(1, 13, 5);
    let b = argb_source(2, 6, 4, 0xF84C);
    assert!(upload_sprite_source(&a));
    assert!(upload_sprite_source(&b));
    assert!(sprite_source_held(1) && sprite_source_held(2));
    assert!(show_sprites(&[(1, at(&a, 100, 50)), (2, at(&b, 300, 60))]));
    super::super::frame_end();
    let (d, _) = table(&mut file);
    assert_eq!((d.spr_list, d.spr_count, d.spr_npal), (SPRITES_ADDR, 2, 1));
    // the frame was drawn without the sprites: the UI premultiplied
    assert_eq!(d.ui.fmt, RgbFormat::Pargb8888);

    // what the core's model reads there: the sprites, their sources and
    // the palette
    let rd = |addr: u32| {
        let mut byte = [0u8];
        file.read_exact_at(&mut byte, u64::from(addr)).unwrap();
        byte[0]
    };
    let lfb = abi::Lfb {
        en: true,
        fmt: 6,
        base: 0x2200_0000,
        width: 1920,
        height: 1080,
        stride: 7680,
        hmax: 1919,
        vmax: 1079,
        ..abi::Lfb::default()
    };
    let cfg = abi::config(&rd, &lfb, true);
    assert_eq!(cfg.state & (abi::ST_REJ_SPRITE | abi::ST_REJ_SPRLIST), 0);
    assert_eq!(cfg.spr_ok, [true, true]);
    assert_eq!(cfg.spr[0].pal, 0);
    assert_eq!(cfg.spr[0].base, SPRITES_ADDR + ARENA_OFF);
    let line = abi::sprite_line(&cfg, 52, 1920);
    // source pixel (4, 2) of `a`: index 10, grey 10 at alpha 10
    assert_eq!(line[104], Some((0, 4)));
    assert_eq!(abi::sprite_pixel(&rd, &cfg, &cfg.spr[0], 4, 52), [10; 4]);
    let line = abi::sprite_line(&cfg, 61, 1920);
    let (i, n) = line[302].unwrap();
    assert_eq!(
        abi::sprite_pixel(&rd, &cfg, &cfg.spr[i], n, 61),
        [0x88, 0x44, 0xCC, 0xFF]
    );
    release();
}

#[test]
fn blocks_are_used_in_turn_and_written_once_the_core_left_them() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    let a = pal_source(1, 8, 8);
    assert!(upload_sprite_source(&a));
    let frame = |file: &mut std::fs::File, x: u32| {
        let ok = show_sprites(&[(1, at(&a, x, 10))]);
        super::super::frame_end();
        ok.then(|| table(file).0)
    };
    let d1 = frame(&mut file, 0).unwrap();
    assert_eq!(d1.spr_list, block_addr(0));
    // the core still on the first table: other blocks
    let d2 = frame(&mut file, 1).unwrap();
    assert_eq!(d2.spr_list, block_addr(1));
    let d3 = frame(&mut file, 2).unwrap();
    assert_eq!(d3.spr_list, block_addr(2));
    let d4 = frame(&mut file, 3).unwrap();
    assert_eq!(d4.spr_list, block_addr(3));
    // none left: the frame draws its sprites
    assert!(!show_sprites(&[(1, at(&a, 4, 10))]));
    // the same sprites as the table: its block, no table written
    assert!(show_sprites(&[(1, at(&a, 3, 10))]));
    super::super::frame_end();
    assert_eq!(table(&mut file).0.seq, d4.seq);
    // the core applied the last table: the first block is free again
    applied(&mut file);
    let d5 = frame(&mut file, 5).unwrap();
    assert_eq!(d5.spr_list, block_addr(0));
    // a frame without sprites: the table of 1.5 again
    super::super::frame_end();
    let (d, w) = table(&mut file);
    assert_eq!((d.spr_count, d.ui.fmt), (0, RgbFormat::Xrgb8888));
    assert_eq!(w[abi::OFF_SPR_CTRL / 4], 0);
    release();
}

#[test]
fn what_cannot_be_shown_is_refused() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    let sources: Vec<SpriteSource> = (1..=5).map(|i| pal_source(i, 8, 8)).collect();
    for s in &sources {
        assert!(upload_sprite_source(s));
    }
    // five palettes
    let five: Vec<(u64, Sprite)> = sources
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, at(s, 10 * i as u32, 0)))
        .collect();
    assert!(!show_sprites(&five));
    assert!(show_sprites(&five[..4]));
    // a source not held, a base past it, another format
    assert!(!show_sprites(&[(9, at(&sources[0], 0, 0))]));
    let mut past = at(&sources[0], 0, 0);
    past.base = 64;
    assert!(!show_sprites(&[(1, past)]));
    let mut other = past;
    other.base = 0;
    other.fmt = SpriteFormat::Argb4444;
    assert!(!show_sprites(&[(1, other)]));
    // a row the core's row cache would not take
    let mut wide = at(&sources[0], 0, 0);
    wide.src_w = 1025;
    assert!(!show_sprites(&[(1, wide)]));
    // none, or too many
    assert!(!show_sprites(&[]));
    let many = vec![(1, at(&sources[0], 0, 0)); abi::SPR_MAX + 1];
    assert!(!show_sprites(&many));
    // a palettized source without its palette
    let mut bare = pal_source(7, 8, 8);
    bare.palette = None;
    assert!(!upload_sprite_source(&bare));
    release();
    assert!(!sprite_source_held(1));
}

#[test]
fn sources_come_back_once_no_table_shows_them() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    // three sources of 6 MiB: two fit the 16 MiB arena
    let big = |id| argb_source(id, 512, 6 * 1024, 0xFFFF);
    let (a, b, c) = (big(1), big(2), big(3));
    assert!(upload_sprite_source(&a));
    assert!(upload_sprite_source(&b));
    // the first one shown by the table the core reads
    assert!(show_sprites(&[(1, at(&a, 0, 0))]));
    super::super::frame_end();
    applied(&mut file);
    super::super::frame_end();
    // the second goes (used least recently, shown by no table)
    assert!(upload_sprite_source(&c));
    assert!(sprite_source_held(1) && !sprite_source_held(2) && sprite_source_held(3));
    // the first, let go while a table the core may read shows it, keeps
    // its memory until the core applied a later one: the next source
    // takes the third's
    assert!(show_sprites(&[(1, at(&a, 1, 0))]));
    super::super::frame_end();
    drop_sprite_source(1);
    assert!(!sprite_source_held(1));
    let offset = |id| {
        let cmp = super::super::current().unwrap();
        let st = lock(&cmp.state);
        st.sprites
            .sources
            .iter()
            .find(|s| s.id == id && !s.dropped)
            .map(|s| s.offset)
    };
    let c_offset = offset(3).unwrap();
    assert!(upload_sprite_source(&b));
    assert_eq!(offset(2), Some(c_offset));
    assert!(!sprite_source_held(3));
    super::super::frame_end();
    applied(&mut file);
    // now the first's
    assert!(upload_sprite_source(&c));
    assert_eq!(offset(3), Some(0));
    // the arena holds the sources where they were written
    let mut row = vec![0u8; 1024];
    let c_offset = offset(3).unwrap();
    file.read_exact_at(&mut row, u64::from(SPRITES_ADDR + ARENA_OFF + c_offset))
        .unwrap();
    assert!(row.iter().all(|&v| v == 0xFF));
    release();
}

#[test]
fn the_core_s_word_on_the_sprites_is_read_with_them() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, 6, true);
    assert!(sprite_window().is_some());
    let a = pal_source(1, 8, 8);
    assert!(upload_sprite_source(&a));
    // a sprite left out, 3 late lines so far
    let mut s = status_of(6, 0, true);
    s[4] |= abi::ST_REJ_SPRITE;
    s[5] = 3;
    put(&mut file, abi::STAT_ADDR, &s);
    assert!(show_sprites(&[(1, at(&a, 0, 0))]));
    super::super::frame_end();
    s[5] = 10;
    put(&mut file, abi::STAT_ADDR, &s);
    assert!(show_sprites(&[(1, at(&a, 1, 0))]));
    super::super::frame_end();
    {
        let c = super::super::current().unwrap();
        let st = lock(&c.state);
        assert!(st.sprites.warned);
        let run = st.sprites.run.unwrap();
        assert_eq!((run.frames, run.last - run.underruns), (2, 7));
    }
    // the run ends with the first table without sprites
    super::super::frame_end();
    let c = super::super::current().unwrap();
    assert!(lock(&c.state).sprites.run.is_none());
    drop(c);
    release();
}
