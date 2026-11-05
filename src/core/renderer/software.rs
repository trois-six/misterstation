//! CPU rasterizer backend, for the DE10-Nano and boards without a GPU.
//!
//! ES repaints the whole screen every frame, which a Cortex-A9 can't afford.
//! Each frame's display list is compared with the previous one: the common
//! prefix and suffix are unchanged, and only the screen area covered by the
//! commands in between is cleared and replayed. A static menu costs nothing; a
//! moving cursor costs the rows it touches. The previous frame's list is the
//! renderer's (handed to [`Backend::render_list`] with the new one): nothing
//! is copied, and the comparison reads both vertex arenas in place.
//!
//! Axis-aligned textured quads (every image, glyph and rectangle ES draws
//! unless rotated) take a fixed-point fast path; anything else goes through a
//! generic affine triangle rasterizer.

use super::effects::{self, ScreenEffectRegion};
use super::{
    Backend, Blend, DisplayList, DrawCmd, ListCmd, MipLevel, Pixels, Primitive, Rect, Swap,
    TextureType, Vertex,
};
use crate::core::math::Vec2;

/// Where finished frames go: a framebuffer device, a window, a test buffer.
pub trait Surface {
    /// `frame` is `width * height` pixels of `0xFFRRGGBB`; only `dirty`
    /// changed since the previous call (unless it's the first).
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect);

    /// The screen effects to fold into the next presents (batocera
    /// themes' `screenshader` elements). Returns true when the surface
    /// applies them itself while copying the frame (the framebuffer's
    /// per-row copy); false lets the backend apply them to a copy of the
    /// dirty area.
    fn set_screen_effects(&mut self, _effects: &[ScreenEffectRegion]) -> bool {
        false
    }

    /// Whether the last [`present`](Self::present) waited for the vertical
    /// blank (a framebuffer with `FBIO_WAITFORVSYNC`); windows don't.
    fn synced(&self) -> bool {
        false
    }
}

pub struct SoftwareBackend {
    width: i32,
    height: i32,
    frame: Vec<u32>,
    surface: Box<dyn Surface>,
    /// Screen effects of the current frame (empty for RetroPie themes).
    effects: Vec<ScreenEffectRegion>,
    /// Area to repaint because the effects changed.
    effects_dirty: Rect,
    /// The surface applies the effects itself.
    surface_fuses: bool,
    /// The frame with the effects applied, for surfaces that don't fuse
    /// them (allocated only while effects are active).
    scratch: Vec<u32>,
    /// What the last [`Backend::render_list`] did.
    last_swap: Swap,
}

impl SoftwareBackend {
    pub fn new(width: i32, height: i32, surface: Box<dyn Surface>) -> Self {
        Self {
            width,
            height,
            frame: vec![0xFF00_0000; (width * height) as usize],
            surface,
            effects: Vec::new(),
            effects_dirty: Rect::default(),
            surface_fuses: false,
            scratch: Vec::new(),
            last_swap: Swap::Unchanged,
        }
    }

    pub fn frame(&self) -> &[u32] {
        &self.frame
    }

    pub fn surface_mut(&mut self) -> &mut dyn Surface {
        self.surface.as_mut()
    }
}

impl Backend for SoftwareBackend {
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        let screen = Rect::new(0, 0, self.width, self.height);
        let mut dirty = if force {
            screen
        } else {
            diff_area(prev, list).intersect(&screen)
        };
        if !self.effects_dirty.is_empty() {
            dirty = dirty.union(&self.effects_dirty.intersect(&screen));
            self.effects_dirty = Rect::default();
        }
        self.last_swap = Swap::Unchanged;
        if !dirty.is_empty() {
            fill(&mut self.frame, self.width, dirty, 0xFF00_0000);
            #[cfg(feature = "perf-stats")]
            let mut drawn = 0u64;
            for (cmd, verts) in list.iter() {
                let clip = cmd.clip.intersect(&dirty);
                if !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty() {
                    #[cfg(feature = "perf-stats")]
                    {
                        let r = cmd.bounds.intersect(&clip);
                        drawn += (r.w as u64) * (r.h as u64);
                    }
                    draw(&mut self.frame, self.width, clip, cmd, verts);
                }
            }
            #[cfg(feature = "perf-stats")]
            {
                let area = (dirty.w as u64) * (dirty.h as u64);
                crate::core::perf_stats::software_frame(area, drawn, area);
            }
            if self.effects.is_empty() || self.surface_fuses {
                self.surface
                    .present(&self.frame, self.width, self.height, dirty);
            } else {
                self.present_with_effects(dirty);
            }
            self.last_swap = if self.surface.synced() {
                Swap::Synced
            } else {
                Swap::Presented
            };
        }
    }

    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        self.render_list(&DisplayList::from_cmds(cmds), &DisplayList::new(), true);
    }

    fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
        if effects == self.effects.as_slice() {
            return;
        }
        // repaint where an effect appears, moves or goes away
        self.effects_dirty = self
            .effects_dirty
            .union(&effects::regions_bounds(&self.effects))
            .union(&effects::regions_bounds(effects));
        self.effects.clear();
        self.effects.extend_from_slice(effects);
        self.surface_fuses = self.surface.set_screen_effects(&self.effects);
        if self.effects.is_empty() || self.surface_fuses {
            self.scratch = Vec::new();
        }
    }

    fn capture_frame(&mut self, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        f(&self.frame, self.width, self.height);
        true
    }

    fn last_swap(&self) -> Swap {
        self.last_swap
    }
}

impl SoftwareBackend {
    /// Presents the frame with the screen effects applied to a copy of the
    /// dirty area (surfaces that can't fold them into their own copy).
    fn present_with_effects(&mut self, dirty: Rect) {
        let n = self.frame.len();
        let mut dirty = dirty;
        if self.scratch.len() != n {
            self.scratch = self.frame.clone();
            dirty = Rect::new(0, 0, self.width, self.height);
        }
        let w = self.width as usize;
        for y in dirty.y..dirty.y + dirty.h {
            let start = y as usize * w + dirty.x as usize;
            let end = start + dirty.w as usize;
            let row = &mut self.scratch[start..end];
            row.copy_from_slice(&self.frame[start..end]);
            effects::apply_row(&self.effects, row, dirty.x, y);
        }
        self.surface
            .present(&self.scratch, self.width, self.height, dirty);
    }
}

/// Rasterizes `list` over a black `width` x `height` buffer (offscreen
/// rendering: text glow baking), returning `0xFFRRGGBB` pixels.
pub fn rasterize(list: &DisplayList, width: i32, height: i32) -> Vec<u32> {
    let mut buf = vec![0xFF00_0000; (width.max(0) * height.max(0)) as usize];
    let screen = Rect::new(0, 0, width, height);
    for (cmd, verts) in list.iter() {
        let clip = cmd.clip.intersect(&screen);
        if !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty() {
            draw(&mut buf, width, clip, cmd, verts);
        }
    }
    buf
}

/// Union of the bounds of every command that differs between two frames:
/// the common prefix and suffix (commands equal as [`DrawCmd`]s: same
/// state, same vertices) are unchanged.
fn diff_area(prev: &DisplayList, cur: &DisplayList) -> Rect {
    let (p, c) = (prev.cmds(), cur.cmds());
    let same = |a: &ListCmd, b: &ListCmd| prev.same_cmd(a, cur, b);
    let prefix = p.iter().zip(c).take_while(|(a, b)| same(a, b)).count();
    let suffix = p[prefix..]
        .iter()
        .rev()
        .zip(c[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    p[prefix..p.len() - suffix]
        .iter()
        .chain(&c[prefix..c.len() - suffix])
        .fold(Rect::default(), |acc, c| acc.union(&c.bounds))
}

fn fill(frame: &mut [u32], stride: i32, r: Rect, color: u32) {
    for y in r.y..r.y + r.h {
        let start = (y * stride + r.x) as usize;
        frame[start..start + r.w as usize].fill(color);
    }
}

fn draw(frame: &mut [u32], stride: i32, clip: Rect, cmd: &ListCmd, v: &[Vertex]) {
    match cmd.kind {
        Primitive::Lines => {
            for pair in v.chunks_exact(2) {
                line(frame, stride, clip, cmd, &pair[0], &pair[1]);
            }
        }
        Primitive::TriangleStrip => {
            let mut i = 0;
            while i + 2 < v.len() {
                if i + 3 < v.len() && is_rect(&v[i..i + 4]) {
                    rect(frame, stride, clip, cmd, &v[i..i + 4]);
                    i += 2;
                } else {
                    triangle(frame, stride, clip, cmd, [&v[i], &v[i + 1], &v[i + 2]]);
                    i += 1;
                }
            }
        }
    }
}

/// ES quad layout: 0 = top-left, 1 = bottom-left, 2 = top-right,
/// 3 = bottom-right, with texture coordinates following the edges.
fn is_rect(q: &[Vertex]) -> bool {
    q[0].pos.x == q[1].pos.x
        && q[2].pos.x == q[3].pos.x
        && q[0].pos.y == q[2].pos.y
        && q[1].pos.y == q[3].pos.y
        && q[0].pos.x != q[2].pos.x
        && q[0].pos.y != q[1].pos.y
        && q[0].tex.x == q[1].tex.x
        && q[2].tex.x == q[3].tex.x
        && q[0].tex.y == q[2].tex.y
        && q[1].tex.y == q[3].tex.y
}

/// Unpacks an ES `0xRRGGBBAA` color to `[r, g, b, a]`.
fn rgba(c: u32) -> [u32; 4] {
    [c >> 24, (c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF]
}

#[inline(always)]
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

enum Texels<'a> {
    Rgba(&'a [u32]),
    Alpha(&'a [u8]),
}

struct Sampler<'a> {
    texels: Texels<'a>,
    w: i32,
    h: i32,
    repeat: bool,
}

impl Sampler<'_> {
    /// Texel at 16.16 fixed-point texel coordinates, as `[r, g, b, a]`.
    #[inline(always)]
    fn fetch(&self, u: i64, v: i64) -> [u32; 4] {
        let (mut x, mut y) = ((u >> 16) as i32, (v >> 16) as i32);
        if self.repeat {
            x = x.rem_euclid(self.w);
            y = y.rem_euclid(self.h);
        } else {
            x = x.clamp(0, self.w - 1);
            y = y.clamp(0, self.h - 1);
        }
        let i = (y * self.w + x) as usize;
        match self.texels {
            Texels::Rgba(p) => {
                let p = p[i];
                [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF, p >> 24]
            }
            Texels::Alpha(p) => [255, 255, 255, u32::from(p[i])],
        }
    }
}

/// Blends source `[r, g, b, a]` onto a `0xFFRRGGBB` destination pixel.
#[inline(always)]
fn blend(dst: &mut u32, s: [u32; 4], src_f: Blend, dst_f: Blend) {
    let d = [(*dst >> 16) & 0xFF, (*dst >> 8) & 0xFF, *dst & 0xFF];
    let out = if (src_f, dst_f) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) {
        match s[3] {
            0 => return,
            255 => [s[0], s[1], s[2]],
            a => {
                let ia = 255 - a;
                [
                    mul255(s[0], a) + mul255(d[0], ia),
                    mul255(s[1], a) + mul255(d[1], ia),
                    mul255(s[2], a) + mul255(d[2], ia),
                ]
            }
        }
    } else {
        let factor = |f: Blend, c: usize| -> u32 {
            match f {
                Blend::Zero => 0,
                Blend::One => 255,
                Blend::SrcColor => s[c],
                Blend::OneMinusSrcColor => 255 - s[c],
                Blend::SrcAlpha => s[3],
                Blend::OneMinusSrcAlpha => 255 - s[3],
                Blend::DstColor => d[c],
                Blend::OneMinusDstColor => 255 - d[c],
                // The framebuffer has no alpha channel, it reads as 1.
                Blend::DstAlpha => 255,
                Blend::OneMinusDstAlpha => 0,
            }
        };
        let mut o = [0u32; 3];
        for (c, out) in o.iter_mut().enumerate() {
            *out = (mul255(s[c], factor(src_f, c)) + mul255(d[c], factor(dst_f, c))).min(255);
        }
        o
    };
    *dst = 0xFF00_0000 | out[0] << 16 | out[1] << 8 | out[2];
}

#[inline(always)]
fn modulate(t: [u32; 4], c: [u32; 4]) -> [u32; 4] {
    [
        mul255(t[0], c[0]),
        mul255(t[1], c[1]),
        mul255(t[2], c[2]),
        mul255(t[3], c[3]),
    ]
}

fn lerp_col(a: [u32; 4], b: [u32; 4], t: f32) -> [u32; 4] {
    let t = (t.clamp(0.0, 1.0) * 256.0) as u32;
    let mix = |x: u32, y: u32| (x * (256 - t) + y * t) >> 8;
    [
        mix(a[0], b[0]),
        mix(a[1], b[1]),
        mix(a[2], b[2]),
        mix(a[3], b[3]),
    ]
}

/// Pixels `[start, end)` whose centers lie between edges `a` and `b`.
fn span(a: f32, b: f32, lo: i32, hi: i32) -> (i32, i32) {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    (
        ((a - 0.5).ceil() as i32).max(lo),
        ((b - 0.5).ceil() as i32).min(hi),
    )
}

/// Runs `f` with a sampler for the command's texture, picking a mip level
/// matching `texels_per_pixel`. `None` means untextured (white).
fn with_sampler<R>(
    cmd: &ListCmd,
    texels_per_pixel: f32,
    f: impl FnOnce(Option<&Sampler<'_>>) -> R,
) -> R {
    let Some(tex) = &cmd.texture else {
        return f(None);
    };
    let mip: Option<std::rc::Rc<MipLevel>> = tex.mip_for(texels_per_pixel);
    if let Some(level) = &mip {
        let s = Sampler {
            texels: Texels::Rgba(&level.pixels),
            w: level.width as i32,
            h: level.height as i32,
            repeat: tex.repeat(),
        };
        return f(Some(&s));
    }
    let pixels = tex.pixels();
    let texels = match &*pixels {
        Pixels::Rgba(p) => Texels::Rgba(p),
        Pixels::Alpha(p) => Texels::Alpha(p),
    };
    debug_assert_eq!(
        matches!(texels, Texels::Alpha(_)),
        tex.kind() == TextureType::Alpha
    );
    let s = Sampler {
        texels,
        w: tex.width() as i32,
        h: tex.height() as i32,
        repeat: tex.repeat(),
    };
    f(Some(&s))
}

fn rect(frame: &mut [u32], stride: i32, clip: Rect, cmd: &ListCmd, q: &[Vertex]) {
    let (x0, x1) = (q[0].pos.x, q[2].pos.x);
    let (y0, y1) = (q[0].pos.y, q[1].pos.y);
    let (px0, px1) = span(x0, x1, clip.x, clip.x + clip.w);
    let (py0, py1) = span(y0, y1, clip.y, clip.y + clip.h);
    if px0 >= px1 || py0 >= py1 {
        return;
    }
    let colors = [
        rgba(q[0].col),
        rgba(q[1].col),
        rgba(q[2].col),
        rgba(q[3].col),
    ];
    let flat = q.iter().all(|v| v.col == q[0].col);
    let (tw, th) = cmd
        .texture
        .as_ref()
        .map_or((1.0, 1.0), |t| (t.width() as f32, t.height() as f32));
    let du_dx = (q[2].tex.x - q[0].tex.x) / (x1 - x0);
    let dv_dy = (q[1].tex.y - q[0].tex.y) / (y1 - y0);
    let footprint = (du_dx * tw).abs().max((dv_dy * th).abs());
    with_sampler(cmd, footprint, |sampler| {
        let (sw, sh) = sampler.map_or((1.0, 1.0), |s| (s.w as f32, s.h as f32));
        let fx = 65536.0 * sw;
        let fy = 65536.0 * sh;
        let u_start = ((q[0].tex.x + (px0 as f32 + 0.5 - x0) * du_dx) * fx) as i64;
        let u_step = (du_dx * fx) as i64;
        for py in py0..py1 {
            let ty = (py as f32 + 0.5 - y0) / (y1 - y0);
            let v = ((q[0].tex.y + (py as f32 + 0.5 - y0) * dv_dy) * fy) as i64;
            let row = &mut frame[(py * stride) as usize..((py + 1) * stride) as usize];
            let (left, right) = (
                lerp_col(colors[0], colors[1], ty),
                lerp_col(colors[2], colors[3], ty),
            );
            let mut u = u_start;
            for px in px0..px1 {
                let c = if flat {
                    colors[0]
                } else {
                    lerp_col(left, right, (px as f32 + 0.5 - x0) / (x1 - x0))
                };
                let s = match sampler {
                    Some(sm) => modulate(sm.fetch(u, v), c),
                    None => c,
                };
                blend(&mut row[px as usize], s, cmd.src, cmd.dst);
                u += u_step;
            }
        }
    });
}

fn triangle(frame: &mut [u32], stride: i32, clip: Rect, cmd: &ListCmd, t: [&Vertex; 3]) {
    let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-6 {
        return;
    }
    let (x0, x1) = span(
        a.x.min(b.x).min(c.x),
        a.x.max(b.x).max(c.x),
        clip.x,
        clip.x + clip.w,
    );
    let (y0, y1) = span(
        a.y.min(b.y).min(c.y),
        a.y.max(b.y).max(c.y),
        clip.y,
        clip.y + clip.h,
    );
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let cols = [rgba(t[0].col), rgba(t[1].col), rgba(t[2].col)];
    let (tw, th) = cmd
        .texture
        .as_ref()
        .map_or((1.0, 1.0), |t| (t.width() as f32, t.height() as f32));
    // Texel footprint: texture-space length of a screen pixel along an edge.
    let edge = |p: Vec2, q: Vec2| (q - p).x.abs().max((q - p).y.abs()).max(1.0);
    let du = ((t[1].tex.x - t[0].tex.x) * tw).abs() / edge(a, b);
    let dv = ((t[2].tex.y - t[0].tex.y) * th).abs() / edge(a, c);
    with_sampler(cmd, du.max(dv), |sampler| {
        let (sw, sh) = sampler.map_or((1.0, 1.0), |s| (s.w as f32, s.h as f32));
        let inv = 1.0 / area;
        // Top-left fill rule so adjacent triangles don't overlap.
        let owns = |p: Vec2, q: Vec2| {
            let e = q - p;
            if area > 0.0 {
                e.y < 0.0 || (e.y == 0.0 && e.x > 0.0)
            } else {
                e.y > 0.0 || (e.y == 0.0 && e.x < 0.0)
            }
        };
        let owned = [owns(b, c), owns(c, a), owns(a, b)];
        let inside = |w: f32, own: bool| if own { w >= 0.0 } else { w > 0.0 };
        for py in y0..y1 {
            let y = py as f32 + 0.5;
            let row = &mut frame[(py * stride) as usize..((py + 1) * stride) as usize];
            for px in x0..x1 {
                let x = px as f32 + 0.5;
                let w0 = ((c.x - b.x) * (y - b.y) - (c.y - b.y) * (x - b.x)) * inv;
                let w1 = ((a.x - c.x) * (y - c.y) - (a.y - c.y) * (x - c.x)) * inv;
                let w2 = 1.0 - w0 - w1;
                if !(inside(w0, owned[0]) && inside(w1, owned[1]) && inside(w2, owned[2])) {
                    continue;
                }
                let mut col = [0u32; 4];
                for (ch, out) in col.iter_mut().enumerate() {
                    *out = (cols[0][ch] as f32 * w0
                        + cols[1][ch] as f32 * w1
                        + cols[2][ch] as f32 * w2)
                        .clamp(0.0, 255.0) as u32;
                }
                let s = match sampler {
                    Some(sm) => {
                        let u = t[0].tex.x * w0 + t[1].tex.x * w1 + t[2].tex.x * w2;
                        let v = t[0].tex.y * w0 + t[1].tex.y * w1 + t[2].tex.y * w2;
                        modulate(
                            sm.fetch((u * sw * 65536.0) as i64, (v * sh * 65536.0) as i64),
                            col,
                        )
                    }
                    None => col,
                };
                blend(&mut row[px as usize], s, cmd.src, cmd.dst);
            }
        }
    });
}

fn line(frame: &mut [u32], stride: i32, clip: Rect, cmd: &ListCmd, a: &Vertex, b: &Vertex) {
    let (mut x, mut y) = (a.pos.x as i32, a.pos.y as i32);
    let (x1, y1) = (b.pos.x as i32, b.pos.y as i32);
    let dx = (x1 - x).abs();
    let dy = -(y1 - y).abs();
    let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    let c = rgba(a.col);
    loop {
        if x >= clip.x && x < clip.x + clip.w && y >= clip.y && y < clip.y + clip.h {
            blend(&mut frame[(y * stride + x) as usize], c, cmd.src, cmd.dst);
        }
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::super::{self as renderer, Geometry, Texture};
    use super::*;
    use crate::core::math::Vec2i;

    /// Surface keeping a copy of the frame and the dirty rectangles.
    #[derive(Default, Clone)]
    struct Probe {
        frame: Rc<RefCell<Vec<u32>>>,
        dirty: Rc<RefCell<Vec<Rect>>>,
        width: i32,
        /// Presents as if after a wait for the vertical blank.
        synced: bool,
    }

    impl Surface for Probe {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, dirty: Rect) {
            *self.frame.borrow_mut() = frame.to_vec();
            self.dirty.borrow_mut().push(dirty);
        }

        fn synced(&self) -> bool {
            self.synced
        }
    }

    impl Probe {
        fn px(&self, x: i32, y: i32) -> u32 {
            self.frame.borrow()[(y * self.width + x) as usize] & 0x00FF_FFFF
        }
    }

    fn setup(w: i32, h: i32) -> Probe {
        let probe = Probe {
            width: w,
            ..Probe::default()
        };
        let geometry = Geometry {
            window_width: w,
            window_height: h,
            screen_width: w,
            screen_height: h,
            ..Geometry::default()
        };
        renderer::init(
            geometry,
            Box::new(SoftwareBackend::new(w, h, Box::new(probe.clone()))),
        );
        probe
    }

    fn fill(x: f32, y: f32, w: f32, h: f32, c: u32) {
        renderer::draw_rect(x, y, w, h, c, c);
    }

    #[test]
    fn opaque_rect_fills_exact_pixels() {
        let p = setup(8, 8);
        fill(2.0, 2.0, 3.0, 2.0, 0xFF0000FF);
        renderer::swap_buffers();
        assert_eq!(p.px(2, 2), 0xFF0000);
        assert_eq!(p.px(4, 3), 0xFF0000);
        assert_eq!(p.px(5, 3), 0);
        assert_eq!(p.px(2, 4), 0);
    }

    #[test]
    fn half_alpha_blends_over_black() {
        let p = setup(4, 4);
        fill(0.0, 0.0, 4.0, 4.0, 0xFFFFFF80);
        renderer::swap_buffers();
        assert_eq!(p.px(1, 1), 0x808080);
    }

    #[test]
    fn clip_rect_limits_drawing() {
        let p = setup(8, 8);
        renderer::push_clip_rect(Vec2i::new(0, 0), Vec2i::new(4, 8));
        fill(0.0, 0.0, 8.0, 8.0, 0x00FF00FF);
        renderer::pop_clip_rect();
        renderer::swap_buffers();
        assert_eq!(p.px(3, 0), 0x00FF00);
        assert_eq!(p.px(4, 0), 0);
    }

    #[test]
    fn unchanged_frame_is_not_presented() {
        let p = setup(8, 8);
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Presented);
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        // nothing presented, nothing waited: the main loop paces itself
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
        assert_eq!(p.dirty.borrow().len(), 1);
        fill(1.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Presented);
        let dirty = *p.dirty.borrow().last().unwrap();
        assert!(dirty.x <= 0 && dirty.x + dirty.w >= 3 && dirty.w < 8);
        assert_eq!(p.px(0, 0), 0);
        assert_eq!(p.px(2, 0), 0xFFFFFF);
    }

    #[test]
    fn swap_reports_a_present_after_the_vertical_blank() {
        let probe = Probe {
            width: 4,
            synced: true,
            ..Probe::default()
        };
        renderer::init(
            Geometry {
                window_width: 4,
                window_height: 4,
                screen_width: 4,
                screen_height: 4,
                ..Geometry::default()
            },
            Box::new(SoftwareBackend::new(4, 4, Box::new(probe.clone()))),
        );
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Synced);
        // an unchanged frame does not reach the surface, so it waits for
        // nothing
        fill(0.0, 0.0, 2.0, 2.0, 0xFFFFFFFF);
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
        assert_eq!(probe.dirty.borrow().len(), 1);
        drop(renderer::deinit());
        // no backend: nothing shown
        assert_eq!(renderer::swap_buffers(), Swap::Unchanged);
    }

    #[test]
    fn textured_quad_samples_nearest() {
        let p = setup(4, 4);
        let tex = Texture::new(
            TextureType::Rgba,
            false,
            false,
            2,
            1,
            Some(&[255, 0, 0, 255, 0, 0, 255, 255]),
        );
        renderer::bind_texture(Some(&tex));
        let v = [
            Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(0.0, 4.0), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 0.0), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 4.0), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        assert_eq!(p.px(0, 0), 0xFF0000);
        assert_eq!(p.px(1, 3), 0xFF0000);
        assert_eq!(p.px(2, 0), 0x0000FF);
        assert_eq!(p.px(3, 3), 0x0000FF);
    }

    #[test]
    fn rotated_quad_uses_triangle_path() {
        let p = setup(8, 8);
        let v = [
            Vertex::new(Vec2::new(4.0, 0.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(0.0, 4.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(8.0, 4.0), Vec2::ZERO, 0xFFFFFFFF),
            Vertex::new(Vec2::new(4.0, 8.0), Vec2::ZERO, 0xFFFFFFFF),
        ];
        renderer::draw_triangle_strips(&v);
        renderer::swap_buffers();
        assert_eq!(p.px(4, 4), 0xFFFFFF);
        assert_eq!(p.px(0, 0), 0);
        assert_eq!(p.px(7, 7), 0);
    }

    /// The diff before the display list had a vertex arena: over owned
    /// commands, compared with `DrawCmd`'s `==`.
    fn diff_area_owned(prev: &[DrawCmd], cur: &[DrawCmd]) -> Rect {
        let prefix = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
        let suffix = prev[prefix..]
            .iter()
            .rev()
            .zip(cur[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        prev[prefix..prev.len() - suffix]
            .iter()
            .chain(&cur[prefix..cur.len() - suffix])
            .fold(Rect::default(), |acc, c| acc.union(&c.bounds))
    }

    #[test]
    fn diff_area_matches_the_owned_command_diff() {
        let tex = Texture::new(TextureType::Alpha, false, false, 2, 2, None);
        let cmd = |i: usize, x: f32, textured: bool| {
            let y = i as f32 * 3.0;
            let v = |px: f32, py: f32| Vertex::new(Vec2::new(px, py), Vec2::ZERO, 0xFFFF_FFFF);
            DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: vec![
                    v(x, y),
                    v(x, y + 2.0),
                    v(x + 2.0 + i as f32, y),
                    v(x + 2.0 + i as f32, y + 2.0),
                ],
                texture: textured.then(|| tex.clone()),
                tex_version: 0,
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: Rect::new(0, 0, 64, 64),
                bounds: Rect::new(x as i32 - 1, y as i32 - 1, 5 + i as i32, 4),
            }
        };
        let base: Vec<DrawCmd> = (0..8).map(|i| cmd(i, 1.0, i % 3 == 0)).collect();
        let mut frames = vec![base.clone(), Vec::new(), base[..1].to_vec()];
        for i in 0..base.len() {
            let mut moved = base.clone();
            moved[i] = cmd(i, 2.0, i % 3 == 0);
            frames.push(moved);
            let mut retextured = base.clone();
            retextured[i].texture = None;
            frames.push(retextured);
            let mut removed = base.clone();
            removed.remove(i);
            frames.push(removed);
            let mut inserted = base.clone();
            inserted.insert(i, cmd(9, 0.0, false));
            frames.push(inserted);
            let mut swapped = base.clone();
            swapped.swap(i, (i + 3) % base.len());
            frames.push(swapped);
        }
        for p in &frames {
            for c in &frames {
                assert_eq!(
                    diff_area(&DisplayList::from_cmds(p), &DisplayList::from_cmds(c)),
                    diff_area_owned(p, c)
                );
            }
        }
    }

    #[test]
    fn invert_blend_like_component_list_selector() {
        let p = setup(2, 1);
        fill(0.0, 0.0, 2.0, 1.0, 0x204060FF);
        renderer::draw_rect_ex(
            0.0,
            0.0,
            2.0,
            1.0,
            0xFFFFFFFF,
            0xFFFFFFFF,
            false,
            Blend::OneMinusDstColor,
            Blend::Zero,
        );
        renderer::swap_buffers();
        assert_eq!(p.px(0, 0), 0xDFBF9F);
    }
}
