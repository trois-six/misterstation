//! nanosvg parser: number, color, unit, transform, path and gradient
//! parsing as in ES's nanosvg, quirks included.

use super::*;

fn parse_px(svg: &str) -> Image {
    parse(svg.as_bytes(), "px", 96.0)
}

#[test]
fn atof_is_nanosvgs() {
    assert_eq!(atof(b"1.5"), 1.5);
    assert_eq!(atof(b"-.5e2"), -50.0);
    assert_eq!(atof(b"+3"), 3.0);
    // no digits: 0, the exponent alone is not a number
    assert_eq!(atof(b"e5"), 0.0);
    assert_eq!(atof(b"."), 0.0);
    assert_eq!(atof(b"abc"), 0.0);
    // an exponent without digits is ignored; strtol skips whitespace
    assert_eq!(atof(b"2e"), 2.0);
    assert_eq!(atof(b"2e 1"), 20.0);
    assert_eq!(atof(b"2E-1"), 0.2);
    // stops at the first character that isn't part of the number
    assert_eq!(atof(b"12px"), 12.0);
    // nanosvg quirk kept: a fraction of more than 18 digits saturates
    // strtoll (LLONG_MAX / 10^23)
    assert_eq!(
        atof(b"0.12345678901234567890123"),
        i64::MAX as f64 / 10f64.powf(23.0)
    );
    // 0 * inf
    assert!(atof(b"0e999").is_nan());
}

#[test]
fn strtoll_saturates() {
    assert_eq!(strtoll(b"99999999999999999999", 0), (i64::MAX, 20));
    assert_eq!(strtoll(b"-99999999999999999999", 0), (i64::MIN, 21));
    assert_eq!(strtoll(b"9223372036854775808", 0), (i64::MAX, 19));
    assert_eq!(strtoll(b"-9223372036854775808", 0), (i64::MIN, 20));
    assert_eq!(strtoll(b" \t+42x", 0), (42, 5));
    assert_eq!(strtoll(b"x", 0), (0, 0));
    assert_eq!(strtoll(b"-", 0), (0, 0));
}

#[test]
fn parse_number_copies_63_bytes_at_most() {
    let mut it = [0u8; 64];
    assert_eq!(parse_number(b"-1.5e+3,", 0, &mut it), 7);
    assert_eq!(cstr(&it), b"-1.5e+3");
    // "em" and "ex" are units, not exponents
    assert_eq!(parse_number(b"2em", 0, &mut it), 1);
    assert_eq!(cstr(&it), b"2");
    let long = "1".repeat(100);
    assert_eq!(parse_number(long.as_bytes(), 0, &mut it), 100);
    assert_eq!(cstr(&it).len(), 63);
}

#[test]
fn colors() {
    assert_eq!(parse_color(b"#ff8000"), 0x0080ff);
    assert_eq!(parse_color(b"  #f80"), 0x0088ff);
    // #abcd: two 2-digit values only, so the 1-digit form wins
    assert_eq!(parse_color(b"#abcd"), 0xccbbaa);
    // the third value may have one digit
    assert_eq!(parse_color(b"#aabbc"), 0x0cbbaa);
    // sscanf skips whitespace before %x
    assert_eq!(parse_color(b"# 10 20 30"), 0x302010);
    assert_eq!(parse_color(b"#zz"), 0x808080);
    assert_eq!(parse_color(b"rgb(255, 0, 10)"), 0x0a00ff);
    assert_eq!(parse_color(b"rgb(255,0,10)"), 0x0a00ff);
    // clipped
    assert_eq!(parse_color(b"rgb(300, 0, 0)"), 0x0000ff);
    // percents
    assert_eq!(parse_color(b"rgb(100%, 50%, 0%)"), 0x0080ff);
    assert_eq!(parse_color(b"rgb( 10.5% ,0%,0%)"), 0x00001b);
    // "33.%" and negative percents are errors: gray
    assert_eq!(parse_color(b"rgb(33.%,0%,0%)"), 0x808080);
    assert_eq!(parse_color(b"rgb(-5%,0%,0%)"), 0x808080);
    assert_eq!(parse_color(b"red"), 0x0000ff);
    assert_eq!(
        parse_color(b"lightgoldenrodyellow"),
        nsvg_rgb(250, 250, 210)
    );
    assert_eq!(parse_color(b"Red"), 0x808080);
    assert_eq!(parse_color(b"currentColor"), 0x808080);
}

#[test]
fn units_at_96_dpi() {
    let img = parse_px("<svg width='1in' height='2.54cm'></svg>");
    assert_eq!((img.width, img.height), (96.0, 96.0));
    let img = parse_px("<svg width='72pt' height='6pc'></svg>");
    assert_eq!((img.width, img.height), (96.0, 96.0));
    let img = parse_px("<svg width='25.4mm' height='10'></svg>");
    assert_eq!((img.width, img.height), (96.0, 10.0));
    // percents of nothing
    let img = parse_px("<svg width='50%' height='10'></svg>");
    assert_eq!((img.width, img.height), (0.0, 10.0));
}

#[test]
fn size_from_the_view_box_or_the_shapes() {
    let img = parse_px("<svg viewBox='0 0 30 20'></svg>");
    assert_eq!((img.width, img.height), (30.0, 20.0));
    // no size at all: the bounds of the shapes
    let img = parse_px("<svg><rect x='5' y='5' width='10' height='4'/></svg>");
    assert_eq!((img.width, img.height), (10.0, 4.0));
    assert_eq!(img.shapes[0].bounds, [0.0, 0.0, 10.0, 4.0]);
    // nothing: 0 x 0, which ES rejects
    let img = parse_px("<svg></svg>");
    assert_eq!((img.width, img.height), (0.0, 0.0));
    let img = parse_px("garbage");
    assert_eq!((img.width, img.height), (0.0, 0.0));
}

#[test]
fn view_box_scales_without_preserving_the_aspect_ratio() {
    // no preserveAspectRatio: nanosvg's default is "none"
    let img = parse_px(
        "<svg width='20' height='10' viewBox='0 0 10 10'><rect width='10' height='10'/></svg>",
    );
    assert_eq!(img.shapes[0].bounds, [0.0, 0.0, 20.0, 10.0]);
    let img = parse_px(
        "<svg width='20' height='10' viewBox='0 0 10 10' preserveAspectRatio='xMidYMid meet'><rect width='10' height='10'/></svg>",
    );
    assert_eq!(img.shapes[0].bounds, [5.0, 0.0, 15.0, 10.0]);
}

#[test]
fn incomplete_view_box_ends_the_svg_element() {
    // nanosvg quirk kept: the attributes after an incomplete viewBox are
    // ignored
    let img =
        parse_px("<svg viewBox='0 0' width='5' height='5'><rect width='1' height='1'/></svg>");
    assert_eq!((img.width, img.height), (1.0, 1.0));
}

#[test]
fn paths_are_cubic_beziers() {
    let img = parse_px("<svg width='10' height='10'><path d='M0 0L10 0 10 10z'/></svg>");
    assert_eq!(img.shapes.len(), 1);
    let path = &img.shapes[0].paths[0];
    // 1 + 3 per segment: two lines and the closing one
    assert_eq!(path.npts, 10);
    assert!(path.closed);
    assert_eq!(&path.pts[..2], &[0.0, 0.0]);
    assert_eq!(&path.pts[6..8], &[10.0, 0.0]);
    assert_eq!(path.bounds, [0.0, 0.0, 10.0, 10.0]);
    // the shape's default fill is opaque black, no stroke
    assert_eq!(img.shapes[0].fill.kind, NSVG_PAINT_COLOR);
    assert_eq!(img.shapes[0].fill.color, 0xff00_0000);
    assert_eq!(img.shapes[0].stroke.kind, NSVG_PAINT_NONE);
}

#[test]
fn subpaths_are_listed_newest_first() {
    let img = parse_px("<svg width='10' height='10'><path d='M0 0h1v1zM5 5h1v1z'/></svg>");
    let paths = &img.shapes[0].paths;
    assert_eq!(paths.len(), 2);
    assert_eq!(&paths[0].pts[..2], &[5.0, 5.0]);
    assert_eq!(&paths[1].pts[..2], &[0.0, 0.0]);
}

#[test]
fn relative_and_smooth_commands() {
    let img = parse_px(
        "<svg width='10' height='10'><path d='m1 1 2 0 q1 1 2 0 t2 0 c1 1 2 1 3 0 s2 -1 3 0 H0 V5 h1 v1'/></svg>",
    );
    let path = &img.shapes[0].paths[0];
    assert!(!path.closed);
    let n = path.npts as usize;
    assert_eq!(&path.pts[(n - 1) * 2..], &[1.0, 6.0]);
}

#[test]
fn arcs() {
    // a half circle of radius 5 from (0,5) to (10,5)
    let img = parse_px("<svg width='10' height='10'><path d='M0 5A5 5 0 0 1 10 5'/></svg>");
    let path = &img.shapes[0].paths[0];
    let n = path.npts as usize;
    assert_eq!(n % 3, 1);
    assert!((path.pts[(n - 1) * 2] - 10.0).abs() < 1e-4);
    // the flags may be written without separators
    let img2 = parse_px("<svg width='10' height='10'><path d='M0 5a5 5 0 0110 0'/></svg>");
    assert_eq!(img2.shapes[0].paths[0].pts, path.pts);
}

#[test]
fn commands_before_the_first_move_are_ignored() {
    let img = parse_px("<svg width='10' height='10'><path d='L5 5 M0 0 L10 10'/></svg>");
    assert_eq!(img.shapes[0].paths.len(), 1);
    assert_eq!(&img.shapes[0].paths[0].pts[..2], &[0.0, 0.0]);
}

#[test]
fn styles_and_attributes() {
    let img = parse_px(
        "<svg width='10' height='10'><g fill='red' stroke='#00f' stroke-width='2'><rect style=' fill : #00ff00 ; opacity:0.5; ' width='5' height='5'/></g></svg>",
    );
    let shape = &img.shapes[0];
    assert_eq!(shape.fill.color, 0xff00_ff00);
    assert_eq!(shape.stroke.kind, NSVG_PAINT_COLOR);
    assert_eq!(shape.stroke.color, 0xffff_0000);
    assert_eq!(shape.stroke_width, 2.0);
    assert_eq!(shape.opacity, 0.5);
    // the group's attributes end with it
    let img = parse_px(
        "<svg width='10' height='10'><g fill='red'></g><rect width='5' height='5'/></svg>",
    );
    assert_eq!(img.shapes[0].fill.color, 0xff00_0000);
}

#[test]
fn display_none_hides() {
    let img = parse_px(
        "<svg width='10' height='10'><g display='none'><rect width='5' height='5' display='inline'/></g></svg>",
    );
    assert_eq!(img.shapes[0].flags & NSVG_FLAGS_VISIBLE, 0);
}

#[test]
fn transforms() {
    let mut t = [0.0; 6];
    parse_transform(&mut t, b"translate(10, 20) scale(2)");
    assert_eq!(t, [2.0, 0.0, 0.0, 2.0, 10.0, 20.0]);
    parse_transform(&mut t, b"matrix(1 2 3 4 5 6)");
    assert_eq!(t, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    parse_transform(&mut t, b"rotate(90)");
    assert!((t[1] - 1.0).abs() < 1e-6 && (t[2] + 1.0).abs() < 1e-6);
    // ES bug fixed: an incomplete matrix is ignored (was uninitialized)
    parse_transform(&mut t, b"matrix(1 2 3)");
    assert_eq!(t, IDENTITY);
    // ES bug fixed: missing arguments are zero (were uninitialized)
    parse_transform(&mut t, b"translate()");
    assert_eq!(t, IDENTITY);
    // too many arguments: skipped
    parse_transform(&mut t, b"translate(1 2 3) scale(3)");
    assert_eq!(t, [3.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
    let img = parse_px(
        "<svg width='10' height='10'><rect transform='translate(2 3)' width='1' height='1'/></svg>",
    );
    assert_eq!(img.shapes[0].bounds, [2.0, 3.0, 3.0, 4.0]);
}

#[test]
fn rect_circle_ellipse_line_poly() {
    let img = parse_px(
        "<svg width='100' height='100'>\
         <rect x='1' y='2' width='10' height='20' rx='2'/>\
         <circle cx='50' cy='50' r='10'/>\
         <ellipse cx='50' cy='50' rx='10' ry='5'/>\
         <line x1='0' y1='0' x2='10' y2='10'/>\
         <polyline points='0,0 10,0 10,10'/>\
         <polygon points='0 0 10 0 10 10'/>\
         <rect width='0' height='5'/>\
         </svg>",
    );
    assert_eq!(img.shapes.len(), 6);
    assert_eq!(img.shapes[0].bounds, [1.0, 2.0, 11.0, 22.0]);
    assert_eq!(img.shapes[1].bounds, [40.0, 40.0, 60.0, 60.0]);
    assert_eq!(img.shapes[2].bounds, [40.0, 45.0, 60.0, 55.0]);
    assert!(!img.shapes[3].paths[0].closed);
    assert!(!img.shapes[4].paths[0].closed);
    assert!(img.shapes[5].paths[0].closed);
}

#[test]
fn gradients() {
    let img = parse_px(
        "<svg width='10' height='10'><defs>\
         <linearGradient id='g'><stop offset='1' stop-color='#fff'/><stop offset='0' stop-color='#000' stop-opacity='0.5'/></linearGradient>\
         <linearGradient id='h' xlink:href='#g' x2='0%' y2='100%'/>\
         </defs>\
         <rect width='10' height='10' fill='url(#h)'/>\
         <rect width='10' height='10' fill='url(#missing)'/>\
         </svg>",
    );
    let fill = &img.shapes[0].fill;
    assert_eq!(fill.kind, NSVG_PAINT_LINEAR_GRADIENT);
    let grad = fill.gradient.as_ref().unwrap();
    // stops sorted by offset, the references' stops taken
    assert_eq!(grad.stops.len(), 2);
    assert_eq!(grad.stops[0].offset, 0.0);
    assert_eq!(grad.stops[0].color, 0x7f00_0000);
    assert_eq!(grad.stops[1].color, 0xffff_ffff);
    // vertical gradient over the 10x10 box: the inverse maps y to [0, 1]
    let (_, gy) = xform_point(3.0, 10.0, &grad.xform);
    assert!((gy - 1.0).abs() < 1e-6);
    // a missing gradient: no fill
    assert_eq!(img.shapes[1].fill.kind, NSVG_PAINT_NONE);
}

#[test]
fn linear_and_radial_gradient_coordinates_share_storage() {
    // nanosvg quirk kept (union): `cx` on a linear gradient is its x1
    let mut p = create_parser();
    parse_gradient(
        &mut p,
        &[b"id", b"a", b"cx", b"30%"],
        NSVG_PAINT_LINEAR_GRADIENT,
    );
    let grad = &p.gradients[0];
    assert_eq!(grad.coords[LINEAR_X1].value, 30.0);
    assert_eq!(grad.coords[LINEAR_X1].units, NSVG_UNITS_PERCENT);
    // ES bug fixed: an empty xlink:href references nothing
    parse_gradient(&mut p, &[b"xlink:href", b""], NSVG_PAINT_LINEAR_GRADIENT);
    assert_eq!(cstr(&p.gradients[1].ref_), b"");
}

#[test]
fn ids_keep_63_bytes() {
    let mut p = create_parser();
    let long = vec![b'a'; 100];
    parse_attr(&mut p, b"id", &long);
    assert_eq!(cstr(&get_attr(&p).id).len(), 63);
}

#[test]
fn xml_tokenizer_quirks() {
    // comments, processing instructions and doctype are skipped
    let img = parse_px(
        "<?xml version='1.0'?><!-- c --><!DOCTYPE svg><svg width='4' height='4'><rect width='2' height='2'/></svg>",
    );
    assert_eq!(img.shapes.len(), 1);
    // parsing stops at the first NUL byte
    let img = parse(
        b"<svg width='4' height='4'>\0<rect width='2' height='2'/></svg>",
        "px",
        96.0,
    );
    assert_eq!(img.width, 4.0);
    assert!(img.shapes.is_empty());
    // a self-closing group is the tag "g/": ignored
    let img = parse_px("<svg width='4' height='4'><g/><rect width='2' height='2'/></svg>");
    assert_eq!(img.shapes.len(), 1);
}

#[test]
fn stroke_dash_array() {
    let img = parse_px(
        "<svg width='10' height='10'><line x2='10' stroke='#000' stroke-dasharray='2, 1 x'/><line x2='10' stroke='#000' stroke-dasharray='0 0'/></svg>",
    );
    assert_eq!(img.shapes[0].stroke_dash_count, 3);
    assert_eq!(&img.shapes[0].stroke_dash_array[..3], &[2.0, 1.0, 0.0]);
    // a zero sum: no dashes
    assert_eq!(img.shapes[1].stroke_dash_count, 0);
}
