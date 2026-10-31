//! Port of `es-app/src/SystemData.{h,cpp}`. TODO: not ported yet.

use std::rc::Rc;

/// `class SystemData`.
pub struct SystemData {}

/// `SystemData*` as held throughout ES.
pub type SystemDataRef = Rc<SystemData>;
