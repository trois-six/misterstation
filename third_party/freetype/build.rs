//! Compiles the vendored FreeType (`freetype2/`) into a static library.
//!
//! The configuration of freetype-sys-nopng 0.24.0's `bundled` build, which
//! this crate replaces, unchanged: the same translation units in the same
//! order, `FT2_BUILD_LIBRARY`, FreeType's own `ftoption.h` and `ftmodule.h`
//! (no zlib, libpng, bzip2, Brotli or HarfBuzz from the system), `cc`'s
//! default flags without warnings. Glyph bitmaps and metrics therefore stay
//! those of that crate; see `README.md`.

use std::path::Path;

/// The sources under `freetype2/src`, without their `.c`: every module of
/// FreeType's default `ftmodule.h` and the base files, as
/// freetype-sys-nopng lists them.
const SOURCES: &[&str] = &[
    "autofit/autofit",
    "base/ftbase",
    "base/ftbbox",
    "base/ftbdf",
    "base/ftbitmap",
    "base/ftcid",
    "base/ftdebug",
    "base/ftfstype",
    "base/ftgasp",
    "base/ftglyph",
    "base/ftgxval",
    "base/ftinit",
    "base/ftmm",
    "base/ftotval",
    "base/ftpatent",
    "base/ftpfr",
    "base/ftstroke",
    "base/ftsynth",
    "base/ftsystem",
    "base/fttype1",
    "base/ftwinfnt",
    "bdf/bdf",
    "bzip2/ftbzip2",
    "cache/ftcache",
    "cff/cff",
    "cid/type1cid",
    "gzip/ftgzip",
    "lzw/ftlzw",
    "pcf/pcf",
    "pfr/pfr",
    "psaux/psaux",
    "pshinter/pshinter",
    "psnames/psnames",
    "raster/raster",
    "sdf/sdf",
    "svg/svg",
    "sfnt/sfnt",
    "smooth/smooth",
    "truetype/truetype",
    "type1/type1",
    "type42/type42",
    "winfonts/winfnt",
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=freetype2");

    let src = Path::new("freetype2/src");
    let mut build = cc::Build::new();
    build
        .warnings(false)
        .include(".")
        .include("freetype2/include")
        .define("FT2_BUILD_LIBRARY", None);
    build.files(
        SOURCES
            .iter()
            .map(|file| src.join(file).with_extension("c")),
    );
    build.include(src);
    build.compile("freetype2");
}
