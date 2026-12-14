//! A frame drawn by a rasterizer outside the CPU (MiSTerStation, not in
//! ES): MiSTer's menu core draws a half-size motion frame from a list of
//! axis-aligned quads (the rasterizer's phase P1, see
//! `docs/research/mister-fpga-rasterizer.md`). The software renderer
//! translates the frame's display list into these quads
//! (`software::raster`); the surface hands them to the core.
//!
//! The quads are the core's command descriptors (its ABI 1.8-draft,
//! `src/app/mister/compositor/raster.rs`) before packing: the pixels each
//! covers, its texture (resident in the core's memory), its 16.16 texel
//! steppers, its tint and its blend; from the core's phase P3, turned
//! textured triangles too ([`RasterAffine`]): the rows the software's affine
//! stepping draws, with their 32.32 starts.

/// What the core blends a quad with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterBlend {
    /// `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`.
    Over,
    /// `ONE, ZERO`.
    Copy,
}

/// A texture resident in the core's memory: its first texel's physical
/// address, its row stride in bytes and its size in texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RasterTexture {
    pub base: u32,
    pub stride: u32,
    pub width: u32,
    pub height: u32,
}

/// One quad of a rasterized frame: the pixels `[px0, px1) x [py0, py1)`
/// of the frame, already clipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RasterQuad {
    pub px0: i32,
    pub py0: i32,
    pub px1: i32,
    pub py1: i32,
    /// `None`: the color alone.
    pub texture: Option<RasterTexture>,
    /// `GL_LINEAR` (the steppers then have half a texel taken off).
    pub linear: bool,
    /// Signed 16.16: the texel column of pixel column `px0` and its step,
    /// the row of pixel row `py0` and its step.
    pub u0: i32,
    pub du: i32,
    pub v0: i32,
    pub dv: i32,
    /// ES's `0xRRGGBBAA`.
    pub color: u32,
    pub blend: RasterBlend,
    /// Source-over keeps the alpha byte (a frame drawn over the FPGA's
    /// background layer).
    pub keep: bool,
    /// A turned textured triangle (P3): `[px0, px1) x [py0, py1)` is its
    /// box, its pixels those of its rows; the steppers above unused.
    pub affine: Option<RasterAffine>,
}

/// A turned textured triangle (the core's AFFINE op, phase P3): its rows
/// `rows` of the frame's ([`RasterFrame::rows`], one per pixel row of the
/// quad's box from `py0`), and the signed 32.32 texel steps per pixel along
/// a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RasterAffine {
    pub rows: (u32, u32),
    pub su: i64,
    pub sv: i64,
}

/// A row of a turned triangle: its pixels `[x0, x1)` (empty: none) and the
/// signed 32.32 texel coordinates at `x0` (the software's `Affine::start`
/// stepped to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RasterRow {
    pub x0: i32,
    pub x1: i32,
    pub u: i64,
    pub v: i64,
}

/// A texture's identity in the core's memory: the renderer's texture,
/// the version of its texels, and the level sampled (its size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey {
    pub id: u64,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    /// The decode of a file the texels sampled are, unchanged
    /// (`Texture::decode`, of a texture's own texels, not a mip level: the
    /// file's path and its status as it was read), 0 otherwise: the same
    /// texels whatever texture holds them (one made again after `MaxVRAM`
    /// let the first go, or not made yet: the texture loader's decode made
    /// resident ahead); a file written again is another decode.
    pub source: u64,
}

/// The texels of a texture to make resident: `0xAARRGGBB` words, or the
/// alpha bytes of a font atlas (white texels of that alpha).
#[derive(Debug, Clone, Copy)]
pub enum RasterTexels<'a> {
    Rgba(&'a [u32]),
    Alpha(&'a [u8]),
}

/// A frame for the rasterizer: `width` x `height` pixels starting from
/// `clear` (`0xAARRGGBB`), then `quads` in order.
#[derive(Debug, Clone, Copy)]
pub struct RasterFrame<'a> {
    pub width: i32,
    pub height: i32,
    /// The part of the frame drawn (the core's area: its left edge and
    /// width even), the quads inside it; the page keeps its other pixels
    /// (the whole frame unless the page holds the frame before but for
    /// it, see `software::half`).
    pub area: super::Rect,
    pub clear: u32,
    pub quads: &'a [RasterQuad],
    /// The turned triangles' rows ([`RasterAffine::rows`]).
    pub rows: &'a [RasterRow],
}
