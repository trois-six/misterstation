//! Port of `es-core/src/utils/FileSystemUtil.{h,cpp}` (`Utils::FileSystem`).
//! TODO: bodies not ported yet; signatures are the contract.
//!
//! Paths are generic strings (`/` separators) like in ES.

pub fn get_dir_content(_path: &str, _recursive: bool) -> Vec<String> {
    todo!()
}
pub fn get_path_list(_path: &str) -> Vec<String> {
    todo!()
}
pub fn set_home_path(_path: &str) {
    todo!()
}
pub fn get_home_path() -> String {
    todo!()
}
pub fn get_cwd_path() -> String {
    todo!()
}
pub fn set_exe_path(_path: &str) {
    todo!()
}
pub fn get_exe_path() -> String {
    todo!()
}
pub fn get_preferred_path(_path: &str) -> String {
    todo!()
}
pub fn get_generic_path(_path: &str) -> String {
    todo!()
}
pub fn get_escaped_path(_path: &str) -> String {
    todo!()
}
pub fn get_canonical_path(_path: &str) -> String {
    todo!()
}
/// `getAbsolutePath(path, base = getCWDPath())`.
pub fn get_absolute_path(_path: &str, _base: &str) -> String {
    todo!()
}
pub fn get_parent(_path: &str) -> String {
    todo!()
}
pub fn get_file_name(_path: &str) -> String {
    todo!()
}
pub fn get_stem(_path: &str) -> String {
    todo!()
}
pub fn get_extension(_path: &str) -> String {
    todo!()
}
pub fn resolve_relative_path(
    _path: &str,
    _relative_to: &str,
    _allow_home: bool,
    _skip_directory_check: bool,
) -> String {
    todo!()
}
pub fn create_relative_path(
    _path: &str,
    _relative_to: &str,
    _allow_home: bool,
    _skip_directory_check: bool,
) -> String {
    todo!()
}
/// Returns the path with `common` removed and whether it contained it.
pub fn remove_common_path(
    _path: &str,
    _common: &str,
    _skip_directory_check: bool,
) -> (String, bool) {
    todo!()
}
pub fn resolve_symlink(_path: &str) -> String {
    todo!()
}
pub fn remove_file(_path: &str) -> bool {
    todo!()
}
pub fn create_directory(_path: &str) -> bool {
    todo!()
}
pub fn exists(_path: &str) -> bool {
    todo!()
}
pub fn is_absolute(_path: &str) -> bool {
    todo!()
}
pub fn is_regular_file(_path: &str) -> bool {
    todo!()
}
pub fn is_directory(_path: &str) -> bool {
    todo!()
}
pub fn is_symlink(_path: &str) -> bool {
    todo!()
}
pub fn is_hidden(_path: &str) -> bool {
    todo!()
}
pub fn is_executable(_path: &str) -> bool {
    todo!()
}
