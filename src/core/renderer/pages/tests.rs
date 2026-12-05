//! Camera groups recorded in page space: where a still screen draws each
//! element, the frame's list unchanged, what the backend is given.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::manual_assert_eq
)] // (the test scenes' small screen coordinates; lists without `Debug`)

use std::cell::RefCell;
use std::rc::Rc;

use super::super::{
    Backend, DrawCmd, Geometry, begin_page_group, deinit, draw_rect, draw_video_key,
    end_page_group, init, pop_clip_rect, push_clip_rect, push_clip_rect_at, set_matrix,
    set_pages_wanted, swap_buffers,
};
use super::*;
use crate::core::math::{Vec2i, Vec3};

const W: i32 = 64;
const H: i32 = 48;
const WF: f32 = 64.0;

/// What a frame handed to the backend.
#[derive(Default, Clone)]
struct Seen {
    frame: Vec<DrawCmd>,
    /// The group: its spec, its commands in the frame, its page-space
    /// commands, and whether the previous frame's were given.
    page: Option<(PageSpec, usize, usize, Vec<DrawCmd>, bool)>,
}

/// A backend keeping what it is given; it hides the first `hidden`
/// commands of every frame.
struct Pager {
    seen: Rc<RefCell<Vec<Seen>>>,
    hidden: usize,
    wanted: bool,
}

impl Backend for Pager {
    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        if let Some(last) = self.seen.borrow_mut().last_mut() {
            last.frame = cmds.to_vec();
        }
    }

    fn hidden_head(&self, list: &DisplayList) -> usize {
        self.hidden.min(list.cmds().len())
    }

    fn page_head(&mut self, _: &DisplayList, page: Option<&PageFrame<'_>>, _: bool) -> usize {
        self.seen.borrow_mut().push(Seen {
            frame: Vec::new(),
            page: page.map(|p| {
                (
                    p.spec,
                    p.start,
                    p.end,
                    p.list.to_draw_cmds(),
                    p.prev.is_some(),
                )
            }),
        });
        set_pages_wanted(self.wanted);
        0
    }
}

fn start(hidden: usize, wanted: bool) -> Rc<RefCell<Vec<Seen>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    init(
        Geometry {
            window_width: W,
            window_height: H,
            screen_width: W,
            screen_height: H,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 0,
        },
        Box::new(Pager {
            seen: seen.clone(),
            hidden,
            wanted,
        }),
    );
    set_pages_wanted(wanted);
    seen
}

/// System `i`'s extras on a camera at `cam` (`render_extras`' layout:
/// translated by `(i - cam) * W`, clipped to the system's screen): a
/// rectangle at a fractional local position, one reaching past the
/// system's right edge, both in the system's color.
fn system(i: i32, cam: f32) {
    let tx = (i as f32 - cam) * WF;
    #[allow(clippy::cast_possible_truncation)]
    push_clip_rect_at(
        Vec2i::new(tx as i32, 0),
        Vec2i::new(W, H),
        Vec2::new(tx, 0.0),
        Vec2i::new(W, H),
    );
    let col = 0x1020_30FF + (i.rem_euclid(8) as u32) * 0x0800_0000;
    let mut t = Transform::from_translation(Vec3::new(tx, 0.0, 0.0));
    t.translate(Vec3::new(5.3, 7.0, 0.0));
    set_matrix(&t);
    draw_rect(0.0, 0.0, 20.0, 10.0, col, col);
    let mut t = Transform::from_translation(Vec3::new(tx, 0.0, 0.0));
    t.translate(Vec3::new(50.0, 30.0, 0.0));
    set_matrix(&t);
    draw_rect(0.0, 0.0, 30.0, 30.0, col, col);
    pop_clip_rect();
}

/// A carousel frame: the extras of the systems around `cam` (in a group
/// when `grouped`), then a rectangle over them (the UI).
fn frame(cam: f32, grouped: bool) {
    push_clip_rect(Vec2i::new(0, 0), Vec2i::new(W, H));
    let p = crate::core::math::floor(cam);
    #[allow(clippy::cast_possible_truncation)]
    let first = p as i32;
    if grouped {
        begin_page_group(PageSpec {
            key: u64::from(first.unsigned_abs()),
            layout: PageLayout::Wide,
            left_ms: 60_000,
            ahead: false,
            camera: Vec2::new((cam - p) * WF, 0.0),
        });
    }
    for i in first - 1..=first + 2 {
        system(i, cam);
    }
    if grouped {
        end_page_group();
    }
    pop_clip_rect();
    set_matrix(&Transform::IDENTITY);
    draw_rect(10.0, 40.0, 40.0, 6.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
    swap_buffers();
}

fn frames(cams: &[f32], grouped: bool, wanted: bool) -> Vec<Seen> {
    let seen = start(0, wanted);
    for &c in cams {
        frame(c, grouped);
    }
    drop(deinit());
    seen.take()
}

const CAMS: [f32; 6] = [2.13, 2.5, 2.501, 2.77, 2.98, 2.999_99];

#[test]
fn a_camera_group_is_recorded_where_the_still_screen_draws_it() {
    let seen = frames(&CAMS, true, true);
    let pages: Vec<_> = seen.iter().map(|s| s.page.clone().unwrap()).collect();
    // every frame of the slide records the same page, bit for bit
    for p in &pages {
        assert_eq!(p.0.layout, PageLayout::Wide);
        assert!(p.3 == pages[0].3);
    }
    // slot 0 is system 2 as the still screen at 2.0 draws it, slot 1
    // system 3 as the still screen at 3.0 draws it, one screen right
    let rest = frames(&[2.0, 3.0], false, true);
    let mine = |f: &[DrawCmd], col: u32| -> Vec<DrawCmd> {
        f.iter()
            .filter(|c| c.verts[0].col == col)
            .cloned()
            .collect()
    };
    let (c2, c3) = (0x1020_30FF + 2 * 0x0800_0000, 0x1020_30FF + 3 * 0x0800_0000);
    // (system 2's clip, cut at the screen's left edge in the frame, reaches
    // the page's end: `push_clip_rect`'s rule, see `the_page_keeps...`)
    let verts = |c: Vec<DrawCmd>| -> Vec<Vec<Vertex>> { c.into_iter().map(|c| c.verts).collect() };
    assert!(verts(mine(&pages[0].3, c2)) == verts(mine(&rest[0].frame, c2)));
    let mut slot1 = mine(&rest[1].frame, c3);
    for c in &mut slot1 {
        for v in &mut c.verts {
            v.pos.x += WF;
        }
        c.clip.x += W;
        c.bounds.x += W;
    }
    assert!(mine(&pages[0].3, c3) == slot1);
    // (the quad past the system's edge is clipped to its screen at rest)
    assert_eq!(mine(&pages[0].3, c3).len(), 2);
}

#[test]
fn the_frame_is_recorded_as_without_a_group() {
    let with = frames(&CAMS, true, true);
    let without = frames(&CAMS, false, true);
    for (a, b) in with.iter().zip(&without) {
        assert!(a.frame == b.frame);
        assert!(b.page.is_none());
    }
}

#[test]
fn the_page_keeps_what_the_frame_leaves_off_the_screen_and_only_its_two_screens() {
    let seen = frames(&[2.1], true, true);
    let (_, start, end, page, prev) = seen[0].page.clone().unwrap();
    // system 3's second rectangle (at 50 + 0.9 * 64) is off the screen;
    // system 1's (at 50 - 70.4) shows, past its edge: its clip, which
    // starts left of the screen's, starts at the screen's edge with its
    // width kept (ES's `pushClipRect`), and so does the page's, to the
    // page's end
    let frame_group = &seen[0].frame[start..end];
    assert_eq!(frame_group.len(), 4);
    assert_eq!(page.len(), 5);
    // system 4 is outside the page, system 1 only past its edge
    let cols: Vec<u32> = page.iter().map(|c| c.verts[0].col >> 24).collect();
    assert_eq!(cols, [0x18, 0x20, 0x20, 0x28, 0x28]);
    assert!(!prev);
    // the group starts the frame, the UI follows it
    assert_eq!(start, 0);
    assert_eq!(seen[0].frame.len(), end + 1);
}

#[test]
fn the_previous_frame_is_given_for_the_same_page_only() {
    let seen = frames(&[2.1, 2.2, 3.1, 3.2], true, true);
    let prev: Vec<bool> = seen.iter().map(|s| s.page.as_ref().unwrap().4).collect();
    assert_eq!(prev, [false, true, false, true]);
}

#[test]
fn nothing_is_recorded_twice_without_a_page_layer() {
    let seen = frames(&[2.1, 2.2], true, false);
    assert!(seen.iter().all(|s| s.page.is_none()));
}

#[test]
fn a_group_inside_a_group_is_part_of_it_and_a_second_group_is_left_out() {
    let seen = start(0, true);
    let spec = |key| PageSpec {
        key,
        layout: PageLayout::Tall,
        left_ms: 60_000,
        ahead: false,
        camera: Vec2::new(0.0, 10.0),
    };
    begin_page_group(spec(1));
    draw_rect(0.0, 0.0, 8.0, 8.0, 0xFF00_00FF, 0xFF00_00FF);
    begin_page_group(spec(2));
    draw_rect(0.0, 8.0, 8.0, 8.0, 0x00FF_00FF, 0x00FF_00FF);
    end_page_group();
    draw_rect(0.0, 16.0, 8.0, 8.0, 0x0000_FFFF, 0x0000_FFFF);
    end_page_group();
    begin_page_group(spec(3));
    draw_rect(0.0, 24.0, 8.0, 8.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
    end_page_group();
    swap_buffers();
    drop(deinit());
    let seen = seen.take();
    let (spec, start, end, page, _) = seen[0].page.clone().unwrap();
    assert_eq!((spec.key, start, end), (1, 0, 3));
    // in page space, 10 pixels down
    assert_eq!(page.len(), 3);
    assert_eq!(page[2].verts[0].pos.y, 26.0);
}

#[test]
fn a_video_key_leaves_the_group_out() {
    let seen = start(0, true);
    begin_page_group(PageSpec {
        key: 7,
        layout: PageLayout::Wide,
        left_ms: 60_000,
        ahead: false,
        camera: Vec2::new(3.0, 0.0),
    });
    draw_rect(0.0, 0.0, 8.0, 8.0, 0xFF00_00FF, 0xFF00_00FF);
    let v = |x, y| Vertex::new(Vec2::new(x, y), Vec2::default(), 0xFFFF_FFFF);
    draw_video_key(&[v(0.0, 0.0), v(0.0, 9.0), v(9.0, 0.0), v(9.0, 9.0)], None);
    end_page_group();
    swap_buffers();
    drop(deinit());
    assert!(seen.take()[0].page.is_none());
}

#[test]
fn hidden_commands_move_the_group_s_place_in_the_frame() {
    // the backend hides the first command (as a later opaque one would)
    let seen = start(1, true);
    frame(2.1, true);
    drop(deinit());
    let (_, start, end, page, _) = seen.take()[0].page.clone().unwrap();
    assert_eq!((start, end), (0, 3));
    // the page keeps it
    assert_eq!(page.len(), 5);
    // hiding the whole group: none
    let seen = start_hidden_all();
    assert!(seen[0].page.is_none());
}

fn start_hidden_all() -> Vec<Seen> {
    let seen = start(4, true);
    frame(2.1, true);
    drop(deinit());
    seen.take()
}

#[test]
fn page_content_is_compared_within_a_pixel_of_clip_and_a_fraction_of_position() {
    let list = |dx: f32, clip: i32, tex: f32| {
        let v = |x: f32, y: f32| Vertex::new(Vec2::new(x + dx, y), Vec2::new(tex, 0.0), 0xFF);
        DisplayList::from_cmds(&[DrawCmd {
            kind: super::super::Primitive::TriangleStrip,
            verts: vec![v(0.0, 0.0), v(0.0, 4.0), v(4.0, 0.0), v(4.0, 4.0)],
            texture: None,
            tex_version: 0,
            src: super::super::Blend::SrcAlpha,
            dst: super::super::Blend::OneMinusSrcAlpha,
            clip: Rect::new(clip, 0, 64, 48),
            bounds: Rect::new(0, 0, 6, 6),
            smooth: false,
        }])
    };
    let a = list(0.0, 0, 0.0);
    assert!(same_content(&a, &list(0.01, 1, 0.0)));
    assert!(!same_content(&a, &list(0.05, 0, 0.0)));
    assert!(!same_content(&a, &list(0.0, 2, 0.0)));
    assert!(!same_content(&a, &list(0.0, 0, 0.5)));
    assert!(!same_content(&a, &DisplayList::new()));
}

#[test]
fn the_camera_s_whole_pixel_offset_stays_in_the_page() {
    let c = |x, y| Vec2::new(x, y);
    assert_eq!(PageLayout::Wide.offset(c(10.4, 3.0), 64, 48), (10, 0));
    assert_eq!(PageLayout::Wide.offset(c(10.5, 0.0), 64, 48), (11, 0));
    assert_eq!(PageLayout::Wide.offset(c(70.0, 0.0), 64, 48), (64, 0));
    assert_eq!(PageLayout::Tall.offset(c(0.0, -0.2), 64, 48), (0, 0));
    assert_eq!(PageLayout::Tall.offset(c(0.0, 47.6), 64, 48), (0, 48));
    assert_eq!(PageLayout::Tall.size(64, 48), (64, 96));
}

#[test]
fn an_element_on_a_half_pixel_rounds_the_same_in_every_frame() {
    // a centered text at rest on x = 30.5 (ES rounds it to 31), the
    // camera's fractions leaving a few ulps either way
    let seen = start(0, true);
    for k in 1..200 {
        let f = k as f32 / 200.0;
        let cam = 2.0 + f;
        let tx = (2.0 - cam) * WF;
        begin_page_group(PageSpec {
            key: 2,
            layout: PageLayout::Wide,
            left_ms: 60_000,
            ahead: false,
            camera: Vec2::new(f * WF, 0.0),
        });
        let mut t = Transform::from_translation(Vec3::new(tx, 0.0, 0.0));
        t.translate(Vec3::new(30.5, 10.5, 0.0));
        set_matrix(&t);
        // (wide enough to stay on the screen: the frame keeps the group)
        draw_rect(0.0, 0.0, 64.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        end_page_group();
        swap_buffers();
    }
    drop(deinit());
    let seen = seen.take();
    for s in &seen {
        let page = &s.page.as_ref().unwrap().3;
        assert_eq!(page[0].verts[0].pos, Vec2::new(31.0, 11.0));
    }
}

#[test]
fn a_page_of_the_first_commands_holds_the_frame_s_first_commands() {
    let list = DisplayList::new();
    let page = |pairs: &'static [u32], hidden, limit| PageFrame {
        spec: PageSpec {
            key: 0,
            layout: PageLayout::Wide,
            left_ms: 60_000,
            ahead: false,
            camera: Vec2::default(),
        },
        start: 0,
        end: 9,
        list: &list,
        prev: None,
        pairs,
        hidden,
        limit,
    };
    // page commands 0..4 drawn by frame commands 0, -, 1, 2
    let p = page(&[0, NONE, 1, 2], 0, usize::MAX);
    assert_eq!(p.frame_head(1), Some(1));
    assert_eq!(p.frame_head(2), Some(1));
    assert_eq!(p.frame_head(4), Some(3));
    assert_eq!(p.frame_head(0), None);
    assert_eq!(p.frame_head(5), None);
    // nothing on the screen
    assert_eq!(page(&[NONE, NONE], 0, usize::MAX).frame_head(2), None);
    // the frame's first command hidden: the rest moves up
    assert_eq!(page(&[0, 1, 2], 1, usize::MAX).frame_head(3), Some(2));
    // a frame command the page lacks before the third
    assert_eq!(page(&[0, 1, 2], 0, 2).frame_head(3), None);
    assert_eq!(page(&[0, 1, 2], 0, 2).frame_head(2), Some(2));
}
