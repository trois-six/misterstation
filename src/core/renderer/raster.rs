//! A frame drawn by a rasterizer outside the CPU (MiSTerStation, not in
//! ES): MiSTer's menu core draws a half-size motion frame from a list of
//! axis-aligned quads (the rasterizer's phase P1, see
//! `docs/research/mister-fpga-rasterizer.md`). The software renderer
//! translates the frame's display list into these quads
//! (`software::raster`); the surface hands them to the core.
//!
//! The quads are the core's command descriptors (its ABI 1.7-draft,
//! `src/app/mister/compositor/raster.rs`) before packing: the pixels each
//! covers, its texture (resident in the core's memory), its 16.16 texel
//! steppers, its tint and its blend.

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
}

/// A texture's identity in the core's memory: the renderer's texture,
/// the version of its texels, and the level sampled (its size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey {
    pub id: u64,
    pub version: u32,
    pub width: u32,
    pub height: u32,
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
    pub clear: u32,
    pub quads: &'a [RasterQuad],
}
