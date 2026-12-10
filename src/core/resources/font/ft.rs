//! The FreeType calls of [`super`] (ES's `Font.cpp`: `FT_Init_FreeType`,
//! `FT_New_Memory_Face`, `FT_Set_Pixel_Sizes`, `FT_Get_Char_Index`,
//! `FT_Load_Char`, `FT_Done_Face`) behind a safe interface: the library,
//! faces owning the bytes they read, and the bitmap `FT_Load_Char`
//! renders, borrowed from its face until the next load. The font code's
//! only `unsafe` (see the unsafe policy, `docs/ARCHITECTURE.md`).

#![allow(unsafe_code)]

use std::ptr::NonNull;
use std::rc::Rc;

use freetype_sys as sys;

use super::SharedFontFile;
use crate::core::resources::resource_manager::ResourceData;

/// `FT_Library`, made once per thread (`Font::initLibrary`) and never
/// released (ES never calls `FT_Done_FreeType`): no face outlives it.
/// Not `Send` (FreeType objects stay on the thread that made them).
#[derive(Clone, Copy)]
pub(super) struct Library(NonNull<sys::FT_LibraryRec>);

impl Library {
    /// `FT_Init_FreeType`; `None` on error.
    pub(super) fn init() -> Option<Self> {
        let mut library: sys::FT_Library = std::ptr::null_mut();
        // SAFETY: `library` is a valid out pointer.
        if unsafe { sys::FT_Init_FreeType(&raw mut library) } != 0 {
            return None;
        }
        NonNull::new(library).map(Self)
    }
}

/// The bytes of a font file a face reads from.
pub(super) enum FaceData {
    /// ES's `ResourceData`, read for the face (the font itself).
    Owned(ResourceData),
    /// A fallback font file, mapped once per path and shared by every font
    /// size (item B8 of the Batocera report).
    Shared(Rc<SharedFontFile>),
}

impl FaceData {
    /// The bytes: a heap buffer or a mapping, neither of which moves when
    /// the `FaceData` does.
    pub(super) fn as_slice(&self) -> &[u8] {
        match self {
            FaceData::Owned(data) => data.as_slice(),
            FaceData::Shared(file) => file.as_slice(),
        }
    }

    /// `ResourceData::length`.
    pub(super) fn len(&self) -> usize {
        self.as_slice().len()
    }
}

/// `Font::FontFace`: a FreeType face over the font bytes it owns, sized
/// by `FT_Set_Pixel_Sizes(face, 0, size)`, released on drop. A face
/// FreeType could not open is kept as such, as ES keeps its null face: it
/// has no glyph.
pub(super) struct Face {
    face: Option<NonNull<sys::FT_FaceRec>>,
    /// The bytes FreeType reads, owned (and so alive and unmoved) as long
    /// as the face.
    data: FaceData,
}

impl Face {
    /// `FT_New_Memory_Face` over `data`, then `FT_Set_Pixel_Sizes`.
    pub(super) fn new(library: Option<Library>, data: FaceData, size: i32) -> Self {
        // (without a library FreeType fails as for bytes it can't read)
        let face = library.and_then(|library| {
            let bytes = data.as_slice();
            let mut face: sys::FT_Face = std::ptr::null_mut();
            // SAFETY: a live library; `bytes` stays alive and unmoved as long
            // as the face (owned by `data`, see `FaceData::as_slice`); `face`
            // is a valid out pointer. FreeType rejects empty data.
            let err = unsafe {
                sys::FT_New_Memory_Face(
                    library.0.as_ptr(),
                    bytes.as_ptr(),
                    bytes.len() as sys::FT_Long,
                    0,
                    &raw mut face,
                )
            };
            let face = NonNull::new(face).filter(|_| err == 0)?;
            // SAFETY: the face was just created.
            unsafe { sys::FT_Set_Pixel_Sizes(face.as_ptr(), 0, size as sys::FT_UInt) };
            Some(face)
        });
        Face { face, data }
    }

    /// Whether FreeType opened the face.
    pub(super) fn is_open(&self) -> bool {
        self.face.is_some()
    }

    /// The bytes the face reads.
    pub(super) fn data(&self) -> &FaceData {
        &self.data
    }

    /// `FT_Get_Char_Index(face, id)`: 0 when the face has no glyph for
    /// `id` (as for a face FreeType could not open).
    pub(super) fn char_index(&self, id: u32) -> u32 {
        let Some(face) = self.face else {
            return 0;
        };
        // SAFETY: a live face.
        unsafe { sys::FT_Get_Char_Index(face.as_ptr(), sys::FT_ULong::from(id)) }
    }

    /// `FT_Load_Char(face, id, FT_LOAD_RENDER)`: the glyph rendered into
    /// the face's glyph slot, which the next load overwrites (hence the
    /// borrow); `None` on error.
    pub(super) fn load_char(&mut self, id: u32) -> Option<GlyphBitmap<'_>> {
        let face = self.face?;
        // SAFETY: a live face, exclusively borrowed.
        let err = unsafe {
            sys::FT_Load_Char(face.as_ptr(), sys::FT_ULong::from(id), sys::FT_LOAD_RENDER)
        };
        if err != 0 {
            return None;
        }
        // SAFETY: a live face's glyph slot, which stays valid and unchanged
        // until the next `FT_Load_Char` or `FT_Done_Face`: both need the
        // face borrowed mutably, which the returned bitmap prevents.
        let slot = unsafe { &*(*face.as_ptr()).glyph };
        let b = &slot.bitmap;
        let len = b.rows.max(0) as usize * b.pitch.unsigned_abs() as usize;
        let buffer = if b.buffer.is_null() || len == 0 {
            &[][..]
        } else {
            // SAFETY: a rendered bitmap holds `rows * |pitch|` bytes at
            // `buffer`, owned by the glyph slot (see above).
            unsafe { std::slice::from_raw_parts(b.buffer, len) }
        };
        Some(GlyphBitmap {
            width: b.width,
            rows: b.rows,
            pitch: b.pitch,
            buffer,
            metrics: slot.metrics,
        })
    }

    /// The code points the face maps (`FT_Get_First_Char`,
    /// `FT_Get_Next_Char`); none when it is not open.
    #[cfg(test)]
    pub(super) fn code_points(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let Some(face) = self.face else {
            return out;
        };
        let mut glyph: sys::FT_UInt = 0;
        // SAFETY: a live face; `glyph` is a valid out pointer.
        let mut c = unsafe { sys::FT_Get_First_Char(face.as_ptr(), &raw mut glyph) };
        while glyph != 0 {
            out.push(c as u32);
            // SAFETY: as above.
            c = unsafe { sys::FT_Get_Next_Char(face.as_ptr(), c, &raw mut glyph) };
        }
        out
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        if let Some(face) = self.face {
            // SAFETY: the face was created by `FT_New_Memory_Face` and is
            // released once, before `data` (dropped after this).
            unsafe { sys::FT_Done_Face(face.as_ptr()) };
        }
    }
}

/// A glyph rendered by [`Face::load_char`].
pub(super) struct GlyphBitmap<'a> {
    pub(super) width: i32,
    pub(super) rows: i32,
    /// Bytes from one row to the next, negative for bottom-up rows.
    pub(super) pitch: i32,
    /// `rows * |pitch|` bytes, the first row first (the last one when
    /// `pitch` is negative); empty without a bitmap.
    pub(super) buffer: &'a [u8],
    pub(super) metrics: sys::FT_Glyph_Metrics,
}

#[cfg(test)]
mod tests {
    use super::{Face, FaceData, Library, sys};
    use crate::core::resources::resource_manager::ResourceData;
    use std::fmt::Write as _;
    use std::mem::{offset_of, size_of};

    /// The vendored declarations (`third_party/freetype/src/lib.rs`) have
    /// FreeType 2.13's layout: the sizes and the offsets read here, as C
    /// gives them for the 64-bit targets (`x86_64`, `aarch64`) and the 32-bit
    /// one (armv7).
    #[test]
    fn declarations_have_freetype_layout() {
        let layout = [
            size_of::<sys::FT_Bitmap>(),
            size_of::<sys::FT_Glyph_Metrics>(),
            size_of::<sys::FT_FaceRec>(),
            offset_of!(sys::FT_FaceRec, glyph),
            size_of::<sys::FT_GlyphSlotRec>(),
            offset_of!(sys::FT_GlyphSlotRec, metrics),
            offset_of!(sys::FT_GlyphSlotRec, bitmap),
        ];
        let c = if cfg!(target_pointer_width = "64") {
            [40, 64, 248, 152, 304, 48, 152]
        } else {
            [24, 32, 132, 84, 160, 24, 76]
        };
        assert_eq!(layout, c);
    }

    /// A face over `bytes` at 20 pixels.
    fn face(bytes: Vec<u8>) -> Face {
        let length = bytes.len();
        let data = FaceData::Owned(ResourceData {
            ptr: Some(bytes),
            length,
            stamp: 0,
        });
        Face::new(Library::init(), data, 20)
    }

    /// The bitmap and metrics of `c` in `face`.
    fn glyph(face: &mut Face, c: char) -> (Vec<u8>, i32, i32, sys::FT_Glyph_Metrics) {
        let g = face.load_char(u32::from(c)).expect("glyph");
        (g.buffer.to_vec(), g.width, g.rows, g.metrics)
    }

    fn be16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    fn be32(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    /// `font` (a TrueType file) with `extra` tables added.
    fn with_tables(font: &[u8], extra: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
        let read16 = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
        let read32 = |at: usize| {
            usize::try_from(u32::from_be_bytes([
                font[at],
                font[at + 1],
                font[at + 2],
                font[at + 3],
            ]))
            .unwrap()
        };
        let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..read16(4))
            .map(|i| {
                let record = 12 + 16 * i;
                let (offset, length) = (read32(record + 8), read32(record + 12));
                (
                    font[record..record + 4].try_into().unwrap(),
                    font[offset..offset + length].to_vec(),
                )
            })
            .collect();
        tables.extend(extra);
        tables.sort_by_key(|t| t.0);
        let mut out = Vec::new();
        be32(&mut out, 0x0001_0000);
        be16(&mut out, u16::try_from(tables.len()).unwrap());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + 16 * tables.len();
        for (tag, data) in &tables {
            out.extend_from_slice(tag);
            be32(&mut out, 0);
            be32(&mut out, u32::try_from(offset).unwrap());
            be32(&mut out, u32::try_from(data.len()).unwrap());
            offset += data.len().next_multiple_of(4);
        }
        for (_, data) in &tables {
            out.extend_from_slice(data);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }

    /// CVE-2026-23865 (backported fix, `third_party/freetype/patches/0001`):
    /// a variable font whose MVAR item variation data has
    /// `2 * (wordDeltaCount + regionIndexCount) * itemCount` = 2^32 + 4
    /// bytes of deltas. Unpatched, FreeType allocates 4 bytes and reads far
    /// past them while opening and sizing the face (a crash); patched, it
    /// ignores the MVAR table and the font renders as without it.
    #[test]
    fn overflowing_variation_store_is_ignored() {
        const REGIONS: u16 = 16513;
        const WORDS: u16 = 16512;
        const ITEMS: u16 = 65026;
        let base = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/opensans_hebrew_condensed_regular.ttf"
        ))
        .unwrap();
        // fvar: one axis (wght 100..400..900), no named instance
        let mut fvar = Vec::new();
        be32(&mut fvar, 0x0001_0000);
        for v in [16, 2, 1, 20, 0, 8] {
            be16(&mut fvar, v);
        }
        fvar.extend_from_slice(b"wght");
        for v in [100 << 16, 400 << 16, 900 << 16] {
            be32(&mut fvar, v);
        }
        be16(&mut fvar, 0);
        be16(&mut fvar, 256);
        // MVAR: one value record (hasc) on the last item of the store
        let mut mvar = Vec::new();
        for v in [1, 0, 0, 8, 1, 20] {
            be16(&mut mvar, v);
        }
        mvar.extend_from_slice(b"hasc");
        be16(&mut mvar, 0);
        be16(&mut mvar, ITEMS - 1);
        // the item variation store: its region list, then one item
        // variation data with long words
        be16(&mut mvar, 1);
        be32(&mut mvar, 12);
        be16(&mut mvar, 1);
        be32(&mut mvar, 12 + 4 + u32::from(REGIONS) * 6);
        be16(&mut mvar, 1);
        be16(&mut mvar, REGIONS);
        for _ in 0..REGIONS {
            for v in [0, 0x4000, 0x4000] {
                be16(&mut mvar, v);
            }
        }
        be16(&mut mvar, ITEMS);
        be16(&mut mvar, 0x8000 | WORDS);
        be16(&mut mvar, REGIONS);
        for i in 0..REGIONS {
            be16(&mut mvar, i);
        }
        mvar.extend_from_slice(&[0x7f; 64]);
        let font = with_tables(&base, vec![(*b"fvar", fvar), (*b"MVAR", mvar)]);

        let mut crafted = face(font);
        assert!(crafted.is_open());
        let mut plain = face(base);
        for c in ['A', 'g', '0'] {
            assert_eq!(glyph(&mut crafted, c), glyph(&mut plain, c), "{c}");
        }
    }

    /// A CID-keyed font of `dicts` font dictionaries that all map the same
    /// subroutine, spanning the whole 2000-byte binary section.
    fn cid_font(dicts: usize) -> Vec<u8> {
        const DATA: usize = 2000;
        let mut ps = String::from(
            "%!PS-Adobe-3.0 Resource-CIDFont\n/CIDFontName /Overlap def\n\
             /CIDFontType 0 def\n/FontBBox [0 0 1000 1000] def\n\
             /CIDMapOffset 0 def\n/FDBytes 0 def\n/GDBytes 1 def\n/CIDCount 1 def\n",
        );
        writeln!(ps, "/FDArray {dicts} array").unwrap();
        for i in 0..dicts {
            write!(
                ps,
                "dup {i}\n%ADOBeginFontDict\n/FontMatrix [0.001 0 0 0.001 0 0] def\n\
                 /SubrMapOffset 1 def /SDBytes 2 def /SubrCount 1 def\n%ADOEndFontDict\nput\n"
            )
            .unwrap();
        }
        write!(ps, "(Binary) {DATA} StartData ").unwrap();
        let mut font = ps.into_bytes();
        // the CID map (one byte), the subroutine map (two 2-byte offsets:
        // 5 and the end of the data), then the subroutine
        let mut data = vec![0; DATA];
        data[1..3].copy_from_slice(&5u16.to_be_bytes());
        data[3..5].copy_from_slice(&u16::try_from(DATA).unwrap().to_be_bytes());
        font.extend_from_slice(&data);
        font
    }

    /// CVE-2026-95512 (backported fix, `third_party/freetype/patches/0002`):
    /// font dictionaries mapping overlapping subroutines made FreeType
    /// allocate and decrypt the same bytes once per dictionary, without
    /// bound. Patched, a font whose subroutines add up to more than four
    /// times its size is refused, while a few overlaps still open.
    #[test]
    fn cid_font_with_overlapping_subroutines_is_refused() {
        assert!(face(cid_font(4)).is_open());
        assert!(!face(cid_font(8)).is_open());
    }
}
