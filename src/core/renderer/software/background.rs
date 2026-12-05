//! The bottom image of a frame shown by the FPGA under the frame
//! (MiSTerStation, not in ES; prototype P of
//! `docs/research/mister-fpga-background-layer.md`, the owner's decisions
//! of 2026-11-27).
//!
//! A theme whose full-screen background moves (Hypermax-Plus-PixN's
//! wallpaper scales 1.0 to 1.2 and back forever) makes every frame repaint
//! the screen: the wallpaper, then everything over it. A carousel that
//! slides repaints its backgrounds in every frame of the motion too
//! (carbon-batocera's systems' own pictures, carbon's tiled fiber, one copy
//! per system). MiSTerStation's menu core can compose a picture under the
//! UI at scanout, scaled and placed by its table: the image goes there,
//! and the frame is drawn without it.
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
//! * **Which image** ([`choose`]), frame by frame from the display list:
//!   its bottom images (the first command after the commands an opaque
//!   one hides, and later ones whose pixels no earlier command drew,
//!   [`cover`]), each a single axis-aligned quad, not mirrored, of an
//!   opaque RGBA texture, of one color (its tint, `GL_MODULATE`, is baked
//!   into the layer's picture; its alpha becomes the layer's opacity),
//!   blended source-over, not tiled or tiled one texel per pixel (the
//!   picture is then the tile repeated, [`crate::core::renderer::Tile`]);
//!   copies of the same pixels beside each other form one group (each
//!   system's copy of a `static` extra or of a tiled background); the
//!   group covering the most of the screen, at least half of it, is
//!   shown (its picture uploaded only once it stayed [`STAY`] frames:
//!   not a held carousel's systems' pictures, a new one every step;
//!   a tiled picture, one for every system, at once, and made while the
//!   screen rests).
//!   Every command of
//!   the frame blended source-over (a blend reading the destination, ES's
//!   menu selector, would read a partial sum), no video key (the video
//!   layer is the prototype's), no screen effect. The group's first
//!   command of the frame is dropped, the others blanked in place
//!   ([`DisplayList::blank`]).
//! * **While it moves.** From its second frame in a row moving (scale,
//!   position, opacity) on the same picture, until [`CALM`] frames in a
//!   row without a move.
//! * **Or under the frames of a motion, still or not** (the half-size frames'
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
//! the menu core); then one pass over the commands (their blend factors
//! and covers), a few comparisons each.

use super::{
    Backend as _, BackgroundQuad, Blend, DisplayList, DrawCmd, ListCmd, Primitive, Rect,
    SoftwareBackend, Surface, TextureType, Vertex, is_rect, layer_cache::LayerCache,
};
use crate::core::renderer::{TextureRef, Tile};

/// Frames in a row moving the bottom image before the layer shows it: a
/// one-frame change (a new view's first frame) does not.
const RUN: u32 = 2;
/// Frames in a row without a move that end it (one frame of the next
/// motion in between does not), as the half-size frames' calm.
const CALM: u32 = 3;
/// Frames in a row the layer wants a picture (under the frames of a
/// motion, or moving) before its upload is asked for: a picture that stays (a moving wallpaper, a tiled
/// background sliding, one picture all along), not each system's picture
/// of a held carousel (two to four frames each on the board: their
/// uploads, 50 to 220 ms each, cost the frames more than they gave).
const STAY: u32 = 6;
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
    /// A tiled picture's size and phase ([`Tile`]), zero otherwise.
    tile: [u32; 4],
}

impl Pose {
    /// The picture the layer shows: the texels at a version, tinted (a
    /// tiled one at its size and phase).
    fn picture(&self) -> (u64, u32, u32, [u32; 4]) {
        (self.texture, self.version, self.col >> 8, self.tile)
    }
}

/// The bottom image of a frame that the layer can show ([`choose`]).
struct Candidate<'a> {
    quad: BackgroundQuad<'a>,
    pose: Pose,
    /// Its commands: the first `n` (the first of the frame, or ones where
    /// nothing was drawn before them; its copies beside it after the
    /// first).
    parts: [usize; MAX_PARTS],
    n: usize,
}

impl Candidate<'_> {
    /// The candidate of a frame's layout (the frame without a screen
    /// margin), its layer's quad placed inside `viewport` as the frame
    /// shows it (and inside a frame around the screen, `border`).
    fn inside(
        mut self,
        viewport: &crate::core::renderer::margin::Viewport,
        border: Option<crate::core::renderer::FrameBorder>,
        width: i32,
        height: i32,
    ) -> Self {
        let [x0, y0, x1, y1] = self.quad.rect;
        let a = viewport.map_point(crate::core::math::Vec2::new(x0, y0));
        let b = viewport.map_point(crate::core::math::Vec2::new(x1, y1));
        self.quad.rect = [a.x, a.y, b.x, b.y];
        let clip = viewport.map_rect(self.quad.clip);
        self.quad.clip = border.map_or(clip, |e| {
            clip.intersect(&Rect::new(
                e.left,
                e.top,
                width - e.left - e.right,
                height - e.top - e.bottom,
            ))
        });
        self
    }
}

/// A command of the bottom image taken out of the frame on display, drawn
/// back by a capture.
#[derive(Clone, Copy)]
struct BottomPart {
    verts: [Vertex; 4],
    clip: Rect,
    bounds: Rect,
}

/// The bottom image taken out of the frame on display, drawn back by a
/// capture: its commands, in their order.
struct Bottom {
    texture: TextureRef,
    tex_version: u32,
    smooth: bool,
    parts: [Option<BottomPart>; MAX_PARTS],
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
    /// How the layer shows it (while `active`).
    pub(super) shown: Shown,
    /// What happened to it in the motion going on.
    marks: Marks,
    /// Frames in a row the layer wanted the same picture.
    seen: u32,
    /// The frame buffers hold a frame drawn without it.
    drawn: bool,
    /// The bottom image of the frame on display, while shown.
    bottom: Option<Bottom>,
    /// A capture draws the frame with its bottom image.
    capturing: bool,
}

/// How the layer shows the bottom image ([`Background::active`]).
#[derive(Default, Clone, Copy)]
pub(super) struct Shown {
    /// Because it moves (else: under the frames of a motion).
    pub(super) moves: bool,
    /// It moved or changed this frame (the screen moves there).
    pub(super) shifted: bool,
}

/// What happened to the bottom image in the motion going on.
#[derive(Default, Clone, Copy)]
struct Marks {
    /// It left the layer before the motion's end: not taken again before
    /// the next motion.
    spent: bool,
    /// Why it stayed in the frame was logged.
    noted: bool,
}

/// What [`Background::track`] decided for a frame's bottom image.
#[derive(Clone, Copy)]
struct Track {
    /// It moved or changed since the last frame.
    shifted: bool,
    /// The layer shows it because it moves.
    moves: bool,
    /// The layer wants it (moving, or under the frames of a motion).
    want: bool,
}

impl Background {
    /// The bottom image of this frame (`pose`) against the last one's: the
    /// counters of its moves, the motion's marks (`motion`: a motion goes
    /// on, `steady`: its next frame cannot end it), and what the layer
    /// wants of it.
    fn track(&mut self, pose: Pose, motion: bool, steady: bool) -> Track {
        let same = self.last.is_some_and(|l| l.picture() == pose.picture());
        let shifted = self.last != Some(pose);
        if !same {
            // another picture (its texels or its tint changed, the next
            // system's background): drawn in the frame until it moves
            // again, or shown under the frames of a motion
            self.moving = 0;
            self.still = 0;
            self.shown.moves = false;
        } else if shifted {
            self.moving += 1;
            self.still = 0;
        } else {
            self.still += 1;
            if !self.shown.moves {
                self.moving = 0;
            }
        }
        self.last = Some(pose);
        let moves = if self.shown.moves {
            self.still < CALM
        } else {
            self.moving >= RUN
        };
        // under the frames of a motion that goes on, still or not (they
        // repaint most of the screen, the image with them); once per
        // motion: it leaves the layer a frame before the motion can end,
        // and that switch's repaint counts as a large frame of the motion
        if !motion {
            self.marks.spent = false;
        } else if self.active && !self.shown.moves && !steady {
            self.marks.spent = true;
        }
        let want = moves || (steady && !self.marks.spent);
        // (a picture's upload only once the layer wanted it `STAY` frames
        // in a row)
        self.seen = match (want, same) {
            (false, _) => 0,
            (true, true) => self.seen.saturating_add(1),
            (true, false) => 1,
        };
        Track {
            shifted,
            moves,
            want,
        }
    }

    fn reset(&mut self) {
        self.last = None;
        self.moving = 0;
        self.still = 0;
        self.active = false;
        self.shown = Shown::default();
        self.seen = 0;
        self.bottom = None;
    }
}

/// `a` and `b` side by side, sharing a whole edge: their union.
fn beside(a: Rect, b: Rect) -> Option<Rect> {
    let rows = a.y == b.y && a.h == b.h && (a.x + a.w == b.x || b.x + b.w == a.x);
    let columns = a.x == b.x && a.w == b.w && (a.y + a.h == b.y || b.y + b.h == a.y);
    (rows || columns).then(|| a.union(&b))
}

/// A tiled texture drawn one texel per pixel on whole pixels (ES's
/// `<tile>true</tile>` images: carbon's `carbon_fiber.png`): the texel
/// column at the quad's left pixel and the texel row at its top pixel,
/// and whether the rows go down the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Tiling {
    col: i64,
    row: i64,
    down: bool,
}

/// A command the layer could show: an axis-aligned quad of an opaque RGBA
/// texture, not mirrored, tiled only one texel per pixel, of one color,
/// source-over.
struct Shape<'a> {
    texture: &'a TextureRef,
    flipped: bool,
    rect: [f32; 4],
    tex: [f32; 4],
    col: u32,
    tiling: Option<Tiling>,
}

impl<'a> Shape<'a> {
    /// The layer's quad of this shape over `cover` (the pixels its group
    /// draws), clipped inside a frame around the screen (a light gun's
    /// border: the display shows the border's color around a half-size
    /// frame). A tiled one shows a picture of the tile repeated, one tile
    /// wider and taller than `cover`, placed on the tiles so that it is
    /// the same picture wherever the quad slides.
    fn quad(
        &self,
        list: &DisplayList,
        cover: Rect,
        width: i32,
        height: i32,
    ) -> (BackgroundQuad<'a>, [u32; 4]) {
        let clip = list.frame_border().map_or(cover, |b| {
            cover.intersect(&Rect::new(
                b.left,
                b.top,
                width - b.left - b.right,
                height - b.top - b.bottom,
            ))
        });
        let mut quad = BackgroundQuad {
            texture: self.texture,
            flipped: self.flipped,
            rect: self.rect,
            tex: self.tex,
            clip,
            alpha: (self.col & 0xFF) as u8,
            tint: self.col >> 8,
            tile: None,
        };
        let Some(t) = self.tiling else {
            return (quad, [0; 4]);
        };
        let (tw, th) = (self.texture.width(), self.texture.height());
        let (tile_w, tile_h) = (i64::from(tw), i64::from(th));
        // (whole pixels: checked by `shape`)
        let (x0, y0) = (self.rect[0] as i64, self.rect[1] as i64);
        let rx0 = i64::from(cover.x) - (i64::from(cover.x) - x0).rem_euclid(tile_w);
        let ry0 = i64::from(cover.y) - (i64::from(cover.y) - y0).rem_euclid(tile_h);
        let (pw, ph) = (cover.w.unsigned_abs() + tw, cover.h.unsigned_abs() + th);
        // (`rx0 - x0` and `ry0 - y0` are whole tiles: the phase is the
        // quad's)
        let col = u32::try_from(t.col.rem_euclid(tile_w)).unwrap_or(0);
        let row = u32::try_from(t.row.rem_euclid(tile_h)).unwrap_or(0);
        #[allow(clippy::cast_precision_loss)] // (screen coordinates)
        let rect = [
            rx0 as f32,
            ry0 as f32,
            (rx0 + i64::from(pw)) as f32,
            (ry0 + i64::from(ph)) as f32,
        ];
        quad.rect = rect;
        quad.tex = [0.0, 0.0, 1.0, 1.0];
        quad.flipped = false;
        quad.tile = Some(Tile {
            width: pw,
            height: ph,
            col,
            row,
            down: t.down,
        });
        (quad, [pw, ph, col | row << 16, u32::from(t.down)])
    }

    fn pose(&self, tile: [u32; 4]) -> Pose {
        Pose {
            texture: self.texture.id(),
            version: self.texture.version(),
            rect: self.rect.map(f32::to_bits),
            tex: self.tex.map(f32::to_bits),
            col: self.col,
            tile,
        }
    }

    /// `o` draws the same pixels as this one where both are: the same
    /// quad, or the same tiled quad moved by whole tiles.
    fn same_pixels(&self, o: &Shape<'_>) -> bool {
        if !std::rc::Rc::ptr_eq(self.texture, o.texture) || self.col != o.col {
            return false;
        }
        match (self.tiling, o.tiling) {
            (None, None) => bits(self.rect) == bits(o.rect) && bits(self.tex) == bits(o.tex),
            (Some(_), Some(_)) => {
                let size = |r: [f32; 4]| [(r[2] - r[0]).to_bits(), (r[3] - r[1]).to_bits()];
                let (tw, th) = (self.texture.width(), self.texture.height());
                #[allow(clippy::cast_possible_truncation)] // (whole pixels)
                let tiles = |a: f32, b: f32, n: u32| ((b - a) as i64).rem_euclid(i64::from(n)) == 0;
                bits(self.tex) == bits(o.tex)
                    && size(self.rect) == size(o.rect)
                    && tiles(self.rect[0], o.rect[0], tw)
                    && tiles(self.rect[1], o.rect[1], th)
            }
            _ => false,
        }
    }
}

/// The bits of `v`: coordinates compared exactly (the same vertices).
fn bits(v: [f32; 4]) -> [u32; 4] {
    v.map(f32::to_bits)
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

/// `x` is a whole number (within float precision).
fn whole(x: f32) -> bool {
    (x - x.round()).abs() < 1e-3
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
    // not mirrored; an image's texels are stored bottom row first (ES
    // flips them at load: its top vertex samples `v` = 1), the picture
    // the layer shows top row first
    let (x0, y0, x1, y1) = (v[0].pos.x, v[0].pos.y, v[2].pos.x, v[1].pos.y);
    let (u0, u1) = (v[0].tex.x, v[2].tex.x);
    let (vt, vb) = (v[0].tex.y, v[1].tex.y);
    let flipped = vt > vb;
    let (v0, v1) = if flipped {
        (1.0 - vt, 1.0 - vb)
    } else {
        (vt, vb)
    };
    if !(x1 > x0 && y1 > y0 && u1 > u0) {
        return Err("mirrored");
    }
    let inside = |a: f32, b: f32| a >= 0.0 && b <= 1.0;
    if inside(u0, u1) && inside(v0, v1) {
        return Ok(Shape {
            texture,
            flipped,
            rect: [x0, y0, x1, y1],
            tex: [u0, v0, u1, v1],
            col,
            tiling: None,
        });
    }
    // tiled: one texel per pixel, on whole pixels and whole texels (each
    // pixel center samples one texel's center: the picture is the tile
    // repeated, whatever the filter)
    #[allow(clippy::cast_precision_loss)] // (texture sizes)
    let (tw, th) = (texture.width() as f32, texture.height() as f32);
    let one_to_one = texture.repeat()
        && whole(x0)
        && whole(y0)
        && whole(x1)
        && whole(y1)
        && ((u1 - u0) * tw - (x1 - x0)).abs() < 1e-2
        && ((vb - vt).abs() * th - (y1 - y0)).abs() < 1e-2
        && whole(u0 * tw)
        && whole(vt * th);
    if !one_to_one {
        return Err("tiled, not one texel per pixel");
    }
    // (the texel row at the top pixel: `vt * th` going down, the one
    // below it going up)
    #[allow(clippy::cast_possible_truncation)] // (whole texels)
    let (col0, row0) = ((u0 * tw).round() as i64, (vt * th).round() as i64);
    let down = vb > vt;
    Ok(Shape {
        texture,
        flipped: false,
        rect: [x0.round(), y0.round(), x1.round(), y1.round()],
        tex: [u0, vt, u1, vb],
        col,
        tiling: Some(Tiling {
            col: col0,
            row: if down { row0 } else { row0 - 1 },
            down,
        }),
    })
}

/// Tests: the bottom image of `list` that the layer can show (see the
/// module documentation), on a `width` x `height` screen.
#[cfg(test)]
fn candidate(list: &DisplayList, width: i32, height: i32) -> Option<Candidate<'_>> {
    choose(list, width, height).ok()
}

/// A bottom image of the frame and its copies beside it ([`choose`]).
#[derive(Clone, Copy)]
struct Group {
    /// Its commands, the first `n`.
    parts: [usize; MAX_PARTS],
    n: usize,
    /// The pixels they draw (side by side: one rectangle).
    cover: Rect,
}

/// The bottom image of `list` that the layer can show (see the module
/// documentation), on a `width` x `height` screen, or why there is none.
///
/// The bottom images (`parts`): the first command, and every later one
/// where no command before it drew ([`cover`]: its pixels clear of
/// theirs, in one box), that the layer could show ([`shape`]); Batocera's
/// carousel draws each system's background on its part of the screen
/// while it slides (`render_extras_batocera`), ES each system's extras
/// translated with its system. A part drawing the same pixels as an
/// earlier one ([`Shape::same_pixels`]: the same quad, or the same tiled
/// quad moved by whole tiles), beside it, joins it (a `static` extra: one
/// copy per system; carbon's tiled background, one per system). The
/// layer shows the group covering the most of the screen, at least half
/// of it. Taking a part that is not the first command is exact: nothing
/// before it drew where it draws, so it is the bottom of its pixels.
fn choose(list: &DisplayList, width: i32, height: i32) -> Result<Candidate<'_>, &'static str> {
    if list.video_key().is_some() {
        return Err("a video key");
    }
    let mut groups = [Group {
        parts: [0; MAX_PARTS],
        n: 0,
        cover: Rect::default(),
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
                Ok(s) => {
                    parts += 1;
                    let twin = groups[..found].iter_mut().find(|g| {
                        let o = &list.cmds()[g.parts[0]];
                        o.kind == c.kind
                            && o.smooth == c.smooth
                            && o.tex_version == c.tex_version
                            && beside(g.cover, covered).is_some()
                            && shape(list, o).is_ok_and(|o| o.same_pixels(&s))
                    });
                    if let Some(g) = twin {
                        g.cover = beside(g.cover, covered).unwrap_or(g.cover);
                        g.parts[g.n] = i;
                        g.n += 1;
                    } else {
                        let mut members = [0; MAX_PARTS];
                        members[0] = i;
                        groups[found] = Group {
                            parts: members,
                            n: 1,
                            cover: covered,
                        };
                        found += 1;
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
        let r = g.cover.intersect(&screen);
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
    let s = shape(list, &list.cmds()[g.parts[0]])?;
    let (quad, tile) = s.quad(list, g.cover, width, height);
    let pose = s.pose(tile);
    Ok(Candidate {
        quad,
        pose,
        parts: g.parts,
        n: g.n,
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

/// The bottom image `c` of `list` as a capture draws it back: its
/// commands as the frame had them.
fn bottom_of(list: &DisplayList, c: &Candidate<'_>) -> Bottom {
    let head = &list.cmds()[c.parts[0]];
    let mut parts = [None; MAX_PARTS];
    for (part, &i) in parts.iter_mut().zip(&c.parts[..c.n]) {
        let cmd = &list.cmds()[i];
        let v = list.verts(cmd);
        *part = Some(BottomPart {
            verts: [v[0], v[1], v[2], v[3]],
            clip: cmd.clip,
            bounds: cmd.bounds,
        });
    }
    Bottom {
        texture: c.quad.texture.clone(),
        tex_version: head.tex_version,
        smooth: head.smooth,
        parts,
    }
}

/// Logs the bottom image `c` moving to the layer (`on`; `moves`: because
/// it moves, else under the frames of a motion) or leaving it.
fn log_switch(c: &Candidate<'_>, on: bool, moves: bool) {
    if !on {
        log::debug!("Software renderer: the bottom image leaves the FPGA's layer");
        return;
    }
    let t = c.quad.texture;
    log::debug!(
        "Software renderer: the bottom image moves to the FPGA's layer ({}x{}{}, {} part{}){}",
        t.width(),
        t.height(),
        if c.quad.tile.is_some() { " tiled" } else { "" },
        c.n,
        if c.n > 1 { "s" } else { "" },
        if moves {
            ""
        } else {
            " (under the frames of a motion)"
        }
    );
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
        // inside a screen margin (a Sinden border), from the frame's layout
        // when it has one (as the frame without a margin has it: a tiled
        // background one texel per pixel there), placed where the frame
        // shows it
        let layout = list
            .layout()
            .filter(|l| l.list.cmds().len() == list.cmds().len());
        let found = match layout {
            _ if !capable => Err("not allowed, screen effects or no layer"),
            Some(l) => choose(&l.list, self.width, self.height)
                .map(|c| c.inside(&l.viewport, list.frame_border(), self.width, self.height)),
            None => choose(list, self.width, self.height),
        };
        #[cfg(test)]
        if let Err(why) = &found {
            trace(|| format!("no candidate: {why}; {}", describe(list)));
        }
        let (motion, steady) = self.motion.steady();
        if !motion {
            self.bg.marks.noted = false;
        }
        let c = match found {
            Ok(c) => c,
            Err(why) => {
                if self.bg.last.is_some() || self.bg.active {
                    self.bg.reset();
                }
                self.note(motion && capable, why);
                return 0;
            }
        };
        let t = self.bg.track(c.pose, motion, steady);
        // (a tiled picture is one for every system: at once)
        let tiled = c.quad.tile.is_some();
        let upload = self.bg.seen >= STAY || tiled;
        let on = t.want && self.surface.show_background(&c.quad, upload);
        // a tiled background while the screen rests: its picture made for
        // the next motion (the view's first frames, the end of a motion)
        if !motion && !t.want && tiled {
            self.surface.prepare_background(&c.quad);
        }
        if t.want && !on {
            self.note(
                motion,
                if upload {
                    "its picture is being uploaded"
                } else {
                    "its picture is not uploaded (it has not stayed yet)"
                },
            );
        }
        #[cfg(test)]
        trace(|| {
            format!(
                "candidate: moving {} still {} seen {} moves {} motion {motion} steady {steady} \
                 spent {} -> {on}; {}",
                self.bg.moving,
                self.bg.still,
                self.bg.seen,
                t.moves,
                self.bg.marks.spent,
                describe(list)
            )
        });
        if on != self.bg.active {
            log_switch(&c, on, t.moves);
        }
        self.bg.active = on;
        self.bg.shown = Shown {
            moves: on && t.moves,
            shifted: on && t.shifted,
        };
        self.bg.bottom = on.then(|| bottom_of(list, &c));
        let (parts, n) = (c.parts, c.n);
        if !on {
            return 0;
        }
        // (the first command of the frame leaves it, the others draw
        // nothing in place)
        for &i in parts[..n].iter().filter(|&&i| i > 0) {
            list.blank(i);
        }
        usize::from(parts[0] == 0)
    }

    /// Logs, once per motion (`motion`), why its frames keep their bottom
    /// image: what the board's log says about the layer.
    fn note(&mut self, motion: bool, why: &str) {
        if motion && !self.bg.marks.noted && !self.bg.active {
            self.bg.marks.noted = true;
            log::debug!("Software renderer: the bottom image stays in the frame: {why}");
        }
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
        self.bg.active && (self.bg.shown.moves || self.bg.shown.shifted)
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
        // its commands first: nothing drew before them where they draw
        let mut full = DisplayList::new();
        for p in b.parts.iter().flatten() {
            full.push(&DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: p.verts.to_vec(),
                texture: Some(b.texture.clone()),
                tex_version: b.tex_version,
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: p.clip,
                bounds: p.bounds,
                smooth: b.smooth,
            });
        }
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
