//! Port of `es-app/src/FileData.{h,cpp}`. TODO: not ported yet.

use std::rc::Rc;

/// `class FileData`.
pub struct FileData {}

/// `FileData*` as held throughout ES.
pub type FileDataRef = Rc<FileData>;
