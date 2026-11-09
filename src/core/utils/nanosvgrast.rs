//! Port of nanosvg's rasterizer (`external/nanosvg/nanosvgrast.h`, as
//! vendored by ES at `d9efd746`), which rasterizes ES's SVG textures
//! (`TextureData::initSVGFromMemory`). Not an ES file: SVG images must be
//! pixel identical to ES's, so every function is ported in nanosvg's order
//! with its comments, the same float operations in the same order, the
//! same fixed-point scanline coverage, the same edge sort (glibc's stable
//! merge sort of `qsort`) and the same blending. The parser is
//! [`nanosvg`](super::nanosvg).
//!
//! Altered source version: the C code was translated to Rust (the active
//! edge list lives in an index arena instead of memory pages); the
//! original notice follows, the zlib license is in `LICENSES/nanosvg.txt`.
//!
//! ```text
//! Copyright (c) 2013-14 Mikko Mononen memon@inside.org
//!
//! This software is provided 'as-is', without any express or implied
//! warranty.  In no event will the authors be held liable for any damages
//! arising from the use of this software.
//!
//! Permission is granted to anyone to use this software for any purpose,
//! including commercial applications, and to alter it and redistribute it
//! freely, subject to the following restrictions:
//!
//! 1. The origin of this software must not be misrepresented; you must not
//! claim that you wrote the original software. If you use this software
//! in a product, an acknowledgment in the product documentation would be
//! appreciated but is not required.
//! 2. Altered source versions must be plainly marked as such, and must not be
//! misrepresented as being the original software.
//! 3. This notice may not be removed or altered from any source distribution.
//!
//! The polygon rasterization is heavily based on stb_truetype rasterizer
//! by Sean Barrett - http://nothings.org/
//! ```
//!
//! Example usage (`nsvgCreateRasterizer`, `nsvgRasterize`):
//!
//! ```
//! use misterstation::core::utils::{nanosvg, nanosvgrast};
//! let image = nanosvg::parse(b"<svg width='4' height='4'><rect width='2' height='4'/></svg>", "px", 96.0);
//! let (w, h) = (4, 4);
//! let mut img = vec![0u8; w * h * 4];
//! nanosvgrast::Rasterizer::new().rasterize(&image, 0.0, 0.0, 1.0, &mut img, w, h, w * 4);
//! assert_eq!(&img[..4], &[0, 0, 0, 255]);
//! ```
//!
//! # C behaviors reproduced
//!
//! * `nsvg__roundf` adds `0.5` in double precision before `floorf` /
//!   `ceilf` (the C literal is a double).
//! * Integer additions wrap (x86 behavior of C's signed overflow) and
//!   coverage bytes wrap (`(unsigned char)` casts); out-of-range float to
//!   integer conversions saturate (ES's behavior on ARM, undefined in C).
//!
//! # ES bugs fixed (undefined behavior in nanosvg)
//!
//! * `nsvg__flattenShapeStroke`: the last piece of a dashed stroke was
//!   expanded without `nsvg__prepareStroke`, from the directions and
//!   extrusions left in the point buffer by earlier pieces or shapes
//!   (uninitialized memory the first time); it is prepared like the other
//!   pieces.
//! * A NaN gradient coordinate indexed the color table with
//!   `(int)NaN` (out of bounds on x86); it reads its first color.

use super::nanosvg::{
    Image, NSVG_CAP_BUTT, NSVG_CAP_ROUND, NSVG_CAP_SQUARE, NSVG_FILLRULE_EVENODD,
    NSVG_FILLRULE_NONZERO, NSVG_FLAGS_VISIBLE, NSVG_JOIN_BEVEL, NSVG_JOIN_ROUND, NSVG_PAINT_COLOR,
    NSVG_PAINT_LINEAR_GRADIENT, NSVG_PAINT_NONE, NSVG_PAINT_RADIAL_GRADIENT, NSVG_PI, Paint, Shape,
};

const NSVG_SUBSAMPLES: i32 = 5;
const NSVG_FIXSHIFT: i32 = 10;
const NSVG_FIX: i32 = 1 << NSVG_FIXSHIFT;
const NSVG_FIXMASK: i32 = NSVG_FIX - 1;

/// `NSVGedge`.
#[derive(Debug, Clone, Copy, Default)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dir: i32,
}

/// `NSVGpoint`.
#[derive(Debug, Clone, Copy, Default)]
struct Point {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    len: f32,
    dmx: f32,
    dmy: f32,
    flags: u8,
}

/// The end of the active edge list.
const NIL: u32 = u32::MAX;
/// The arena slot holding the head of the active edge list (`active`).
const HEAD: u32 = 0;

/// `NSVGactiveEdge`, linked by arena index.
#[derive(Debug, Clone, Copy)]
struct ActiveEdge {
    x: i32,
    dx: i32,
    ey: f32,
    dir: i32,
    next: u32,
}

/// `NSVGcachedPaint`.
struct CachedPaint {
    kind: i8,
    spread: i8,
    xform: [f32; 6],
    colors: [u32; 256],
}

/// `NSVGrasterizer` (`nsvgCreateRasterizer` / `nsvgDeleteRasterizer` are
/// [`Rasterizer::new`] and dropping it). Its buffers are kept between
/// shapes (and images) like nanosvg's.
pub struct Rasterizer {
    tess_tol: f32,
    dist_tol: f32,

    /// `edges` (`nedges` is its length).
    edges: Vec<Edge>,
    /// The merge buffer of the edge sort (glibc's `qsort` temporary).
    edges_tmp: Vec<Edge>,

    /// `points` (`npoints` is its length).
    points: Vec<Point>,
    /// `points2`.
    points2: Vec<Point>,

    /// The active edges (`freelist`, `pages`, `curpage`): slot [`HEAD`]
    /// holds the head of the list in its `next`.
    active: Vec<ActiveEdge>,
    freelist: u32,

    scanline: Vec<u8>,

    width: i32,
    height: i32,
    stride: usize,
}

impl Default for Rasterizer {
    fn default() -> Self {
        Self::new()
    }
}

/// `nsvg__ptEquals`.
fn pt_equals(x1: f32, y1: f32, x2: f32, y2: f32, tol: f32) -> bool {
    let dx = x2 - x1;
    let dy = y2 - y1;
    dx * dx + dy * dy < tol * tol
}

/// The most edges one shape's fill or stroke gets (24 MiB).
///
/// ES bug fixed: nanosvg adds edges without limit, so a stroke with a
/// huge width (round joins and caps) or tiny dashes on a long path made
/// billions of edges (out of memory, or a hang). Past this count the
/// shape's other edges are dropped (it draws incomplete); real images
/// have a few thousand.
pub const MAX_EDGES: usize = 1 << 20;

/// The most segments of a round join or cap (half a circle): a stroke
/// half-width of 200,000 pixels.
const MAX_CURVE_DIVS: i32 = 1024;

/// `nsvg__addEdge`.
fn add_edge(edges: &mut Vec<Edge>, x0: f32, y0: f32, x1: f32, y1: f32) {
    // Skip horizontal edges
    if y0 == y1 {
        return;
    }
    // ES bug fixed: see MAX_EDGES
    if edges.len() >= MAX_EDGES {
        return;
    }

    let e = if y0 < y1 {
        Edge {
            x0,
            y0,
            x1,
            y1,
            dir: 1,
        }
    } else {
        Edge {
            x0: x1,
            y0: y1,
            x1: x0,
            y1: y0,
            dir: -1,
        }
    };
    edges.push(e);
}

/// `nsvg__normalize`.
fn normalize(x: &mut f32, y: &mut f32) -> f32 {
    let d = ((*x) * (*x) + (*y) * (*y)).sqrt();
    if d > 1e-6 {
        let id = 1.0 / d;
        *x *= id;
        *y *= id;
    }
    d
}

fn absf(x: f32) -> f32 {
    if x < 0.0 { -x } else { x }
}

/// `nsvg__roundf`: `x + 0.5` is a double, rounded to float by `floorf`'s
/// parameter.
fn roundf(x: f32) -> f32 {
    if x >= 0.0 {
        ((f64::from(x) + 0.5) as f32).floor()
    } else {
        ((f64::from(x) - 0.5) as f32).ceil()
    }
}

const NSVG_PT_CORNER: u8 = 0x01;
const NSVG_PT_BEVEL: u8 = 0x02;
const NSVG_PT_LEFT: u8 = 0x04;

fn init_closed(left: &mut Point, right: &mut Point, p0: &Point, p1: &Point, line_width: f32) {
    let w = line_width * 0.5;
    let mut dx = p1.x - p0.x;
    let mut dy = p1.y - p0.y;
    let len = normalize(&mut dx, &mut dy);
    let px = p0.x + dx * len * 0.5;
    let py = p0.y + dy * len * 0.5;
    let dlx = dy;
    let dly = -dx;
    let lx = px - dlx * w;
    let ly = py - dly * w;
    let rx = px + dlx * w;
    let ry = py + dly * w;
    left.x = lx;
    left.y = ly;
    right.x = rx;
    right.y = ry;
}

/// The extrusion of a cap or join: the edges it adds go to `edges`.
struct Ends<'a> {
    edges: &'a mut Vec<Edge>,
    left: Point,
    right: Point,
}

#[allow(clippy::too_many_arguments)]
fn butt_cap(
    edges: &mut Vec<Edge>,
    left: &mut Point,
    right: &mut Point,
    p: &Point,
    dx: f32,
    dy: f32,
    line_width: f32,
    connect: bool,
) {
    let w = line_width * 0.5;
    let px = p.x;
    let py = p.y;
    let dlx = dy;
    let dly = -dx;
    let lx = px - dlx * w;
    let ly = py - dly * w;
    let rx = px + dlx * w;
    let ry = py + dly * w;

    add_edge(edges, lx, ly, rx, ry);

    if connect {
        add_edge(edges, left.x, left.y, lx, ly);
        add_edge(edges, rx, ry, right.x, right.y);
    }
    left.x = lx;
    left.y = ly;
    right.x = rx;
    right.y = ry;
}

#[allow(clippy::too_many_arguments)]
fn square_cap(
    edges: &mut Vec<Edge>,
    left: &mut Point,
    right: &mut Point,
    p: &Point,
    dx: f32,
    dy: f32,
    line_width: f32,
    connect: bool,
) {
    let w = line_width * 0.5;
    let px = p.x - dx * w;
    let py = p.y - dy * w;
    let dlx = dy;
    let dly = -dx;
    let lx = px - dlx * w;
    let ly = py - dly * w;
    let rx = px + dlx * w;
    let ry = py + dly * w;

    add_edge(edges, lx, ly, rx, ry);

    if connect {
        add_edge(edges, left.x, left.y, lx, ly);
        add_edge(edges, rx, ry, right.x, right.y);
    }
    left.x = lx;
    left.y = ly;
    right.x = rx;
    right.y = ry;
}

#[allow(clippy::too_many_arguments)]
fn round_cap(
    edges: &mut Vec<Edge>,
    left: &mut Point,
    right: &mut Point,
    p: &Point,
    dx: f32,
    dy: f32,
    line_width: f32,
    ncap: i32,
    connect: bool,
) {
    let w = line_width * 0.5;
    let px = p.x;
    let py = p.y;
    let dlx = dy;
    let dly = -dx;
    let (mut lx, mut ly, mut rx, mut ry, mut prevx, mut prevy) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);

    for i in 0..ncap {
        let a = i as f32 / (ncap - 1) as f32 * NSVG_PI;
        let ax = a.cos() * w;
        let ay = a.sin() * w;
        let x = px - dlx * ax - dx * ay;
        let y = py - dly * ax - dy * ay;

        if i > 0 {
            add_edge(edges, prevx, prevy, x, y);
        }

        prevx = x;
        prevy = y;

        if i == 0 {
            lx = x;
            ly = y;
        } else if i == ncap - 1 {
            rx = x;
            ry = y;
        }
    }

    if connect {
        add_edge(edges, left.x, left.y, lx, ly);
        add_edge(edges, rx, ry, right.x, right.y);
    }

    left.x = lx;
    left.y = ly;
    right.x = rx;
    right.y = ry;
}

fn bevel_join(ends: &mut Ends<'_>, p0: &Point, p1: &Point, line_width: f32) {
    let w = line_width * 0.5;
    let dlx0 = p0.dy;
    let dly0 = -p0.dx;
    let dlx1 = p1.dy;
    let dly1 = -p1.dx;
    let lx0 = p1.x - (dlx0 * w);
    let ly0 = p1.y - (dly0 * w);
    let rx0 = p1.x + (dlx0 * w);
    let ry0 = p1.y + (dly0 * w);
    let lx1 = p1.x - (dlx1 * w);
    let ly1 = p1.y - (dly1 * w);
    let rx1 = p1.x + (dlx1 * w);
    let ry1 = p1.y + (dly1 * w);

    add_edge(ends.edges, lx0, ly0, ends.left.x, ends.left.y);
    add_edge(ends.edges, lx1, ly1, lx0, ly0);

    add_edge(ends.edges, ends.right.x, ends.right.y, rx0, ry0);
    add_edge(ends.edges, rx0, ry0, rx1, ry1);

    ends.left.x = lx1;
    ends.left.y = ly1;
    ends.right.x = rx1;
    ends.right.y = ry1;
}

fn miter_join(ends: &mut Ends<'_>, p0: &Point, p1: &Point, line_width: f32) {
    let w = line_width * 0.5;
    let dlx0 = p0.dy;
    let dly0 = -p0.dx;
    let dlx1 = p1.dy;
    let dly1 = -p1.dx;
    let (lx1, ly1, rx1, ry1);

    if p1.flags & NSVG_PT_LEFT != 0 {
        lx1 = p1.x - p1.dmx * w;
        ly1 = p1.y - p1.dmy * w;
        add_edge(ends.edges, lx1, ly1, ends.left.x, ends.left.y);

        let rx0 = p1.x + (dlx0 * w);
        let ry0 = p1.y + (dly0 * w);
        rx1 = p1.x + (dlx1 * w);
        ry1 = p1.y + (dly1 * w);
        add_edge(ends.edges, ends.right.x, ends.right.y, rx0, ry0);
        add_edge(ends.edges, rx0, ry0, rx1, ry1);
    } else {
        let lx0 = p1.x - (dlx0 * w);
        let ly0 = p1.y - (dly0 * w);
        lx1 = p1.x - (dlx1 * w);
        ly1 = p1.y - (dly1 * w);
        add_edge(ends.edges, lx0, ly0, ends.left.x, ends.left.y);
        add_edge(ends.edges, lx1, ly1, lx0, ly0);

        rx1 = p1.x + p1.dmx * w;
        ry1 = p1.y + p1.dmy * w;
        add_edge(ends.edges, ends.right.x, ends.right.y, rx1, ry1);
    }

    ends.left.x = lx1;
    ends.left.y = ly1;
    ends.right.x = rx1;
    ends.right.y = ry1;
}

fn round_join(ends: &mut Ends<'_>, p0: &Point, p1: &Point, line_width: f32, ncap: i32) {
    let w = line_width * 0.5;
    let dlx0 = p0.dy;
    let dly0 = -p0.dx;
    let dlx1 = p1.dy;
    let dly1 = -p1.dx;
    let a0 = dly0.atan2(dlx0);
    let a1 = dly1.atan2(dlx1);
    let mut da = a1 - a0;

    if da < NSVG_PI {
        da += NSVG_PI * 2.0;
    }
    if da > NSVG_PI {
        da -= NSVG_PI * 2.0;
    }

    let mut n = ((absf(da) / NSVG_PI) * ncap as f32).ceil() as i32;
    if n < 2 {
        n = 2;
    }
    if n > ncap {
        n = ncap;
    }

    let mut lx = ends.left.x;
    let mut ly = ends.left.y;
    let mut rx = ends.right.x;
    let mut ry = ends.right.y;

    for i in 0..n {
        let u = i as f32 / (n - 1) as f32;
        let a = a0 + u * da;
        let ax = a.cos() * w;
        let ay = a.sin() * w;
        let lx1 = p1.x - ax;
        let ly1 = p1.y - ay;
        let rx1 = p1.x + ax;
        let ry1 = p1.y + ay;

        add_edge(ends.edges, lx1, ly1, lx, ly);
        add_edge(ends.edges, rx, ry, rx1, ry1);

        lx = lx1;
        ly = ly1;
        rx = rx1;
        ry = ry1;
    }

    ends.left.x = lx;
    ends.left.y = ly;
    ends.right.x = rx;
    ends.right.y = ry;
}

fn straight_join(ends: &mut Ends<'_>, p1: &Point, line_width: f32) {
    let w = line_width * 0.5;
    let lx = p1.x - (p1.dmx * w);
    let ly = p1.y - (p1.dmy * w);
    let rx = p1.x + (p1.dmx * w);
    let ry = p1.y + (p1.dmy * w);

    add_edge(ends.edges, lx, ly, ends.left.x, ends.left.y);
    add_edge(ends.edges, ends.right.x, ends.right.y, rx, ry);

    ends.left.x = lx;
    ends.left.y = ly;
    ends.right.x = rx;
    ends.right.y = ry;
}

fn curve_divs(r: f32, arc: f32, tol: f32) -> i32 {
    let da = (r / (r + tol)).acos() * 2.0;
    let mut divs = (arc / da).ceil() as i32;
    if divs < 2 {
        divs = 2;
    }
    // ES bug fixed: with r >= about 1e7, `da` is 0 and `(int)INFINITY` is
    // undefined (INT_MAX on ARM): billions of segments per join
    divs.min(MAX_CURVE_DIVS)
}

/// `nsvg__expandStroke(r, points, npoints, ...)`: the edges go to `edges`.
#[allow(clippy::too_many_arguments)]
fn expand_stroke(
    edges: &mut Vec<Edge>,
    tess_tol: f32,
    points: &[Point],
    closed: bool,
    line_join: i8,
    line_cap: i8,
    line_width: f32,
) {
    let npoints = points.len();
    let ncap = curve_divs(line_width * 0.5, NSVG_PI, tess_tol); // Calculate divisions per half circle.
    let mut ends = Ends {
        edges,
        left: Point::default(),
        right: Point::default(),
    };
    let mut first_left = Point::default();
    let mut first_right = Point::default();
    let (mut p0, mut p1, s, e);

    // Build stroke edges
    if closed {
        // Looping
        p0 = npoints - 1;
        p1 = 0;
        s = 0;
        e = npoints;
    } else {
        // Add cap
        p0 = 0;
        p1 = 1;
        s = 1;
        e = npoints - 1;
    }

    if closed {
        init_closed(
            &mut ends.left,
            &mut ends.right,
            &points[p0],
            &points[p1],
            line_width,
        );
        first_left = ends.left;
        first_right = ends.right;
    } else {
        // Add cap
        let mut dx = points[p1].x - points[p0].x;
        let mut dy = points[p1].y - points[p0].y;
        normalize(&mut dx, &mut dy);
        let (left, right) = (&mut ends.left, &mut ends.right);
        if line_cap == NSVG_CAP_BUTT {
            butt_cap(
                ends.edges,
                left,
                right,
                &points[p0],
                dx,
                dy,
                line_width,
                false,
            );
        } else if line_cap == NSVG_CAP_SQUARE {
            square_cap(
                ends.edges,
                left,
                right,
                &points[p0],
                dx,
                dy,
                line_width,
                false,
            );
        } else if line_cap == NSVG_CAP_ROUND {
            round_cap(
                ends.edges,
                left,
                right,
                &points[p0],
                dx,
                dy,
                line_width,
                ncap,
                false,
            );
        }
    }

    for _ in s..e {
        let (pt0, pt1) = (&points[p0], &points[p1]);
        if pt1.flags & NSVG_PT_CORNER != 0 {
            if line_join == NSVG_JOIN_ROUND {
                round_join(&mut ends, pt0, pt1, line_width, ncap);
            } else if line_join == NSVG_JOIN_BEVEL || (pt1.flags & NSVG_PT_BEVEL) != 0 {
                bevel_join(&mut ends, pt0, pt1, line_width);
            } else {
                miter_join(&mut ends, pt0, pt1, line_width);
            }
        } else {
            straight_join(&mut ends, pt1, line_width);
        }
        p0 = p1;
        p1 += 1;
    }

    if closed {
        // Loop it
        add_edge(
            ends.edges,
            first_left.x,
            first_left.y,
            ends.left.x,
            ends.left.y,
        );
        add_edge(
            ends.edges,
            ends.right.x,
            ends.right.y,
            first_right.x,
            first_right.y,
        );
    } else {
        // Add cap
        let mut dx = points[p1].x - points[p0].x;
        let mut dy = points[p1].y - points[p0].y;
        normalize(&mut dx, &mut dy);
        // the ends are swapped: right first
        let (left, right) = (&mut ends.left, &mut ends.right);
        if line_cap == NSVG_CAP_BUTT {
            butt_cap(
                ends.edges,
                right,
                left,
                &points[p1],
                -dx,
                -dy,
                line_width,
                true,
            );
        } else if line_cap == NSVG_CAP_SQUARE {
            square_cap(
                ends.edges,
                right,
                left,
                &points[p1],
                -dx,
                -dy,
                line_width,
                true,
            );
        } else if line_cap == NSVG_CAP_ROUND {
            round_cap(
                ends.edges,
                right,
                left,
                &points[p1],
                -dx,
                -dy,
                line_width,
                ncap,
                true,
            );
        }
    }
}

/// `nsvg__prepareStroke(r, miterLimit, lineJoin)` on `points`.
fn prepare_stroke(points: &mut [Point], miter_limit: f32, line_join: i8) {
    let npoints = points.len();

    let mut p0 = npoints - 1;
    let mut p1 = 0;
    for _ in 0..npoints {
        // Calculate segment direction and length
        let mut dx = points[p1].x - points[p0].x;
        let mut dy = points[p1].y - points[p0].y;
        let len = normalize(&mut dx, &mut dy);
        points[p0].dx = dx;
        points[p0].dy = dy;
        points[p0].len = len;
        // Advance
        p0 = p1;
        p1 += 1;
    }

    // calculate joins
    p0 = npoints - 1;
    p1 = 0;
    for _ in 0..npoints {
        let dlx0 = points[p0].dy;
        let dly0 = -points[p0].dx;
        let dlx1 = points[p1].dy;
        let dly1 = -points[p1].dx;
        // Calculate extrusions
        points[p1].dmx = (dlx0 + dlx1) * 0.5;
        points[p1].dmy = (dly0 + dly1) * 0.5;
        let dmr2 = points[p1].dmx * points[p1].dmx + points[p1].dmy * points[p1].dmy;
        if dmr2 > 0.000001 {
            let mut s2 = 1.0 / dmr2;
            if s2 > 600.0 {
                s2 = 600.0;
            }
            points[p1].dmx *= s2;
            points[p1].dmy *= s2;
        }

        // Clear flags, but keep the corner.
        points[p1].flags = if points[p1].flags & NSVG_PT_CORNER != 0 {
            NSVG_PT_CORNER
        } else {
            0
        };

        // Keep track of left turns.
        let cross = points[p1].dx * points[p0].dy - points[p0].dx * points[p1].dy;
        if cross > 0.0 {
            points[p1].flags |= NSVG_PT_LEFT;
        }

        // Check to see if the corner needs to be beveled.
        if points[p1].flags & NSVG_PT_CORNER != 0
            && ((dmr2 * miter_limit * miter_limit) < 1.0
                || line_join == NSVG_JOIN_BEVEL
                || line_join == NSVG_JOIN_ROUND)
        {
            points[p1].flags |= NSVG_PT_BEVEL;
        }

        p0 = p1;
        p1 += 1;
    }
}

/// `nsvg__cmpEdge`.
fn cmp_edge(a: &Edge, b: &Edge) -> i32 {
    if a.y0 < b.y0 {
        return -1;
    }
    if a.y0 > b.y0 {
        return 1;
    }
    0
}

/// glibc's `qsort` (`msort_with_tmp`, the stable merge sort it uses when
/// the temporary buffer can be allocated) with `nsvg__cmpEdge`: the same
/// order as ES for equal keys, and for NaN keys (an inconsistent order,
/// which Rust's sorts may reject).
fn msort(b: &mut [Edge], tmp: &mut Vec<Edge>) {
    let n = b.len();
    if n <= 1 {
        return;
    }

    let n1 = n / 2;
    msort(&mut b[..n1], tmp);
    msort(&mut b[n1..], tmp);

    tmp.clear();
    let (mut i1, mut i2) = (0, n1);
    while i1 < n1 && i2 < n {
        if cmp_edge(&b[i1], &b[i2]) <= 0 {
            tmp.push(b[i1]);
            i1 += 1;
        } else {
            tmp.push(b[i2]);
            i2 += 1;
        }
    }
    if i1 < n1 {
        tmp.extend_from_slice(&b[i1..n1]);
    }
    let merged = tmp.len();
    b[..merged].copy_from_slice(tmp);
}

/// `nsvg__fillScanline`.
#[allow(clippy::too_many_arguments)]
fn fill_scanline(
    scanline: &mut [u8],
    len: i32,
    x0: i32,
    x1: i32,
    max_weight: i32,
    xmin: &mut i32,
    xmax: &mut i32,
) {
    let mut i = x0 >> NSVG_FIXSHIFT;
    let mut j = x1 >> NSVG_FIXSHIFT;
    if i < *xmin {
        *xmin = i;
    }
    if j > *xmax {
        *xmax = j;
    }
    if i < len && j >= 0 {
        if i == j {
            // x0,x1 are the same pixel, so compute combined coverage
            let c = &mut scanline[i as usize];
            *c = c.wrapping_add(
                (x1.wrapping_sub(x0).wrapping_mul(max_weight) >> NSVG_FIXSHIFT) as u8,
            );
        } else {
            if i >= 0 {
                // add antialiasing for x0
                let c = &mut scanline[i as usize];
                *c = c.wrapping_add(
                    (((NSVG_FIX - (x0 & NSVG_FIXMASK)) * max_weight) >> NSVG_FIXSHIFT) as u8,
                );
            } else {
                i = -1; // clip
            }

            if j < len {
                // add antialiasing for x1
                let c = &mut scanline[j as usize];
                *c = c.wrapping_add((((x1 & NSVG_FIXMASK) * max_weight) >> NSVG_FIXSHIFT) as u8);
            } else {
                j = len; // clip
            }

            i += 1;
            while i < j {
                // fill pixels between x0 and x1
                let c = &mut scanline[i as usize];
                *c = c.wrapping_add(max_weight as u8);
                i += 1;
            }
        }
    }
}

fn clampf(a: f32, mn: f32, mx: f32) -> f32 {
    if a < mn {
        mn
    } else if a > mx {
        mx
    } else {
        a
    }
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16) | (u32::from(a) << 24)
}

fn lerp_rgba(c0: u32, c1: u32, u: f32) -> u32 {
    let iu = (clampf(u, 0.0, 1.0) * 256.0) as i32;
    let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as i32;
    let r = (ch(c0, 0) * (256 - iu) + (ch(c1, 0) * iu)) >> 8;
    let g = (ch(c0, 8) * (256 - iu) + (ch(c1, 8) * iu)) >> 8;
    let b = (ch(c0, 16) * (256 - iu) + (ch(c1, 16) * iu)) >> 8;
    let a = (ch(c0, 24) * (256 - iu) + (ch(c1, 24) * iu)) >> 8;
    rgba(r as u8, g as u8, b as u8, a as u8)
}

fn apply_opacity(c: u32, u: f32) -> u32 {
    let iu = (clampf(u, 0.0, 1.0) * 256.0) as i32;
    let r = (c & 0xff) as i32;
    let g = ((c >> 8) & 0xff) as i32;
    let b = ((c >> 16) & 0xff) as i32;
    let a = ((((c >> 24) & 0xff) as i32) * iu) >> 8;
    rgba(r as u8, g as u8, b as u8, a as u8)
}

#[inline]
fn div255(x: i32) -> i32 {
    ((x + 1) * 257) >> 16
}

/// Blends `cover` of the color `c` over the pixel `dst` (the body of
/// `nsvg__scanlineSolid`'s loops).
#[inline]
fn blend(dst: &mut [u8], cover: u8, c: u32) {
    // Not in nanosvg, same result: no coverage leaves the pixel as it is
    // (`a` is 0 and `div255(255 * v)` is `v` for every byte), and full
    // coverage of an opaque color writes the color (`a` is 255, `ia` 0
    // and `div255(255 * v)` is `v`).
    if cover == 0 {
        return;
    }
    if cover == 255 && c >> 24 == 255 {
        dst[0] = c as u8;
        dst[1] = (c >> 8) as u8;
        dst[2] = (c >> 16) as u8;
        dst[3] = 255;
        return;
    }

    let cr = (c & 0xff) as i32;
    let cg = ((c >> 8) & 0xff) as i32;
    let cb = ((c >> 16) & 0xff) as i32;
    let ca = ((c >> 24) & 0xff) as i32;

    let mut a = div255(i32::from(cover) * ca);
    let ia = 255 - a;

    // Premultiply
    let mut r = div255(cr * a);
    let mut g = div255(cg * a);
    let mut b = div255(cb * a);

    // Blend over
    r += div255(ia * i32::from(dst[0]));
    g += div255(ia * i32::from(dst[1]));
    b += div255(ia * i32::from(dst[2]));
    a += div255(ia * i32::from(dst[3]));

    dst[0] = r as u8;
    dst[1] = g as u8;
    dst[2] = b as u8;
    dst[3] = a as u8;
}

/// `nsvg__scanlineSolid`.
#[allow(clippy::too_many_arguments)]
fn scanline_solid(
    dst: &mut [u8],
    count: usize,
    cover: &[u8],
    x: i32,
    y: i32,
    tx: f32,
    ty: f32,
    scale: f32,
    cache: &CachedPaint,
) {
    let pixels = dst[..count * 4]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(&cover[..count]);
    if cache.kind == NSVG_PAINT_COLOR {
        let c = cache.colors[0];
        for (px, &cover) in pixels {
            blend(px, cover, c);
        }
    } else if cache.kind == NSVG_PAINT_LINEAR_GRADIENT {
        // TODO: spread modes.
        // TODO: plenty of opportunities to optimize.
        let t = &cache.xform;

        let mut fx = (x as f32 - tx) / scale;
        let fy = (y as f32 - ty) / scale;
        let dx = 1.0 / scale;

        for (px, &cover) in pixels {
            let gy = fx * t[1] + fy * t[3] + t[5];
            // ES bug fixed: (int)NaN indexed out of bounds; `as` gives 0
            let c = cache.colors[clampf(gy * 255.0, 0.0, 255.0) as usize];
            blend(px, cover, c);
            fx += dx;
        }
    } else if cache.kind == NSVG_PAINT_RADIAL_GRADIENT {
        // TODO: spread modes.
        // TODO: plenty of opportunities to optimize.
        // TODO: focus (fx,fy)
        let t = &cache.xform;

        let mut fx = (x as f32 - tx) / scale;
        let fy = (y as f32 - ty) / scale;
        let dx = 1.0 / scale;

        for (px, &cover) in pixels {
            let gx = fx * t[0] + fy * t[2] + t[4];
            let gy = fx * t[1] + fy * t[3] + t[5];
            let gd = (gx * gx + gy * gy).sqrt();
            // ES bug fixed: (int)NaN indexed out of bounds; `as` gives 0
            let c = cache.colors[clampf(gd * 255.0, 0.0, 255.0) as usize];
            blend(px, cover, c);
            fx += dx;
        }
    }
}

/// `nsvg__unpremultiplyAlpha`: straight alpha, then transparent pixels
/// take the average color of their opaque neighbours ("defringe") so linear
/// filtering doesn't darken the edges.
///
/// nanosvg quirk kept: the left and top neighbours are only looked at from
/// `x > 1` / `y > 1` (`x-1 > 0`).
pub fn unpremultiply_alpha(image: &mut [u8], w: usize, h: usize, stride: usize) {
    // Unpremultiply
    for y in 0..h {
        let row = &mut image[y * stride..y * stride + w * 4];
        for px in row.as_chunks_mut::<4>().0 {
            let (r, g, b, a) = (
                i32::from(px[0]),
                i32::from(px[1]),
                i32::from(px[2]),
                i32::from(px[3]),
            );
            // Not in nanosvg, same result: `v * 255 / 255` is `v`, so
            // opaque pixels are left as they are.
            if a != 0 && a != 255 {
                px[0] = (r * 255 / a) as u8;
                px[1] = (g * 255 / a) as u8;
                px[2] = (b * 255 / a) as u8;
            }
        }
    }

    // Defringe
    //
    // Row by row, with the rows above and below borrowed apart: only the
    // color of transparent pixels changes, and only the color of
    // non-transparent pixels is read, so reading a neighbour before or
    // after its own pass gives the same value, as in nanosvg's single
    // buffer.
    let len = w * 4;
    for y in 0..h {
        let start = y * stride;
        let (head, tail) = image.split_at_mut(start);
        let (row, rest) = tail.split_at_mut(len);
        // `y-1 > 0`, `y+1 < h`
        let above = (y > 1).then(|| &head[start - stride..start - stride + len]);
        let below = (y + 1 < h).then(|| &rest[stride - len..stride]);
        for x in 0..w {
            let i = x * 4;
            if row[i + 3] != 0 {
                continue;
            }
            let (mut r, mut g, mut b, mut n) = (0i32, 0i32, 0i32, 0i32);
            if x > 1 && row[i - 1] != 0 {
                r += i32::from(row[i - 4]);
                g += i32::from(row[i - 3]);
                b += i32::from(row[i - 2]);
                n += 1;
            }
            if x + 1 < w && row[i + 7] != 0 {
                r += i32::from(row[i + 4]);
                g += i32::from(row[i + 5]);
                b += i32::from(row[i + 6]);
                n += 1;
            }
            if let Some(above) = above
                && above[i + 3] != 0
            {
                r += i32::from(above[i]);
                g += i32::from(above[i + 1]);
                b += i32::from(above[i + 2]);
                n += 1;
            }
            if let Some(below) = below
                && below[i + 3] != 0
            {
                r += i32::from(below[i]);
                g += i32::from(below[i + 1]);
                b += i32::from(below[i + 2]);
                n += 1;
            }
            if n > 0 {
                row[i] = (r / n) as u8;
                row[i + 1] = (g / n) as u8;
                row[i + 2] = (b / n) as u8;
            }
        }
    }
}

/// `nsvg__initPaint`.
fn init_paint(cache: &mut CachedPaint, paint: &Paint, opacity: f32) {
    cache.kind = paint.kind;

    if paint.kind == NSVG_PAINT_COLOR {
        cache.colors[0] = apply_opacity(paint.color, opacity);
        return;
    }

    let grad = paint
        .gradient
        .as_ref()
        .expect("a gradient paint has its gradient");

    cache.spread = grad.spread;
    cache.xform = grad.xform;

    let nstops = grad.stops.len();
    if nstops == 0 {
        cache.colors.fill(0);
    } else if nstops == 1 {
        let color = apply_opacity(grad.stops[0].color, opacity);
        cache.colors.fill(color);
    } else {
        let mut cb = 0u32;

        let mut ca = apply_opacity(grad.stops[0].color, opacity);
        let mut ua = clampf(grad.stops[0].offset, 0.0, 1.0);
        let mut ub = clampf(grad.stops[nstops - 1].offset, ua, 1.0);
        let mut ia = (ua * 255.0) as i32;
        let mut ib = (ub * 255.0) as i32;
        for i in 0..ia.max(0) as usize {
            cache.colors[i] = ca;
        }

        for i in 0..nstops - 1 {
            ca = apply_opacity(grad.stops[i].color, opacity);
            cb = apply_opacity(grad.stops[i + 1].color, opacity);
            ua = clampf(grad.stops[i].offset, 0.0, 1.0);
            ub = clampf(grad.stops[i + 1].offset, 0.0, 1.0);
            ia = (ua * 255.0) as i32;
            ib = (ub * 255.0) as i32;
            let count = ib - ia;
            if count <= 0 {
                continue;
            }
            let mut u = 0.0f32;
            let du = 1.0 / count as f32;
            for j in 0..count {
                cache.colors[(ia + j) as usize] = lerp_rgba(ca, cb, u);
                u += du;
            }
        }

        for i in ib.max(0) as usize..256 {
            cache.colors[i] = cb;
        }
    }
}

impl Rasterizer {
    /// `nsvgCreateRasterizer`.
    pub fn new() -> Rasterizer {
        Rasterizer {
            tess_tol: 0.25,
            dist_tol: 0.01,
            edges: Vec::new(),
            edges_tmp: Vec::new(),
            points: Vec::new(),
            points2: Vec::new(),
            active: Vec::new(),
            freelist: NIL,
            scanline: Vec::new(),
            width: 0,
            height: 0,
            stride: 0,
        }
    }

    /// `nsvg__resetPool` and `r->freelist = NULL`.
    fn reset_pool(&mut self) {
        self.active.clear();
        self.active.push(ActiveEdge {
            x: 0,
            dx: 0,
            ey: 0.0,
            dir: 0,
            next: NIL,
        });
        self.freelist = NIL;
    }

    fn add_path_point(&mut self, x: f32, y: f32, flags: u8) {
        if let Some(pt) = self.points.last_mut()
            && pt_equals(pt.x, pt.y, x, y, self.dist_tol)
        {
            pt.flags |= flags;
            return;
        }

        self.points.push(Point {
            x,
            y,
            flags,
            ..Point::default()
        });
    }

    fn append_path_point(&mut self, pt: Point) {
        self.points.push(pt);
    }

    fn duplicate_points(&mut self) {
        self.points2.clear();
        self.points2.extend_from_slice(&self.points);
    }

    #[allow(clippy::too_many_arguments)]
    fn flatten_cubic_bez(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        x4: f32,
        y4: f32,
        level: i32,
        kind: u8,
    ) {
        if level > 10 {
            return;
        }

        // Not in nanosvg, same result: a curve whose four points are the
        // same point (the closing line of a path that already ends where it
        // starts) never adds a point: the tolerance test is `0 < 0` (or
        // NaN for an infinite point), and each half is the same curve again
        // until level 11. nanosvg makes those 2,047 calls for nothing;
        // they were half of the instructions of rasterizing carbon's logos.
        if x1 == x2 && x2 == x3 && x3 == x4 && y1 == y2 && y2 == y3 && y3 == y4 {
            return;
        }

        let x12 = (x1 + x2) * 0.5;
        let y12 = (y1 + y2) * 0.5;
        let x23 = (x2 + x3) * 0.5;
        let y23 = (y2 + y3) * 0.5;
        let x34 = (x3 + x4) * 0.5;
        let y34 = (y3 + y4) * 0.5;
        let x123 = (x12 + x23) * 0.5;
        let y123 = (y12 + y23) * 0.5;

        let dx = x4 - x1;
        let dy = y4 - y1;
        let d2 = absf((x2 - x4) * dy - (y2 - y4) * dx);
        let d3 = absf((x3 - x4) * dy - (y3 - y4) * dx);

        if (d2 + d3) * (d2 + d3) < self.tess_tol * (dx * dx + dy * dy) {
            self.add_path_point(x4, y4, kind);
            return;
        }

        let x234 = (x23 + x34) * 0.5;
        let y234 = (y23 + y34) * 0.5;
        let x1234 = (x123 + x234) * 0.5;
        let y1234 = (y123 + y234) * 0.5;

        self.flatten_cubic_bez(x1, y1, x12, y12, x123, y123, x1234, y1234, level + 1, 0);
        self.flatten_cubic_bez(x1234, y1234, x234, y234, x34, y34, x4, y4, level + 1, kind);
    }

    /// Flattens the curves of `pts` (scaled) after its first point.
    fn flatten_path(&mut self, pts: &[f32], npts: usize, scale: f32, kind: u8) {
        let mut i = 0;
        while i + 1 < npts {
            let p = &pts[i * 2..i * 2 + 8];
            self.flatten_cubic_bez(
                p[0] * scale,
                p[1] * scale,
                p[2] * scale,
                p[3] * scale,
                p[4] * scale,
                p[5] * scale,
                p[6] * scale,
                p[7] * scale,
                0,
                kind,
            );
            i += 3;
        }
    }

    fn flatten_shape(&mut self, shape: &Shape, scale: f32) {
        for path in &shape.paths {
            self.points.clear();
            // Flatten path
            self.add_path_point(path.pts[0] * scale, path.pts[1] * scale, 0);
            self.flatten_path(&path.pts, path.npts as usize, scale, 0);
            // Close path
            self.add_path_point(path.pts[0] * scale, path.pts[1] * scale, 0);
            // Build edges
            let npoints = self.points.len();
            let mut j = npoints - 1;
            for i in 0..npoints {
                let (a, b) = (self.points[j], self.points[i]);
                add_edge(&mut self.edges, a.x, a.y, b.x, b.y);
                j = i;
            }
        }
    }

    fn flatten_shape_stroke(&mut self, shape: &Shape, scale: f32) {
        let miter_limit = shape.miter_limit;
        let line_join = shape.stroke_line_join;
        let line_cap = shape.stroke_line_cap;
        let line_width = shape.stroke_width * scale;

        for path in &shape.paths {
            // Flatten path
            self.points.clear();
            self.add_path_point(path.pts[0] * scale, path.pts[1] * scale, NSVG_PT_CORNER);
            self.flatten_path(&path.pts, path.npts as usize, scale, NSVG_PT_CORNER);
            if self.points.len() < 2 {
                continue;
            }

            let mut closed = path.closed;

            // If the first and last points are the same, remove the last, mark as closed path.
            let p0 = self.points[self.points.len() - 1];
            let p1 = self.points[0];
            if pt_equals(p0.x, p0.y, p1.x, p1.y, self.dist_tol) {
                self.points.pop();
                closed = true;
            }

            if shape.stroke_dash_count > 0 {
                let dash_count = shape.stroke_dash_count as usize;
                let dashes = &shape.stroke_dash_array;
                let mut idash = 0usize;
                let mut dash_state = true;
                let mut total_dist = 0.0f32;

                if closed {
                    let first = self.points[0];
                    self.append_path_point(first);
                }

                // Duplicate points -> points2.
                self.duplicate_points();

                self.points.clear();
                let mut cur = self.points2[0];
                self.append_path_point(cur);

                // Figure out dash offset.
                let mut all_dash_len = 0.0f32;
                for &dash in &dashes[..dash_count] {
                    all_dash_len += dash;
                }
                if dash_count & 1 != 0 {
                    all_dash_len *= 2.0;
                }
                // Find location inside pattern
                let mut dash_offset = shape.stroke_dash_offset % all_dash_len;
                if dash_offset < 0.0 {
                    dash_offset += all_dash_len;
                }

                while dash_offset > dashes[idash] {
                    dash_offset -= dashes[idash];
                    idash = (idash + 1) % dash_count;
                }
                let mut dash_len = (dashes[idash] - dash_offset) * scale;

                let mut j = 1;
                let mut steps = 0usize;
                while j < self.points2.len() {
                    // ES bug fixed: tiny dashes on a long path looped for
                    // ages (forever once a dash is below the coordinates'
                    // float precision): at most MAX_EDGES steps
                    steps += 1;
                    if steps > MAX_EDGES || self.edges.len() >= MAX_EDGES {
                        break;
                    }
                    let dx = self.points2[j].x - cur.x;
                    let dy = self.points2[j].y - cur.y;
                    let dist = (dx * dx + dy * dy).sqrt();

                    if (total_dist + dist) > dash_len {
                        // Calculate intermediate point
                        let d = (dash_len - total_dist) / dist;
                        let x = cur.x + dx * d;
                        let y = cur.y + dy * d;
                        self.add_path_point(x, y, NSVG_PT_CORNER);

                        // Stroke
                        if self.points.len() > 1 && dash_state {
                            prepare_stroke(&mut self.points, miter_limit, line_join);
                            expand_stroke(
                                &mut self.edges,
                                self.tess_tol,
                                &self.points,
                                false,
                                line_join,
                                line_cap,
                                line_width,
                            );
                        }
                        // Advance dash pattern
                        dash_state = !dash_state;
                        idash = (idash + 1) % dash_count;
                        dash_len = dashes[idash] * scale;
                        // Restart
                        cur.x = x;
                        cur.y = y;
                        cur.flags = NSVG_PT_CORNER;
                        total_dist = 0.0;
                        self.points.clear();
                        self.append_path_point(cur);
                    } else {
                        total_dist += dist;
                        cur = self.points2[j];
                        self.append_path_point(cur);
                        j += 1;
                    }
                }
                // Stroke any leftover path
                if self.points.len() > 1 && dash_state {
                    // ES bug fixed: the leftover was expanded unprepared
                    // (stale or uninitialized directions and extrusions)
                    prepare_stroke(&mut self.points, miter_limit, line_join);
                    expand_stroke(
                        &mut self.edges,
                        self.tess_tol,
                        &self.points,
                        false,
                        line_join,
                        line_cap,
                        line_width,
                    );
                }
            } else {
                prepare_stroke(&mut self.points, miter_limit, line_join);
                expand_stroke(
                    &mut self.edges,
                    self.tess_tol,
                    &self.points,
                    closed,
                    line_join,
                    line_cap,
                    line_width,
                );
            }
        }
    }

    /// `nsvg__addActive`.
    fn add_active(&mut self, e: &Edge, start_point: f32) -> u32 {
        let dxdy = (e.x1 - e.x0) / (e.y1 - e.y0);
        //	STBTT_assert(e->y0 <= start_point);
        // round dx down to avoid going too far
        let dx = if dxdy < 0.0 {
            (-roundf(NSVG_FIX as f32 * -dxdy)) as i32
        } else {
            roundf(NSVG_FIX as f32 * dxdy) as i32
        };
        let z = ActiveEdge {
            x: roundf(NSVG_FIX as f32 * (e.x0 + dxdy * (start_point - e.y0))) as i32,
            //	z->x -= off_x * FIX;
            dx,
            ey: e.y1,
            next: NIL,
            dir: e.dir,
        };

        if self.freelist != NIL {
            // Restore from freelist.
            let i = self.freelist;
            self.freelist = self.active[i as usize].next;
            self.active[i as usize] = z;
            i
        } else {
            // Alloc new edge.
            self.active.push(z);
            (self.active.len() - 1) as u32
        }
    }

    /// `nsvg__freeActive`.
    fn free_active(&mut self, z: u32) {
        self.active[z as usize].next = self.freelist;
        self.freelist = z;
    }

    /// `nsvg__fillActiveEdges`.
    // note: this routine clips fills that extend off the edges... ideally this
    // wouldn't happen, but it could happen if the truetype glyph bounding boxes
    // are wrong, or if the user supplies a too-small bitmap
    fn fill_active_edges(
        &mut self,
        max_weight: i32,
        xmin: &mut i32,
        xmax: &mut i32,
        fill_rule: i8,
    ) {
        // non-zero winding fill
        let mut x0 = 0;
        let mut w = 0;
        let len = self.width;
        let mut e = self.active[HEAD as usize].next;

        if fill_rule == NSVG_FILLRULE_NONZERO {
            // Non-zero
            while e != NIL {
                let edge = self.active[e as usize];
                if w == 0 {
                    // if we're currently at zero, we need to record the edge start point
                    x0 = edge.x;
                    w += edge.dir;
                } else {
                    let x1 = edge.x;
                    w += edge.dir;
                    // if we went to zero, we need to draw
                    if w == 0 {
                        fill_scanline(&mut self.scanline, len, x0, x1, max_weight, xmin, xmax);
                    }
                }
                e = edge.next;
            }
        } else if fill_rule == NSVG_FILLRULE_EVENODD {
            // Even-odd
            while e != NIL {
                let edge = self.active[e as usize];
                if w == 0 {
                    // if we're currently at zero, we need to record the edge start point
                    x0 = edge.x;
                    w = 1;
                } else {
                    let x1 = edge.x;
                    w = 0;
                    fill_scanline(&mut self.scanline, len, x0, x1, max_weight, xmin, xmax);
                }
                e = edge.next;
            }
        }
    }

    /// `nsvg__rasterizeSortedEdges`.
    #[allow(clippy::too_many_arguments)]
    fn rasterize_sorted_edges(
        &mut self,
        dst: &mut [u8],
        tx: f32,
        ty: f32,
        scale: f32,
        cache: &CachedPaint,
        fill_rule: i8,
    ) {
        let mut e = 0;
        let max_weight = 255 / NSVG_SUBSAMPLES; // weight per vertical scanline
        let width = self.width;

        for y in 0..self.height {
            self.scanline[..width as usize].fill(0);
            let mut xmin = width;
            let mut xmax = 0;
            for s in 0..NSVG_SUBSAMPLES {
                // find center of pixel for this scanline
                let scany = (y * NSVG_SUBSAMPLES + s) as f32 + 0.5;

                // update all active edges;
                // remove all active edges that terminate before the center of this scanline
                let mut step = HEAD;
                loop {
                    let z = self.active[step as usize].next;
                    if z == NIL {
                        break;
                    }
                    if self.active[z as usize].ey <= scany {
                        self.active[step as usize].next = self.active[z as usize].next; // delete from list
                        //					NSVG__assert(z->valid);
                        self.free_active(z);
                    } else {
                        let edge = &mut self.active[z as usize];
                        edge.x = edge.x.wrapping_add(edge.dx); // advance to position for current scanline
                        step = z; // advance through list
                    }
                }

                // resort the list if needed
                loop {
                    let mut changed = false;
                    step = HEAD;
                    loop {
                        let t = self.active[step as usize].next;
                        if t == NIL {
                            break;
                        }
                        let q = self.active[t as usize].next;
                        if q == NIL {
                            break;
                        }
                        if self.active[t as usize].x > self.active[q as usize].x {
                            self.active[t as usize].next = self.active[q as usize].next;
                            self.active[q as usize].next = t;
                            self.active[step as usize].next = q;
                            changed = true;
                        }
                        step = self.active[step as usize].next;
                    }
                    if !changed {
                        break;
                    }
                }

                // insert all edges that start before the center of this scanline -- omit ones that also end on this scanline
                while e < self.edges.len() && self.edges[e].y0 <= scany {
                    if self.edges[e].y1 > scany {
                        let edge = self.edges[e];
                        let z = self.add_active(&edge, scany);
                        let zx = self.active[z as usize].x;
                        // find insertion point
                        let active = self.active[HEAD as usize].next;
                        if active == NIL {
                            self.active[HEAD as usize].next = z;
                        } else if zx < self.active[active as usize].x {
                            // insert at front
                            self.active[z as usize].next = active;
                            self.active[HEAD as usize].next = z;
                        } else {
                            // find thing to insert AFTER
                            let mut p = active;
                            loop {
                                let next = self.active[p as usize].next;
                                if next != NIL && self.active[next as usize].x < zx {
                                    p = next;
                                } else {
                                    break;
                                }
                            }
                            // at this point, p->next->x is NOT < z->x
                            self.active[z as usize].next = self.active[p as usize].next;
                            self.active[p as usize].next = z;
                        }
                    }
                    e += 1;
                }

                // now process all active edges in non-zero fashion
                if self.active[HEAD as usize].next != NIL {
                    self.fill_active_edges(max_weight, &mut xmin, &mut xmax, fill_rule);
                }
            }
            // Blit
            if xmin < 0 {
                xmin = 0;
            }
            if xmax > width - 1 {
                xmax = width - 1;
            }
            if xmin <= xmax {
                let row = y as usize * self.stride + xmin as usize * 4;
                scanline_solid(
                    &mut dst[row..],
                    (xmax - xmin + 1) as usize,
                    &self.scanline[xmin as usize..],
                    xmin,
                    y,
                    tx,
                    ty,
                    scale,
                    cache,
                );
            }
        }
    }

    /// Translates and scales the edges to the subsampled scanlines, then
    /// sorts them (`qsort`).
    fn prepare_edges(&mut self, tx: f32, ty: f32) {
        // Scale and translate edges
        for e in &mut self.edges {
            e.x0 += tx; // tx + e->x0
            e.y0 = (ty + e.y0) * NSVG_SUBSAMPLES as f32;
            e.x1 += tx;
            e.y1 = (ty + e.y1) * NSVG_SUBSAMPLES as f32;
        }

        // Rasterize edges
        if !self.edges.is_empty() {
            msort(&mut self.edges, &mut self.edges_tmp);
        }
    }

    /// `nsvgRasterize(r, image, tx, ty, scale, dst, w, h, stride)`:
    /// rasterizes the image into `dst` as RGBA (non-premultiplied alpha).
    ///
    /// * `tx`, `ty`: image offset (applied after scaling)
    /// * `scale`: image scale
    /// * `dst`: destination image data, 4 bytes per pixel (RGBA)
    /// * `w`, `h`: size of the image to render
    /// * `stride`: number of bytes per scaleline in the destination buffer
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize(
        &mut self,
        image: &Image,
        tx: f32,
        ty: f32,
        scale: f32,
        dst: &mut [u8],
        w: usize,
        h: usize,
        stride: usize,
    ) {
        let mut cache = CachedPaint {
            kind: 0,
            spread: 0,
            xform: [0.0; 6],
            colors: [0; 256],
        };

        self.width = w as i32;
        self.height = h as i32;
        self.stride = stride;

        if w > self.scanline.len() {
            self.scanline.resize(w, 0);
        }

        for i in 0..h {
            dst[i * stride..i * stride + w * 4].fill(0);
        }

        for shape in &image.shapes {
            if shape.flags & NSVG_FLAGS_VISIBLE == 0 {
                continue;
            }

            if shape.fill.kind != NSVG_PAINT_NONE {
                self.reset_pool();
                self.edges.clear();

                self.flatten_shape(shape, scale);

                self.prepare_edges(tx, ty);

                // now, traverse the scanlines and find the intersections on each scanline, use non-zero rule
                init_paint(&mut cache, &shape.fill, shape.opacity);

                self.rasterize_sorted_edges(dst, tx, ty, scale, &cache, shape.fill_rule);
            }
            if shape.stroke.kind != NSVG_PAINT_NONE && (shape.stroke_width * scale) > 0.01 {
                self.reset_pool();
                self.edges.clear();

                self.flatten_shape_stroke(shape, scale);

                //			dumpEdges(r, "edge.svg");

                self.prepare_edges(tx, ty);

                // now, traverse the scanlines and find the intersections on each scanline, use non-zero rule
                init_paint(&mut cache, &shape.stroke, shape.opacity);

                self.rasterize_sorted_edges(dst, tx, ty, scale, &cache, NSVG_FILLRULE_NONZERO);
            }
        }

        unpremultiply_alpha(dst, w, h, stride);

        self.width = 0;
        self.height = 0;
        self.stride = 0;
    }
}

#[cfg(test)]
mod tests;
