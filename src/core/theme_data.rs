//! Port of `es-core/src/ThemeData.{h,cpp}`. TODO: not ported yet.

use super::math::{Vec2, Vec4};

/// `namespace ThemeFlags`.
pub mod theme_flags {
    pub const PATH: u32 = 1;
    pub const POSITION: u32 = 2;
    pub const SIZE: u32 = 4;
    pub const ORIGIN: u32 = 8;
    pub const COLOR: u32 = 16;
    pub const FONT_PATH: u32 = 32;
    pub const FONT_SIZE: u32 = 64;
    pub const SOUND: u32 = 128;
    pub const ALIGNMENT: u32 = 256;
    pub const TEXT: u32 = 512;
    pub const FORCE_UPPERCASE: u32 = 1024;
    pub const LINE_SPACING: u32 = 2048;
    pub const DELAY: u32 = 4096;
    pub const Z_INDEX: u32 = 8192;
    pub const ROTATION: u32 = 16384;
    pub const VISIBLE: u32 = 32768;
    pub const ALL: u32 = 0xFFFF_FFFF;
}

/// `ThemeData::ThemeElement`.
pub struct ThemeElement {
    pub extra: bool,
    pub r#type: String,
}

impl ThemeElement {
    pub fn has(&self, _prop: &str) -> bool {
        todo!()
    }
    pub fn get_vec2(&self, _prop: &str) -> Vec2 {
        todo!()
    }
    pub fn get_vec4(&self, _prop: &str) -> Vec4 {
        todo!()
    }
    pub fn get_string(&self, _prop: &str) -> &str {
        todo!()
    }
    pub fn get_uint(&self, _prop: &str) -> u32 {
        todo!()
    }
    pub fn get_float(&self, _prop: &str) -> f32 {
        todo!()
    }
    pub fn get_bool(&self, _prop: &str) -> bool {
        todo!()
    }
}

/// `class ThemeData`.
pub struct ThemeData {}

impl ThemeData {
    pub fn get_element(
        &self,
        _view: &str,
        _element: &str,
        _expected_type: &str,
    ) -> Option<&ThemeElement> {
        todo!("port ThemeData::getElement")
    }
}
