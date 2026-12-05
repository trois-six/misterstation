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
//!   system's copy of a `static` extra or of a tiled background); a
//!   bottom image of one color (an opaque texture of one texel value)
//!   takes the color layers drawn right over it with it ([`color_stack`]:
//!   knulli's `hide`, `colorTop`, `colorBottom` and `colorMask`, the
//!   picture what the frame draws there, [`ColorStack::row`]); the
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
//! * **Two pictures** (ABI 1.7, [`upper_of`]): the picture drawn right
//!   over the bottom image (a cross-fade's incoming picture, fading or
//!   sliding in over the outgoing one), a single axis-aligned opaque quad
//!   of one color over half the screen or more, where nothing but the
//!   bottom image was drawn before it, goes to the core's second picture
//!   layer with the bottom image in the first, under the frames of a
//!   half-size motion, when both pictures were uploaded ahead
//!   ([`Surface::show_pair`]): what the frame draws, whatever the theme
//!   or view. A frame at rest gives its bottom image
//!   ([`Surface::picture_at_rest`]): the view's next pictures are uploaded
//!   once it is one of them.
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
//! and covers), a few comparisons each, and for each bottom image the
//! command after it looked at (a color layer's texels, at most 4096,
//! compared only when it would join).

use super::{
    Backend as _, BackgroundQuad, Blend, DisplayList, DrawCmd, ListCmd, Primitive, Rect,
    SoftwareBackend, Surface, TextureType, Vertex, is_rect, layer_cache::LayerCache,
};
use crate::core::renderer::{ColorLayer, ColorStack, Pixels, STACK_LAYERS, TextureRef, Tile};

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
    /// The color layers over it, in its picture ([`ColorStack`]).
    stack: Option<ColorStack>,
}

impl Pose {
    /// The picture the layer shows: the texels at a version, tinted (a
    /// tiled one at its size and phase, a color stack's layers).
    fn picture(&self) -> (u64, u32, u32, [u32; 4], Option<ColorStack>) {
        (
            self.texture,
            self.version,
            self.col >> 8,
            self.tile,
            self.stack,
        )
    }
}

/// The bottom image of a frame that the layer can show ([`choose`]).
struct Candidate<'a> {
    quad: BackgroundQuad<'a>,
    pose: Pose,
    /// Its commands: the first `n` (the first of the frame, or ones where
    /// nothing was drawn before them; its copies beside it after the
    /// first), each with the color layers right after it (`runs`: the
    /// commands from it, 1 without any).
    parts: [usize; MAX_PARTS],
    runs: [usize; MAX_PARTS],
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
struct BottomPart {
    verts: [Vertex; 4],
    clip: Rect,
    bounds: Rect,
    texture: Option<TextureRef>,
    tex_version: u32,
    smooth: bool,
}

/// The most commands of a bottom image: its parts, each with its color
/// layers.
const BOTTOM_CMDS: usize = MAX_PARTS * (1 + STACK_LAYERS);

/// The bottom image taken out of the frame on display, drawn back by a
/// capture: its commands, in their order.
struct Bottom {
    parts: [Option<BottomPart>; BOTTOM_CMDS],
}

/// The layer's state across frames (see the module documentation).
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent states of the layer across frames, each its own flag"
)]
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
    /// The layers show two pictures this frame (ABI 1.7), and the frame
    /// buffers hold a frame drawn without both.
    pair: bool,
    pair_drawn: bool,
    /// The last pair shown: where both pictures were drawn.
    pair_last: Option<(Pose, Pose)>,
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
            stack: None,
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

    fn pose(&self, tile: [u32; 4], stack: Option<ColorStack>) -> Pose {
        Pose {
            texture: self.texture.id(),
            version: self.texture.version(),
            rect: self.rect.map(f32::to_bits),
            tex: self.tex.map(f32::to_bits),
            col: self.col,
            tile,
            stack,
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

/// The value of every texel of `tex`, when they are all the same (white.png
/// or another texture of one color): RGBA, not repeated (the renderer
/// takes such a quad as a solid rectangle, `uniform_texel`), at most
/// [`super::UNIFORM_TEXELS`] texels looked at.
fn uniform(tex: &TextureRef) -> Option<u32> {
    if tex.kind() != TextureType::Rgba || tex.repeat() {
        return None;
    }
    let pixels = tex.pixels();
    let Pixels::Rgba(p) = &*pixels else {
        return None;
    };
    let first = *p.first()?;
    (p.len() <= super::UNIFORM_TEXELS && p.iter().all(|&t| t == first)).then_some(first)
}

/// The quad `v` of `cmd` samples its texture's base level (under two
/// texels per pixel: no mip level), or has none.
fn base_level(cmd: &ListCmd, v: &[Vertex]) -> bool {
    cmd.texture.as_ref().is_none_or(|t| {
        #[allow(clippy::cast_precision_loss)] // (texture sizes)
        let (tw, th) = (t.full_width() as f32, t.full_height() as f32);
        let du = (v[2].tex.x - v[0].tex.x) / (v[2].pos.x - v[0].pos.x);
        let dv = (v[1].tex.y - v[0].tex.y) / (v[1].pos.y - v[0].pos.y);
        (du * tw).abs().max((dv * th).abs()) < 2.0
    })
}

/// `texel` modulated by the vertex color `col` (`0xRRGGBBAA`), as the
/// renderer draws a quad of one texel value.
fn tinted(texel: u32, col: u32) -> u32 {
    if col == u32::MAX {
        return texel;
    }
    let mut s = [texel];
    super::simd::tint_scalar(&mut s, super::argb(super::rgba(col)));
    s[0]
}

/// The pixels `[start, end)` of the edges `a`, `b`, unclipped.
fn pixels(a: f32, b: f32) -> (i32, i32) {
    super::span(a, b, i32::MIN, i32::MAX)
}

/// `cmd` as a color layer over the bottom image `base` (its quad's
/// top-left corner `origin`, its pixels `columns` x `rows`): an
/// axis-aligned quad inside it, with its clip, blended source-over,
/// untextured or of one texel value at its base level, of one color or a
/// gradient along one axis (the quads the renderer draws a row or a column
/// of one color at a time, `gradient_spans`).
fn color_layer(
    list: &DisplayList,
    base: &ListCmd,
    origin: (f32, f32),
    (columns, rows): ((i32, i32), (i32, i32)),
    cmd: &ListCmd,
) -> Option<ColorLayer> {
    let v = list.verts(cmd);
    if cmd.kind != Primitive::TriangleStrip
        || v.len() != 4
        || !is_rect(v)
        || (cmd.src, cmd.dst) != (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        || cmd.clip != base.clip
        || !base_level(cmd, v)
    {
        return None;
    }
    let c = [v[0].col, v[1].col, v[2].col, v[3].col];
    // (top corners alike and bottom ones, or left corners alike and right
    // ones; a quad of nothing, the carousel's transparent rectangle, stays
    // in the frame: the picture the same whether it follows or not)
    if !(c[0] == c[2] && c[1] == c[3] || c[0] == c[1] && c[2] == c[3])
        || c.iter().all(|&k| k.to_le_bytes()[0] == 0)
    {
        return None;
    }
    let (x0, y0, x1, y1) = (v[0].pos.x, v[0].pos.y, v[2].pos.x, v[1].pos.y);
    let (px, py) = (pixels(x0, x1), pixels(y0, y1));
    if px.0 < columns.0 || px.1 > columns.1 || py.0 < rows.0 || py.1 > rows.1 {
        return None;
    }
    let texel = match &cmd.texture {
        None => None,
        Some(t) => Some(uniform(t)?),
    };
    let (ox, oy) = origin;
    // (from the bottom image's corner, on 1/1024 of a pixel: the same
    // numbers wherever the stack is, a sliding carousel's fractions of a
    // pixel rounded away; exact on whole pixels and their usual fractions)
    let at = |v: f32| ((v * 1024.0).round() / 1024.0).to_bits();
    Some(ColorLayer {
        rect: [x0 - ox, y0 - oy, x1 - ox, y1 - oy].map(at),
        colors: c,
        texel,
    })
}

/// The bottom image `s`, command `i` of `list`, with the color layers
/// drawn right after it ([`color_layer`]), and how many there are: none
/// unless it is of one color (an opaque texture of one texel value, its
/// vertex color opaque), on whole pixels wide and high, and has some.
fn color_stack(list: &DisplayList, i: usize, s: &Shape<'_>) -> Option<(ColorStack, usize)> {
    if s.tiling.is_some() || s.col & 0xFF != 0xFF {
        return None;
    }
    let cmds = list.cmds();
    let base = &cmds[i];
    let [x0, y0, x1, y1] = s.rect;
    let (columns, rows) = (pixels(x0, x1), pixels(y0, y1));
    let origin = (x0, y0);
    // (the next command first: most bottom images have no color layer)
    let first = color_layer(list, base, origin, (columns, rows), cmds.get(i + 1)?)?;
    if !whole(x1 - x0) || !whole(y1 - y0) || !base_level(base, list.verts(base)) {
        return None;
    }
    let texel = uniform(s.texture)?;
    let mut layers = [ColorLayer::default(); STACK_LAYERS];
    layers[0] = first;
    let mut n = 1;
    while n < STACK_LAYERS {
        let Some(l) = cmds
            .get(i + 1 + n)
            .and_then(|c| color_layer(list, base, origin, (columns, rows), c))
        else {
            break;
        };
        layers[n] = l;
        n += 1;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // (whole, positive)
    let (width, height) = ((x1 - x0).round() as u32, (y1 - y0).round() as u32);
    let stack = ColorStack {
        width,
        height,
        base: tinted(texel, s.col),
        layers,
        n,
    };
    Some((stack, n))
}

impl ColorStack {
    /// Row `y` of the picture into `out` (its width): the bottom image's
    /// color, then each layer as the renderer draws it in a full-size
    /// frame over opaque pixels (`rect_spans`, `gradient_spans`): a row
    /// of a vertical gradient, or a quad of one color, the color of its
    /// row (`lerp_col` at the pixel center, the texel tinted by it) filled
    /// or mixed by its alpha; a horizontal gradient, each column's color
    /// the same way, blended over its pixel by its own alpha (`over`).
    ///
    /// # Panics
    ///
    /// When `out` is not the picture's width.
    pub fn row(&self, y: u32, out: &mut [u32]) {
        assert_eq!(out.len(), self.width as usize, "a row of the picture");
        out.fill(self.base);
        let (width, height) = (
            i32::try_from(self.width).unwrap_or(i32::MAX),
            i32::try_from(self.height).unwrap_or(i32::MAX),
        );
        let Ok(py) = i32::try_from(y) else {
            return;
        };
        for layer in &self.layers[..self.n] {
            let [x0, y0, x1, y1] = layer.rect.map(f32::from_bits);
            let (py0, py1) = super::span(y0, y1, 0, height);
            let (px0, px1) = super::span(x0, x1, 0, width);
            if py < py0 || py >= py1 || px0 >= px1 {
                continue;
            }
            #[allow(clippy::cast_sign_loss)] // (inside the picture)
            let row = &mut out[px0 as usize..px1 as usize];
            let corners = layer.colors.map(super::rgba);
            if corners[0] == corners[2] && corners[1] == corners[3] {
                // one color, or one per row
                let color = if layer.colors.iter().all(|&k| k == layer.colors[0]) {
                    corners[0]
                } else {
                    #[allow(clippy::cast_precision_loss)] // (picture rows)
                    let along = (py as f32 + 0.5 - y0) / (y1 - y0);
                    super::lerp_col(corners[0], corners[1], along)
                };
                let source = match layer.texel {
                    Some(texel) if color != [255; 4] => {
                        let mut tinted = [texel];
                        super::simd::tint_scalar(&mut tinted, super::argb(color));
                        tinted[0]
                    }
                    Some(texel) => texel,
                    None => super::argb(color),
                };
                match source >> 24 {
                    0 => {}
                    255 => row.fill(source),
                    alpha => {
                        for pixel in row {
                            *pixel = super::mix_k::<false>(*pixel, source, alpha);
                        }
                    }
                }
            } else {
                // one color per column
                for (px, pixel) in (px0..px1).zip(row) {
                    #[allow(clippy::cast_precision_loss)] // (picture columns)
                    let along = (px as f32 + 0.5 - x0) / (x1 - x0);
                    let color = super::argb(super::lerp_col(corners[0], corners[2], along));
                    let source = match layer.texel {
                        Some(texel) => {
                            let mut tinted = [texel];
                            super::simd::tint_scalar(&mut tinted, color);
                            tinted[0]
                        }
                        None => color,
                    };
                    super::over_k::<false>(pixel, source);
                }
            }
        }
    }

    /// This picture (a bottom image's, some of whose layers are not drawn:
    /// off the screen) is `full`'s wherever `visible` (in the picture's
    /// pixels) shows it: the same bottom image and layers, in order, each
    /// layer missing outside `visible`.
    fn shows_as(&self, full: &ColorStack, visible: Rect) -> bool {
        if (self.width, self.height, self.base) != (full.width, full.height, full.base) {
            return false;
        }
        let (w, h) = (
            i32::try_from(full.width).unwrap_or(i32::MAX),
            i32::try_from(full.height).unwrap_or(i32::MAX),
        );
        let mut mine = self.layers[..self.n].iter().peekable();
        for l in &full.layers[..full.n] {
            if mine.peek() == Some(&l) {
                mine.next();
                continue;
            }
            let [x0, y0, x1, y1] = l.rect.map(f32::from_bits);
            let (px0, px1) = super::span(x0, x1, 0, w);
            let (py0, py1) = super::span(y0, y1, 0, h);
            let drawn = Rect::new(px0, py0, px1 - px0, py1 - py0);
            if !drawn.is_empty() && !drawn.intersect(&visible).is_empty() {
                return false;
            }
        }
        mine.next().is_none()
    }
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

/// The layer's `clip` under a motion's half-size frames (`list` the frame,
/// on a `width` x `height` screen): out to whole half-size pixels, inside
/// the frame around the screen. A half-size pixel holds two pixels of each
/// axis: where a part of the bottom image ends between them (a system's
/// background at a fraction of a pixel while the carousel slides), the
/// half-size frame gives the pixel to one part or the other, and the
/// layer shows its part under both pixels (the other part, drawn in the
/// frame, hides the layer there).
fn on_halves(clip: Rect, list: &DisplayList, width: i32, height: i32) -> Rect {
    let (x0, y0) = (clip.x - clip.x.rem_euclid(2), clip.y - clip.y.rem_euclid(2));
    let (x1, y1) = (clip.x + clip.w, clip.y + clip.h);
    let (x1, y1) = (x1 + x1.rem_euclid(2), y1 + y1.rem_euclid(2));
    let inside = list
        .frame_border()
        .map_or(Rect::new(0, 0, width, height), |b| {
            Rect::new(
                b.left,
                b.top,
                width - b.left - b.right,
                height - b.top - b.bottom,
            )
        });
    Rect::new(x0, y0, x1 - x0, y1 - y0).intersect(&inside)
}

/// Tests: the bottom image of `list` that the layer can show (see the
/// module documentation), on a `width` x `height` screen.
#[cfg(test)]
fn candidate(list: &DisplayList, width: i32, height: i32) -> Option<Candidate<'_>> {
    choose(list, width, height).ok()
}

/// The picture drawn right over the bottom image `c` of `list` (on a
/// `width` x `height` screen), which the core's second picture layer shows
/// over the first (ABI 1.7): a cross-fade's incoming picture. `c` is one
/// picture (one part, not tiled, no color layers); the command right
/// after it is a quad the layer could show ([`shape`]), not tiled, over
/// half the screen or more, where no command before `c` drew: the two
/// pictures are the bottom of their pixels, in that order, as the core
/// composes its layers.
fn upper_of<'a>(
    list: &'a DisplayList,
    c: &Candidate<'_>,
    width: i32,
    height: i32,
) -> Result<Candidate<'a>, &'static str> {
    if c.n != 1 || c.runs[0] != 1 || c.quad.tile.is_some() || c.quad.stack.is_some() {
        return Err("the bottom image is not one picture");
    }
    let i = c.parts[0];
    let cmds = list.cmds();
    let cmd = cmds.get(i + 1).ok_or("nothing over the bottom image")?;
    let s = shape(list, cmd)?;
    if s.tiling.is_some() {
        return Err("a tiled picture over the bottom image");
    }
    let covered = cover(list, cmd);
    let on = covered.intersect(&Rect::new(0, 0, width, height));
    if i64::from(on.w) * i64::from(on.h) * 2 < i64::from(width) * i64::from(height) {
        return Err("a picture over less than half the screen");
    }
    if cmds[..i]
        .iter()
        .any(|o| !cover(list, o).intersect(&covered).is_empty())
    {
        return Err("a picture over other commands");
    }
    let (quad, tile) = s.quad(list, covered, width, height);
    Ok(Candidate {
        quad,
        pose: s.pose(tile, None),
        parts: [i + 1, 0, 0, 0],
        runs: [1; MAX_PARTS],
        n: 1,
    })
}

/// Another bottom image of `list` beside the bottom image `c` (on a
/// `width` x `height` screen), which the core's second picture layer
/// shows with the first (ABI 1.7): a slide's other picture. `c` is one
/// picture; the other is a quad the layer could show ([`shape`]) of
/// another texture, not tiled, where no command before it drew (in one
/// box, as [`choose`] looks), clear of `c`'s pixels; both together cover
/// half the screen or more.
fn beside_of<'a>(
    list: &'a DisplayList,
    c: &Candidate<'_>,
    width: i32,
    height: i32,
) -> Result<Candidate<'a>, &'static str> {
    if c.n != 1 || c.runs[0] != 1 || c.quad.tile.is_some() || c.quad.stack.is_some() {
        return Err("the bottom image is not one picture");
    }
    let cmds = list.cmds();
    let i = c.parts[0];
    let screen = Rect::new(0, 0, width, height);
    let area = |r: Rect| {
        let r = r.intersect(&screen);
        i64::from(r.w) * i64::from(r.h)
    };
    let first = cover(list, &cmds[i]);
    let mut drawn = Rect::default();
    for (k, cmd) in cmds.iter().enumerate() {
        let covered = cover(list, cmd);
        if k != i
            && !covered.is_empty()
            && drawn.intersect(&covered).is_empty()
            && first.intersect(&covered).is_empty()
            && (area(first) + area(covered)) * 2 >= i64::from(width) * i64::from(height)
            && let Ok(s) = shape(list, cmd)
            && s.tiling.is_none()
            && !std::rc::Rc::ptr_eq(s.texture, c.quad.texture)
        {
            let (quad, tile) = s.quad(list, covered, width, height);
            return Ok(Candidate {
                quad,
                pose: s.pose(tile, None),
                parts: [k, 0, 0, 0],
                runs: [1; MAX_PARTS],
                n: 1,
            });
        }
        drawn = drawn.union(&covered);
    }
    Err("no picture beside the bottom image")
}

/// A bottom image of the frame and its copies beside it ([`choose`]).
#[derive(Clone, Copy)]
struct Group {
    /// Its commands, the first `n`, each with its color layers (`runs`:
    /// the commands from it).
    parts: [usize; MAX_PARTS],
    runs: [usize; MAX_PARTS],
    n: usize,
    /// The pixels they draw (side by side: one rectangle).
    cover: Rect,
    /// Its color layers' picture ([`color_stack`]).
    stack: Option<ColorStack>,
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
/// before it drew where it draws, so it is the bottom of its pixels; its
/// color layers are drawn right after it, inside it, over nothing else.
fn choose(list: &DisplayList, width: i32, height: i32) -> Result<Candidate<'_>, &'static str> {
    if list.video_key().is_some() {
        return Err("a video key");
    }
    let mut groups = [Group {
        parts: [0; MAX_PARTS],
        runs: [1; MAX_PARTS],
        n: 0,
        cover: Rect::default(),
        stack: None,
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
                    let (stack, run) =
                        color_stack(list, i, &s).map_or((None, 1), |(t, n)| (Some(t), 1 + n));
                    let twin = groups[..found].iter_mut().find(|g| {
                        let o = &list.cmds()[g.parts[0]];
                        o.kind == c.kind
                            && o.smooth == c.smooth
                            && o.tex_version == c.tex_version
                            && g.stack == stack
                            && beside(g.cover, covered).is_some()
                            && shape(list, o).is_ok_and(|o| o.same_pixels(&s))
                    });
                    if let Some(g) = twin {
                        g.cover = beside(g.cover, covered).unwrap_or(g.cover);
                        g.parts[g.n] = i;
                        g.runs[g.n] = run;
                        g.n += 1;
                    } else {
                        let mut members = [0; MAX_PARTS];
                        members[0] = i;
                        let mut runs = [1; MAX_PARTS];
                        runs[0] = run;
                        groups[found] = Group {
                            parts: members,
                            runs,
                            n: 1,
                            cover: covered,
                            stack,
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
    let (mut quad, tile) = s.quad(list, g.cover, width, height);
    if let Some(stack) = g.stack {
        quad.stack = Some(stack);
        // (the picture over the quad)
        quad.tex = [0.0, 0.0, 1.0, 1.0];
        quad.flipped = false;
    }
    let pose = s.pose(tile, g.stack);
    Ok(Candidate {
        quad,
        pose,
        parts: g.parts,
        runs: g.runs,
        n: g.n,
    })
}

impl Candidate<'_> {
    /// A candidate with color layers as `list` (the frame on the screen:
    /// a screen margin's frame draws them inside it, scaled) draws them
    /// (`choose` may have looked at its layout), each layer that a part
    /// does not draw (off the screen) taken from `before` (the picture of
    /// the frame before, [`ColorStack::shows_as`]): one picture while
    /// only some layers show.
    fn on_screen(
        mut self,
        list: &DisplayList,
        before: Option<&ColorStack>,
    ) -> Result<Self, &'static str> {
        if self.quad.stack.is_none() {
            return Ok(self);
        }
        let head = self.parts[0];
        let s = shape(list, &list.cmds()[head])?;
        let stack = match color_stack(list, head, &s) {
            Some((t, n)) if n + 1 == self.runs[0] => t,
            _ => return Err("a color stack the screen draws otherwise"),
        };
        let (bx, by) = (
            pixels(s.rect[0], s.rect[2]).0,
            pixels(s.rect[1], s.rect[3]).0,
        );
        let visible = Rect::new(
            self.quad.clip.x - bx,
            self.quad.clip.y - by,
            self.quad.clip.w,
            self.quad.clip.h,
        );
        let stack = match before {
            Some(full) if *full != stack && stack.shows_as(full, visible) => *full,
            _ => stack,
        };
        self.quad.rect = s.rect;
        self.quad.stack = Some(stack);
        self.pose.stack = Some(stack);
        Ok(self)
    }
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
/// commands as the frame had them (each part, then its color layers).
fn bottom_of(list: &DisplayList, c: &Candidate<'_>) -> Bottom {
    let mut parts = [const { None }; BOTTOM_CMDS];
    let commands = c.parts[..c.n]
        .iter()
        .zip(&c.runs)
        .flat_map(|(&i, &run)| i..i + run);
    for (part, i) in parts.iter_mut().zip(commands) {
        let cmd = &list.cmds()[i];
        let v = list.verts(cmd);
        *part = Some(BottomPart {
            verts: [v[0], v[1], v[2], v[3]],
            clip: cmd.clip,
            bounds: cmd.bounds,
            texture: cmd.texture.clone(),
            tex_version: cmd.tex_version,
            smooth: cmd.smooth,
        });
    }
    Bottom { parts }
}

/// Command `i` of `list` added after the commands of `bottom` (a pair's
/// upper picture, drawn back by a capture after the bottom image).
fn add_part(bottom: &mut Bottom, list: &DisplayList, i: usize) {
    let Some(slot) = bottom.parts.iter_mut().find(|p| p.is_none()) else {
        return;
    };
    let cmd = &list.cmds()[i];
    let v = list.verts(cmd);
    *slot = Some(BottomPart {
        verts: [v[0], v[1], v[2], v[3]],
        clip: cmd.clip,
        bounds: cmd.bounds,
        texture: cmd.texture.clone(),
        tex_version: cmd.tex_version,
        smooth: cmd.smooth,
    });
}

/// Logs the bottom image `c` moving to the layer (`on`; `moves`: because
/// it moves, else under the frames of a motion) or leaving it.
fn log_switch(c: &Candidate<'_>, on: bool, moves: bool) {
    if !on {
        log::debug!("Software renderer: the bottom image leaves the FPGA's layer");
        return;
    }
    let tex = c.quad.texture;
    let (w, h, kind) = match &c.quad.stack {
        Some(s) => (s.width(), s.height(), " colors"),
        None if c.quad.tile.is_some() => (tex.width(), tex.height(), " tiled"),
        None => (tex.width(), tex.height(), ""),
    };
    let layers = c.runs[0] - 1;
    log::debug!(
        "Software renderer: the bottom image moves to the FPGA's layer ({w}x{h}{kind}{}, {} part{}){}",
        match layers {
            0 => String::new(),
            1 => ", 1 layer".to_owned(),
            n => format!(", {n} layers"),
        },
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
        let (motion, steady) = self.motion.steady();
        if motion {
            self.surface.picture_motion();
        }
        let halves = motion && self.surface.half_frames();
        let (found, upper) = self.candidates(list, capable, halves);
        #[cfg(test)]
        if let Err(why) = &found {
            trace(|| format!("no candidate: {why}; {}", describe(list)));
        }
        if !motion {
            self.bg.marks.noted = false;
        }
        self.bg.pair = false;
        let mut c = match found {
            Ok(c) => c,
            Err(why) => {
                if self.bg.last.is_some() || self.bg.active {
                    self.bg.reset();
                }
                if capable && !motion {
                    self.surface.picture_at_rest(None);
                }
                self.bg.pair_last = None;
                self.note(motion && capable, why);
                return 0;
            }
        };
        if halves {
            c.quad.clip = on_halves(c.quad.clip, list, self.width, self.height);
        }
        if !motion {
            self.surface.picture_at_rest(Some(&c.quad));
        }
        let t = self.bg.track(c.pose, motion, steady);
        // two pictures in the core's two picture layers (ABI 1.7): the
        // bottom image and the one right over it
        if let Some(u) = upper {
            if let Some((i, j)) = self.pair(list, &c, u) {
                for k in [i, j].into_iter().filter(|&k| k > 0) {
                    list.blank(k);
                }
                // (a slide's other picture may be the first command)
                return usize::from(i == 0 || j == 0);
            }
            self.note(motion, "two pictures not uploaded ahead");
        }
        self.bg.pair_last = None;
        // (a tiled picture is one for every system: at once)
        let tiled = c.quad.tile.is_some();
        let upload = self.bg.seen >= STAY || tiled;
        let on = t.want && self.surface.show_background(&c.quad, upload);
        // a tiled background, or color layers, while the screen rests:
        // its picture made for the next motion (the view's first frames,
        // the end of a motion)
        if !motion && !t.want && (tiled || c.quad.stack.is_some()) {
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
                "candidate: parts {:?} runs {:?} clip {:?} moving {} still {} seen {} moves {} \
                 motion {motion} steady {steady} spent {} -> {on}; {}",
                &c.parts[..c.n],
                &c.runs[..c.n],
                c.quad.clip,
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
        let (parts, runs, n) = (c.parts, c.runs, c.n);
        if !on {
            return 0;
        }
        // (the first command of the frame leaves it, the others, and the
        // color layers, draw nothing in place)
        for (&i, &run) in parts[..n].iter().zip(&runs) {
            for k in (i..i + run).filter(|&k| k > 0) {
                list.blank(k);
            }
        }
        usize::from(parts[0] == 0)
    }

    /// The bottom image of `list` the layer can show when it is `capable`
    /// ([`choose`], inside a
    /// screen margin from the frame's layout), and with `halves` (under a
    /// half-size motion, ABI 1.7) the picture over or beside it that the
    /// second picture layer can show ([`upper_of`], [`beside_of`]).
    fn candidates<'a>(
        &self,
        list: &'a DisplayList,
        capable: bool,
        halves: bool,
    ) -> (Result<Candidate<'a>, &'static str>, Option<Candidate<'a>>) {
        if !capable {
            return (Err("not allowed, screen effects or no layer"), None);
        }
        let (w, h) = (self.width, self.height);
        let layout = list
            .layout()
            .filter(|l| l.list.cmds().len() == list.cmds().len());
        let before = self.bg.last.and_then(|p| p.stack);
        let second = |l: &'a DisplayList, c: &Candidate<'_>| {
            upper_of(l, c, w, h).or_else(|_| beside_of(l, c, w, h)).ok()
        };
        let mut upper = None;
        let found = match layout {
            Some(l) => choose(&l.list, w, h).map(|c| {
                if halves {
                    upper = second(&l.list, &c)
                        .map(|u| u.inside(&l.viewport, list.frame_border(), w, h));
                }
                c.inside(&l.viewport, list.frame_border(), w, h)
            }),
            None => choose(list, w, h).inspect(|c| {
                if halves {
                    upper = second(list, c);
                }
            }),
        }
        .and_then(|c| c.on_screen(list, before.as_ref()));
        (found, upper)
    }

    /// The bottom image `c` of `list` and the picture `u` over or beside it
    /// shown by the surface's two picture layers (ABI 1.7, see the module
    /// documentation): the commands of both (to leave the frame), or none
    /// when the surface cannot show them.
    fn pair(
        &mut self,
        list: &DisplayList,
        c: &Candidate<'_>,
        mut u: Candidate<'_>,
    ) -> Option<(usize, usize)> {
        u.quad.clip = on_halves(u.quad.clip, list, self.width, self.height);
        if !self.surface.show_pair(&c.quad, &u.quad) {
            return None;
        }
        if !self.bg.active || !self.bg.pair_drawn {
            log::debug!(
                "Software renderer: two pictures move to the FPGA's layers ({}x{} and {}x{})",
                c.quad.texture.width(),
                c.quad.texture.height(),
                u.quad.texture.width(),
                u.quad.texture.height()
            );
        }
        // (the screen moves while either picture moves or fades)
        let poses = Some((c.pose, u.pose));
        let shifted = self.bg.pair_last != poses;
        self.bg.pair_last = poses;
        self.bg.active = true;
        self.bg.pair = true;
        self.bg.shown = Shown {
            moves: false,
            shifted,
        };
        let mut bottom = bottom_of(list, c);
        let j = u.parts[0];
        add_part(&mut bottom, list, j);
        self.bg.bottom = Some(bottom);
        Some((c.parts[0], j))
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
        // (one picture or two in the layers: other commands drawn)
        let pair = self.bg.pair && keep;
        if keep == self.bg.drawn && pair == self.bg.pair_drawn {
            return false;
        }
        self.bg.drawn = keep;
        self.bg.pair_drawn = pair;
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
                texture: p.texture.clone(),
                tex_version: p.tex_version,
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: p.clip,
                bounds: p.bounds,
                smooth: p.smooth,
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
