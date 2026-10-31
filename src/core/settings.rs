//! Port of `es-core/src/Settings.{h,cpp}`: the settings singleton
//! (`Settings::getInstance()->getBool("X")` is `settings::get_bool("X")`).
//! TODO: bodies not ported yet; signatures are the contract.

use std::collections::BTreeMap;

pub const ONE_MINUTE_IN_MS: i32 = 1000 * 60;

pub fn load_file() {
    todo!()
}
pub fn save_file() {
    todo!()
}
pub fn get_bool(_name: &str) -> bool {
    todo!()
}
pub fn get_int(_name: &str) -> i32 {
    todo!()
}
pub fn get_float(_name: &str) -> f32 {
    todo!()
}
pub fn get_string(_name: &str) -> String {
    todo!()
}
pub fn get_map(_name: &str) -> BTreeMap<String, i32> {
    todo!()
}
pub fn set_bool(_name: &str, _value: bool) {
    todo!()
}
pub fn set_int(_name: &str, _value: i32) {
    todo!()
}
pub fn set_float(_name: &str, _value: f32) {
    todo!()
}
pub fn set_string(_name: &str, _value: &str) {
    todo!()
}
pub fn set_map(_name: &str, _map: &BTreeMap<String, i32>) {
    todo!()
}
