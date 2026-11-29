//! Camera pages (MiSTerStation, not in ES): stage A of the FPGA layered
//! composition (`docs/research/mister-fpga-layered-composition.md`, the
//! owner's decisions "FPGA layered composition" of 2026-11-28).
//!
//! Most full-screen motion in ES is a **camera** moving over content that
//! does not change: the carousel's extras slide by `(i - camOffset) *
//! screen width`, the view transitions slide the system view and a game
//! list by `MoveCameraAnimation`'s translation. While the camera moves,
//! MiSTerStation's menu core can show that content as a **page** in its
//! background layer, moved by whole pixels at scanout, and the software
//! renderer draws only what lies above it.
//!
//! The views say where their camera is ([`super::begin_page_group`]):
//! the commands they draw until [`super::end_page_group`] form the
//! frame's **camera group**, and the renderer records each of them twice:
//!
//! * in the frame, exactly as before (what ES draws, bit for bit: the
//!   frame's list does not change);
//! * in **page space**, as the same component would draw it with the
//!   camera at rest on its screen: the translation of every matrix the
//!   group sets moves by the camera's position in the page
//!   ([`PageSpec::camera`]) before ES's rounding, so each element is
//!   rounded where ES rounds it on a still screen; the clip rectangles
//!   move with it (or are given in page space by the view,
//!   [`super::push_clip_rect_at`]). Commands outside the screen, which the
//!   frame drops, are kept when they fall inside the page: a page holds
//!   the motion's whole extent (two screens side by side or stacked,
//!   [`PageLayout`]), not what one frame shows.
//!
//! The backend ([`super::Backend::page_head`]) compares the page-space
//! commands from frame to frame ([`same_content`]): content that does not
//! change is rendered once into the page; a frame whose group differs from
//! the page (an image loaded, a storyboard, a text scrolling) is drawn in
//! software, as before.
//!
//! **Free when unused**: the views ask [`super::pages_wanted`] (a
//! thread-local the backend sets, false without a page layer) before
//! opening a group; without a group, one branch per `set_matrix`, clip and
//! command recorded.

use super::{DisplayList, ListCmd, Rect, Transform, Vertex, same_texture};
use crate::core::math::Vec2;

/// How a page lays its two screens out: the camera moves across them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageLayout {
    /// Side by side: two screens wide (a horizontal carousel, a slide
    /// between game lists).
    Wide,
    /// Stacked: two screens tall (a vertical carousel, the slide between
    /// the system view and a game list, which ES places below it).
    Tall,
}

impl PageLayout {
    /// The page's size, in pixels, for a `w` x `h` screen.
    #[must_use]
    pub fn size(self, w: i32, h: i32) -> (i32, i32) {
        match self {
            Self::Wide => (2 * w, h),
            Self::Tall => (w, 2 * h),
        }
    }

    /// The camera's position in a page of a `w` x `h` screen, in whole
    /// pixels (nearest, the layer moves by whole pixels: the owner's
    /// decision), within the page.
    #[must_use]
    pub fn offset(self, camera: Vec2, w: i32, h: i32) -> (i32, i32) {
        #[allow(clippy::cast_possible_truncation)] // (clamped to the screen)
        let whole = |v: f32, max: i32| (crate::core::math::round(v) as i32).clamp(0, max);
        match self {
            Self::Wide => (whole(camera.x, w), 0),
            Self::Tall => (0, whole(camera.y, h)),
        }
    }
}

/// A camera group ([`super::begin_page_group`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSpec {
    /// What the page shows (the systems or views in its two screens): a
    /// page of another key is another page. The content itself is
    /// compared too ([`same_content`]).
    pub key: u64,
    pub layout: PageLayout,
    /// Where the screen's top-left corner lies in the page (the camera),
    /// in pixels: page coordinates are the screen's plus this.
    pub camera: Vec2,
}

/// A frame's camera group, handed to [`super::Backend::page_head`].
pub struct PageFrame<'a> {
    pub spec: PageSpec,
    /// The group's commands in the frame's list: `start..end` (after the
    /// commands a later opaque one hides were dropped).
    pub start: usize,
    pub end: usize,
    /// The group in page space (see the module documentation).
    pub list: &'a DisplayList,
    /// The previous frame's, when that frame recorded the same page (its
    /// key and layout).
    pub prev: Option<&'a DisplayList>,
}

/// The group being recorded.
#[derive(Clone, Copy)]
struct Open {
    spec: PageSpec,
    /// The page-space matrix (the frame's, moved by the camera, rounded
    /// as the frame's).
    matrix: Transform,
    /// The page-space scissor.
    scissor: Rect,
    /// The page: `0, 0` to its size.
    extent: Rect,
    /// The first command of the group in the frame's list.
    start: usize,
    /// A video key was drawn in the group: no page.
    spoiled: bool,
}

/// A recorded group: its spec and its commands in the frame's list.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mark {
    pub(super) spec: PageSpec,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// The renderer's side of the camera groups (in its state).
#[derive(Default)]
pub(super) struct Recorder {
    /// Groups opened and not closed (a group opened inside another is part
    /// of it).
    depth: u32,
    open: Option<Open>,
    /// The page-space clip stack of the open group (kept from a frame to
    /// the next: no allocation).
    clips: Vec<Rect>,
    /// This frame's group, once closed (the first one: the bottom of the
    /// frame).
    pub(super) mark: Option<Mark>,
    /// This frame's page-space commands (`lists[cur]`) and the previous
    /// frame's.
    pub(super) lists: [DisplayList; 2],
    pub(super) cur: usize,
    /// The previous frame's group: its key and layout.
    pub(super) prev: Option<(u64, PageLayout)>,
}

impl Recorder {
    /// Whether a group is being recorded (one load per call of the
    /// recording functions).
    #[inline]
    pub(super) fn recording(&self) -> bool {
        self.open.is_some()
    }

    /// Opens a group (see [`super::begin_page_group`]): `matrix`, the
    /// frame's current matrix unrounded; `start`, the frame's next
    /// command; `screen`, the screen's size.
    pub(super) fn begin(
        &mut self,
        spec: PageSpec,
        matrix: &Transform,
        start: usize,
        screen: (i32, i32),
        wanted: bool,
    ) {
        self.depth += 1;
        if self.depth > 1 || self.mark.is_some() || !wanted {
            return;
        }
        let (w, h) = spec.layout.size(screen.0, screen.1);
        let extent = Rect::new(0, 0, w, h);
        self.clips.clear();
        let mut open = Open {
            spec,
            matrix: Transform::IDENTITY,
            scissor: extent,
            extent,
            start,
            spoiled: false,
        };
        open.matrix = page_matrix(matrix, spec.camera);
        self.open = Some(open);
        let list = &mut self.lists[self.cur];
        list.cmds.clear();
        list.verts.clear();
    }

    /// Closes a group; `end`: the frame's next command.
    pub(super) fn end(&mut self, end: usize) {
        self.depth = self.depth.saturating_sub(1);
        if self.depth > 0 {
            return;
        }
        if let Some(open) = self.open.take()
            && !open.spoiled
        {
            self.mark = Some(Mark {
                spec: open.spec,
                start: open.start,
                end,
            });
        }
    }

    /// The frame's matrix is `m` (before ES's rounding): the page's is `m`
    /// moved by the camera, rounded the same way.
    #[inline]
    pub(super) fn set_matrix(&mut self, m: &Transform) {
        if let Some(open) = &mut self.open {
            open.matrix = page_matrix(m, open.spec.camera);
        }
    }

    /// A clip rectangle pushed in the frame, `r` in page space.
    pub(super) fn push_clip(&mut self, r: Rect) {
        let Some(open) = &mut self.open else {
            return;
        };
        let top = self.clips.last().copied().unwrap_or(open.extent);
        let b = r.intersect(&top);
        self.clips.push(b);
        open.scissor = b;
    }

    /// A clip rectangle popped in the frame (one pushed before the group
    /// opened leaves the page's alone).
    pub(super) fn pop_clip(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        self.clips.pop();
        open.scissor = self.clips.last().copied().unwrap_or(open.extent);
    }

    /// The page-space position of a clip pushed in the frame at `pos`
    /// with no page position of its own: moved by the camera, in whole
    /// pixels.
    pub(super) fn camera_px(&self) -> (i32, i32) {
        #[allow(clippy::cast_possible_truncation)] // (page coordinates)
        self.open.map_or((0, 0), |o| {
            (
                crate::core::math::round(o.spec.camera.x) as i32,
                crate::core::math::round(o.spec.camera.y) as i32,
            )
        })
    }

    /// The camera of the open group.
    pub(super) fn camera(&self) -> Vec2 {
        self.open.map_or(Vec2::default(), |o| o.spec.camera)
    }

    /// Records a command drawn in the group, in page space: what the
    /// frame records with the page's matrix and scissor.
    pub(super) fn record(&mut self, cmd: &super::Recording<'_>) {
        let Some(open) = &self.open else {
            return;
        };
        let (m, scissor) = (open.matrix, open.scissor);
        super::push_transformed(&mut self.lists[self.cur], &m, scissor, cmd);
    }

    /// A video key was drawn in the group: the group cannot be a page
    /// (the video layer and a page together are over the core's
    /// bandwidth).
    pub(super) fn spoil(&mut self) {
        if let Some(open) = &mut self.open {
            open.spoiled = true;
        }
    }

    /// At the start of a frame (or after [`super::init`]): no group open.
    pub(super) fn reset(&mut self) {
        self.depth = 0;
        self.open = None;
        self.mark = None;
        self.prev = None;
        for l in &mut self.lists {
            l.cmds.clear();
            l.verts.clear();
        }
    }

    /// After the frame was handed to the backend: this frame's list
    /// becomes the previous one, the other is emptied for the next frame
    /// (allocations kept).
    pub(super) fn next_frame(&mut self) {
        self.prev = self.mark.take().map(|m| (m.spec.key, m.spec.layout));
        self.depth = 0;
        self.open = None;
        self.cur ^= 1;
        let list = &mut self.lists[self.cur];
        list.cmds.clear();
        list.verts.clear();
    }
}

/// `m` moved by `camera` (page space), with ES's rounding of the
/// translation (none with Batocera's rendering).
///
/// The sum is snapped to 1/64 of a pixel first: the frame's translation
/// holds the camera's fraction, and adding the page's back leaves a few
/// ulps that change from a frame to the next. An element whose still
/// screen places it on a half pixel (a centered text) would round one
/// frame up and the next down: snapped, it rounds where the still screen
/// rounds it, in every frame.
fn page_matrix(m: &Transform, camera: Vec2) -> Transform {
    let snap = |v: f32| crate::core::math::round(v * 64.0) / 64.0;
    let mut p = *m;
    p.m[12] = snap(p.m[12] + camera.x);
    p.m[13] = snap(p.m[13] + camera.y);
    if !super::batocera_rendering() {
        p.round();
    }
    p
}

/// Positions closer than this are the same (Batocera's rendering does not
/// round: the camera's sum moves its elements by a few ulps from a frame
/// to the next).
const POS_EPSILON: f32 = 1.0 / 64.0;

/// Whether `a` and `b` (page-space groups, [`PageFrame::list`]) draw the
/// same page: the same commands (texture object and version, blend
/// factors, filter, texture coordinates and colors bit for bit), at the
/// same positions within [`POS_EPSILON`], clipped the same within a pixel
/// (a clip rectangle a component pushes from its own float position
/// truncated moves by a pixel with the camera's fraction).
#[must_use]
pub fn same_content(a: &DisplayList, b: &DisplayList) -> bool {
    a.cmds.len() == b.cmds.len()
        && a.cmds
            .iter()
            .zip(&b.cmds)
            .all(|(x, y)| same_cmd(x, a.verts(x), y, b.verts(y)))
}

fn same_cmd(a: &ListCmd, va: &[Vertex], b: &ListCmd, vb: &[Vertex]) -> bool {
    let near = |p: i32, q: i32| (p - q).abs() <= 1;
    a.kind == b.kind
        && a.src == b.src
        && a.dst == b.dst
        && a.smooth == b.smooth
        && a.tex_version == b.tex_version
        && same_texture(a.texture.as_ref(), b.texture.as_ref())
        && near(a.clip.x, b.clip.x)
        && near(a.clip.y, b.clip.y)
        && near(a.clip.x + a.clip.w, b.clip.x + b.clip.w)
        && near(a.clip.y + a.clip.h, b.clip.y + b.clip.h)
        && va.len() == vb.len()
        && va.iter().zip(vb).all(|(p, q)| {
            p.col == q.col
                && p.tex.x.to_bits() == q.tex.x.to_bits()
                && p.tex.y.to_bits() == q.tex.y.to_bits()
                && (p.pos.x - q.pos.x).abs() <= POS_EPSILON
                && (p.pos.y - q.pos.y).abs() <= POS_EPSILON
        })
}

/// Tests of the views: a renderer whose backend shows pages and keeps
/// each frame's camera group (its spec and its commands in the frame).
#[cfg(test)]
pub mod spy {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::{PageFrame, PageSpec};
    use crate::core::renderer::{Backend, DisplayList, DrawCmd, Geometry};

    /// Each frame's group: its spec, its first and end command.
    pub type Groups = Rc<RefCell<Vec<Option<(PageSpec, usize, usize)>>>>;

    struct Spy(Groups);

    impl Backend for Spy {
        fn render(&mut self, _: &[DrawCmd], _: bool) {}

        fn page_head(&mut self, _: &DisplayList, page: Option<&PageFrame<'_>>, _: bool) -> usize {
            self.0
                .borrow_mut()
                .push(page.map(|p| (p.spec, p.start, p.end)));
            crate::core::renderer::set_pages_wanted(true);
            0
        }
    }

    /// Installs the renderer on a `w` x `h` screen, pages wanted.
    pub fn install(w: i32, h: i32) -> Groups {
        let groups = Groups::default();
        crate::core::renderer::init(
            Geometry {
                window_width: w,
                window_height: h,
                screen_width: w,
                screen_height: h,
                screen_offset_x: 0,
                screen_offset_y: 0,
                screen_rotate: 0,
            },
            Box::new(Spy(groups.clone())),
        );
        crate::core::renderer::set_pages_wanted(true);
        groups
    }
}

#[cfg(test)]
mod tests;
