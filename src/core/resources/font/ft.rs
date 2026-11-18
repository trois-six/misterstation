//! The FreeType calls of [`super`] (ES's `Font.cpp`: `FT_Init_FreeType`,
//! `FT_New_Memory_Face`, `FT_Set_Pixel_Sizes`, `FT_Get_Char_Index`,
//! `FT_Load_Char`, `FT_Done_Face`) behind a safe interface: the library,
//! faces owning the bytes they read, and the bitmap `FT_Load_Char`
//! renders, borrowed from its face until the next load. The font code's
//! only `unsafe` (see the unsafe policy, `docs/ARCHITECTURE.md`).

#![allow(unsafe_code)]

use std::ptr::NonNull;
use std::rc::Rc;

use freetype_sys_nopng as sys;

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
