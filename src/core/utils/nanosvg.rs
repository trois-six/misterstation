//! Port of nanosvg's SVG parser (`external/nanosvg/nanosvg.h`, as vendored
//! by ES at `d9efd746`, built with `NANOSVG_ALL_COLOR_KEYWORDS`), the parser
//! behind ES's `TextureData::initSVGFromMemory`. Not an ES file: theme and
//! resource SVGs must parse exactly as in ES, so every function is ported
//! in nanosvg's order with its comments, its float and double arithmetic
//! (same operations in the same order and precision), its in-place XML
//! tokenizer and its quirks. The rasterizer is
//! [`nanosvgrast`](super::nanosvgrast).
//!
//! Altered source version: the C code was translated to Rust (linked lists
//! are vectors, C strings are byte slices read through [`at`]); the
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
//! The SVG parser is based on Anti-Grain Geometry 2.4 SVG example
//! Copyright (C) 2002-2004 Maxim Shemanarev (McSeem) (http://www.antigrain.com/)
//!
//! Arc calculation code based on canvg (https://code.google.com/p/canvg/)
//!
//! Bounding box calculation based on http://blog.hackers-cafe.net/2009/06/how-to-calculate-bezier-curves-bounding.html
//! ```
//!
//! NanoSVG is a simple stupid single-header-file SVG parse. The output of
//! the parser is a list of cubic bezier shapes.
//!
//! The library suits well for anything from rendering scalable icons in
//! your editor application to prototyping a game.
//!
//! NanoSVG supports a wide range of SVG features, but something may be
//! missing, feel free to create a pull request!
//!
//! The shapes in the SVG images are transformed by the viewBox and
//! converted to specified units. That is, you should get the same looking
//! data as your designed in your favorite app.
//!
//! NanoSVG can return the paths in few different units. For example if you
//! want to render an image, you may choose to get the paths in pixels, or
//! if you are feeding the data into a CNC-cutter, you may want to use
//! millimeters.
//!
//! The units passed to NanoSVG should be one of: 'px', 'pt', 'pc' 'mm',
//! 'cm', or 'in'. DPI (dots-per-inch) controls how the unit conversion is
//! done.
//!
//! If you don't know or care about the units stuff, "px" and 96 should get
//! you going.
//!
//! # C behaviors reproduced
//!
//! * C strings: a string is the bytes up to its terminator; reading at or
//!   past its end gives `0` ([`at`]), and `nsvg__isspace(0)` is true
//!   (`strchr` finds the terminator), which the style trimming relies on.
//! * `strtoll` / `strtol` (saturating, leading C whitespace and sign),
//!   `pow` from the C library, and glibc's `sscanf` for the `#%2x%2x%2x`,
//!   `#%1x%1x%1x` and `rgb(%u, %u, %u)` color formats.
//! * Fixed-size buffers: ids keep 63 bytes, gradient references 62, path
//!   items and numbers 63, style names and values 511.
//! * `NSVGgradientData`'s union: a linear gradient's `x1, y1, x2, y2` are
//!   a radial one's `cx, cy, r, fx` (a `cx` attribute on a linear gradient
//!   moves its `x1`).
//! * Float to integer conversions out of the destination's range (C
//!   undefined behavior) saturate, which is what ES does on ARM.
//!
//! # ES bugs fixed (undefined behavior in nanosvg)
//!
//! * `nsvg__parseTransform`: a `matrix(...)` without six values left the
//!   transform uninitialized (garbage applied to the shape); it starts as
//!   the identity, so such a matrix is ignored.
//! * `nsvg__parseTranslate`, `Scale`, `SkewX`, `SkewY`, `Rotate`: missing
//!   arguments (`translate()`, `rotate` without parentheses) were read
//!   uninitialized; they are zero.
//! * `nsvg__createGradients`: a shape whose transform can't be inverted
//!   left the inverse uninitialized (`nsvg__xformInverse` resets its input
//!   instead of its output); the inverse starts as the identity.
//! * `nsvg__parseGradient`: an empty `xlink:href` was read from past its
//!   end; it references nothing.

use std::path::Path as FsPath;

// ---------------------------------------------------------------------------
// Public types (nanosvg.h's API)
// ---------------------------------------------------------------------------

/// `NSVGpaintType`.
pub const NSVG_PAINT_UNDEF: i8 = -1;
pub const NSVG_PAINT_NONE: i8 = 0;
pub const NSVG_PAINT_COLOR: i8 = 1;
pub const NSVG_PAINT_LINEAR_GRADIENT: i8 = 2;
pub const NSVG_PAINT_RADIAL_GRADIENT: i8 = 3;

/// `NSVGspreadType`.
pub const NSVG_SPREAD_PAD: i8 = 0;
pub const NSVG_SPREAD_REFLECT: i8 = 1;
pub const NSVG_SPREAD_REPEAT: i8 = 2;

/// `NSVGlineJoin`.
pub const NSVG_JOIN_MITER: i8 = 0;
pub const NSVG_JOIN_ROUND: i8 = 1;
pub const NSVG_JOIN_BEVEL: i8 = 2;

/// `NSVGlineCap`.
pub const NSVG_CAP_BUTT: i8 = 0;
pub const NSVG_CAP_ROUND: i8 = 1;
pub const NSVG_CAP_SQUARE: i8 = 2;

/// `NSVGfillRule`.
pub const NSVG_FILLRULE_NONZERO: i8 = 0;
pub const NSVG_FILLRULE_EVENODD: i8 = 1;

/// `NSVGflags`.
pub const NSVG_FLAGS_VISIBLE: u8 = 0x01;

/// `NSVGgradientStop`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GradientStop {
    pub color: u32,
    pub offset: f32,
}

/// `NSVGgradient`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gradient {
    pub xform: [f32; 6],
    pub spread: i8,
    pub fx: f32,
    pub fy: f32,
    /// `stops` (`nstops` is its length).
    pub stops: Vec<GradientStop>,
}

/// `NSVGpaint`: `type` and the union of `color` and `gradient`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paint {
    pub kind: i8,
    pub color: u32,
    pub gradient: Option<Box<Gradient>>,
}

/// `NSVGpath`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    /// Cubic bezier points: x0,y0, [cpx1,cpx1,cpx2,cpy2,x1,y1], ...
    pub pts: Vec<f32>,
    /// Total number of bezier points.
    pub npts: i32,
    /// Flag indicating if shapes should be treated as closed.
    pub closed: bool,
    /// Tight bounding box of the shape [minx,miny,maxx,maxy].
    pub bounds: [f32; 4],
}

/// `NSVGshape`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Optional 'id' attr of the shape or its group
    pub id: [u8; 64],
    /// Fill paint
    pub fill: Paint,
    /// Stroke paint
    pub stroke: Paint,
    /// Opacity of the shape.
    pub opacity: f32,
    /// Stroke width (scaled).
    pub stroke_width: f32,
    /// Stroke dash offset (scaled).
    pub stroke_dash_offset: f32,
    /// Stroke dash array (scaled).
    pub stroke_dash_array: [f32; 8],
    /// Number of dash values in dash array.
    pub stroke_dash_count: i8,
    /// Stroke join type.
    pub stroke_line_join: i8,
    /// Stroke cap type.
    pub stroke_line_cap: i8,
    /// Miter limit
    pub miter_limit: f32,
    /// Fill rule, see NSVGfillRule.
    pub fill_rule: i8,
    /// Logical or of NSVG_FLAGS_* flags
    pub flags: u8,
    /// Tight bounding box of the shape [minx,miny,maxx,maxy].
    pub bounds: [f32; 4],
    /// Optional 'id' of fill gradient
    pub fill_gradient: [u8; 64],
    /// Optional 'id' of stroke gradient
    pub stroke_gradient: [u8; 64],
    /// Root transformation for fill/stroke gradient
    pub xform: [f32; 6],
    /// Linked list of paths in the image (in the list's order).
    pub paths: Vec<Path>,
}

/// `NSVGimage`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    /// Width of the image.
    pub width: f32,
    /// Height of the image.
    pub height: f32,
    /// Linked list of shapes in the image (in the list's order).
    pub shapes: Vec<Shape>,
}

// ---------------------------------------------------------------------------
// Implementation
// ---------------------------------------------------------------------------

/// `NSVG_PI` (`3.14159265358979323846264338327f`).
pub(crate) const NSVG_PI: f32 = std::f32::consts::PI;
/// Length proportional to radius of a cubic bezier handle for 90deg arcs.
#[allow(clippy::excessive_precision)]
const NSVG_KAPPA90: f32 = 0.5522847493;

const NSVG_ALIGN_MIN: i32 = 0;
const NSVG_ALIGN_MID: i32 = 1;
const NSVG_ALIGN_MAX: i32 = 2;
const NSVG_ALIGN_NONE: i32 = 0;
const NSVG_ALIGN_MEET: i32 = 1;
const NSVG_ALIGN_SLICE: i32 = 2;

/// `NSVG_RGB(r, g, b)`.
const fn nsvg_rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

/// `*(s + i)` of a C string: the terminator (0) at and past its end.
#[inline]
pub(crate) fn at(s: &[u8], i: usize) -> u8 {
    match s.get(i) {
        Some(&c) => c,
        None => 0,
    }
}

/// A C string held in a fixed buffer: its bytes up to the terminator.
#[inline]
pub(crate) fn cstr(buf: &[u8]) -> &[u8] {
    match buf.iter().position(|&c| c == 0) {
        Some(n) => &buf[..n],
        None => buf,
    }
}

/// The C string starting at `i` (empty past the end).
#[inline]
fn cstr_from(s: &[u8], i: usize) -> &[u8] {
    match s.get(i..) {
        Some(rest) => cstr(rest),
        None => &[],
    }
}

/// `strncpy(dst, src, n); dst[n] = '\0'` into a 64-byte buffer.
fn strncpy(dst: &mut [u8; 64], src: &[u8], n: usize) {
    let len = src.len().min(n);
    dst[..len].copy_from_slice(&src[..len]);
    dst[len..=n].fill(0);
}

fn isspace(c: u8) -> bool {
    // strchr(" \t\n\v\f\r", c) != 0: also true for the terminator
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | 0)
}

fn isdigit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// The C library's `isspace` (C locale), as `strtol` and `sscanf` use it.
fn c_isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

#[inline]
fn minf(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

#[inline]
fn maxf(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

// Simple XML parser

const NSVG_XML_TAG: i32 = 1;
const NSVG_XML_CONTENT: i32 = 2;
const NSVG_XML_MAX_ATTRIBS: usize = 256;

fn parse_content(s: &[u8], p: &mut Parser) {
    // Trim start white spaces
    let mut i = 0;
    while at(s, i) != 0 && isspace(s[i]) {
        i += 1;
    }
    if at(s, i) == 0 {
        return;
    }

    content(p, &s[i..]);
}

fn parse_element(s: &mut [u8], p: &mut Parser) {
    let mut attr = [0usize; NSVG_XML_MAX_ATTRIBS];
    let mut nattr = 0;
    let mut start = false;
    let mut end = false;
    let mut i = 0;

    // Skip white space after the '<'
    while at(s, i) != 0 && isspace(s[i]) {
        i += 1;
    }

    // Check if the tag is end tag
    if at(s, i) == b'/' {
        i += 1;
        end = true;
    } else {
        start = true;
    }

    // Skip comments, data and preprocessor stuff.
    if at(s, i) == 0 || at(s, i) == b'?' || at(s, i) == b'!' {
        return;
    }

    // Get tag name
    let name = i;
    while at(s, i) != 0 && !isspace(s[i]) {
        i += 1;
    }
    if at(s, i) != 0 {
        s[i] = 0;
        i += 1;
    }

    // Get attribs
    while !end && at(s, i) != 0 && nattr < NSVG_XML_MAX_ATTRIBS - 3 {
        // Skip white space before the attrib name
        while at(s, i) != 0 && isspace(s[i]) {
            i += 1;
        }
        if at(s, i) == 0 {
            break;
        }
        if s[i] == b'/' {
            end = true;
            break;
        }
        let attr_name = i;
        // Find end of the attrib name.
        while at(s, i) != 0 && !isspace(s[i]) && s[i] != b'=' {
            i += 1;
        }
        if at(s, i) != 0 {
            s[i] = 0;
            i += 1;
        }
        // Skip until the beginning of the value.
        while at(s, i) != 0 && s[i] != b'"' && s[i] != b'\'' {
            i += 1;
        }
        if at(s, i) == 0 {
            break;
        }
        let quote = s[i];
        i += 1;
        // Store value and find the end of it.
        let value = i;
        while at(s, i) != 0 && s[i] != quote {
            i += 1;
        }
        if at(s, i) != 0 {
            s[i] = 0;
            i += 1;
        }

        // Store only well formed attributes
        attr[nattr] = attr_name;
        attr[nattr + 1] = value;
        nattr += 2;
    }

    // List terminator: the attributes are the first `nattr` strings.
    let s: &[u8] = s;
    let mut strings: [&[u8]; NSVG_XML_MAX_ATTRIBS] = [&[]; NSVG_XML_MAX_ATTRIBS];
    for (string, &index) in strings.iter_mut().zip(&attr[..nattr]) {
        *string = cstr_from(s, index);
    }
    let name = cstr_from(s, name);

    // Call callbacks.
    if start {
        start_element(p, name, &strings[..nattr]);
    }
    if end {
        end_element(p, name);
    }
}

/// `nsvg__parseXML` with nanosvg's callbacks; `input` is modified in place.
fn parse_xml(input: &mut [u8], p: &mut Parser) {
    let mut s = 0;
    let mut mark = 0;
    let mut state = NSVG_XML_CONTENT;
    while at(input, s) != 0 {
        if input[s] == b'<' && state == NSVG_XML_CONTENT {
            // Start of a tag
            input[s] = 0;
            s += 1;
            parse_content(&input[mark..s - 1], p);
            mark = s;
            state = NSVG_XML_TAG;
        } else if input[s] == b'>' && state == NSVG_XML_TAG {
            // Start of a content or new tag.
            input[s] = 0;
            s += 1;
            parse_element(&mut input[mark..s - 1], p);
            mark = s;
            state = NSVG_XML_CONTENT;
        } else {
            s += 1;
        }
    }
}

/* Simple SVG parser. */

const NSVG_MAX_ATTR: usize = 128;

/// `NSVGgradientUnits`.
const NSVG_USER_SPACE: i8 = 0;
const NSVG_OBJECT_SPACE: i8 = 1;

const NSVG_MAX_DASHES: usize = 8;

/// `NSVGunits`.
const NSVG_UNITS_USER: i32 = 0;
const NSVG_UNITS_PX: i32 = 1;
const NSVG_UNITS_PT: i32 = 2;
const NSVG_UNITS_PC: i32 = 3;
const NSVG_UNITS_MM: i32 = 4;
const NSVG_UNITS_CM: i32 = 5;
const NSVG_UNITS_IN: i32 = 6;
const NSVG_UNITS_PERCENT: i32 = 7;
const NSVG_UNITS_EM: i32 = 8;
const NSVG_UNITS_EX: i32 = 9;

/// `NSVGcoordinate`.
#[derive(Debug, Clone, Copy, Default)]
struct Coordinate {
    value: f32,
    units: i32,
}

// `NSVGgradientData`'s union, as indices into `coords`: `linear`
// (`x1, y1, x2, y2`) and `radial` (`cx, cy, r, fx, fy`) share the storage.
const LINEAR_X1: usize = 0;
const LINEAR_Y1: usize = 1;
const LINEAR_X2: usize = 2;
const LINEAR_Y2: usize = 3;
const RADIAL_CX: usize = 0;
const RADIAL_CY: usize = 1;
const RADIAL_R: usize = 2;
const RADIAL_FX: usize = 3;
const RADIAL_FY: usize = 4;

/// `NSVGgradientData`.
#[derive(Debug, Clone)]
struct GradientData {
    id: [u8; 64],
    ref_: [u8; 64],
    kind: i8,
    coords: [Coordinate; 5],
    spread: i8,
    units: i8,
    xform: [f32; 6],
    /// `stops` (`nstops` is its length).
    stops: Vec<GradientStop>,
}

/// `NSVGattrib`.
#[derive(Debug, Clone, Copy)]
struct Attrib {
    id: [u8; 64],
    xform: [f32; 6],
    fill_color: u32,
    stroke_color: u32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    fill_gradient: [u8; 64],
    stroke_gradient: [u8; 64],
    stroke_width: f32,
    stroke_dash_offset: f32,
    stroke_dash_array: [f32; NSVG_MAX_DASHES],
    stroke_dash_count: i32,
    stroke_line_join: i8,
    stroke_line_cap: i8,
    miter_limit: f32,
    fill_rule: i8,
    font_size: f32,
    stop_color: u32,
    stop_opacity: f32,
    stop_offset: f32,
    has_fill: i8,
    has_stroke: i8,
    visible: i8,
}

/// `NSVGparser`.
struct Parser {
    /// `attr[0..=attrHead]`: the attribute stack (at most `NSVG_MAX_ATTR`).
    attr: Vec<Attrib>,
    /// `pts` (`npts` is half its length).
    pts: Vec<f32>,
    /// `plist`, in creation order (the C list is newest first).
    plist: Vec<Path>,
    image: Image,
    /// `gradients`, in creation order (the C list is newest first).
    gradients: Vec<GradientData>,
    view_minx: f32,
    view_miny: f32,
    view_width: f32,
    view_height: f32,
    align_x: i32,
    align_y: i32,
    align_type: i32,
    dpi: f32,
    path_flag: bool,
    defs_flag: bool,
}

fn xform_identity(t: &mut [f32; 6]) {
    t[0] = 1.0;
    t[1] = 0.0;
    t[2] = 0.0;
    t[3] = 1.0;
    t[4] = 0.0;
    t[5] = 0.0;
}

const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn xform_set_translation(t: &mut [f32; 6], tx: f32, ty: f32) {
    t[0] = 1.0;
    t[1] = 0.0;
    t[2] = 0.0;
    t[3] = 1.0;
    t[4] = tx;
    t[5] = ty;
}

fn xform_set_scale(t: &mut [f32; 6], sx: f32, sy: f32) {
    t[0] = sx;
    t[1] = 0.0;
    t[2] = 0.0;
    t[3] = sy;
    t[4] = 0.0;
    t[5] = 0.0;
}

fn xform_set_skew_x(t: &mut [f32; 6], a: f32) {
    t[0] = 1.0;
    t[1] = 0.0;
    t[2] = a.tan();
    t[3] = 1.0;
    t[4] = 0.0;
    t[5] = 0.0;
}

fn xform_set_skew_y(t: &mut [f32; 6], a: f32) {
    t[0] = 1.0;
    t[1] = a.tan();
    t[2] = 0.0;
    t[3] = 1.0;
    t[4] = 0.0;
    t[5] = 0.0;
}

fn xform_set_rotation(t: &mut [f32; 6], a: f32) {
    let cs = a.cos();
    let sn = a.sin();
    t[0] = cs;
    t[1] = sn;
    t[2] = -sn;
    t[3] = cs;
    t[4] = 0.0;
    t[5] = 0.0;
}

pub(crate) fn xform_multiply(t: &mut [f32; 6], s: &[f32; 6]) {
    let t0 = t[0] * s[0] + t[1] * s[2];
    let t2 = t[2] * s[0] + t[3] * s[2];
    let t4 = t[4] * s[0] + t[5] * s[2] + s[4];
    t[1] = t[0] * s[1] + t[1] * s[3];
    t[3] = t[2] * s[1] + t[3] * s[3];
    t[5] = t[4] * s[1] + t[5] * s[3] + s[5];
    t[0] = t0;
    t[2] = t2;
    t[4] = t4;
}

/// `nsvg__xformInverse(inv, t)`. nanosvg quirk kept: a transform that
/// can't be inverted resets `t` to the identity and leaves `inv` as it is.
fn xform_inverse(inv: &mut [f32; 6], t: &mut [f32; 6]) {
    let det = f64::from(t[0]) * f64::from(t[3]) - f64::from(t[2]) * f64::from(t[1]);
    if det > -1e-6 && det < 1e-6 {
        xform_identity(t);
        return;
    }
    let invdet = 1.0 / det;
    inv[0] = (f64::from(t[3]) * invdet) as f32;
    inv[2] = (-f64::from(t[2]) * invdet) as f32;
    inv[4] =
        ((f64::from(t[2]) * f64::from(t[5]) - f64::from(t[3]) * f64::from(t[4])) * invdet) as f32;
    inv[1] = (-f64::from(t[1]) * invdet) as f32;
    inv[3] = (f64::from(t[0]) * invdet) as f32;
    inv[5] =
        ((f64::from(t[1]) * f64::from(t[4]) - f64::from(t[0]) * f64::from(t[5])) * invdet) as f32;
}

fn xform_premultiply(t: &mut [f32; 6], s: &[f32; 6]) {
    let mut s2 = *s;
    xform_multiply(&mut s2, t);
    *t = s2;
}

#[inline]
fn xform_point(x: f32, y: f32, t: &[f32; 6]) -> (f32, f32) {
    (x * t[0] + y * t[2] + t[4], x * t[1] + y * t[3] + t[5])
}

#[inline]
fn xform_vec(x: f32, y: f32, t: &[f32; 6]) -> (f32, f32) {
    (x * t[0] + y * t[2], x * t[1] + y * t[3])
}

const NSVG_EPSILON: f64 = 1e-12;

fn pt_in_bounds(pt: &[f32], bounds: &[f32; 4]) -> bool {
    pt[0] >= bounds[0] && pt[0] <= bounds[2] && pt[1] >= bounds[1] && pt[1] <= bounds[3]
}

fn eval_bezier(t: f64, p0: f64, p1: f64, p2: f64, p3: f64) -> f64 {
    let it = 1.0 - t;
    it * it * it * p0 + 3.0 * it * it * t * p1 + 3.0 * it * t * t * p2 + t * t * t * p3
}

/// `nsvg__curveBounds(bounds, curve)`: `curve` holds the 8 coordinates.
fn curve_bounds(bounds: &mut [f32; 4], curve: &[f32]) {
    let v0 = &curve[0..2];
    let v1 = &curve[2..4];
    let v2 = &curve[4..6];
    let v3 = &curve[6..8];

    // Start the bounding box by end points
    bounds[0] = minf(v0[0], v3[0]);
    bounds[1] = minf(v0[1], v3[1]);
    bounds[2] = maxf(v0[0], v3[0]);
    bounds[3] = maxf(v0[1], v3[1]);

    // Bezier curve fits inside the convex hull of it's control points.
    // If control points are inside the bounds, we're done.
    if pt_in_bounds(v1, bounds) && pt_in_bounds(v2, bounds) {
        return;
    }

    // Add bezier curve inflection points in X and Y.
    for i in 0..2 {
        let (p0, p1, p2, p3) = (
            f64::from(v0[i]),
            f64::from(v1[i]),
            f64::from(v2[i]),
            f64::from(v3[i]),
        );
        let a = -3.0 * p0 + 9.0 * p1 - 9.0 * p2 + 3.0 * p3;
        let b = 6.0 * p0 - 12.0 * p1 + 6.0 * p2;
        let c = 3.0 * p1 - 3.0 * p0;
        let mut roots = [0.0f64; 2];
        let mut count = 0;
        if a.abs() < NSVG_EPSILON {
            if b.abs() > NSVG_EPSILON {
                let t = -c / b;
                if t > NSVG_EPSILON && t < 1.0 - NSVG_EPSILON {
                    roots[count] = t;
                    count += 1;
                }
            }
        } else {
            let b2ac = b * b - 4.0 * c * a;
            if b2ac > NSVG_EPSILON {
                let t = (-b + b2ac.sqrt()) / (2.0 * a);
                if t > NSVG_EPSILON && t < 1.0 - NSVG_EPSILON {
                    roots[count] = t;
                    count += 1;
                }
                let t = (-b - b2ac.sqrt()) / (2.0 * a);
                if t > NSVG_EPSILON && t < 1.0 - NSVG_EPSILON {
                    roots[count] = t;
                    count += 1;
                }
            }
        }
        for &root in &roots[..count] {
            let v = eval_bezier(root, p0, p1, p2, p3);
            bounds[i] = minf(bounds[i], v as f32);
            bounds[2 + i] = maxf(bounds[2 + i], v as f32);
        }
    }
}

/// `nsvg__createParser`.
fn create_parser() -> Parser {
    // Init style
    let attr = Attrib {
        id: [0; 64],
        xform: IDENTITY,
        fill_color: nsvg_rgb(0, 0, 0),
        stroke_color: nsvg_rgb(0, 0, 0),
        opacity: 1.0,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        fill_gradient: [0; 64],
        stroke_gradient: [0; 64],
        stroke_width: 1.0,
        stroke_dash_offset: 0.0,
        stroke_dash_array: [0.0; NSVG_MAX_DASHES],
        stroke_dash_count: 0,
        stroke_line_join: NSVG_JOIN_MITER,
        stroke_line_cap: NSVG_CAP_BUTT,
        miter_limit: 4.0,
        fill_rule: NSVG_FILLRULE_NONZERO,
        font_size: 0.0,
        stop_color: 0,
        stop_opacity: 1.0,
        stop_offset: 0.0,
        has_fill: 1,
        has_stroke: 0,
        visible: 1,
    };

    let mut attrs = Vec::with_capacity(8);
    attrs.push(attr);
    Parser {
        attr: attrs,
        pts: Vec::new(),
        plist: Vec::new(),
        image: Image::default(),
        gradients: Vec::new(),
        view_minx: 0.0,
        view_miny: 0.0,
        view_width: 0.0,
        view_height: 0.0,
        align_x: 0,
        align_y: 0,
        align_type: 0,
        dpi: 0.0,
        path_flag: false,
        defs_flag: false,
    }
}

fn reset_path(p: &mut Parser) {
    p.pts.clear();
}

#[inline]
fn npts(p: &Parser) -> usize {
    p.pts.len() / 2
}

fn add_point(p: &mut Parser, x: f32, y: f32) {
    p.pts.push(x);
    p.pts.push(y);
}

fn move_to(p: &mut Parser, x: f32, y: f32) {
    let n = npts(p);
    if n > 0 {
        p.pts[(n - 1) * 2] = x;
        p.pts[(n - 1) * 2 + 1] = y;
    } else {
        add_point(p, x, y);
    }
}

fn line_to(p: &mut Parser, x: f32, y: f32) {
    let n = npts(p);
    if n > 0 {
        let px = p.pts[(n - 1) * 2];
        let py = p.pts[(n - 1) * 2 + 1];
        let dx = x - px;
        let dy = y - py;
        add_point(p, px + dx / 3.0, py + dy / 3.0);
        add_point(p, x - dx / 3.0, y - dy / 3.0);
        add_point(p, x, y);
    }
}

fn cubic_bez_to(p: &mut Parser, cpx1: f32, cpy1: f32, cpx2: f32, cpy2: f32, x: f32, y: f32) {
    if npts(p) > 0 {
        add_point(p, cpx1, cpy1);
        add_point(p, cpx2, cpy2);
        add_point(p, x, y);
    }
}

#[inline]
fn get_attr(p: &Parser) -> &Attrib {
    p.attr.last().expect("the attribute stack is never empty")
}

#[inline]
fn get_attr_mut(p: &mut Parser) -> &mut Attrib {
    p.attr
        .last_mut()
        .expect("the attribute stack is never empty")
}

fn push_attr(p: &mut Parser) {
    if p.attr.len() < NSVG_MAX_ATTR {
        let top = *get_attr(p);
        p.attr.push(top);
    }
}

fn pop_attr(p: &mut Parser) {
    if p.attr.len() > 1 {
        p.attr.pop();
    }
}

fn actual_orig_x(p: &Parser) -> f32 {
    p.view_minx
}

fn actual_orig_y(p: &Parser) -> f32 {
    p.view_miny
}

fn actual_width(p: &Parser) -> f32 {
    p.view_width
}

fn actual_height(p: &Parser) -> f32 {
    p.view_height
}

fn actual_length(p: &Parser) -> f32 {
    let w = actual_width(p);
    let h = actual_height(p);
    (w * w + h * h).sqrt() / 2.0f32.sqrt()
}

fn convert_to_pixels(p: &Parser, c: Coordinate, orig: f32, length: f32) -> f32 {
    let attr = get_attr(p);
    match c.units {
        NSVG_UNITS_USER => c.value,
        NSVG_UNITS_PX => c.value,
        NSVG_UNITS_PT => c.value / 72.0 * p.dpi,
        NSVG_UNITS_PC => c.value / 6.0 * p.dpi,
        NSVG_UNITS_MM => c.value / 25.4 * p.dpi,
        NSVG_UNITS_CM => c.value / 2.54 * p.dpi,
        NSVG_UNITS_IN => c.value * p.dpi,
        NSVG_UNITS_EM => c.value * attr.font_size,
        NSVG_UNITS_EX => c.value * attr.font_size * 0.52, // x-height of Helvetica.
        NSVG_UNITS_PERCENT => orig + c.value / 100.0 * length,
        _ => c.value,
    }
}

/// The most recently defined gradient named `id` (the C list is newest
/// first).
fn find_gradient_data<'a>(p: &'a Parser, id: &[u8]) -> Option<&'a GradientData> {
    if id.is_empty() {
        return None;
    }
    p.gradients.iter().rev().find(|grad| cstr(&grad.id) == id)
}

/// `nsvg__createGradient`: `None` leaves `paint_type` unchanged.
fn create_gradient(
    p: &Parser,
    id: &[u8],
    local_bounds: &[f32; 4],
    xform: &[f32; 6],
    paint_type: &mut i8,
) -> Option<Box<Gradient>> {
    let data = find_gradient_data(p, id)?;

    // TODO: use ref to fill in all unset values too.
    let mut stops: Option<&[GradientStop]> = None;
    let mut reference = Some(data);
    let mut ref_iter = 0;
    while let Some(r) = reference {
        if stops.is_none() && !r.stops.is_empty() {
            stops = Some(&r.stops);
            break;
        }
        let next_ref = find_gradient_data(p, cstr(&r.ref_));
        if next_ref.is_some_and(|next| std::ptr::eq(next, r)) {
            break; // prevent infite loops on malformed data
        }
        reference = next_ref;
        ref_iter += 1;
        if ref_iter > 32 {
            break; // prevent infite loops on malformed data
        }
    }
    let stops = stops?;

    let mut grad = Box::new(Gradient::default());

    // The shape width and height.
    let (ox, oy, sw, sh) = if data.units == NSVG_OBJECT_SPACE {
        (
            local_bounds[0],
            local_bounds[1],
            local_bounds[2] - local_bounds[0],
            local_bounds[3] - local_bounds[1],
        )
    } else {
        (
            actual_orig_x(p),
            actual_orig_y(p),
            actual_width(p),
            actual_height(p),
        )
    };
    let sl = (sw * sw + sh * sh).sqrt() / 2.0f32.sqrt();

    if data.kind == NSVG_PAINT_LINEAR_GRADIENT {
        let x1 = convert_to_pixels(p, data.coords[LINEAR_X1], ox, sw);
        let y1 = convert_to_pixels(p, data.coords[LINEAR_Y1], oy, sh);
        let x2 = convert_to_pixels(p, data.coords[LINEAR_X2], ox, sw);
        let y2 = convert_to_pixels(p, data.coords[LINEAR_Y2], oy, sh);
        // Calculate transform aligned to the line
        let dx = x2 - x1;
        let dy = y2 - y1;
        grad.xform[0] = dy;
        grad.xform[1] = -dx;
        grad.xform[2] = dx;
        grad.xform[3] = dy;
        grad.xform[4] = x1;
        grad.xform[5] = y1;
    } else {
        let cx = convert_to_pixels(p, data.coords[RADIAL_CX], ox, sw);
        let cy = convert_to_pixels(p, data.coords[RADIAL_CY], oy, sh);
        let fx = convert_to_pixels(p, data.coords[RADIAL_FX], ox, sw);
        let fy = convert_to_pixels(p, data.coords[RADIAL_FY], oy, sh);
        let r = convert_to_pixels(p, data.coords[RADIAL_R], 0.0, sl);
        // Calculate transform aligned to the circle
        grad.xform[0] = r;
        grad.xform[1] = 0.0;
        grad.xform[2] = 0.0;
        grad.xform[3] = r;
        grad.xform[4] = cx;
        grad.xform[5] = cy;
        grad.fx = fx / r;
        grad.fy = fy / r;
    }

    xform_multiply(&mut grad.xform, &data.xform);
    xform_multiply(&mut grad.xform, xform);

    grad.spread = data.spread;
    grad.stops = stops.to_vec();

    *paint_type = data.kind;

    Some(grad)
}

fn get_average_scale(t: &[f32; 6]) -> f32 {
    let sx = (t[0] * t[0] + t[2] * t[2]).sqrt();
    let sy = (t[1] * t[1] + t[3] * t[3]).sqrt();
    (sx + sy) * 0.5
}

fn get_local_bounds(bounds: &mut [f32; 4], shape: &Shape, xform: &[f32; 6]) {
    let mut curve = [0.0f32; 8];
    let mut curve_bounds_ = [0.0f32; 4];
    let mut first = true;
    for path in &shape.paths {
        (curve[0], curve[1]) = xform_point(path.pts[0], path.pts[1], xform);
        let mut i = 0;
        while i + 1 < path.npts as usize {
            (curve[2], curve[3]) =
                xform_point(path.pts[(i + 1) * 2], path.pts[(i + 1) * 2 + 1], xform);
            (curve[4], curve[5]) =
                xform_point(path.pts[(i + 2) * 2], path.pts[(i + 2) * 2 + 1], xform);
            (curve[6], curve[7]) =
                xform_point(path.pts[(i + 3) * 2], path.pts[(i + 3) * 2 + 1], xform);
            curve_bounds(&mut curve_bounds_, &curve);
            if first {
                *bounds = curve_bounds_;
                first = false;
            } else {
                bounds[0] = minf(bounds[0], curve_bounds_[0]);
                bounds[1] = minf(bounds[1], curve_bounds_[1]);
                bounds[2] = maxf(bounds[2], curve_bounds_[2]);
                bounds[3] = maxf(bounds[3], curve_bounds_[3]);
            }
            curve[0] = curve[6];
            curve[1] = curve[7];
            i += 3;
        }
    }
}

fn add_shape(p: &mut Parser) {
    if p.plist.is_empty() {
        return;
    }

    let attr = *get_attr(p);
    let scale = get_average_scale(&attr.xform);
    let mut shape = Shape {
        id: attr.id,
        fill: Paint::default(),
        stroke: Paint::default(),
        opacity: attr.opacity,
        stroke_width: attr.stroke_width * scale,
        stroke_dash_offset: attr.stroke_dash_offset * scale,
        stroke_dash_array: [0.0; 8],
        stroke_dash_count: attr.stroke_dash_count as i8,
        stroke_line_join: attr.stroke_line_join,
        stroke_line_cap: attr.stroke_line_cap,
        miter_limit: attr.miter_limit,
        fill_rule: attr.fill_rule,
        flags: 0,
        bounds: [0.0; 4],
        fill_gradient: attr.fill_gradient,
        stroke_gradient: attr.stroke_gradient,
        xform: attr.xform,
        paths: Vec::new(),
    };
    let count = attr.stroke_dash_count as usize;
    for (dash, &attr_dash) in shape.stroke_dash_array[..count]
        .iter_mut()
        .zip(&attr.stroke_dash_array)
    {
        *dash = attr_dash * scale;
    }

    // The C list is newest first.
    shape.paths = std::mem::take(&mut p.plist);
    shape.paths.reverse();

    // Calculate shape bounds
    shape.bounds = shape.paths[0].bounds;
    for path in &shape.paths[1..] {
        shape.bounds[0] = minf(shape.bounds[0], path.bounds[0]);
        shape.bounds[1] = minf(shape.bounds[1], path.bounds[1]);
        shape.bounds[2] = maxf(shape.bounds[2], path.bounds[2]);
        shape.bounds[3] = maxf(shape.bounds[3], path.bounds[3]);
    }

    // Set fill
    if attr.has_fill == 0 {
        shape.fill.kind = NSVG_PAINT_NONE;
    } else if attr.has_fill == 1 {
        shape.fill.kind = NSVG_PAINT_COLOR;
        shape.fill.color = attr.fill_color;
        shape.fill.color |= ((attr.fill_opacity * 255.0) as u32) << 24;
    } else if attr.has_fill == 2 {
        shape.fill.kind = NSVG_PAINT_UNDEF;
    }

    // Set stroke
    if attr.has_stroke == 0 {
        shape.stroke.kind = NSVG_PAINT_NONE;
    } else if attr.has_stroke == 1 {
        shape.stroke.kind = NSVG_PAINT_COLOR;
        shape.stroke.color = attr.stroke_color;
        shape.stroke.color |= ((attr.stroke_opacity * 255.0) as u32) << 24;
    } else if attr.has_stroke == 2 {
        shape.stroke.kind = NSVG_PAINT_UNDEF;
    }

    // Set flags
    shape.flags = if attr.visible != 0 {
        NSVG_FLAGS_VISIBLE
    } else {
        0x00
    };

    // Add to tail
    p.image.shapes.push(shape);
}

fn add_path(p: &mut Parser, closed: bool) {
    if npts(p) < 4 {
        return;
    }

    if closed {
        let (x, y) = (p.pts[0], p.pts[1]);
        line_to(p, x, y);
    }

    // Expect 1 + N*3 points (N = number of cubic bezier segments).
    let n = npts(p);
    if (n % 3) != 1 {
        return;
    }

    let xform = get_attr(p).xform;
    let mut path = Path {
        pts: Vec::with_capacity(n * 2),
        npts: n as i32,
        closed,
        bounds: [0.0; 4],
    };

    // Transform path.
    for pt in p.pts.as_chunks::<2>().0 {
        let (x, y) = xform_point(pt[0], pt[1], &xform);
        path.pts.push(x);
        path.pts.push(y);
    }

    // Find bounds
    let mut bounds = [0.0f32; 4];
    let mut i = 0;
    while i + 1 < n {
        curve_bounds(&mut bounds, &path.pts[i * 2..i * 2 + 8]);
        if i == 0 {
            path.bounds = bounds;
        } else {
            path.bounds[0] = minf(path.bounds[0], bounds[0]);
            path.bounds[1] = minf(path.bounds[1], bounds[1]);
            path.bounds[2] = maxf(path.bounds[2], bounds[2]);
            path.bounds[3] = maxf(path.bounds[3], bounds[3]);
        }
        i += 3;
    }

    p.plist.push(path);
}

/// `strtoll(s + i, &end, 10)` / `strtol`: the value (saturated) and the
/// index after it (`i` when there are no digits).
fn strtoll(s: &[u8], i: usize) -> (i64, usize) {
    let mut j = i;
    while c_isspace(at(s, j)) {
        j += 1;
    }
    let negative = at(s, j) == b'-';
    if at(s, j) == b'-' || at(s, j) == b'+' {
        j += 1;
    }
    if !isdigit(at(s, j)) {
        return (0, i);
    }
    // Accumulated as a negative number, like the C library, so i64::MIN
    // is reached.
    let mut value: i64 = 0;
    let mut overflow = false;
    while isdigit(at(s, j)) {
        let digit = i64::from(at(s, j) - b'0');
        match value.checked_mul(10).and_then(|v| v.checked_sub(digit)) {
            Some(v) => value = v,
            None => overflow = true,
        }
        j += 1;
    }
    let value = if overflow {
        if negative { i64::MIN } else { i64::MAX }
    } else if negative {
        value
    } else {
        value.checked_neg().unwrap_or(i64::MAX)
    };
    (value, j)
}

/// `pow(10.0, e)` from the C library.
#[inline]
fn pow10(e: f64) -> f64 {
    10f64.powf(e)
}

/// `nsvg__atof`.
// We roll our own string to float because the std library one uses locale and messes things up.
fn atof(s: &[u8]) -> f64 {
    let mut cur = 0;
    let mut res = 0.0f64;
    let mut sign = 1.0f64;
    let mut has_int_part = false;
    let mut has_frac_part = false;

    // Parse optional sign
    if at(s, cur) == b'+' {
        cur += 1;
    } else if at(s, cur) == b'-' {
        sign = -1.0;
        cur += 1;
    }

    // Parse integer part
    if isdigit(at(s, cur)) {
        // Parse digit sequence
        let (int_part, end) = strtoll(s, cur);
        if cur != end {
            res = int_part as f64;
            has_int_part = true;
            cur = end;
        }
    }

    // Parse fractional part.
    if at(s, cur) == b'.' {
        cur += 1; // Skip '.'
        if isdigit(at(s, cur)) {
            // Parse digit sequence
            let (frac_part, end) = strtoll(s, cur);
            if cur != end {
                res += frac_part as f64 / pow10((end - cur) as f64);
                has_frac_part = true;
                cur = end;
            }
        }
    }

    // A valid number should have integer or fractional part.
    if !has_int_part && !has_frac_part {
        return 0.0;
    }

    // Parse optional exponent
    if at(s, cur) == b'e' || at(s, cur) == b'E' {
        cur += 1; // skip 'E'
        let (exp_part, end) = strtoll(s, cur); // Parse digit sequence with sign
        if cur != end {
            res *= pow10(exp_part as f64);
        }
    }

    res * sign
}

/// `nsvg__parseNumber(s, it, 64)`: copies the number at `s[i..]` into
/// `it` (at most 63 bytes, terminated) and returns the index after it.
fn parse_number(s: &[u8], mut i: usize, it: &mut [u8; 64]) -> usize {
    let last = it.len() - 1;
    let mut n = 0;

    // sign
    if at(s, i) == b'-' || at(s, i) == b'+' {
        if n < last {
            it[n] = s[i];
            n += 1;
        }
        i += 1;
    }
    // integer part
    while at(s, i) != 0 && isdigit(s[i]) {
        if n < last {
            it[n] = s[i];
            n += 1;
        }
        i += 1;
    }
    if at(s, i) == b'.' {
        // decimal point
        if n < last {
            it[n] = s[i];
            n += 1;
        }
        i += 1;
        // fraction part
        while at(s, i) != 0 && isdigit(s[i]) {
            if n < last {
                it[n] = s[i];
                n += 1;
            }
            i += 1;
        }
    }
    // exponent
    if (at(s, i) == b'e' || at(s, i) == b'E') && (at(s, i + 1) != b'm' && at(s, i + 1) != b'x') {
        if n < last {
            it[n] = s[i];
            n += 1;
        }
        i += 1;
        if at(s, i) == b'-' || at(s, i) == b'+' {
            if n < last {
                it[n] = s[i];
                n += 1;
            }
            i += 1;
        }
        while at(s, i) != 0 && isdigit(s[i]) {
            if n < last {
                it[n] = s[i];
                n += 1;
            }
            i += 1;
        }
    }
    it[n] = 0;

    i
}

fn get_next_path_item_when_arc_flag(s: &[u8], mut i: usize, it: &mut [u8; 64]) -> usize {
    it[0] = 0;
    while at(s, i) != 0 && (isspace(s[i]) || s[i] == b',') {
        i += 1;
    }
    if at(s, i) == 0 {
        return i;
    }
    if s[i] == b'0' || s[i] == b'1' {
        it[0] = s[i];
        i += 1;
        it[1] = 0;
        return i;
    }
    i
}

fn get_next_path_item(s: &[u8], mut i: usize, it: &mut [u8; 64]) -> usize {
    it[0] = 0;
    // Skip white spaces and commas
    while at(s, i) != 0 && (isspace(s[i]) || s[i] == b',') {
        i += 1;
    }
    if at(s, i) == 0 {
        return i;
    }
    if s[i] == b'-' || s[i] == b'+' || s[i] == b'.' || isdigit(s[i]) {
        i = parse_number(s, i, it);
    } else {
        // Parse command
        it[0] = s[i];
        i += 1;
        it[1] = 0;
        return i;
    }

    i
}

/// One glibc `sscanf` integer conversion (`%Nx`, `%u`) at `s[*i..]`:
/// leading whitespace, sign, the `0x` prefix of hexadecimal numbers, then
/// digits, at most `width` characters; the value is `strtoul`'s, truncated
/// to `unsigned int`. `None`: no number (the conversion fails).
fn scan_unsigned(s: &[u8], i: &mut usize, width: Option<usize>, base: u32) -> Option<u32> {
    // Eat whitespace.
    while c_isspace(at(s, *i)) {
        *i += 1;
    }
    if at(s, *i) == 0 {
        return None; // input failure
    }
    // -1: no width
    let mut width = width.map_or(-1i64, |w| w as i64);
    let mut negative = false;
    let mut digits = 0usize;
    // strtoul: saturated at ULONG_MAX
    let mut value: Option<u64> = Some(0);
    let mut push = |d: u32| {
        digits += 1;
        value = value
            .and_then(|v| v.checked_mul(u64::from(base)))
            .and_then(|v| v.checked_add(u64::from(d)));
    };

    // Check for a sign.
    if at(s, *i) == b'-' || at(s, *i) == b'+' {
        negative = at(s, *i) == b'-';
        if width > 0 {
            width -= 1;
        }
        *i += 1;
    }

    // Look for a leading indication of base.
    if width != 0 && at(s, *i) == b'0' {
        if width > 0 {
            width -= 1;
        }
        push(0);
        *i += 1;
        if width != 0 && at(s, *i).eq_ignore_ascii_case(&b'x') && base == 16 {
            if width > 0 {
                width -= 1;
            }
            *i += 1;
        }
    }

    // Read the number into workspace.
    while width != 0 {
        let Some(d) = char::from(at(s, *i)).to_digit(base) else {
            break;
        };
        push(d);
        if width > 0 {
            width -= 1;
        }
        *i += 1;
    }

    if digits == 0 {
        return None; // There was no number.
    }
    let value = match value {
        Some(v) if negative => v.wrapping_neg(),
        Some(v) => v,
        None => u64::MAX,
    };
    // *ARG (unsigned int *) = (unsigned int) num.ul
    Some(value as u32)
}

/// A literal character of a `sscanf` format.
fn scan_literal(s: &[u8], i: &mut usize, c: u8) -> bool {
    if at(s, *i) == c {
        *i += 1;
        true
    } else {
        false
    }
}

/// `sscanf(str, "#%Nx%Nx%Nx", &r, &g, &b) == 3`.
fn scan_hex3(s: &[u8], width: usize) -> Option<[u32; 3]> {
    let mut i = 0;
    if !scan_literal(s, &mut i, b'#') {
        return None;
    }
    let mut out = [0u32; 3];
    for v in &mut out {
        *v = scan_unsigned(s, &mut i, Some(width), 16)?;
    }
    Some(out)
}

/// `sscanf(str, "rgb(%u, %u, %u)", ...) == 3`.
fn scan_rgb(s: &[u8]) -> Option<[u32; 3]> {
    let mut i = 0;
    for &c in b"rgb(" {
        if !scan_literal(s, &mut i, c) {
            return None;
        }
    }
    let mut out = [0u32; 3];
    for (n, v) in out.iter_mut().enumerate() {
        if n > 0 {
            // ", ": the comma, then any whitespace
            if !scan_literal(s, &mut i, b',') {
                return None;
            }
            while c_isspace(at(s, i)) {
                i += 1;
            }
        }
        *v = scan_unsigned(s, &mut i, None, 10)?;
    }
    // The closing ')' is matched after the three conversions: it doesn't
    // change the count.
    Some(out)
}

fn parse_color_hex(s: &[u8]) -> u32 {
    if let Some([r, g, b]) = scan_hex3(s, 2) {
        // 2 digit hex
        return nsvg_rgb(r, g, b);
    }
    if let Some([r, g, b]) = scan_hex3(s, 1) {
        // 1 digit hex, e.g. #abc -> 0xccbbaa
        return nsvg_rgb(r.wrapping_mul(17), g.wrapping_mul(17), b.wrapping_mul(17)); // same effect as (r<<4|r), (g<<4|g), ..
    }
    nsvg_rgb(128, 128, 128)
}

/// `nsvg__parseColorRGB`.
// Parse rgb color. The pointer 'str' must point at "rgb(" (4+ characters).
// This function returns gray (rgb(128, 128, 128) == '#808080') on parse errors
// for backwards compatibility. Note: other image viewers return black instead.
fn parse_color_rgb(s: &[u8]) -> u32 {
    let mut rgbi = [0u32; 3];
    let mut rgbf = [0.0f32; 3];
    // try decimal integers first
    if let Some(values) = scan_rgb(s) {
        rgbi = values;
    } else {
        // integers failed, try percent values (float, locale independent)
        let delimiter = *b",,)";
        let mut j = 4; // skip "rgb("
        let mut i = 0;
        while i < 3 {
            while at(s, j) != 0 && isspace(s[j]) {
                j += 1; // skip leading spaces
            }
            if at(s, j) == b'+' {
                j += 1; // skip '+' (don't allow '-')
            }
            if at(s, j) == 0 {
                break;
            }
            rgbf[i] = atof(&s[j..]) as f32;

            // Note 1: it would be great if nsvg__atof() returned how many
            // bytes it consumed but it doesn't. We need to skip the number,
            // the '%' character, spaces, and the delimiter ',' or ')'.

            // Note 2: The following code does not allow values like "33.%",
            // i.e. a decimal point w/o fractional part, but this is consistent
            // with other image viewers, e.g. firefox, chrome, eog, gimp.

            while at(s, j) != 0 && isdigit(s[j]) {
                j += 1; // skip integer part
            }
            if at(s, j) == b'.' {
                j += 1;
                if !isdigit(at(s, j)) {
                    break; // error: no digit after '.'
                }
                while at(s, j) != 0 && isdigit(s[j]) {
                    j += 1; // skip fractional part
                }
            }
            if at(s, j) == b'%' {
                j += 1;
            } else {
                break;
            }
            while at(s, j) != 0 && isspace(s[j]) {
                j += 1;
            }
            if at(s, j) == delimiter[i] {
                j += 1;
            } else {
                break;
            }
            i += 1;
        }
        if i == 3 {
            rgbi[0] = (rgbf[0] * 2.55).round() as u32;
            rgbi[1] = (rgbf[1] * 2.55).round() as u32;
            rgbi[2] = (rgbf[2] * 2.55).round() as u32;
        } else {
            rgbi = [128, 128, 128];
        }
    }
    // clip values as the CSS spec requires
    for v in &mut rgbi {
        if *v > 255 {
            *v = 255;
        }
    }
    nsvg_rgb(rgbi[0], rgbi[1], rgbi[2])
}

/// `NSVGNamedColor nsvg__colors[]` (with `NANOSVG_ALL_COLOR_KEYWORDS`).
static COLORS: &[(&[u8], u32)] = &[
    (b"red", nsvg_rgb(255, 0, 0)),
    (b"green", nsvg_rgb(0, 128, 0)),
    (b"blue", nsvg_rgb(0, 0, 255)),
    (b"yellow", nsvg_rgb(255, 255, 0)),
    (b"cyan", nsvg_rgb(0, 255, 255)),
    (b"magenta", nsvg_rgb(255, 0, 255)),
    (b"black", nsvg_rgb(0, 0, 0)),
    (b"grey", nsvg_rgb(128, 128, 128)),
    (b"gray", nsvg_rgb(128, 128, 128)),
    (b"white", nsvg_rgb(255, 255, 255)),
    (b"aliceblue", nsvg_rgb(240, 248, 255)),
    (b"antiquewhite", nsvg_rgb(250, 235, 215)),
    (b"aqua", nsvg_rgb(0, 255, 255)),
    (b"aquamarine", nsvg_rgb(127, 255, 212)),
    (b"azure", nsvg_rgb(240, 255, 255)),
    (b"beige", nsvg_rgb(245, 245, 220)),
    (b"bisque", nsvg_rgb(255, 228, 196)),
    (b"blanchedalmond", nsvg_rgb(255, 235, 205)),
    (b"blueviolet", nsvg_rgb(138, 43, 226)),
    (b"brown", nsvg_rgb(165, 42, 42)),
    (b"burlywood", nsvg_rgb(222, 184, 135)),
    (b"cadetblue", nsvg_rgb(95, 158, 160)),
    (b"chartreuse", nsvg_rgb(127, 255, 0)),
    (b"chocolate", nsvg_rgb(210, 105, 30)),
    (b"coral", nsvg_rgb(255, 127, 80)),
    (b"cornflowerblue", nsvg_rgb(100, 149, 237)),
    (b"cornsilk", nsvg_rgb(255, 248, 220)),
    (b"crimson", nsvg_rgb(220, 20, 60)),
    (b"darkblue", nsvg_rgb(0, 0, 139)),
    (b"darkcyan", nsvg_rgb(0, 139, 139)),
    (b"darkgoldenrod", nsvg_rgb(184, 134, 11)),
    (b"darkgray", nsvg_rgb(169, 169, 169)),
    (b"darkgreen", nsvg_rgb(0, 100, 0)),
    (b"darkgrey", nsvg_rgb(169, 169, 169)),
    (b"darkkhaki", nsvg_rgb(189, 183, 107)),
    (b"darkmagenta", nsvg_rgb(139, 0, 139)),
    (b"darkolivegreen", nsvg_rgb(85, 107, 47)),
    (b"darkorange", nsvg_rgb(255, 140, 0)),
    (b"darkorchid", nsvg_rgb(153, 50, 204)),
    (b"darkred", nsvg_rgb(139, 0, 0)),
    (b"darksalmon", nsvg_rgb(233, 150, 122)),
    (b"darkseagreen", nsvg_rgb(143, 188, 143)),
    (b"darkslateblue", nsvg_rgb(72, 61, 139)),
    (b"darkslategray", nsvg_rgb(47, 79, 79)),
    (b"darkslategrey", nsvg_rgb(47, 79, 79)),
    (b"darkturquoise", nsvg_rgb(0, 206, 209)),
    (b"darkviolet", nsvg_rgb(148, 0, 211)),
    (b"deeppink", nsvg_rgb(255, 20, 147)),
    (b"deepskyblue", nsvg_rgb(0, 191, 255)),
    (b"dimgray", nsvg_rgb(105, 105, 105)),
    (b"dimgrey", nsvg_rgb(105, 105, 105)),
    (b"dodgerblue", nsvg_rgb(30, 144, 255)),
    (b"firebrick", nsvg_rgb(178, 34, 34)),
    (b"floralwhite", nsvg_rgb(255, 250, 240)),
    (b"forestgreen", nsvg_rgb(34, 139, 34)),
    (b"fuchsia", nsvg_rgb(255, 0, 255)),
    (b"gainsboro", nsvg_rgb(220, 220, 220)),
    (b"ghostwhite", nsvg_rgb(248, 248, 255)),
    (b"gold", nsvg_rgb(255, 215, 0)),
    (b"goldenrod", nsvg_rgb(218, 165, 32)),
    (b"greenyellow", nsvg_rgb(173, 255, 47)),
    (b"honeydew", nsvg_rgb(240, 255, 240)),
    (b"hotpink", nsvg_rgb(255, 105, 180)),
    (b"indianred", nsvg_rgb(205, 92, 92)),
    (b"indigo", nsvg_rgb(75, 0, 130)),
    (b"ivory", nsvg_rgb(255, 255, 240)),
    (b"khaki", nsvg_rgb(240, 230, 140)),
    (b"lavender", nsvg_rgb(230, 230, 250)),
    (b"lavenderblush", nsvg_rgb(255, 240, 245)),
    (b"lawngreen", nsvg_rgb(124, 252, 0)),
    (b"lemonchiffon", nsvg_rgb(255, 250, 205)),
    (b"lightblue", nsvg_rgb(173, 216, 230)),
    (b"lightcoral", nsvg_rgb(240, 128, 128)),
    (b"lightcyan", nsvg_rgb(224, 255, 255)),
    (b"lightgoldenrodyellow", nsvg_rgb(250, 250, 210)),
    (b"lightgray", nsvg_rgb(211, 211, 211)),
    (b"lightgreen", nsvg_rgb(144, 238, 144)),
    (b"lightgrey", nsvg_rgb(211, 211, 211)),
    (b"lightpink", nsvg_rgb(255, 182, 193)),
    (b"lightsalmon", nsvg_rgb(255, 160, 122)),
    (b"lightseagreen", nsvg_rgb(32, 178, 170)),
    (b"lightskyblue", nsvg_rgb(135, 206, 250)),
    (b"lightslategray", nsvg_rgb(119, 136, 153)),
    (b"lightslategrey", nsvg_rgb(119, 136, 153)),
    (b"lightsteelblue", nsvg_rgb(176, 196, 222)),
    (b"lightyellow", nsvg_rgb(255, 255, 224)),
    (b"lime", nsvg_rgb(0, 255, 0)),
    (b"limegreen", nsvg_rgb(50, 205, 50)),
    (b"linen", nsvg_rgb(250, 240, 230)),
    (b"maroon", nsvg_rgb(128, 0, 0)),
    (b"mediumaquamarine", nsvg_rgb(102, 205, 170)),
    (b"mediumblue", nsvg_rgb(0, 0, 205)),
    (b"mediumorchid", nsvg_rgb(186, 85, 211)),
    (b"mediumpurple", nsvg_rgb(147, 112, 219)),
    (b"mediumseagreen", nsvg_rgb(60, 179, 113)),
    (b"mediumslateblue", nsvg_rgb(123, 104, 238)),
    (b"mediumspringgreen", nsvg_rgb(0, 250, 154)),
    (b"mediumturquoise", nsvg_rgb(72, 209, 204)),
    (b"mediumvioletred", nsvg_rgb(199, 21, 133)),
    (b"midnightblue", nsvg_rgb(25, 25, 112)),
    (b"mintcream", nsvg_rgb(245, 255, 250)),
    (b"mistyrose", nsvg_rgb(255, 228, 225)),
    (b"moccasin", nsvg_rgb(255, 228, 181)),
    (b"navajowhite", nsvg_rgb(255, 222, 173)),
    (b"navy", nsvg_rgb(0, 0, 128)),
    (b"oldlace", nsvg_rgb(253, 245, 230)),
    (b"olive", nsvg_rgb(128, 128, 0)),
    (b"olivedrab", nsvg_rgb(107, 142, 35)),
    (b"orange", nsvg_rgb(255, 165, 0)),
    (b"orangered", nsvg_rgb(255, 69, 0)),
    (b"orchid", nsvg_rgb(218, 112, 214)),
    (b"palegoldenrod", nsvg_rgb(238, 232, 170)),
    (b"palegreen", nsvg_rgb(152, 251, 152)),
    (b"paleturquoise", nsvg_rgb(175, 238, 238)),
    (b"palevioletred", nsvg_rgb(219, 112, 147)),
    (b"papayawhip", nsvg_rgb(255, 239, 213)),
    (b"peachpuff", nsvg_rgb(255, 218, 185)),
    (b"peru", nsvg_rgb(205, 133, 63)),
    (b"pink", nsvg_rgb(255, 192, 203)),
    (b"plum", nsvg_rgb(221, 160, 221)),
    (b"powderblue", nsvg_rgb(176, 224, 230)),
    (b"purple", nsvg_rgb(128, 0, 128)),
    (b"rosybrown", nsvg_rgb(188, 143, 143)),
    (b"royalblue", nsvg_rgb(65, 105, 225)),
    (b"saddlebrown", nsvg_rgb(139, 69, 19)),
    (b"salmon", nsvg_rgb(250, 128, 114)),
    (b"sandybrown", nsvg_rgb(244, 164, 96)),
    (b"seagreen", nsvg_rgb(46, 139, 87)),
    (b"seashell", nsvg_rgb(255, 245, 238)),
    (b"sienna", nsvg_rgb(160, 82, 45)),
    (b"silver", nsvg_rgb(192, 192, 192)),
    (b"skyblue", nsvg_rgb(135, 206, 235)),
    (b"slateblue", nsvg_rgb(106, 90, 205)),
    (b"slategray", nsvg_rgb(112, 128, 144)),
    (b"slategrey", nsvg_rgb(112, 128, 144)),
    (b"snow", nsvg_rgb(255, 250, 250)),
    (b"springgreen", nsvg_rgb(0, 255, 127)),
    (b"steelblue", nsvg_rgb(70, 130, 180)),
    (b"tan", nsvg_rgb(210, 180, 140)),
    (b"teal", nsvg_rgb(0, 128, 128)),
    (b"thistle", nsvg_rgb(216, 191, 216)),
    (b"tomato", nsvg_rgb(255, 99, 71)),
    (b"turquoise", nsvg_rgb(64, 224, 208)),
    (b"violet", nsvg_rgb(238, 130, 238)),
    (b"wheat", nsvg_rgb(245, 222, 179)),
    (b"whitesmoke", nsvg_rgb(245, 245, 245)),
    (b"yellowgreen", nsvg_rgb(154, 205, 50)),
];

fn parse_color_name(s: &[u8]) -> u32 {
    for &(name, color) in COLORS {
        if name == s {
            return color;
        }
    }

    nsvg_rgb(128, 128, 128)
}

fn parse_color(s: &[u8]) -> u32 {
    let mut i = 0;
    while at(s, i) == b' ' {
        i += 1;
    }
    let s = &s[i.min(s.len())..];
    let len = s.len();
    if len >= 1 && s[0] == b'#' {
        parse_color_hex(s)
    } else if len >= 4 && s[0] == b'r' && s[1] == b'g' && s[2] == b'b' && s[3] == b'(' {
        parse_color_rgb(s)
    } else {
        parse_color_name(s)
    }
}

fn parse_opacity(s: &[u8]) -> f32 {
    // if (val < 0.0f) val = 0.0f; if (val > 1.0f) val = 1.0f; (NaN kept)
    (atof(s) as f32).clamp(0.0, 1.0)
}

fn parse_miter_limit(s: &[u8]) -> f32 {
    let mut val = atof(s) as f32;
    if val < 0.0 {
        val = 0.0;
    }
    val
}

fn parse_units(units: &[u8]) -> i32 {
    let (u0, u1) = (at(units, 0), at(units, 1));
    if u0 == b'p' && u1 == b'x' {
        NSVG_UNITS_PX
    } else if u0 == b'p' && u1 == b't' {
        NSVG_UNITS_PT
    } else if u0 == b'p' && u1 == b'c' {
        NSVG_UNITS_PC
    } else if u0 == b'm' && u1 == b'm' {
        NSVG_UNITS_MM
    } else if u0 == b'c' && u1 == b'm' {
        NSVG_UNITS_CM
    } else if u0 == b'i' && u1 == b'n' {
        NSVG_UNITS_IN
    } else if u0 == b'%' {
        NSVG_UNITS_PERCENT
    } else if u0 == b'e' && u1 == b'm' {
        NSVG_UNITS_EM
    } else if u0 == b'e' && u1 == b'x' {
        NSVG_UNITS_EX
    } else {
        NSVG_UNITS_USER
    }
}

fn is_coordinate(s: &[u8]) -> bool {
    let mut i = 0;
    // optional sign
    if at(s, i) == b'-' || at(s, i) == b'+' {
        i += 1;
    }
    // must have at least one digit, or start by a dot
    isdigit(at(s, i)) || at(s, i) == b'.'
}

fn parse_coordinate_raw(s: &[u8]) -> Coordinate {
    let mut buf = [0u8; 64];
    let end = parse_number(s, 0, &mut buf);
    Coordinate {
        units: parse_units(&s[end.min(s.len())..]),
        value: atof(cstr(&buf)) as f32,
    }
}

fn coord(v: f32, units: i32) -> Coordinate {
    Coordinate { value: v, units }
}

fn parse_coordinate(p: &Parser, s: &[u8], orig: f32, length: f32) -> f32 {
    let coord = parse_coordinate_raw(s);
    convert_to_pixels(p, coord, orig, length)
}

/// `nsvg__parseTransformArgs`: the number of arguments read is `na`.
fn parse_transform_args(s: &[u8], args: &mut [f32], na: &mut usize) -> i32 {
    let max_na = args.len();
    *na = 0;
    let mut ptr = 0;
    while at(s, ptr) != 0 && at(s, ptr) != b'(' {
        ptr += 1;
    }
    if at(s, ptr) == 0 {
        return 1;
    }
    let mut end = ptr;
    while at(s, end) != 0 && at(s, end) != b')' {
        end += 1;
    }
    if at(s, end) == 0 {
        return 1;
    }

    let mut it = [0u8; 64];
    while ptr < end {
        let c = s[ptr];
        if c == b'-' || c == b'+' || c == b'.' || isdigit(c) {
            if *na >= max_na {
                return 0;
            }
            ptr = parse_number(s, ptr, &mut it);
            args[*na] = atof(cstr(&it)) as f32;
            *na += 1;
        } else {
            ptr += 1;
        }
    }
    end as i32
}

fn parse_matrix(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    let mut t = [0.0f32; 6];
    let mut na = 0;
    let len = parse_transform_args(s, &mut t, &mut na);
    if na != 6 {
        return len;
    }
    *xform = t;
    len
}

fn parse_translate(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    // ES bug fixed: missing arguments were read uninitialized
    let mut args = [0.0f32; 2];
    let mut t = [0.0f32; 6];
    let mut na = 0;
    let len = parse_transform_args(s, &mut args, &mut na);
    if na == 1 {
        args[1] = 0.0;
    }

    xform_set_translation(&mut t, args[0], args[1]);
    *xform = t;
    len
}

fn parse_scale(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    // ES bug fixed: missing arguments were read uninitialized
    let mut args = [0.0f32; 2];
    let mut na = 0;
    let mut t = [0.0f32; 6];
    let len = parse_transform_args(s, &mut args, &mut na);
    if na == 1 {
        args[1] = args[0];
    }
    xform_set_scale(&mut t, args[0], args[1]);
    *xform = t;
    len
}

fn parse_skew_x(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    // ES bug fixed: a missing argument was read uninitialized
    let mut args = [0.0f32; 1];
    let mut na = 0;
    let mut t = [0.0f32; 6];
    let len = parse_transform_args(s, &mut args, &mut na);
    xform_set_skew_x(&mut t, args[0] / 180.0 * NSVG_PI);
    *xform = t;
    len
}

fn parse_skew_y(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    // ES bug fixed: a missing argument was read uninitialized
    let mut args = [0.0f32; 1];
    let mut na = 0;
    let mut t = [0.0f32; 6];
    let len = parse_transform_args(s, &mut args, &mut na);
    xform_set_skew_y(&mut t, args[0] / 180.0 * NSVG_PI);
    *xform = t;
    len
}

fn parse_rotate(xform: &mut [f32; 6], s: &[u8]) -> i32 {
    // ES bug fixed: missing arguments were read uninitialized
    let mut args = [0.0f32; 3];
    let mut na = 0;
    let mut m = [0.0f32; 6];
    let mut t = [0.0f32; 6];
    let len = parse_transform_args(s, &mut args, &mut na);
    if na == 1 {
        args[1] = 0.0;
        args[2] = 0.0;
    }
    xform_identity(&mut m);

    if na > 1 {
        xform_set_translation(&mut t, -args[1], -args[2]);
        xform_multiply(&mut m, &t);
    }

    xform_set_rotation(&mut t, args[0] / 180.0 * NSVG_PI);
    xform_multiply(&mut m, &t);

    if na > 1 {
        xform_set_translation(&mut t, args[1], args[2]);
        xform_multiply(&mut m, &t);
    }

    *xform = m;

    len
}

fn parse_transform(xform: &mut [f32; 6], s: &[u8]) {
    // ES bug fixed: `t` was uninitialized, so a first `matrix(...)` without
    // six values applied garbage; it starts as the identity.
    let mut t = IDENTITY;
    xform_identity(xform);
    let mut i = 0;
    while at(s, i) != 0 {
        let rest = &s[i..];
        let len = if rest.starts_with(b"matrix") {
            parse_matrix(&mut t, rest)
        } else if rest.starts_with(b"translate") {
            parse_translate(&mut t, rest)
        } else if rest.starts_with(b"scale") {
            parse_scale(&mut t, rest)
        } else if rest.starts_with(b"rotate") {
            parse_rotate(&mut t, rest)
        } else if rest.starts_with(b"skewX") {
            parse_skew_x(&mut t, rest)
        } else if rest.starts_with(b"skewY") {
            parse_skew_y(&mut t, rest)
        } else {
            i += 1;
            continue;
        };
        if len != 0 {
            i += len as usize;
        } else {
            i += 1;
            continue;
        }

        xform_premultiply(xform, &t);
    }
}

fn parse_url(id: &mut [u8; 64], s: &[u8]) {
    let mut i = 0;
    let mut j = 4; // "url(";
    if at(s, j) != 0 && at(s, j) == b'#' {
        j += 1;
    }
    while i < 63 && at(s, j) != 0 && at(s, j) != b')' {
        id[i] = s[j];
        j += 1;
        i += 1;
    }
    id[i] = 0;
}

fn parse_line_cap(s: &[u8]) -> i8 {
    match s {
        b"butt" => NSVG_CAP_BUTT,
        b"round" => NSVG_CAP_ROUND,
        b"square" => NSVG_CAP_SQUARE,
        // TODO: handle inherit.
        _ => NSVG_CAP_BUTT,
    }
}

fn parse_line_join(s: &[u8]) -> i8 {
    match s {
        b"miter" => NSVG_JOIN_MITER,
        b"round" => NSVG_JOIN_ROUND,
        b"bevel" => NSVG_JOIN_BEVEL,
        // TODO: handle inherit.
        _ => NSVG_JOIN_MITER,
    }
}

fn parse_fill_rule(s: &[u8]) -> i8 {
    match s {
        b"nonzero" => NSVG_FILLRULE_NONZERO,
        b"evenodd" => NSVG_FILLRULE_EVENODD,
        // TODO: handle inherit.
        _ => NSVG_FILLRULE_NONZERO,
    }
}

fn get_next_dash_item(s: &[u8], mut i: usize, it: &mut [u8; 64]) -> usize {
    let mut n = 0;
    it[0] = 0;
    // Skip white spaces and commas
    while at(s, i) != 0 && (isspace(s[i]) || s[i] == b',') {
        i += 1;
    }
    // Advance until whitespace, comma or end.
    while at(s, i) != 0 && (!isspace(s[i]) && s[i] != b',') {
        if n < 63 {
            it[n] = s[i];
            n += 1;
        }
        i += 1;
    }
    it[n] = 0;
    i
}

fn parse_stroke_dash_array(p: &Parser, s: &[u8], stroke_dash_array: &mut [f32; 8]) -> i32 {
    let mut item = [0u8; 64];
    let mut count = 0;
    let mut sum = 0.0f32;

    // Handle "none"
    if at(s, 0) == b'n' {
        return 0;
    }

    // Parse dashes
    let mut i = 0;
    while at(s, i) != 0 {
        i = get_next_dash_item(s, i, &mut item);
        if item[0] == 0 {
            break;
        }
        if count < NSVG_MAX_DASHES {
            stroke_dash_array[count] =
                parse_coordinate(p, cstr(&item), 0.0, actual_length(p)).abs();
            count += 1;
        }
    }

    for &dash in &stroke_dash_array[..count] {
        sum += dash;
    }
    if sum <= 1e-6 {
        count = 0;
    }

    count as i32
}

fn parse_attr(p: &mut Parser, name: &[u8], value: &[u8]) -> bool {
    match name {
        b"style" => parse_style(p, value),
        b"display" => {
            if value == b"none" {
                get_attr_mut(p).visible = 0;
            }
            // Don't reset ->visible on display:inline, one display:none hides the whole subtree
        }
        b"fill" => {
            if value == b"none" {
                get_attr_mut(p).has_fill = 0;
            } else if value.starts_with(b"url(") {
                let attr = get_attr_mut(p);
                attr.has_fill = 2;
                parse_url(&mut attr.fill_gradient, value);
            } else {
                let attr = get_attr_mut(p);
                attr.has_fill = 1;
                attr.fill_color = parse_color(value);
            }
        }
        b"opacity" => get_attr_mut(p).opacity = parse_opacity(value),
        b"fill-opacity" => get_attr_mut(p).fill_opacity = parse_opacity(value),
        b"stroke" => {
            if value == b"none" {
                get_attr_mut(p).has_stroke = 0;
            } else if value.starts_with(b"url(") {
                let attr = get_attr_mut(p);
                attr.has_stroke = 2;
                parse_url(&mut attr.stroke_gradient, value);
            } else {
                let attr = get_attr_mut(p);
                attr.has_stroke = 1;
                attr.stroke_color = parse_color(value);
            }
        }
        b"stroke-width" => {
            let v = parse_coordinate(p, value, 0.0, actual_length(p));
            get_attr_mut(p).stroke_width = v;
        }
        b"stroke-dasharray" => {
            // written in place, like nanosvg (values past the count stay)
            let mut dashes = get_attr(p).stroke_dash_array;
            let count = parse_stroke_dash_array(p, value, &mut dashes);
            let attr = get_attr_mut(p);
            attr.stroke_dash_array = dashes;
            attr.stroke_dash_count = count;
        }
        b"stroke-dashoffset" => {
            let v = parse_coordinate(p, value, 0.0, actual_length(p));
            get_attr_mut(p).stroke_dash_offset = v;
        }
        b"stroke-opacity" => get_attr_mut(p).stroke_opacity = parse_opacity(value),
        b"stroke-linecap" => get_attr_mut(p).stroke_line_cap = parse_line_cap(value),
        b"stroke-linejoin" => get_attr_mut(p).stroke_line_join = parse_line_join(value),
        b"stroke-miterlimit" => get_attr_mut(p).miter_limit = parse_miter_limit(value),
        b"fill-rule" => get_attr_mut(p).fill_rule = parse_fill_rule(value),
        b"font-size" => {
            let v = parse_coordinate(p, value, 0.0, actual_length(p));
            get_attr_mut(p).font_size = v;
        }
        b"transform" => {
            let mut xform = [0.0f32; 6];
            parse_transform(&mut xform, value);
            xform_premultiply(&mut get_attr_mut(p).xform, &xform);
        }
        b"stop-color" => get_attr_mut(p).stop_color = parse_color(value),
        b"stop-opacity" => get_attr_mut(p).stop_opacity = parse_opacity(value),
        b"offset" => {
            let v = parse_coordinate(p, value, 0.0, 1.0);
            get_attr_mut(p).stop_offset = v;
        }
        b"id" => strncpy(&mut get_attr_mut(p).id, value, 63),
        _ => return false,
    }
    true
}

/// `nsvg__parseNameValue(p, start, end)` on `s[start..end]` (`end` may be
/// one past the string's terminator, see `parse_style`).
fn parse_name_value(p: &mut Parser, s: &[u8], start: usize, end: usize) -> bool {
    let mut name = [0u8; 512];
    let mut value = [0u8; 512];

    let mut i = start;
    while i < end && at(s, i) != b':' {
        i += 1;
    }

    let mut val = i;

    // Right Trim
    while i > start && (at(s, i) == b':' || isspace(at(s, i))) {
        i -= 1;
    }
    i += 1;

    let n = (i - start).min(511);
    for (k, b) in name[..n].iter_mut().enumerate() {
        *b = at(s, start + k);
    }
    name[n] = 0;

    while val < end && (at(s, val) == b':' || isspace(at(s, val))) {
        val += 1;
    }

    let n = end.saturating_sub(val).min(511);
    for (k, b) in value[..n].iter_mut().enumerate() {
        *b = at(s, val + k);
    }
    value[n] = 0;

    parse_attr(p, cstr(&name), cstr(&value))
}

fn parse_style(p: &mut Parser, s: &[u8]) {
    let mut i = 0;
    while at(s, i) != 0 {
        // Left Trim
        while at(s, i) != 0 && isspace(s[i]) {
            i += 1;
        }
        let start = i;
        while at(s, i) != 0 && s[i] != b';' {
            i += 1;
        }
        let mut end = i;

        // Right Trim
        while end > start && (at(s, end) == b';' || isspace(at(s, end))) {
            end -= 1;
        }
        end += 1;

        parse_name_value(p, s, start, end);
        if at(s, i) != 0 {
            i += 1;
        }
    }
}

fn parse_attribs(p: &mut Parser, attr: &[&[u8]]) {
    for pair in attr.as_chunks::<2>().0 {
        if pair[0] == b"style" {
            parse_style(p, pair[1]);
        } else {
            parse_attr(p, pair[0], pair[1]);
        }
    }
}

fn get_args_per_element(cmd: u8) -> i32 {
    match cmd {
        b'v' | b'V' | b'h' | b'H' => 1,
        b'm' | b'M' | b'l' | b'L' | b't' | b'T' => 2,
        b'q' | b'Q' | b's' | b'S' => 4,
        b'c' | b'C' => 6,
        b'a' | b'A' => 7,
        b'z' | b'Z' => 0,
        _ => -1,
    }
}

/// The current point (`cpx`, `cpy`) and control point (`cpx2`, `cpy2`) of
/// `nsvg__parsePath`.
#[derive(Debug, Default, Clone, Copy)]
struct Cursor {
    cpx: f32,
    cpy: f32,
    cpx2: f32,
    cpy2: f32,
}

fn path_move_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    if rel {
        c.cpx += args[0];
        c.cpy += args[1];
    } else {
        c.cpx = args[0];
        c.cpy = args[1];
    }
    move_to(p, c.cpx, c.cpy);
}

fn path_line_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    if rel {
        c.cpx += args[0];
        c.cpy += args[1];
    } else {
        c.cpx = args[0];
        c.cpy = args[1];
    }
    line_to(p, c.cpx, c.cpy);
}

fn path_h_line_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    if rel {
        c.cpx += args[0];
    } else {
        c.cpx = args[0];
    }
    line_to(p, c.cpx, c.cpy);
}

fn path_v_line_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    if rel {
        c.cpy += args[0];
    } else {
        c.cpy = args[0];
    }
    line_to(p, c.cpx, c.cpy);
}

fn path_cubic_bez_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    let (cx1, cy1, cx2, cy2, x2, y2);

    if rel {
        cx1 = c.cpx + args[0];
        cy1 = c.cpy + args[1];
        cx2 = c.cpx + args[2];
        cy2 = c.cpy + args[3];
        x2 = c.cpx + args[4];
        y2 = c.cpy + args[5];
    } else {
        cx1 = args[0];
        cy1 = args[1];
        cx2 = args[2];
        cy2 = args[3];
        x2 = args[4];
        y2 = args[5];
    }

    cubic_bez_to(p, cx1, cy1, cx2, cy2, x2, y2);

    c.cpx2 = cx2;
    c.cpy2 = cy2;
    c.cpx = x2;
    c.cpy = y2;
}

fn path_cubic_bez_short_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    let (cx2, cy2, x2, y2);

    let x1 = c.cpx;
    let y1 = c.cpy;
    if rel {
        cx2 = c.cpx + args[0];
        cy2 = c.cpy + args[1];
        x2 = c.cpx + args[2];
        y2 = c.cpy + args[3];
    } else {
        cx2 = args[0];
        cy2 = args[1];
        x2 = args[2];
        y2 = args[3];
    }

    let cx1 = 2.0 * x1 - c.cpx2;
    let cy1 = 2.0 * y1 - c.cpy2;

    cubic_bez_to(p, cx1, cy1, cx2, cy2, x2, y2);

    c.cpx2 = cx2;
    c.cpy2 = cy2;
    c.cpx = x2;
    c.cpy = y2;
}

fn path_quad_bez_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    let (cx, cy, x2, y2);

    let x1 = c.cpx;
    let y1 = c.cpy;
    if rel {
        cx = c.cpx + args[0];
        cy = c.cpy + args[1];
        x2 = c.cpx + args[2];
        y2 = c.cpy + args[3];
    } else {
        cx = args[0];
        cy = args[1];
        x2 = args[2];
        y2 = args[3];
    }

    // Convert to cubic bezier
    let cx1 = x1 + 2.0 / 3.0 * (cx - x1);
    let cy1 = y1 + 2.0 / 3.0 * (cy - y1);
    let cx2 = x2 + 2.0 / 3.0 * (cx - x2);
    let cy2 = y2 + 2.0 / 3.0 * (cy - y2);

    cubic_bez_to(p, cx1, cy1, cx2, cy2, x2, y2);

    c.cpx2 = cx;
    c.cpy2 = cy;
    c.cpx = x2;
    c.cpy = y2;
}

fn path_quad_bez_short_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    let (x2, y2);

    let x1 = c.cpx;
    let y1 = c.cpy;
    if rel {
        x2 = c.cpx + args[0];
        y2 = c.cpy + args[1];
    } else {
        x2 = args[0];
        y2 = args[1];
    }

    let cx = 2.0 * x1 - c.cpx2;
    let cy = 2.0 * y1 - c.cpy2;

    // Convert to cubix bezier
    let cx1 = x1 + 2.0 / 3.0 * (cx - x1);
    let cy1 = y1 + 2.0 / 3.0 * (cy - y1);
    let cx2 = x2 + 2.0 / 3.0 * (cx - x2);
    let cy2 = y2 + 2.0 / 3.0 * (cy - y2);

    cubic_bez_to(p, cx1, cy1, cx2, cy2, x2, y2);

    c.cpx2 = cx;
    c.cpy2 = cy;
    c.cpx = x2;
    c.cpy = y2;
}

fn sqr(x: f32) -> f32 {
    x * x
}

fn vmag(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

fn vecrat(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    (ux * vx + uy * vy) / (vmag(ux, uy) * vmag(vx, vy))
}

fn vecang(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    // if (r < -1.0f) r = -1.0f; if (r > 1.0f) r = 1.0f; (NaN kept)
    let r = vecrat(ux, uy, vx, vy).clamp(-1.0, 1.0);
    (if ux * vy < uy * vx { -1.0f32 } else { 1.0 }) * r.acos()
}

fn path_arc_to(p: &mut Parser, c: &mut Cursor, args: &[f32; 10], rel: bool) {
    // Ported from canvg (https://code.google.com/p/canvg/)
    let (mut px, mut py, mut ptanx, mut ptany) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut t = [0.0f32; 6];

    let mut rx = args[0].abs(); // y radius
    let mut ry = args[1].abs(); // x radius
    let rotx = args[2] / 180.0 * NSVG_PI; // x rotation angle
    let fa = f64::from(args[3].abs()) > 1e-6; // Large arc
    let fs = f64::from(args[4].abs()) > 1e-6; // Sweep direction
    let x1 = c.cpx; // start point
    let y1 = c.cpy;
    let (x2, y2) = if rel {
        // end point
        (c.cpx + args[5], c.cpy + args[6])
    } else {
        (args[5], args[6])
    };

    let mut dx = x1 - x2;
    let mut dy = y1 - y2;
    let mut d = (dx * dx + dy * dy).sqrt();
    if d < 1e-6 || rx < 1e-6 || ry < 1e-6 {
        // The arc degenerates to a line
        line_to(p, x2, y2);
        c.cpx = x2;
        c.cpy = y2;
        return;
    }

    let sinrx = rotx.sin();
    let cosrx = rotx.cos();

    // Convert to center point parameterization.
    // http://www.w3.org/TR/SVG11/implnote.html#ArcImplementationNotes
    // 1) Compute x1', y1'
    let x1p = cosrx * dx / 2.0 + sinrx * dy / 2.0;
    let y1p = -sinrx * dx / 2.0 + cosrx * dy / 2.0;
    d = sqr(x1p) / sqr(rx) + sqr(y1p) / sqr(ry);
    if d > 1.0 {
        d = d.sqrt();
        rx *= d;
        ry *= d;
    }
    // 2) Compute cx', cy'
    let mut s = 0.0f32;
    let mut sa = sqr(rx) * sqr(ry) - sqr(rx) * sqr(y1p) - sqr(ry) * sqr(x1p);
    let sb = sqr(rx) * sqr(y1p) + sqr(ry) * sqr(x1p);
    if sa < 0.0 {
        sa = 0.0;
    }
    if sb > 0.0 {
        s = (sa / sb).sqrt();
    }
    if fa == fs {
        s = -s;
    }
    let cxp = s * rx * y1p / ry;
    let cyp = s * -ry * x1p / rx;

    // 3) Compute cx,cy from cx',cy'
    let cx = (x1 + x2) / 2.0 + cosrx * cxp - sinrx * cyp;
    let cy = (y1 + y2) / 2.0 + sinrx * cxp + cosrx * cyp;

    // 4) Calculate theta1, and delta theta.
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let a1 = vecang(1.0, 0.0, ux, uy); // Initial angle
    let mut da = vecang(ux, uy, vx, vy); // Delta angle

    //	if (vecrat(ux,uy,vx,vy) <= -1.0f) da = NSVG_PI;
    //	if (vecrat(ux,uy,vx,vy) >= 1.0f) da = 0;

    if !fs && da > 0.0 {
        da -= 2.0 * NSVG_PI;
    } else if fs && da < 0.0 {
        da += 2.0 * NSVG_PI;
    }

    // Approximate the arc using cubic spline segments.
    t[0] = cosrx;
    t[1] = sinrx;
    t[2] = -sinrx;
    t[3] = cosrx;
    t[4] = cx;
    t[5] = cy;

    // Split arc into max 90 degree segments.
    // The loop assumes an iteration per end point (including start and end), this +1.
    let ndivs = (da.abs() / (NSVG_PI * 0.5) + 1.0) as i32;
    let mut hda = (da / ndivs as f32) / 2.0;
    // Fix for ticket #179: division by 0: avoid cotangens around 0 (infinite)
    if (hda < 1e-3) && (hda > -1e-3) {
        hda *= 0.5;
    } else {
        hda = (1.0 - hda.cos()) / hda.sin();
    }
    let mut kappa = (4.0f32 / 3.0 * hda).abs();
    if da < 0.0 {
        kappa = -kappa;
    }

    let mut i = 0;
    while i <= ndivs {
        let a = a1 + da * (i as f32 / ndivs as f32);
        dx = a.cos();
        dy = a.sin();
        let (x, y) = xform_point(dx * rx, dy * ry, &t); // position
        let (tanx, tany) = xform_vec(-dy * rx * kappa, dx * ry * kappa, &t); // tangent
        if i > 0 {
            cubic_bez_to(p, px + ptanx, py + ptany, x - tanx, y - tany, x, y);
        }
        px = x;
        py = y;
        ptanx = tanx;
        ptany = tany;
        i += 1;
    }

    c.cpx = x2;
    c.cpy = y2;
}

fn parse_path(p: &mut Parser, attr: &[&[u8]]) {
    let mut s: Option<&[u8]> = None;
    let mut cmd = 0u8;
    let mut args = [0.0f32; 10];
    let mut nargs;
    let mut rargs = 0;
    let mut init_point;
    let mut closed_flag;
    let mut item = [0u8; 64];

    for pair in attr.as_chunks::<2>().0 {
        if pair[0] == b"d" {
            s = Some(pair[1]);
        } else {
            parse_attribs(p, pair);
        }
    }

    if let Some(s) = s {
        reset_path(p);
        let mut c = Cursor::default();
        init_point = false;
        closed_flag = false;
        nargs = 0;

        let mut i = 0;
        while at(s, i) != 0 {
            item[0] = 0;
            if (cmd == b'A' || cmd == b'a') && (nargs == 3 || nargs == 4) {
                i = get_next_path_item_when_arc_flag(s, i, &mut item);
            }
            if item[0] == 0 {
                i = get_next_path_item(s, i, &mut item);
            }
            if item[0] == 0 {
                break;
            }
            if cmd != 0 && is_coordinate(cstr(&item)) {
                if nargs < 10 {
                    args[nargs] = atof(cstr(&item)) as f32;
                    nargs += 1;
                }
                if nargs as i32 >= rargs {
                    match cmd {
                        b'm' | b'M' => {
                            path_move_to(p, &mut c, &args, cmd == b'm');
                            // Moveto can be followed by multiple coordinate pairs,
                            // which should be treated as linetos.
                            cmd = if cmd == b'm' { b'l' } else { b'L' };
                            rargs = get_args_per_element(cmd);
                            c.cpx2 = c.cpx;
                            c.cpy2 = c.cpy;
                            init_point = true;
                        }
                        b'l' | b'L' => {
                            path_line_to(p, &mut c, &args, cmd == b'l');
                            c.cpx2 = c.cpx;
                            c.cpy2 = c.cpy;
                        }
                        b'H' | b'h' => {
                            path_h_line_to(p, &mut c, &args, cmd == b'h');
                            c.cpx2 = c.cpx;
                            c.cpy2 = c.cpy;
                        }
                        b'V' | b'v' => {
                            path_v_line_to(p, &mut c, &args, cmd == b'v');
                            c.cpx2 = c.cpx;
                            c.cpy2 = c.cpy;
                        }
                        b'C' | b'c' => path_cubic_bez_to(p, &mut c, &args, cmd == b'c'),
                        b'S' | b's' => path_cubic_bez_short_to(p, &mut c, &args, cmd == b's'),
                        b'Q' | b'q' => path_quad_bez_to(p, &mut c, &args, cmd == b'q'),
                        b'T' | b't' => path_quad_bez_short_to(p, &mut c, &args, cmd == b't'),
                        b'A' | b'a' => {
                            path_arc_to(p, &mut c, &args, cmd == b'a');
                            c.cpx2 = c.cpx;
                            c.cpy2 = c.cpy;
                        }
                        _ => {
                            if nargs >= 2 {
                                c.cpx = args[nargs - 2];
                                c.cpy = args[nargs - 1];
                                c.cpx2 = c.cpx;
                                c.cpy2 = c.cpy;
                            }
                        }
                    }
                    nargs = 0;
                }
            } else {
                cmd = item[0];
                if cmd == b'M' || cmd == b'm' {
                    // Commit path.
                    if npts(p) > 0 {
                        add_path(p, closed_flag);
                    }
                    // Start new subpath.
                    reset_path(p);
                    closed_flag = false;
                    nargs = 0;
                } else if !init_point {
                    // Do not allow other commands until initial point has been set (moveTo called once).
                    cmd = 0;
                }
                if cmd == b'Z' || cmd == b'z' {
                    closed_flag = true;
                    // Commit path.
                    if npts(p) > 0 {
                        // Move current point to first point
                        c.cpx = p.pts[0];
                        c.cpy = p.pts[1];
                        c.cpx2 = c.cpx;
                        c.cpy2 = c.cpy;
                        add_path(p, closed_flag);
                    }
                    // Start new subpath.
                    reset_path(p);
                    move_to(p, c.cpx, c.cpy);
                    closed_flag = false;
                    nargs = 0;
                }
                rargs = get_args_per_element(cmd);
                if rargs == -1 {
                    // Command not recognized
                    cmd = 0;
                    rargs = 0;
                }
            }
        }
        // Commit path.
        if npts(p) > 0 {
            add_path(p, closed_flag);
        }
    }

    add_shape(p);
}

fn parse_rect(p: &mut Parser, attr: &[&[u8]]) {
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut w = 0.0f32;
    let mut h = 0.0f32;
    let mut rx = -1.0f32; // marks not set
    let mut ry = -1.0f32;

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) {
            if name == b"x" {
                x = parse_coordinate(p, value, actual_orig_x(p), actual_width(p));
            }
            if name == b"y" {
                y = parse_coordinate(p, value, actual_orig_y(p), actual_height(p));
            }
            if name == b"width" {
                w = parse_coordinate(p, value, 0.0, actual_width(p));
            }
            if name == b"height" {
                h = parse_coordinate(p, value, 0.0, actual_height(p));
            }
            if name == b"rx" {
                rx = parse_coordinate(p, value, 0.0, actual_width(p)).abs();
            }
            if name == b"ry" {
                ry = parse_coordinate(p, value, 0.0, actual_height(p)).abs();
            }
        }
    }

    if rx < 0.0 && ry > 0.0 {
        rx = ry;
    }
    if ry < 0.0 && rx > 0.0 {
        ry = rx;
    }
    if rx < 0.0 {
        rx = 0.0;
    }
    if ry < 0.0 {
        ry = 0.0;
    }
    if rx > w / 2.0 {
        rx = w / 2.0;
    }
    if ry > h / 2.0 {
        ry = h / 2.0;
    }

    if w != 0.0 && h != 0.0 {
        reset_path(p);

        let k = 1.0 - NSVG_KAPPA90;
        if rx < 0.00001 || ry < 0.0001 {
            move_to(p, x, y);
            line_to(p, x + w, y);
            line_to(p, x + w, y + h);
            line_to(p, x, y + h);
        } else {
            // Rounded rectangle
            move_to(p, x + rx, y);
            line_to(p, x + w - rx, y);
            cubic_bez_to(p, x + w - rx * k, y, x + w, y + ry * k, x + w, y + ry);
            line_to(p, x + w, y + h - ry);
            cubic_bez_to(
                p,
                x + w,
                y + h - ry * k,
                x + w - rx * k,
                y + h,
                x + w - rx,
                y + h,
            );
            line_to(p, x + rx, y + h);
            cubic_bez_to(p, x + rx * k, y + h, x, y + h - ry * k, x, y + h - ry);
            line_to(p, x, y + ry);
            cubic_bez_to(p, x, y + ry * k, x + rx * k, y, x + rx, y);
        }

        add_path(p, true);

        add_shape(p);
    }
}

fn parse_circle(p: &mut Parser, attr: &[&[u8]]) {
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut r = 0.0f32;

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) {
            if name == b"cx" {
                cx = parse_coordinate(p, value, actual_orig_x(p), actual_width(p));
            }
            if name == b"cy" {
                cy = parse_coordinate(p, value, actual_orig_y(p), actual_height(p));
            }
            if name == b"r" {
                r = parse_coordinate(p, value, 0.0, actual_length(p)).abs();
            }
        }
    }

    if r > 0.0 {
        reset_path(p);

        let k = NSVG_KAPPA90;
        move_to(p, cx + r, cy);
        cubic_bez_to(p, cx + r, cy + r * k, cx + r * k, cy + r, cx, cy + r);
        cubic_bez_to(p, cx - r * k, cy + r, cx - r, cy + r * k, cx - r, cy);
        cubic_bez_to(p, cx - r, cy - r * k, cx - r * k, cy - r, cx, cy - r);
        cubic_bez_to(p, cx + r * k, cy - r, cx + r, cy - r * k, cx + r, cy);

        add_path(p, true);

        add_shape(p);
    }
}

fn parse_ellipse(p: &mut Parser, attr: &[&[u8]]) {
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut rx = 0.0f32;
    let mut ry = 0.0f32;

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) {
            if name == b"cx" {
                cx = parse_coordinate(p, value, actual_orig_x(p), actual_width(p));
            }
            if name == b"cy" {
                cy = parse_coordinate(p, value, actual_orig_y(p), actual_height(p));
            }
            if name == b"rx" {
                rx = parse_coordinate(p, value, 0.0, actual_width(p)).abs();
            }
            if name == b"ry" {
                ry = parse_coordinate(p, value, 0.0, actual_height(p)).abs();
            }
        }
    }

    if rx > 0.0 && ry > 0.0 {
        reset_path(p);

        let k = NSVG_KAPPA90;
        move_to(p, cx + rx, cy);
        cubic_bez_to(p, cx + rx, cy + ry * k, cx + rx * k, cy + ry, cx, cy + ry);
        cubic_bez_to(p, cx - rx * k, cy + ry, cx - rx, cy + ry * k, cx - rx, cy);
        cubic_bez_to(p, cx - rx, cy - ry * k, cx - rx * k, cy - ry, cx, cy - ry);
        cubic_bez_to(p, cx + rx * k, cy - ry, cx + rx, cy - ry * k, cx + rx, cy);

        add_path(p, true);

        add_shape(p);
    }
}

fn parse_line(p: &mut Parser, attr: &[&[u8]]) {
    let mut x1 = 0.0f32;
    let mut y1 = 0.0f32;
    let mut x2 = 0.0f32;
    let mut y2 = 0.0f32;

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) {
            if name == b"x1" {
                x1 = parse_coordinate(p, value, actual_orig_x(p), actual_width(p));
            }
            if name == b"y1" {
                y1 = parse_coordinate(p, value, actual_orig_y(p), actual_height(p));
            }
            if name == b"x2" {
                x2 = parse_coordinate(p, value, actual_orig_x(p), actual_width(p));
            }
            if name == b"y2" {
                y2 = parse_coordinate(p, value, actual_orig_y(p), actual_height(p));
            }
        }
    }

    reset_path(p);

    move_to(p, x1, y1);
    line_to(p, x2, y2);

    add_path(p, false);

    add_shape(p);
}

fn parse_poly(p: &mut Parser, attr: &[&[u8]], close_flag: bool) {
    let mut args = [0.0f32; 2];
    let mut npts = 0;
    let mut item = [0u8; 64];

    reset_path(p);

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) && name == b"points" {
            let s = value;
            let mut i = 0;
            let mut nargs = 0;
            while at(s, i) != 0 {
                i = get_next_path_item(s, i, &mut item);
                args[nargs] = atof(cstr(&item)) as f32;
                nargs += 1;
                if nargs >= 2 {
                    if npts == 0 {
                        move_to(p, args[0], args[1]);
                    } else {
                        line_to(p, args[0], args[1]);
                    }
                    nargs = 0;
                    npts += 1;
                }
            }
        }
    }

    add_path(p, close_flag);

    add_shape(p);
}

fn parse_svg(p: &mut Parser, attr: &[&[u8]]) {
    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if !parse_attr(p, name, value) {
            if name == b"width" {
                p.image.width = parse_coordinate(p, value, 0.0, 0.0);
            } else if name == b"height" {
                p.image.height = parse_coordinate(p, value, 0.0, 0.0);
            } else if name == b"viewBox" {
                let s = value;
                let mut buf = [0u8; 64];
                let skip = |s: &[u8], mut i: usize| {
                    while at(s, i) != 0 && (isspace(s[i]) || s[i] == b'%' || s[i] == b',') {
                        i += 1;
                    }
                    i
                };
                let mut i = parse_number(s, 0, &mut buf);
                p.view_minx = atof(cstr(&buf)) as f32;
                i = skip(s, i);
                // nanosvg quirk kept: an incomplete viewBox ends the parsing
                // of the element's attributes
                if at(s, i) == 0 {
                    return;
                }
                i = parse_number(s, i, &mut buf);
                p.view_miny = atof(cstr(&buf)) as f32;
                i = skip(s, i);
                if at(s, i) == 0 {
                    return;
                }
                i = parse_number(s, i, &mut buf);
                p.view_width = atof(cstr(&buf)) as f32;
                i = skip(s, i);
                if at(s, i) == 0 {
                    return;
                }
                parse_number(s, i, &mut buf);
                p.view_height = atof(cstr(&buf)) as f32;
            } else if name == b"preserveAspectRatio" {
                let has = |needle: &[u8]| value.windows(needle.len()).any(|w| w == needle);
                if has(b"none") {
                    // No uniform scaling
                    p.align_type = NSVG_ALIGN_NONE;
                } else {
                    // Parse X align
                    if has(b"xMin") {
                        p.align_x = NSVG_ALIGN_MIN;
                    } else if has(b"xMid") {
                        p.align_x = NSVG_ALIGN_MID;
                    } else if has(b"xMax") {
                        p.align_x = NSVG_ALIGN_MAX;
                    }
                    // Parse X align
                    if has(b"yMin") {
                        p.align_y = NSVG_ALIGN_MIN;
                    } else if has(b"yMid") {
                        p.align_y = NSVG_ALIGN_MID;
                    } else if has(b"yMax") {
                        p.align_y = NSVG_ALIGN_MAX;
                    }
                    // Parse meet/slice
                    p.align_type = NSVG_ALIGN_MEET;
                    if has(b"slice") {
                        p.align_type = NSVG_ALIGN_SLICE;
                    }
                }
            }
        }
    }
}

fn parse_gradient(p: &mut Parser, attr: &[&[u8]], kind: i8) {
    let mut grad = GradientData {
        id: [0; 64],
        ref_: [0; 64],
        kind,
        coords: [Coordinate::default(); 5],
        spread: 0,
        units: NSVG_OBJECT_SPACE,
        xform: [0.0; 6],
        stops: Vec::new(),
    };
    if grad.kind == NSVG_PAINT_LINEAR_GRADIENT {
        grad.coords[LINEAR_X1] = coord(0.0, NSVG_UNITS_PERCENT);
        grad.coords[LINEAR_Y1] = coord(0.0, NSVG_UNITS_PERCENT);
        grad.coords[LINEAR_X2] = coord(100.0, NSVG_UNITS_PERCENT);
        grad.coords[LINEAR_Y2] = coord(0.0, NSVG_UNITS_PERCENT);
    } else if grad.kind == NSVG_PAINT_RADIAL_GRADIENT {
        grad.coords[RADIAL_CX] = coord(50.0, NSVG_UNITS_PERCENT);
        grad.coords[RADIAL_CY] = coord(50.0, NSVG_UNITS_PERCENT);
        grad.coords[RADIAL_R] = coord(50.0, NSVG_UNITS_PERCENT);
    }

    xform_identity(&mut grad.xform);

    for pair in attr.as_chunks::<2>().0 {
        let (name, value) = (pair[0], pair[1]);
        if name == b"id" {
            strncpy(&mut grad.id, value, 63);
        } else if !parse_attr(p, name, value) {
            match name {
                b"gradientUnits" => {
                    if value == b"objectBoundingBox" {
                        grad.units = NSVG_OBJECT_SPACE;
                    } else {
                        grad.units = NSVG_USER_SPACE;
                    }
                }
                b"gradientTransform" => parse_transform(&mut grad.xform, value),
                b"cx" => grad.coords[RADIAL_CX] = parse_coordinate_raw(value),
                b"cy" => grad.coords[RADIAL_CY] = parse_coordinate_raw(value),
                b"r" => grad.coords[RADIAL_R] = parse_coordinate_raw(value),
                b"fx" => grad.coords[RADIAL_FX] = parse_coordinate_raw(value),
                b"fy" => grad.coords[RADIAL_FY] = parse_coordinate_raw(value),
                b"x1" => grad.coords[LINEAR_X1] = parse_coordinate_raw(value),
                b"y1" => grad.coords[LINEAR_Y1] = parse_coordinate_raw(value),
                b"x2" => grad.coords[LINEAR_X2] = parse_coordinate_raw(value),
                b"y2" => grad.coords[LINEAR_Y2] = parse_coordinate_raw(value),
                b"spreadMethod" => {
                    if value == b"pad" {
                        grad.spread = NSVG_SPREAD_PAD;
                    } else if value == b"reflect" {
                        grad.spread = NSVG_SPREAD_REFLECT;
                    } else if value == b"repeat" {
                        grad.spread = NSVG_SPREAD_REPEAT;
                    }
                }
                b"xlink:href" => {
                    // ES bug fixed: an empty value was read past its end
                    let href = value.get(1..).unwrap_or(&[]);
                    strncpy(&mut grad.ref_, href, 62);
                }
                _ => {}
            }
        }
    }

    p.gradients.push(grad);
}

fn parse_gradient_stop(p: &mut Parser, attr: &[&[u8]]) {
    {
        let cur_attr = get_attr_mut(p);
        cur_attr.stop_offset = 0.0;
        cur_attr.stop_color = 0;
        cur_attr.stop_opacity = 1.0;
    }

    for pair in attr.as_chunks::<2>().0 {
        parse_attr(p, pair[0], pair[1]);
    }

    let cur_attr = *get_attr(p);

    // Add stop to the last gradient.
    let Some(grad) = p.gradients.last_mut() else {
        return;
    };

    // Insert
    let nstops = grad.stops.len() + 1;
    let mut idx = nstops - 1;
    for (i, stop) in grad.stops.iter().enumerate() {
        if cur_attr.stop_offset < stop.offset {
            idx = i;
            break;
        }
    }
    let stop = GradientStop {
        color: cur_attr.stop_color | (((cur_attr.stop_opacity * 255.0) as u32) << 24),
        offset: cur_attr.stop_offset,
    };
    grad.stops.insert(idx, stop);
}

fn start_element(p: &mut Parser, el: &[u8], attr: &[&[u8]]) {
    if p.defs_flag {
        // Skip everything but gradients in defs
        match el {
            b"linearGradient" => parse_gradient(p, attr, NSVG_PAINT_LINEAR_GRADIENT),
            b"radialGradient" => parse_gradient(p, attr, NSVG_PAINT_RADIAL_GRADIENT),
            b"stop" => parse_gradient_stop(p, attr),
            _ => {}
        }
        return;
    }

    match el {
        b"g" => {
            push_attr(p);
            parse_attribs(p, attr);
        }
        b"path" => {
            if p.path_flag {
                // Do not allow nested paths.
                return;
            }
            push_attr(p);
            parse_path(p, attr);
            pop_attr(p);
        }
        b"rect" => {
            push_attr(p);
            parse_rect(p, attr);
            pop_attr(p);
        }
        b"circle" => {
            push_attr(p);
            parse_circle(p, attr);
            pop_attr(p);
        }
        b"ellipse" => {
            push_attr(p);
            parse_ellipse(p, attr);
            pop_attr(p);
        }
        b"line" => {
            push_attr(p);
            parse_line(p, attr);
            pop_attr(p);
        }
        b"polyline" => {
            push_attr(p);
            parse_poly(p, attr, false);
            pop_attr(p);
        }
        b"polygon" => {
            push_attr(p);
            parse_poly(p, attr, true);
            pop_attr(p);
        }
        b"linearGradient" => parse_gradient(p, attr, NSVG_PAINT_LINEAR_GRADIENT),
        b"radialGradient" => parse_gradient(p, attr, NSVG_PAINT_RADIAL_GRADIENT),
        b"stop" => parse_gradient_stop(p, attr),
        b"defs" => p.defs_flag = true,
        b"svg" => parse_svg(p, attr),
        _ => {}
    }
}

fn end_element(p: &mut Parser, el: &[u8]) {
    match el {
        b"g" => pop_attr(p),
        b"path" => p.path_flag = false,
        b"defs" => p.defs_flag = false,
        _ => {}
    }
}

fn content(_p: &mut Parser, _s: &[u8]) {
    // empty
}

fn image_bounds(p: &Parser, bounds: &mut [f32; 4]) {
    let Some((first, rest)) = p.image.shapes.split_first() else {
        *bounds = [0.0; 4];
        return;
    };
    *bounds = first.bounds;
    for shape in rest {
        bounds[0] = minf(bounds[0], shape.bounds[0]);
        bounds[1] = minf(bounds[1], shape.bounds[1]);
        bounds[2] = maxf(bounds[2], shape.bounds[2]);
        bounds[3] = maxf(bounds[3], shape.bounds[3]);
    }
}

fn view_align(content: f32, container: f32, kind: i32) -> f32 {
    if kind == NSVG_ALIGN_MIN {
        0.0
    } else if kind == NSVG_ALIGN_MAX {
        container - content
    } else {
        // mid
        (container - content) * 0.5
    }
}

fn scale_gradient(grad: &mut Gradient, tx: f32, ty: f32, sx: f32, sy: f32) {
    let mut t = [0.0f32; 6];
    xform_set_translation(&mut t, tx, ty);
    xform_multiply(&mut grad.xform, &t);

    xform_set_scale(&mut t, sx, sy);
    xform_multiply(&mut grad.xform, &t);
}

fn scale_to_viewbox(p: &mut Parser, units: &[u8]) {
    let mut bounds = [0.0f32; 4];

    // Guess image size if not set completely.
    image_bounds(p, &mut bounds);

    if p.view_width == 0.0 {
        if p.image.width > 0.0 {
            p.view_width = p.image.width;
        } else {
            p.view_minx = bounds[0];
            p.view_width = bounds[2] - bounds[0];
        }
    }
    if p.view_height == 0.0 {
        if p.image.height > 0.0 {
            p.view_height = p.image.height;
        } else {
            p.view_miny = bounds[1];
            p.view_height = bounds[3] - bounds[1];
        }
    }
    if p.image.width == 0.0 {
        p.image.width = p.view_width;
    }
    if p.image.height == 0.0 {
        p.image.height = p.view_height;
    }

    let mut tx = -p.view_minx;
    let mut ty = -p.view_miny;
    let mut sx = if p.view_width > 0.0 {
        p.image.width / p.view_width
    } else {
        0.0
    };
    let mut sy = if p.view_height > 0.0 {
        p.image.height / p.view_height
    } else {
        0.0
    };
    // Unit scaling
    let us = 1.0 / convert_to_pixels(p, coord(1.0, parse_units(units)), 0.0, 1.0);

    // Fix aspect ratio
    if p.align_type == NSVG_ALIGN_MEET {
        // fit whole image into viewbox
        sx = minf(sx, sy);
        sy = sx;
        tx += view_align(p.view_width * sx, p.image.width, p.align_x) / sx;
        ty += view_align(p.view_height * sy, p.image.height, p.align_y) / sy;
    } else if p.align_type == NSVG_ALIGN_SLICE {
        // fill whole viewbox with image
        sx = maxf(sx, sy);
        sy = sx;
        tx += view_align(p.view_width * sx, p.image.width, p.align_x) / sx;
        ty += view_align(p.view_height * sy, p.image.height, p.align_y) / sy;
    }

    // Transform
    sx *= us;
    sy *= us;
    let avgs = (sx + sy) / 2.0;
    for shape in &mut p.image.shapes {
        shape.bounds[0] = (shape.bounds[0] + tx) * sx;
        shape.bounds[1] = (shape.bounds[1] + ty) * sy;
        shape.bounds[2] = (shape.bounds[2] + tx) * sx;
        shape.bounds[3] = (shape.bounds[3] + ty) * sy;
        for path in &mut shape.paths {
            path.bounds[0] = (path.bounds[0] + tx) * sx;
            path.bounds[1] = (path.bounds[1] + ty) * sy;
            path.bounds[2] = (path.bounds[2] + tx) * sx;
            path.bounds[3] = (path.bounds[3] + ty) * sy;
            for pt in path.pts.as_chunks_mut::<2>().0 {
                pt[0] = (pt[0] + tx) * sx;
                pt[1] = (pt[1] + ty) * sy;
            }
        }

        for paint in [&mut shape.fill, &mut shape.stroke] {
            if paint.kind == NSVG_PAINT_LINEAR_GRADIENT || paint.kind == NSVG_PAINT_RADIAL_GRADIENT
            {
                let grad = paint
                    .gradient
                    .as_mut()
                    .expect("a gradient paint has its gradient");
                scale_gradient(grad, tx, ty, sx, sy);
                let mut t = grad.xform;
                xform_inverse(&mut grad.xform, &mut t);
            }
        }

        shape.stroke_width *= avgs;
        shape.stroke_dash_offset *= avgs;
        let count = shape.stroke_dash_count.max(0) as usize;
        for dash in &mut shape.stroke_dash_array[..count] {
            *dash *= avgs;
        }
    }
}

fn create_gradients(p: &mut Parser) {
    let mut shapes = std::mem::take(&mut p.image.shapes);
    for shape in &mut shapes {
        if shape.fill.kind == NSVG_PAINT_UNDEF {
            if shape.fill_gradient[0] != 0 {
                // ES bug fixed: `inv` was left uninitialized when the
                // shape's transform can't be inverted
                let mut inv = IDENTITY;
                let mut local_bounds = [0.0f32; 4];
                xform_inverse(&mut inv, &mut shape.xform);
                get_local_bounds(&mut local_bounds, shape, &inv);
                shape.fill.gradient = create_gradient(
                    p,
                    cstr(&shape.fill_gradient),
                    &local_bounds,
                    &shape.xform,
                    &mut shape.fill.kind,
                );
            }
            if shape.fill.kind == NSVG_PAINT_UNDEF {
                shape.fill.kind = NSVG_PAINT_NONE;
            }
        }
        if shape.stroke.kind == NSVG_PAINT_UNDEF {
            if shape.stroke_gradient[0] != 0 {
                // ES bug fixed: see above
                let mut inv = IDENTITY;
                let mut local_bounds = [0.0f32; 4];
                xform_inverse(&mut inv, &mut shape.xform);
                get_local_bounds(&mut local_bounds, shape, &inv);
                shape.stroke.gradient = create_gradient(
                    p,
                    cstr(&shape.stroke_gradient),
                    &local_bounds,
                    &shape.xform,
                    &mut shape.stroke.kind,
                );
            }
            if shape.stroke.kind == NSVG_PAINT_UNDEF {
                shape.stroke.kind = NSVG_PAINT_NONE;
            }
        }
    }
    p.image.shapes = shapes;
}

/// `nsvgParse(input, units, dpi)`: parses SVG data (up to its first NUL
/// byte, like the C string nanosvg takes) and returns the image as paths.
pub fn parse(input: &[u8], units: &str, dpi: f32) -> Image {
    let mut p = create_parser();
    p.dpi = dpi;

    // nsvgParse changes the string: parse a copy.
    let len = input.iter().position(|&c| c == 0).unwrap_or(input.len());
    let mut copy = input[..len].to_vec();
    parse_xml(&mut copy, &mut p);

    // Create gradients after all definitions have been parsed
    create_gradients(&mut p);

    // Scale to viewBox
    scale_to_viewbox(&mut p, units.as_bytes());

    p.image
}

/// `nsvgParseFromFile`: `None` when the file can't be read.
pub fn parse_from_file(filename: &FsPath, units: &str, dpi: f32) -> Option<Image> {
    let data = std::fs::read(filename).ok()?;
    Some(parse(&data, units, dpi))
}

// `nsvgDuplicatePath` is `Path::clone`; `nsvgDelete` is dropping the image.

#[cfg(test)]
mod tests;
