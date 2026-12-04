//! The bottom image of a frame shown by the FPGA under the frame
//! (MiSTerStation, not in ES; prototype P of
//! `docs/research/mister-fpga-background-layer.md`, the owner's decisions
//! of 2026-11-27).
//!
//! A theme whose full-screen background moves (Hypermax-Plus-PixN's
//! wallpaper scales 1.0 to 1.2 and back forever) makes every frame repaint
//! the screen: the wallpaper, then everything over it. A still background
//! under a carousel that slides (carbon-batocera's tinted `bg.png` at 1.10)
//! is repainted by every frame of the motion too, under what moves over
//! it. MiSTerStation's menu core can compose a picture under the UI at
//! scanout, scaled and placed by its table: the image goes there, and the
//! frame is drawn without it.
//!
//! * **The frame, drawn without its bottom image.** The frame's pixels are
//!   affine in the bottom image's value `W` under ES's source-over
//!   blending: `P(W) = B + W * k`, `B` the frame drawn without it (over
//!   transparent black), `k` what every layer over it lets through. The
//!   core draws the UI premultiplied over the layer, `UI + layer * (255 -
//!   a) / 255`: the UI must hold `B` and `a = 255 * (1 - k)`. Drawn over
//!   transparent black (`0x00000000`), each pixel's alpha byte becomes the
//!   "over" of the coverages, `a + d * (255 - a) / 255`, which is `255 *
//!   (1 - k)`: [`super::mix_k`] and [`super::blend_k`] compute it with
//!   `K` (255 over an opaque pixel), and the frame's NEON kernels and flat
//!   tables, which store opaque pixels, take their Rust twins. The pixel
//!   loops take `K` as a const generic, chosen per command from
//!   `Target::keep`: the other frames run the code they always ran. One
//!   pass, no second rasterization.
//! * **Which image** ([`candidate`]), frame by frame from the display
//!   list: its first command (after the commands an opaque one hides): a
//!   single axis-aligned quad, not mirrored, of an opaque RGBA texture not
//!   tiled, of one color (its tint, `GL_MODULATE`, is baked into the
//!   layer's picture; its alpha becomes the layer's opacity), blended
//!   source-over, at least half the screen; every other command of the
//!   frame blended source-over (a blend reading the destination, ES's
//!   menu selector, would read a partial sum), no video key (the video
//!   layer is the prototype's), no screen effect. The same quad drawn
//!   again further on, clipped to a part of the screen beside the first
//!   one's where nothing was drawn before it (Batocera's `static` extras
//!   while the carousel slides: each system's copy clipped to its part of
//!   the screen), goes with it, blanked in the frame
//!   ([`DisplayList::blank`]): one picture, the union of their clips.
//! * **While it moves.** From its second frame in a row moving (scale,
//!   position, opacity) on the same picture, until [`CALM`] frames in a
//!   row without a move.
//! * **Or still, under the frames of a motion** (the half-size frames'
//!   motion, `half`: frames repainting most of the screen, drawn at a
//!   rung of the quality ladder): from the motion's first frame after it
//!   started, until a frame before the motion could end (its own calm
//!   rule, [`super::half::Motion::steady`]), so that the frame ending the
//!   motion, at the full size, draws the image as before. That switch
//!   repaints everything, which the motion counts as a large frame: the
//!   image is not taken again before the next motion. A still image
//!   outside a motion stays in the frame (ES's pixels, today's
//!   bandwidth).
//! * The surface says whether it can show it ([`Surface::show_background`]:
//!   the menu core with two UI pages, no video, its picture uploaded);
//!   the first frames draw it as before while the picture is prepared.
//! * **Never under a menu**: the window allows it for the view alone
//!   ([`crate::core::renderer::allow_background_layer`]).
//! * **Switches repaint everything** (the frame's alpha changes
//!   everywhere): the layer cache is emptied, the half-size frames and
//!   the full-size one start over.
//! * **Captures** (a menu's frozen background, a screenshot) draw the
//!   bottom image back into a full-size frame first.
//!
//! **Free when unused**: one call to the surface per frame (false without
//! the menu core); then a few comparisons on the first command, and one
//! pass over the commands' blend factors when it qualifies.

use super::{
    Backend as _, BackgroundQuad, Blend, DisplayList, DrawCmd, ListCmd, Primitive, Rect,
    SoftwareBackend, Surface, TextureType, Vertex, is_rect, layer_cache::LayerCache,
};
use crate::core::renderer::{TextureRef, same_texture};

/// Frames in a row moving the bottom image before the layer shows it: a
/// one-frame change (a new view's first frame) does not.
const RUN: u32 = 2;
/// Frames in a row without a move that end it (one frame of the next
/// motion in between does not), as the half-size frames' calm.
const CALM: u32 = 3;
/// The most bottom images of a frame (`parts`, [`choose`]) looked at: two
/// systems' backgrounds while Batocera's carousel slides, each perhaps
/// drawn again beside itself.
const MAX_PARTS: usize = 4;

/// Where a bottom image is drawn, compared bit for bit from one frame to
/// the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pose {
    texture: u64,
    version: u32,
    rect: [u32; 4],
    tex: [u32; 4],
    /// The vertex color, `0xRRGGBBAA`.
    col: u32,
}

impl Pose {
    /// The picture the layer shows: the texels at a version, tinted.
    fn picture(&self) -> (u64, u32, u32) {
        (self.texture, self.version, self.col >> 8)
    }
}

/// The bottom image of a frame that the layer can show ([`candidate`]).
struct Candidate<'a> {
    quad: BackgroundQuad<'a>,
    pose: Pose,
    /// Its command (the first of the frame, or one where nothing was
    /// drawn before it).
    head: usize,
    /// Where it is drawn: its command's clip and its twins', one
    /// rectangle, and its bounds there.
    clip: Rect,
    bounds: Rect,
    /// The later commands drawing it again elsewhere: the first `n`.
    twins: [usize; MAX_PARTS],
    n: usize,
    /// Another bottom image of the frame, of another picture (the system
    /// the carousel brings): its picture is made ahead.
    ahead: Option<BackgroundQuad<'a>>,
}

/// The bottom command taken out of the frame on display, drawn back by a
/// capture.
struct Bottom {
    texture: TextureRef,
    tex_version: u32,
    verts: [Vertex; 4],
    clip: Rect,
    bounds: Rect,
    smooth: bool,
}

/// The layer's state across frames (see the module documentation).
#[derive(Default)]
pub(super) struct Background {
    /// The last frame's bottom image.
    last: Option<Pose>,
    /// Frames in a row it moved, and did not (while shown).
    moving: u32,
    still: u32,
    /// The next frame is drawn without its bottom image.
    pub(super) active: bool,
    /// The layer shows it because it moves (else: under the frames of a
    /// motion).
    pub(super) moves: bool,
    /// The image left the layer before the motion's end: not taken again
    /// before the next motion.
    spent: bool,
    /// The layer's image moved or changed this frame (the screen moves
    /// there).
    pub(super) shifted: bool,
    /// The frame buffers hold a frame drawn without it.
    drawn: bool,
    /// The bottom image of the frame on display, while shown.
    bottom: Option<Bottom>,
    /// A capture draws the frame with its bottom image.
    capturing: bool,
}

impl Background {
    fn reset(&mut self) {
        self.last = None;
        self.moving = 0;
        self.still = 0;
        self.active = false;
        self.moves = false;
        self.shifted = false;
        self.bottom = None;
    }
}

/// `a` and `b` side by side, sharing a whole edge: their union.
fn beside(a: Rect, b: Rect) -> Option<Rect> {
    let rows = a.y == b.y && a.h == b.h && (a.x + a.w == b.x || b.x + b.w == a.x);
    let columns = a.x == b.x && a.w == b.w && (a.y + a.h == b.y || b.y + b.h == a.y);
    (rows || columns).then(|| a.union(&b))
}

/// A command the layer could show: an axis-aligned quad of an opaque RGBA
/// texture, not mirrored or tiled, of one color, source-over.
struct Shape<'a> {
    texture: &'a TextureRef,
    flipped: bool,
    rect: [f32; 4],
    tex: [f32; 4],
    col: u32,
}

impl<'a> Shape<'a> {
    /// The layer's quad of this shape, clipped to `clip` (inside a frame
    /// around the screen, a light gun's border: the display shows the
    /// border's color around a half-size frame).
    fn quad(&self, list: &DisplayList, clip: Rect, width: i32, height: i32) -> BackgroundQuad<'a> {
        let clip = list.frame_border().map_or(clip, |b| {
            clip.intersect(&Rect::new(
                b.left,
                b.top,
                width - b.left - b.right,
                height - b.top - b.bottom,
            ))
        });
        BackgroundQuad {
            texture: self.texture,
            flipped: self.flipped,
            rect: self.rect,
            tex: self.tex,
            clip,
            alpha: (self.col & 0xFF) as u8,
            tint: self.col >> 8,
        }
    }

    fn pose(&self) -> Pose {
        Pose {
            texture: self.texture.id(),
            version: self.texture.version(),
            rect: self.rect.map(f32::to_bits),
            tex: self.tex.map(f32::to_bits),
            col: self.col,
        }
    }
}

/// The pixels `cmd` draws: exactly for an axis-aligned quad (the spans
/// the renderer fills: pixel centers inside it, clipped), its bounds
/// otherwise (a margin around its vertices). Two systems' backgrounds
/// side by side touch exactly; their bounds overlap by that margin.
fn cover(list: &DisplayList, cmd: &ListCmd) -> Rect {
    let v = list.verts(cmd);
    if cmd.kind != Primitive::TriangleStrip || v.len() != 4 || !is_rect(v) {
        return cmd.bounds;
    }
    let c = cmd.clip;
    let (x0, x1) = super::span(v[0].pos.x, v[2].pos.x, c.x, c.x + c.w);
    let (y0, y1) = super::span(v[0].pos.y, v[1].pos.y, c.y, c.y + c.h);
    if x0 >= x1 || y0 >= y1 {
        return Rect::default();
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// `cmd` as a [`Shape`], or why it is none.
fn shape<'a>(list: &DisplayList, cmd: &'a ListCmd) -> Result<Shape<'a>, &'static str> {
    let v = list.verts(cmd);
    if cmd.kind != Primitive::TriangleStrip || v.len() != 4 || !is_rect(v) {
        return Err("not an axis-aligned quad");
    }
    if (cmd.src, cmd.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) {
        return Err("not source-over");
    }
    let texture = cmd.texture.as_ref().ok_or("untextured")?;
    // one color: its tint is baked into the picture, its alpha is the
    // layer's opacity
    let col = v[0].col;
    if texture.kind() != TextureType::Rgba {
        return Err("not an RGBA texture");
    }
    if !texture.is_opaque() {
        return Err("texels with alpha");
    }
    if v.iter().any(|x| x.col != col) {
        return Err("vertices of several colors");
    }
    // not mirrored, not tiled; an image's texels are stored bottom row
    // first (ES flips them at load: its top vertex samples `v` = 1), the
    // picture the layer shows top row first
    let (x0, y0, x1, y1) = (v[0].pos.x, v[0].pos.y, v[2].pos.x, v[1].pos.y);
    let (u0, u1) = (v[0].tex.x, v[2].tex.x);
    let flipped = v[0].tex.y > v[1].tex.y;
    let (v0, v1) = if flipped {
        (1.0 - v[0].tex.y, 1.0 - v[1].tex.y)
    } else {
        (v[0].tex.y, v[1].tex.y)
    };
    let inside = |a: f32, b: f32| a >= 0.0 && b <= 1.0;
    if !(x1 > x0 && y1 > y0 && u1 > u0 && v1 > v0 && inside(u0, u1) && inside(v0, v1)) {
        return Err("mirrored or tiled");
    }
    Ok(Shape {
        texture,
        flipped,
        rect: [x0, y0, x1, y1],
        tex: [u0, v0, u1, v1],
        col,
    })
}

/// The bottom image of `list` that the layer can show (see the module
/// documentation), on a `width` x `height` screen.
fn candidate(list: &DisplayList, width: i32, height: i32) -> Option<Candidate<'_>> {
    choose(list, width, height).ok()
}

/// A bottom image of the frame and its copies beside it ([`choose`]).
#[derive(Clone, Copy)]
struct Group {
    /// Its commands, the first `n`.
    parts: [usize; MAX_PARTS],
    n: usize,
    clip: Rect,
    bounds: Rect,
}

/// [`candidate`], or why there is none.
///
/// The bottom images (`parts`): the first command, and every later one
/// where no command before it drew ([`cover`]: its pixels clear of
/// theirs, in one box), that the
/// layer could show ([`shape`]); Batocera's carousel draws each system's
/// background on its part of the screen while it slides
/// (`render_extras_batocera`). A part drawing the same quad as an earlier
/// one, beside it, joins it (a `static` extra: one copy per system). The
/// layer shows the group covering the most of the screen, at least half
/// of it; another group's picture is made ahead (the system the carousel
/// brings). Taking a part that is not the first command is exact: nothing
/// before it drew where it draws, so it is the bottom of its pixels.
fn choose(list: &DisplayList, width: i32, height: i32) -> Result<Candidate<'_>, &'static str> {
    if list.video_key().is_some() {
        return Err("a video key");
    }
    let mut groups = [Group {
        parts: [0; MAX_PARTS],
        n: 0,
        clip: Rect::default(),
        bounds: Rect::default(),
    }; MAX_PARTS];
    let (mut found, mut parts) = (0, 0);
    let mut first = None;
    // (where the commands so far drew, in one box)
    let mut drawn = Rect::default();
    for (i, c) in list.cmds().iter().enumerate() {
        if (c.src, c.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) {
            return Err("a command blends otherwise than source-over");
        }
        let covered = cover(list, c);
        if parts < MAX_PARTS
            && !covered.is_empty()
            && (i == 0 || drawn.intersect(&covered).is_empty())
        {
            match shape(list, c) {
                Ok(_) => {
                    parts += 1;
                    let v = list.verts(c);
                    let twin = groups[..found].iter_mut().find(|g| {
                        let o = &list.cmds()[g.parts[0]];
                        o.kind == c.kind
                            && o.smooth == c.smooth
                            && o.tex_version == c.tex_version
                            && same_texture(o.texture.as_ref(), c.texture.as_ref())
                            && list.verts(o) == v
                            && beside(g.clip, c.clip).is_some()
                    });
                    match twin {
                        Some(g) => {
                            g.clip = beside(g.clip, c.clip).unwrap_or(g.clip);
                            g.bounds = g.bounds.union(&c.bounds);
                            g.parts[g.n] = i;
                            g.n += 1;
                        }
                        None => {
                            let mut members = [0; MAX_PARTS];
                            members[0] = i;
                            groups[found] = Group {
                                parts: members,
                                n: 1,
                                clip: c.clip,
                                bounds: c.bounds,
                            };
                            found += 1;
                        }
                    }
                }
                Err(why) if i == 0 => first = Some(why),
                Err(_) => {}
            }
        }
        drawn = drawn.union(&covered);
    }
    let screen = Rect::new(0, 0, width, height);
    let area = |g: &Group| {
        let r = g.bounds.intersect(&screen);
        i64::from(r.w) * i64::from(r.h)
    };
    let Some(best) = (0..found).max_by_key(|&k| (area(&groups[k]), std::cmp::Reverse(k))) else {
        return Err(first.unwrap_or("no bottom image"));
    };
    let g = groups[best];
    // a background: at least half the screen
    if area(&g) * 2 < i64::from(width) * i64::from(height) {
        return Err("less than half the screen");
    }
    let head = &list.cmds()[g.parts[0]];
    let s = shape(list, head)?;
    let pose = s.pose();
    // the largest group of another picture
    let ahead = (0..found)
        .filter(|&k| k != best)
        .filter_map(|k| {
            let o = shape(list, &list.cmds()[groups[k].parts[0]]).ok()?;
            (o.pose().picture() != pose.picture()).then_some((area(&groups[k]), k, o))
        })
        .max_by_key(|(a, k, _)| (*a, std::cmp::Reverse(*k)))
        .map(|(_, k, o)| o.quad(list, groups[k].clip, width, height));
    let mut twins = [0; MAX_PARTS];
    twins[..g.n - 1].copy_from_slice(&g.parts[1..g.n]);
    Ok(Candidate {
        quad: s.quad(list, g.clip, width, height),
        pose,
        head: g.parts[0],
        clip: g.clip,
        bounds: g.bounds,
        twins,
        n: g.n - 1,
        ahead,
    })
}

#[cfg(test)]
thread_local! {
    /// Tests (a probe of a real theme): what [`SoftwareBackend::background`]
    /// decided at each frame, while `Some`.
    pub(super) static TRACE: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests: `line` into [`TRACE`] while it records.
#[cfg(test)]
fn trace(line: impl FnOnce() -> String) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            t.push(line());
        }
    });
}

/// Tests: the first commands of `list`, for [`TRACE`].
#[cfg(test)]
fn describe(list: &DisplayList) -> String {
    use std::fmt::Write as _;
    let mut out = format!("{} commands", list.cmds().len());
    for cmd in list.cmds().iter().take(40) {
        let v = list.verts(cmd);
        let tex = cmd.texture.as_ref().map(|t| {
            format!(
                "{}x{} {:?} opaque {}",
                t.width(),
                t.height(),
                t.kind(),
                t.is_opaque()
            )
        });
        let cols: Vec<String> = v.iter().map(|x| format!("{:08X}", x.col)).collect();
        let pos: Vec<String> = v
            .iter()
            .map(|x| {
                format!(
                    "({:.1},{:.1} {:.3},{:.3})",
                    x.pos.x, x.pos.y, x.tex.x, x.tex.y
                )
            })
            .collect();
        let _ = write!(
            out,
            " | {:?} {} verts {} tex {:?} cols {} clip {:?} bounds {:?} {:?}/{:?}",
            cmd.kind,
            v.len(),
            pos.join(" "),
            tex,
            cols.join(","),
            cmd.clip,
            cmd.bounds,
            cmd.src,
            cmd.dst
        );
    }
    out
}

/// A surface that shows nothing: a capture's repaint.
struct NoSurface;

impl Surface for NoSurface {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
}

impl SoftwareBackend {
    /// [`crate::core::renderer::Backend::background_head`]: 1 when the
    /// layer shows the first command of `list` in this frame, else 0 (see
    /// the module documentation; a bottom image further in the list and
    /// the copies of the one shown are blanked in `list`).
    pub(super) fn background(&mut self, list: &mut DisplayList, allowed: bool) -> usize {
        let capable = allowed && self.effects.is_empty() && self.surface.background_layer();
        let found = if capable {
            choose(list, self.width, self.height)
        } else {
            Err("not allowed, screen effects or no layer")
        };
        #[cfg(test)]
        if let Err(why) = &found {
            trace(|| format!("no candidate: {why}; {}", describe(list)));
        }
        let Ok(c) = found else {
            if self.bg.last.is_some() || self.bg.active {
                self.bg.reset();
            }
            return 0;
        };
        let pose = c.pose;
        let same = self.bg.last.is_some_and(|l| l.picture() == pose.picture());
        let shifted = self.bg.last != Some(pose);
        let (motion, steady) = self.motion.steady();
        let bg = &mut self.bg;
        if !same {
            // another picture (its texels or its tint changed, the next
            // system's background): drawn in the frame until it moves
            // again, or shown under the frames of a motion
            bg.moving = 0;
            bg.still = 0;
            bg.moves = false;
        } else if bg.last != Some(pose) {
            bg.moving += 1;
            bg.still = 0;
        } else {
            bg.still += 1;
            if !bg.moves {
                bg.moving = 0;
            }
        }
        bg.last = Some(pose);
        let moves = if bg.moves {
            bg.still < CALM
        } else {
            bg.moving >= RUN
        };
        // under the frames of a motion that goes on, still or not (they
        // repaint most of the screen, the image with them); once per
        // motion: it leaves the layer a frame before the motion can end,
        // and that switch's repaint counts as a large frame of the motion
        if !motion {
            bg.spent = false;
        } else if bg.active && !bg.moves && !steady {
            bg.spent = true;
        }
        let still = steady && !bg.spent;
        let on = (moves || still) && self.surface.show_background(&c.quad);
        // the next system's background, while the carousel brings it: its
        // picture made ahead, ready when it becomes the larger part
        if on && let Some(next) = &c.ahead {
            self.surface.prepare_background(next);
        }
        #[cfg(test)]
        trace(|| {
            format!(
                "candidate: moving {} still {} moves {moves} motion {motion} steady {steady} \
                 spent {} -> {on}; {}",
                self.bg.moving,
                self.bg.still,
                self.bg.spent,
                describe(list)
            )
        });
        if on != self.bg.active {
            log::debug!(
                "Software renderer: the bottom image {} the FPGA's layer{}",
                if on { "moves to" } else { "leaves" },
                if on && !moves {
                    " (under the frames of a motion)"
                } else {
                    ""
                }
            );
        }
        self.bg.active = on;
        self.bg.moves = on && moves;
        self.bg.shifted = on && shifted;
        self.bg.bottom = on.then(|| {
            let cmd = &list.cmds()[c.head];
            let v = list.verts(cmd);
            Bottom {
                texture: c.quad.texture.clone(),
                tex_version: cmd.tex_version,
                verts: [v[0], v[1], v[2], v[3]],
                clip: c.clip,
                bounds: c.bounds,
                smooth: cmd.smooth,
            }
        });
        let (head, twins, n) = (c.head, c.twins, c.n);
        if !on {
            return 0;
        }
        for &i in &twins[..n] {
            list.blank(i);
        }
        if head > 0 {
            list.blank(head);
        }
        usize::from(head == 0)
    }

    /// At the start of a frame: whether it is drawn without its bottom
    /// image, or over the page of its camera group (`page`)
    /// ([`super::KEEP_ALPHA`] set for it), and true when that changed
    /// since the last frame drawn (the caller repaints everything, the
    /// layer cache is emptied).
    pub(super) fn background_frame(&mut self) -> bool {
        let keep = (self.bg.active || self.over_page()) && !self.bg.capturing;
        super::KEEP_ALPHA.set(keep);
        if keep == self.bg.drawn {
            return false;
        }
        self.bg.drawn = keep;
        // (what it kept was drawn over the other clear)
        self.layers = LayerCache::default();
        true
    }

    /// Whether the bottom image moves in the layer this frame (it moves, or
    /// it moved or changed this frame: a carousel's backgrounds sliding):
    /// the half-size frames' rule counts the whole screen as moving (not a
    /// still one: the frames' own changes keep or end the motion).
    pub(super) fn background_moves(&self) -> bool {
        self.bg.active && (self.bg.moves || self.bg.shifted)
    }

    /// Before the frame on display is read back (`shown`: its list):
    /// when it was drawn without its bottom image, the whole frame with it
    /// is drawn into the full-size frame (not shown), and the next frame
    /// repaints everything. False otherwise.
    pub(super) fn background_for_capture(&mut self, shown: &DisplayList) -> bool {
        // (the frame on display was drawn without it: `active` until the
        // next frame's choice)
        if !self.bg.active {
            return false;
        }
        let Some(b) = &self.bg.bottom else {
            return false;
        };
        let mut full = DisplayList::new();
        full.push(&DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: b.verts.to_vec(),
            texture: Some(b.texture.clone()),
            tex_version: b.tex_version,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: b.clip,
            bounds: b.bounds,
            smooth: b.smooth,
        });
        for cmd in shown.to_draw_cmds() {
            full.push(&cmd);
        }
        full.frame_border = shown.frame_border;
        self.draw_for_capture(&full);
        true
    }

    /// A capture's frame: `full` (the frame on display with what a layer
    /// showed under it) drawn whole into the full-size frame, opaque, not
    /// shown; the next frame repaints everything.
    pub(super) fn draw_for_capture(&mut self, full: &DisplayList) {
        let surface = std::mem::replace(&mut self.surface, Box::new(NoSurface));
        let swap = self.last_swap;
        self.motion.capturing = true;
        self.bg.capturing = true;
        self.render_list(full, &DisplayList::new(), true);
        self.bg.capturing = false;
        self.motion.capturing = false;
        self.last_swap = swap;
        self.surface = surface;
        // the frame no longer holds the list shown
        self.frame_is_prev = false;
    }
}

#[cfg(test)]
mod tests;
