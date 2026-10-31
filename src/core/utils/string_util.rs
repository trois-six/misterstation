//! Port of `es-core/src/utils/StringUtil.{h,cpp}` (`Utils::String`).
//! TODO: bodies not ported yet; signatures are the contract.
//!
//! Cursors are byte offsets into UTF-8 strings, as in ES.

pub fn chars2_unicode(_string: &str, _cursor: &mut usize) -> u32 {
    todo!()
}
pub fn unicode2_chars(_unicode: u32) -> String {
    todo!()
}
pub fn next_cursor(_string: &str, _cursor: usize) -> usize {
    todo!()
}
pub fn prev_cursor(_string: &str, _cursor: usize) -> usize {
    todo!()
}
pub fn move_cursor(_string: &str, _cursor: usize, _amount: i32) -> usize {
    todo!()
}
pub fn to_lower(_string: &str) -> String {
    todo!()
}
pub fn to_upper(_string: &str) -> String {
    todo!()
}
pub fn trim(_string: &str) -> String {
    todo!()
}
pub fn replace(_string: &str, _replace: &str, _with: &str) -> String {
    todo!()
}
pub fn starts_with(_string: &str, _start: &str) -> bool {
    todo!()
}
pub fn ends_with(_string: &str, _end: &str) -> bool {
    todo!()
}
pub fn remove_parenthesis(_string: &str) -> String {
    todo!()
}
pub fn delimited_string_to_vector(_string: &str, _delimiter: &str, _sort: bool) -> Vec<String> {
    todo!()
}
pub fn vector_to_delimited_string(_vector: &[String], _delimiter: &str) -> String {
    todo!()
}
pub fn scramble(_input: &str, _key: &str) -> String {
    todo!()
}
