//! The OpenGL 1.4 / OpenGL ES 1.0 entry points `Renderer_GL14.cpp` and
//! `Renderer_GLES10.cpp` call, loaded at run time through
//! `SDL_GL_GetProcAddress` (ES links `libGL` / `libGLESv1_CM`; SDL already
//! loads the right library for the requested context, so nothing is linked
//! here and the binary still starts on machines without GL).
//!
//! `glow` only exposes the programmable pipeline, hence this small table.
//! Its methods are safe wrappers: [`Gl::load`] is only called with the
//! backend's context current, the backend keeps it current while it draws,
//! and every pointer argument is derived from a Rust slice whose length is
//! checked against what GL reads. The one call that dereferences pointers
//! stored earlier (the client-side vertex arrays), [`Gl::draw_arrays`], is
//! `unsafe`.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_void};
use std::marker::PhantomData;

use log::error;
use sdl2::VideoSubsystem;

pub type GLenum = u32;
pub type GLuint = u32;
pub type GLint = i32;
pub type GLsizei = i32;
pub type GLfloat = f32;
pub type GLbitfield = u32;

pub const NO_ERROR: GLenum = 0;

pub const VENDOR: GLenum = 0x1F00;
pub const RENDERER: GLenum = 0x1F01;
pub const VERSION: GLenum = 0x1F02;
pub const EXTENSIONS: GLenum = 0x1F03;
pub const MAX_TEXTURE_SIZE: GLenum = 0x0D33;

pub const TEXTURE_2D: GLenum = 0x0DE1;
pub const BLEND: GLenum = 0x0BE2;
pub const SCISSOR_TEST: GLenum = 0x0C11;
pub const PACK_ALIGNMENT: GLenum = 0x0D05;
pub const UNPACK_ALIGNMENT: GLenum = 0x0CF5;

pub const VERTEX_ARRAY: GLenum = 0x8074;
pub const COLOR_ARRAY: GLenum = 0x8076;
pub const TEXTURE_COORD_ARRAY: GLenum = 0x8078;

pub const TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const TEXTURE_WRAP_S: GLenum = 0x2802;
pub const TEXTURE_WRAP_T: GLenum = 0x2803;
pub const NEAREST: GLenum = 0x2600;
pub const LINEAR: GLenum = 0x2601;
pub const REPEAT: GLenum = 0x2901;
pub const CLAMP_TO_EDGE: GLenum = 0x812F;

pub const ALPHA: GLenum = 0x1906;
pub const RGBA: GLenum = 0x1908;
/// `GL_BGRA` (GL 1.2) and `GL_BGRA_EXT` (`GL_EXT_texture_format_BGRA8888`).
pub const BGRA: GLenum = 0x80E1;
pub const UNSIGNED_BYTE: GLenum = 0x1401;
pub const FLOAT: GLenum = 0x1406;
/// GL 1.2.
pub const UNSIGNED_INT_8_8_8_8_REV: GLenum = 0x8367;

pub const LINES: GLenum = 0x0001;
pub const TRIANGLE_STRIP: GLenum = 0x0005;

pub const MODELVIEW: GLenum = 0x1700;
pub const PROJECTION: GLenum = 0x1701;

pub const DEPTH_BUFFER_BIT: GLbitfield = 0x0100;
pub const COLOR_BUFFER_BIT: GLbitfield = 0x4000;

pub const ZERO: GLenum = 0;
pub const ONE: GLenum = 1;
pub const SRC_COLOR: GLenum = 0x0300;
pub const ONE_MINUS_SRC_COLOR: GLenum = 0x0301;
pub const SRC_ALPHA: GLenum = 0x0302;
pub const ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const DST_ALPHA: GLenum = 0x0304;
pub const ONE_MINUS_DST_ALPHA: GLenum = 0x0305;
pub const DST_COLOR: GLenum = 0x0306;
pub const ONE_MINUS_DST_COLOR: GLenum = 0x0307;

/// Bytes per texel GL reads for an upload of `format` / `ty`.
fn texel_size(format: GLenum, ty: GLenum) -> usize {
    match (format, ty) {
        (ALPHA, UNSIGNED_BYTE) => 1,
        _ => 4,
    }
}

/// Looks up one entry point with `SDL_GL_GetProcAddress`.
///
/// # Safety
///
/// `F` must be the `unsafe extern "system" fn` type matching the C
/// signature of `name`.
unsafe fn proc_address<F: Copy>(video: &VideoSubsystem, name: &str) -> Result<F, String> {
    const { assert!(std::mem::size_of::<F>() == std::mem::size_of::<*const ()>()) };
    let p = video.gl_get_proc_address(name);
    if p.is_null() {
        return Err(format!("missing OpenGL function {name}"));
    }
    // SAFETY: `p` is the non-null address of `name`, whose signature is `F`
    // (guaranteed by the caller); both are pointer sized (checked above).
    Ok(unsafe { std::mem::transmute_copy::<*const (), F>(&p) })
}

/// Loads one entry point as the type of the field being initialized.
macro_rules! load {
    ($video:expr, $name:literal) => {
        // SAFETY: every field of `Gl` is declared with the C signature of
        // the entry point loaded into it (`extern "system"` is `APIENTRY`).
        unsafe { proc_address($video, $name)? }
    };
}

/// The fixed-function GL / GLES 1 entry points ES uses.
pub struct Gl {
    get_error: unsafe extern "system" fn() -> GLenum,
    get_string: unsafe extern "system" fn(GLenum) -> *const u8,
    clear_color: unsafe extern "system" fn(GLfloat, GLfloat, GLfloat, GLfloat),
    clear: unsafe extern "system" fn(GLbitfield),
    enable: unsafe extern "system" fn(GLenum),
    disable: unsafe extern "system" fn(GLenum),
    pixel_storei: unsafe extern "system" fn(GLenum, GLint),
    enable_client_state: unsafe extern "system" fn(GLenum),
    gen_textures: unsafe extern "system" fn(GLsizei, *mut GLuint),
    delete_textures: unsafe extern "system" fn(GLsizei, *const GLuint),
    bind_texture: unsafe extern "system" fn(GLenum, GLuint),
    tex_parameterf: unsafe extern "system" fn(GLenum, GLenum, GLfloat),
    #[allow(clippy::type_complexity)]
    tex_image_2d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLint,
        GLenum,
        GLenum,
        *const c_void,
    ),
    #[allow(clippy::type_complexity)]
    tex_sub_image_2d: unsafe extern "system" fn(
        GLenum,
        GLint,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLenum,
        GLenum,
        *const c_void,
    ),
    vertex_pointer: unsafe extern "system" fn(GLint, GLenum, GLsizei, *const c_void),
    tex_coord_pointer: unsafe extern "system" fn(GLint, GLenum, GLsizei, *const c_void),
    color_pointer: unsafe extern "system" fn(GLint, GLenum, GLsizei, *const c_void),
    blend_func: unsafe extern "system" fn(GLenum, GLenum),
    draw_arrays: unsafe extern "system" fn(GLenum, GLint, GLsizei),
    matrix_mode: unsafe extern "system" fn(GLenum),
    load_matrixf: unsafe extern "system" fn(*const GLfloat),
    viewport: unsafe extern "system" fn(GLint, GLint, GLsizei, GLsizei),
    scissor: unsafe extern "system" fn(GLint, GLint, GLsizei, GLsizei),
    get_integerv: unsafe extern "system" fn(GLenum, *mut GLint),
    #[cfg(test)]
    finish: unsafe extern "system" fn(),
    #[allow(clippy::type_complexity)]
    read_pixels:
        unsafe extern "system" fn(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *mut c_void),
    /// Errors reported by [`Gl::check`] (tests).
    #[cfg(test)]
    pub errors: std::cell::Cell<u32>,
    /// GL contexts are per thread: keep the table on the thread that
    /// loaded it.
    _not_send: PhantomData<*const ()>,
}

impl Gl {
    /// Loads every entry point. The context the backend draws with must be
    /// current.
    pub fn load(video: &VideoSubsystem) -> Result<Self, String> {
        Ok(Self {
            get_error: load!(video, "glGetError"),
            get_string: load!(video, "glGetString"),
            clear_color: load!(video, "glClearColor"),
            clear: load!(video, "glClear"),
            enable: load!(video, "glEnable"),
            disable: load!(video, "glDisable"),
            pixel_storei: load!(video, "glPixelStorei"),
            enable_client_state: load!(video, "glEnableClientState"),
            gen_textures: load!(video, "glGenTextures"),
            delete_textures: load!(video, "glDeleteTextures"),
            bind_texture: load!(video, "glBindTexture"),
            tex_parameterf: load!(video, "glTexParameterf"),
            tex_image_2d: load!(video, "glTexImage2D"),
            tex_sub_image_2d: load!(video, "glTexSubImage2D"),
            vertex_pointer: load!(video, "glVertexPointer"),
            tex_coord_pointer: load!(video, "glTexCoordPointer"),
            color_pointer: load!(video, "glColorPointer"),
            blend_func: load!(video, "glBlendFunc"),
            draw_arrays: load!(video, "glDrawArrays"),
            matrix_mode: load!(video, "glMatrixMode"),
            load_matrixf: load!(video, "glLoadMatrixf"),
            viewport: load!(video, "glViewport"),
            scissor: load!(video, "glScissor"),
            get_integerv: load!(video, "glGetIntegerv"),
            #[cfg(test)]
            finish: load!(video, "glFinish"),
            read_pixels: load!(video, "glReadPixels"),
            #[cfg(test)]
            errors: std::cell::Cell::new(0),
            _not_send: PhantomData,
        })
    }

    /// `GL_CHECK_ERROR`: in debug builds (ES: `_DEBUG`), logs the error
    /// raised by the call just made.
    fn check(&self, function: &str) {
        if cfg!(debug_assertions) {
            // SAFETY: no arguments; the context is current.
            let error_code = unsafe { (self.get_error)() };
            if error_code != NO_ERROR {
                error!("GL error: {function} failed with error code: {error_code}");
                #[cfg(test)]
                self.errors.set(self.errors.get() + 1);
            }
        }
    }

    /// `glGetString`, or `""` when it returns `NULL` (as ES does).
    pub fn get_string(&self, name: GLenum) -> String {
        // SAFETY: the context is current; a non-null result is a static
        // NUL-terminated string owned by GL.
        unsafe {
            let s = (self.get_string)(name);
            if s.is_null() {
                String::new()
            } else {
                CStr::from_ptr(s.cast()).to_string_lossy().into_owned()
            }
        }
    }

    pub fn clear_color(&self, r: f32, g: f32, b: f32, a: f32) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.clear_color)(r, g, b, a) };
        self.check("glClearColor");
    }

    pub fn clear(&self, mask: GLbitfield) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.clear)(mask) };
        self.check("glClear");
    }

    pub fn enable(&self, cap: GLenum) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.enable)(cap) };
        self.check("glEnable");
    }

    pub fn disable(&self, cap: GLenum) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.disable)(cap) };
        self.check("glDisable");
    }

    /// `glPixelStorei(GL_PACK_ALIGNMENT, 1)` then
    /// `glPixelStorei(GL_UNPACK_ALIGNMENT, 1)` (`createContext`). The only
    /// pixel store call: the length checks of [`Self::tex_image_2d`],
    /// [`Self::tex_sub_image_2d`] and the read-backs count tightly packed
    /// rows, so no other alignment may be set.
    pub fn set_byte_alignment(&self) {
        for name in [PACK_ALIGNMENT, UNPACK_ALIGNMENT] {
            // SAFETY: scalar arguments; the context is current.
            unsafe { (self.pixel_storei)(name, 1) };
            self.check("glPixelStorei");
        }
    }

    pub fn enable_client_state(&self, array: GLenum) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.enable_client_state)(array) };
        self.check("glEnableClientState");
    }

    pub fn gen_texture(&self) -> GLuint {
        let mut name = 0;
        // SAFETY: GL writes one name into `name`.
        unsafe { (self.gen_textures)(1, &raw mut name) };
        self.check("glGenTextures");
        name
    }

    pub fn delete_texture(&self, name: GLuint) {
        // SAFETY: GL reads one name from `name`.
        unsafe { (self.delete_textures)(1, &raw const name) };
        self.check("glDeleteTextures");
    }

    pub fn bind_texture(&self, target: GLenum, name: GLuint) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.bind_texture)(target, name) };
        self.check("glBindTexture");
    }

    pub fn tex_parameterf(&self, target: GLenum, name: GLenum, param: GLfloat) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.tex_parameterf)(target, name, param) };
        self.check("glTexParameterf");
    }

    /// `glTexImage2D` of the bound texture. `data` must hold the `w * h`
    /// texels GL reads (unpack alignment 1, set by `createContext`);
    /// `None` leaves the texels undefined (`NULL` data).
    #[allow(clippy::too_many_arguments)]
    pub fn tex_image_2d(
        &self,
        internal_format: GLenum,
        w: GLsizei,
        h: GLsizei,
        format: GLenum,
        ty: GLenum,
        data: Option<&[u8]>,
    ) {
        let needed = w.max(0) as usize * h.max(0) as usize * texel_size(format, ty);
        let ptr = match data {
            Some(data) => {
                assert!(data.len() >= needed, "glTexImage2D: short texel data");
                data.as_ptr().cast()
            }
            None => std::ptr::null(),
        };
        // SAFETY: `ptr` is null (GL reads nothing) or holds at least the
        // bytes GL reads (checked above).
        unsafe {
            (self.tex_image_2d)(
                TEXTURE_2D,
                0,
                internal_format as GLint,
                w,
                h,
                0,
                format,
                ty,
                ptr,
            );
        }
        self.check("glTexImage2D");
    }

    /// `glTexSubImage2D` of the bound texture, same contract as
    /// [`Gl::tex_image_2d`].
    #[allow(clippy::too_many_arguments)]
    pub fn tex_sub_image_2d(
        &self,
        x: GLint,
        y: GLint,
        w: GLsizei,
        h: GLsizei,
        format: GLenum,
        ty: GLenum,
        data: &[u8],
    ) {
        let needed = w.max(0) as usize * h.max(0) as usize * texel_size(format, ty);
        assert!(data.len() >= needed, "glTexSubImage2D: short texel data");
        // SAFETY: `data` holds at least the bytes GL reads (checked above).
        unsafe {
            (self.tex_sub_image_2d)(TEXTURE_2D, 0, x, y, w, h, format, ty, data.as_ptr().cast());
        }
        self.check("glTexSubImage2D");
    }

    /// `glVertexPointer` / `glTexCoordPointer` / `glColorPointer` over
    /// interleaved vertices: `stride` bytes per vertex, the position at
    /// `pos`, texture coordinates at `tex`, color bytes at `col` (byte
    /// offsets into `vertices`). GL only stores the pointers here; they are
    /// read by [`Gl::draw_arrays`].
    pub fn vertex_arrays(
        &self,
        vertices: &[u8],
        stride: usize,
        pos: usize,
        tex: usize,
        col: usize,
    ) {
        let base = vertices.as_ptr();
        // `wrapping_add`: the pointers are not dereferenced here.
        let stride = stride as GLsizei;
        // SAFETY: GL only records the pointers.
        unsafe {
            (self.vertex_pointer)(2, FLOAT, stride, base.wrapping_add(pos).cast());
            self.check("glVertexPointer");
            (self.tex_coord_pointer)(2, FLOAT, stride, base.wrapping_add(tex).cast());
            self.check("glTexCoordPointer");
            (self.color_pointer)(4, UNSIGNED_BYTE, stride, base.wrapping_add(col).cast());
            self.check("glColorPointer");
        }
    }

    pub fn blend_func(&self, src: GLenum, dst: GLenum) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.blend_func)(src, dst) };
        self.check("glBlendFunc");
    }

    /// `glDrawArrays`.
    ///
    /// # Safety
    ///
    /// The vertex arrays last given to [`Gl::vertex_arrays`] must still be
    /// alive and hold at least `first + count` vertices.
    pub unsafe fn draw_arrays(&self, mode: GLenum, first: GLint, count: GLsizei) {
        // SAFETY: guaranteed by the caller.
        unsafe { (self.draw_arrays)(mode, first, count) };
        self.check("glDrawArrays");
    }

    pub fn matrix_mode(&self, mode: GLenum) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.matrix_mode)(mode) };
        self.check("glMatrixMode");
    }

    pub fn load_matrixf(&self, m: &[GLfloat; 16]) {
        // SAFETY: GL reads 16 floats.
        unsafe { (self.load_matrixf)(m.as_ptr()) };
        self.check("glLoadMatrixf");
    }

    pub fn viewport(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.viewport)(x, y, w, h) };
        self.check("glViewport");
    }

    pub fn scissor(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        // SAFETY: scalar arguments; the context is current.
        unsafe { (self.scissor)(x, y, w, h) };
        self.check("glScissor");
    }

    /// `glGetIntegerv` of a single-valued parameter.
    pub fn get_integer(&self, name: GLenum) -> GLint {
        let mut value = 0;
        // SAFETY: the parameters asked for return one value.
        unsafe { (self.get_integerv)(name, &raw mut value) };
        self.check("glGetIntegerv");
        value
    }

    /// `glReadPixels(GL_RGBA, GL_UNSIGNED_BYTE)` of the `w x h` area at
    /// `(x, y)` (bottom-left origin) into `out`, resized to the `w * h * 4`
    /// bytes read; rows bottom-up. The one format and type GLES 1 always
    /// supports.
    pub fn read_rgba_into(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei, out: &mut Vec<u8>) {
        out.resize(w.max(0) as usize * h.max(0) as usize * 4, 0);
        // SAFETY: `out` holds the `w * h * 4` bytes GL writes (pack
        // alignment 1, set by `createContext`).
        unsafe {
            (self.read_pixels)(x, y, w, h, RGBA, UNSIGNED_BYTE, out.as_mut_ptr().cast());
        }
        self.check("glReadPixels");
    }

    /// `glFinish` + [`read_rgba_into`](Self::read_rgba_into) of the `w x
    /// h` area at the origin (tests).
    #[cfg(test)]
    pub fn read_rgba(&self, w: GLsizei, h: GLsizei) -> Vec<u8> {
        let mut out = Vec::new();
        // SAFETY: no arguments; the context is current.
        unsafe { (self.finish)() };
        self.read_rgba_into(0, 0, w, h, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texel_sizes_match_the_uploaded_formats() {
        assert_eq!(texel_size(ALPHA, UNSIGNED_BYTE), 1);
        assert_eq!(texel_size(RGBA, UNSIGNED_BYTE), 4);
        assert_eq!(texel_size(BGRA, UNSIGNED_BYTE), 4);
        assert_eq!(texel_size(BGRA, UNSIGNED_INT_8_8_8_8_REV), 4);
    }
}
