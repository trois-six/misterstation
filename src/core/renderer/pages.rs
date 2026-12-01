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
//! commands from frame to frame ([`common_prefix`]): the group's first
//! commands that do not change are rendered once into the page; from the
//! first one that changes (an image fading in as it loads, a text
//! scrolling, a storyboard), the group is drawn in software over the page
//! with the rest of the frame ([`PageFrame::frame_head`] tells which of
//! the frame's commands the page holds); a frame whose group no longer
//! starts with the page's commands is drawn in software, as before.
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

    /// The camera's position in a page of a `w` x `h` screen in 16.16
    /// fixed point, within the page: for a layer sampled bilinearly (the
    /// menu core's ABI 1.5), which moves by fractions of a pixel. The
    /// fraction lies along the camera's axis only, and is 0 at the page's
    /// far end: a window one pixel wider (or taller) than the screen
    /// stays inside the page whenever its last column (row) is weighed.
    #[must_use]
    pub fn offset_fx(self, camera: Vec2, w: i32, h: i32) -> (i32, i32) {
        // (`as` saturates; clamped to the screen)
        #[allow(clippy::cast_possible_truncation)]
        let fx = |v: f32, max: i32| {
            (crate::core::math::round(v * 65536.0) as i32).clamp(0, max.clamp(0, 0x7FFF) << 16)
        };
        match self {
            Self::Wide => (fx(camera.x, w), 0),
            Self::Tall => (0, fx(camera.y, h)),
        }
    }
}

/// A camera group ([`super::begin_page_group`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSpec {
    /// What the page shows (the systems or views in its two screens): a
    /// page of another key is another page. The content itself is
    /// compared too (`same_content`).
    pub key: u64,
    pub layout: PageLayout,
    /// Where the screen's top-left corner lies in the page (the camera),
    /// in pixels: page coordinates are the screen's plus this.
    pub camera: Vec2,
    /// How long the camera keeps moving over these two screens, in
    /// milliseconds (what is left of the view's animation; 0 when it
    /// will leave them sooner, a held key): a page is made only when
    /// enough of the motion is left to show it.
    pub left_ms: u32,
    /// The camera is at rest: the group is recorded for a page of the
    /// view's next move, drawn ahead while nothing changes on the screen
    /// ([`super::pages_ahead`]), not shown in this frame. What the move
    /// brings on the screen may be drawn for the page only
    /// ([`super::set_page_only`]).
    pub ahead: bool,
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
    /// For each command of `list`, the command of the frame's list (as
    /// recorded, before `hidden` were dropped) drawing it, [`NONE`] where
    /// the frame drew nothing of it.
    pub pairs: &'a [u32],
    /// The commands the frame's list lost at its head.
    pub hidden: usize,
    /// A page holds at most the first `limit` commands of `list`: the
    /// frame drew a command of the group that the page drew nothing of
    /// there.
    pub limit: usize,
}

/// [`PageFrame::pairs`]: the frame drew nothing of that command.
pub const NONE: u32 = u32::MAX;

impl PageFrame<'_> {
    /// How many of the frame's first commands a page of the first `k`
    /// commands of [`list`](Self::list) holds, `None` when such a page
    /// cannot replace any (`k` past [`limit`](Self::limit), nothing of
    /// them on the screen). The frame's commands are recorded in the same
    /// order as the page's: those of the `k` first, then the others.
    #[must_use]
    pub fn frame_head(&self, k: usize) -> Option<usize> {
        if k == 0 || k > self.limit || k > self.pairs.len() {
            return None;
        }
        let shown = self.pairs[..k]
            .iter()
            .filter(|&&f| f != NONE && f as usize >= self.hidden);
        let (n, last) = shown.fold((0, 0), |(n, _), &f| (n + 1, f as usize - self.hidden));
        // (every frame command before the last one the page holds is one
        // of them: none left out)
        (n > 0 && last + 1 == n).then_some(n)
    }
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
    /// The page holds at most this many commands ([`PageFrame::limit`]).
    limit: usize,
}

/// A recorded group: its spec and its commands in the frame's list.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mark {
    pub(super) spec: PageSpec,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) limit: usize,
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
    /// The frame's command drawing each of this frame's page-space
    /// commands ([`PageFrame::pairs`]; kept from a frame to the next).
    pub(super) pairs: Vec<u32>,
    pub(super) cur: usize,
    /// The previous frame's group: its key and layout.
    pub(super) prev: Option<(u64, PageLayout)>,
    /// What is recorded goes to the page only ([`super::set_page_only`]).
    pub(super) page_only: bool,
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
            limit: usize::MAX,
        };
        open.matrix = page_matrix(matrix, spec.camera);
        self.open = Some(open);
        let list = &mut self.lists[self.cur];
        list.cmds.clear();
        list.verts.clear();
        self.pairs.clear();
    }

    /// Closes a group; `end`: the frame's next command.
    pub(super) fn end(&mut self, end: usize) {
        self.depth = self.depth.saturating_sub(1);
        if self.depth > 0 {
            return;
        }
        self.page_only = false;
        if let Some(open) = self.open.take()
            && !open.spoiled
        {
            self.mark = Some(Mark {
                spec: open.spec,
                start: open.start,
                end,
                limit: open.limit,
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
    /// `frame`: the frame's command it is, if the frame drew it.
    pub(super) fn record(&mut self, cmd: &super::Recording<'_>, frame: Option<usize>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let list = &mut self.lists[self.cur];
        let before = list.cmds.len();
        super::push_transformed(list, &open.matrix, open.scissor, cmd);
        if list.cmds.len() > before {
            self.pairs
                .push(frame.map_or(NONE, |f| u32::try_from(f).unwrap_or(NONE)));
        } else if frame.is_some() {
            // (drawn by the frame, not by the page: a page holds only
            // what comes before)
            open.limit = open.limit.min(before);
        }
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
        self.page_only = false;
        self.open = None;
        self.mark = None;
        self.prev = None;
        for l in &mut self.lists {
            l.cmds.clear();
            l.verts.clear();
        }
        self.pairs.clear();
    }

    /// After the frame was handed to the backend: this frame's list
    /// becomes the previous one, the other is emptied for the next frame
    /// (allocations kept).
    pub(super) fn next_frame(&mut self) {
        self.prev = self.mark.take().map(|m| (m.spec.key, m.spec.layout));
        self.depth = 0;
        self.page_only = false;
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
#[cfg(test)]
#[must_use]
pub fn same_content(a: &DisplayList, b: &DisplayList) -> bool {
    a.cmds.len() == b.cmds.len() && common_prefix(a, b) == a.cmds.len()
}

/// How many first commands `a` and `b` have the same, as
/// `same_content` compares them.
#[must_use]
pub fn common_prefix(a: &DisplayList, b: &DisplayList) -> usize {
    a.cmds
        .iter()
        .zip(&b.cmds)
        .take_while(|(x, y)| same_cmd(x, a.verts(x), y, b.verts(y)))
        .count()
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

    /// Each frame's group in page space (empty without one).
    pub type Lists = Rc<RefCell<Vec<DisplayList>>>;

    /// The pages drawn ahead the backend says it holds (their keys).
    pub type Ready = Rc<RefCell<Vec<u64>>>;

    struct Spy {
        groups: Groups,
        lists: Lists,
        /// The pages it holds at once, and those ready.
        ahead: (usize, Ready),
    }

    impl Backend for Spy {
        fn render(&mut self, _: &[DrawCmd], _: bool) {}

        fn page_head(&mut self, _: &DisplayList, page: Option<&PageFrame<'_>>, _: bool) -> usize {
            self.groups
                .borrow_mut()
                .push(page.map(|p| (p.spec, p.start, p.end)));
            self.lists
                .borrow_mut()
                .push(page.map_or_else(DisplayList::new, |p| p.list.copy()));
            crate::core::renderer::set_pages_wanted(true);
            let (slots, ready) = &self.ahead;
            crate::core::renderer::set_pages_ahead(*slots, ready.borrow().iter().copied());
            0
        }
    }

    /// Installs the renderer on a `w` x `h` screen, pages wanted.
    #[must_use]
    pub fn install(w: i32, h: i32) -> Groups {
        install_ahead(w, h, 0, &Ready::default()).0
    }

    /// [`install`], the backend holding `slots` pages drawn ahead, those
    /// of `ready` ready; with each frame's group in page space.
    #[must_use]
    pub fn install_ahead(w: i32, h: i32, slots: usize, ready: &Ready) -> (Groups, Lists) {
        let groups = Groups::default();
        let lists = Lists::default();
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
            Box::new(Spy {
                groups: groups.clone(),
                lists: lists.clone(),
                ahead: (slots, ready.clone()),
            }),
        );
        crate::core::renderer::set_pages_wanted(true);
        crate::core::renderer::set_pages_ahead(slots, ready.borrow().iter().copied());
        (groups, lists)
    }
}

#[cfg(test)]
mod tests;
