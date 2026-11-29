---
type: Reference
title: Vendored FreeType
description: The FreeType sources MiSTerStation compiles in (2.13.2 as freetype-sys-nopng bundled it), their build configuration, the backported CVE fixes and how to update them.
tags: [freetype, vendoring, security, build, licences]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-29T20:00:00Z }
sources:
  - { id: ft-git, resource: https://gitlab.freedesktop.org/freetype/freetype/-/tree/37cefe33b284d0bad4ec52bcccc1a8c2d8704340, title: "FreeType at 37cefe33 (VER-2-13-2-173)" }
  - { id: ft-sys-nopng, resource: https://crates.io/crates/freetype-sys-nopng/0.24.0, title: freetype-sys-nopng 0.24.0 }
  - { id: cve-23865, resource: https://nvd.nist.gov/vuln/detail/CVE-2026-23865, title: CVE-2026-23865 }
  - { id: cve-50811, resource: https://nvd.nist.gov/vuln/detail/CVE-2026-50811, title: CVE-2026-50811 }
  - { id: cve-95512, resource: https://nvd.nist.gov/vuln/detail/CVE-2026-95512, title: CVE-2026-95512 }
  - { id: fix-23865, resource: https://gitlab.freedesktop.org/freetype/freetype/-/commit/fc85a255849229c024c8e65f536fe1875d84841c, title: "[ttgxvar] Check for overflow in array size computation (fc85a255)" }
  - { id: fix-95512, resource: https://gitlab.freedesktop.org/freetype/freetype/-/commit/f3ca71c9900fe860849b3163a6e2c1e765b291d9, title: "cid_read_subrs: Limit overlaps (f3ca71c9)" }
  - { id: bug-50811, resource: https://gitlab.freedesktop.org/freetype/freetype/-/commit/f64c7db2fee3f5304df1cd722df72699736118f3, title: "[gxvar] Set doblend to FALSE if at default location (f64c7db2, introduces CVE-2026-50811)" }
  - { id: debian, resource: https://security-tracker.debian.org/tracker/source-package/freetype, title: Debian security tracker (freetype) }
  - { id: decisions, resource: ../../docs/research/decisions.md, title: "Decisions: FreeType's security fixes" }
---

# Vendored FreeType

MiSTerStation renders all text with FreeType, compiled from the sources
in this directory and linked statically (CLAUDE.md's exception to the C
dependency rule: ES's text layout depends on FreeType's exact glyph
metrics). It stays at the FreeType it has always used, with the security
fixes of its known CVEs backported (owner's decision[^decisions]).

| Path | What it is |
|---|---|
| `freetype2/` | FreeType's sources (a subset, below), patched |
| `patches/` | the backported fixes, one `.patch` per CVE, already applied to `freetype2/` |
| `build.rs` | compiles `freetype2/` with `cc` into a static library |
| `src/lib.rs` | the Rust declarations of the part of FreeType's API the font code calls |
| `Cargo.toml` | the crate `misterstation-freetype-sys` (`freetype_sys` in the code), a path dependency of MiSTerStation |
| `LICENSE-MIT` | the licence of the Rust declarations |

## Which FreeType

The crate it replaces, `freetype-sys-nopng` 0.24.0[^ft-sys-nopng] (one
release, unmaintained), says it bundles FreeType 2.13.2. Its tree is in
fact **FreeType's git at 37cefe33** (`VER-2-13-2-173-g37cefe33`,
2024-06-29)[^ft-git]: 2.13.2 plus 173 commits, still reporting 2.13.2
(`FREETYPE_PATCH`), and differing from the 2.13.2 tarball (GPOS kerning
option, the autofitter, the caches...). `freetype2/` is that commit, byte
for byte the crate's tree for every file kept, so glyph bitmaps and
metrics are unchanged; "FreeType 2.13.2" in the documentation means this
tree.

Kept: `src/` without `gxvalid`, `otvalid`, `tools` and `dlg` (not
compiled); `include/`; `LICENSE.TXT`, `README`, `docs/FTL.TXT`,
`docs/GPLv2.TXT`; `CMakeLists.txt`, `builds/cmake/` (but `testbuild.sh`)
and the four `builds/unix/` files it reads (`configure.raw`,
`ftconfig.h.in`, `ftsystem.c`, `freetype2.in`), which
`scripts/build-es-reference.sh` uses to build the same FreeType for the
reference ES. Left out: the other build systems, `devel/`, `objs/`,
`tests/`, `subprojects/` and the rest of `docs/` and `builds/`.

## Configuration

`build.rs` reproduces the crate's `bundled` build exactly: the same 42
translation units in the same order (every module of FreeType's default
`ftmodule.h`, the base files, `src/base/ftsystem.c` and `ftdebug.c`), the
include paths `.`, `freetype2/include`, `freetype2/src`,
`FT2_BUILD_LIBRARY`, `cc`'s default flags without warnings, and
FreeType's own unmodified `ftoption.h` and `ftmodule.h`: no system zlib,
libpng, bzip2, Brotli or HarfBuzz (the gzip module uses FreeType's zlib
copy), TrueType bytecode interpreter v40, GX/OpenType variations on, SVG
hooks without a renderer, no logging.

Checked when vendoring: the 42 object files compiled from the crate's
tree and from `freetype2/` before the patches, with the same flags, are
byte for byte identical.

## Backported security fixes

| CVE | In this FreeType | Reachable from a theme font | Fix |
|---|---|---|---|
| CVE-2026-23865[^cve-23865] | yes (introduced by 115e9275, 2.13.1) | yes: FreeType parses MVAR when it opens any variable font (`FT_New_Memory_Face` selects the default instance) | `patches/0001-...` = upstream fc85a255[^fix-23865] (2.14.2), unchanged |
| CVE-2026-95512[^cve-95512] | yes | yes: the CID driver is compiled in and tried by `FT_New_Memory_Face` | `patches/0002-...` = upstream f3ca71c9[^fix-95512] (2.15.0), unchanged |
| CVE-2026-50811[^cve-50811] | **no** | no | none: the out-of-bounds read in `TT_Get_Var_Design` was introduced by f64c7db2[^bug-50811] (2.14.0); here the function writes 0 past the axes and reads nothing (Debian's tracker: "vulnerable code introduced later"[^debian]). MiSTerStation never calls `FT_Get_Var_Design_Coordinates` either. |

* **CVE-2026-23865**: in `tt_var_load_item_variation_store`
  (`src/truetype/ttgxvar.c`), `per_region_size * item_count` wraps in 32
  bits: an HVAR, VVAR or MVAR table can get a 4-byte delta array that
  FreeType then reads gigabytes past. The fix refuses the table
  (`Array_Too_Large`) and FreeType goes on without it.
* **CVE-2026-95512**: in `cid_read_subrs` (`src/cid/cidload.c`), the
  subroutines of a CID-keyed font are read and decrypted once per font
  dictionary, so dictionaries whose subroutine ranges overlap make a small
  file cost unbounded memory and time. The fix refuses a font whose
  subroutines add up to more than four times its size
  (`Invalid_File_Format`).

Both fixes only change what happens with these malformed fonts. Checked:

* every glyph of 1,593 font files (the bundled fonts and every font of
  the development machine: TrueType, CFF OpenType, variable, TTC, WOFF,
  Type 1, bitmap), at 8 pixel sizes, 8.8 million renders through
  MiSTerStation's calls, has the same bitmap and metrics with the patched
  build as with freetype-sys-nopng's;
* `src/core/resources/font/ft.rs` tests build each reproducer in memory:
  a variable font whose MVAR overflows (the unpatched FreeType crashes on
  it) opens and renders exactly like the font without that table, and a
  CID font of 8 overlapping dictionaries is refused while one of 4 opens.

## Updating

1. Pick the new upstream commit or release; check its glyph metrics
   against the reference ES first (`docs/es-reference.md`: 2.14.3 changes
   721 of 1,508 font comparisons, which needs the owner's decision).
2. Replace `freetype2/` with the same subset of the new tree, as a commit
   of its own ("vendor as-is").
3. Re-apply each patch still needed (`patch -p1 -d freetype2 <
   patches/NNNN-....patch`), drop those upstream now contains, one commit
   each.
4. Compare `build.rs`'s file list with the new `CMakeLists.txt`
   (`BASE_SRCS`) and `include/freetype/config/ftmodule.h`.
5. Set `[package.metadata.freetype] upstream` in `Cargo.toml` to the new
   commit and update `LICENSES/FreeType.txt` (version, commit, the CVEs of
   `patches/`, the credit's year, the licence texts if they changed):
   `tools/third-party-notices` refuses to package a release until they
   match (`just test-tools`).
6. Run the font tests, the reference tests and the theme sweep
   (`docs/es-reference.md`); update this file and the decision row.

For a new CVE: check whether the vulnerable code is in `freetype2/` (it
may be newer, as CVE-2026-50811's), take the upstream commit unchanged
where it applies, record it under `patches/` with its upstream header, a
note of what was adapted, and a test (the patch file's name carries the
CVE id, which `LICENSES/FreeType.txt` must then name).

[^ft-git]: FreeType at 37cefe33 (VER-2-13-2-173)
[^ft-sys-nopng]: freetype-sys-nopng 0.24.0
[^cve-23865]: CVE-2026-23865
[^cve-50811]: CVE-2026-50811
[^cve-95512]: CVE-2026-95512
[^fix-23865]: [ttgxvar] Check for overflow in array size computation (fc85a255)
[^fix-95512]: cid_read_subrs: Limit overlaps (f3ca71c9)
[^bug-50811]: [gxvar] Set doblend to FALSE if at default location (f64c7db2)
[^debian]: Debian security tracker (freetype)
[^decisions]: Decisions: FreeType's security fixes
