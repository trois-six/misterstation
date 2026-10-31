//! Port of `es-app/src/CollectionSystemManager.{h,cpp}`. TODO: not ported
//! yet (wave 4b). The API below is the contract other modules code against:
//! `CollectionSystemManager::get()->foo()` is `collection_system_manager::foo()`
//! (thread-local singleton). The port keeps every signature.

use std::collections::BTreeMap;

use super::file_data::FileDataRef;
use super::system_data::SystemDataRef;

pub const CUSTOM_COLL_ID: &str = "collections";
pub const RANDOM_COLL_ID: &str = "random";
pub const LAST_PLAYED_MAX: i32 = 50;
pub const RANDOM_SYSTEM_MAX: i32 = 5;
pub const DEFAULT_RANDOM_SYSTEM_GAMES: i32 = 1;
pub const DEFAULT_RANDOM_COLLECTIONS_GAMES: i32 = 0;

/// `enum CollectionSystemType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionSystemType {
    AutoAllGames,
    AutoLastPlayed,
    AutoFavorites,
    AutoRandom,
    CustomCollection,
}

/// `struct CollectionSystemDecl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionSystemDecl {
    pub r#type: CollectionSystemType,
    pub name: String,
    pub long_name: String,
    pub default_sort: String,
    pub theme_folder: String,
    pub is_custom: bool,
}

/// `struct CollectionSystemData`.
#[derive(Clone)]
pub struct CollectionSystemData {
    pub system: SystemDataRef,
    pub decl: CollectionSystemDecl,
    pub is_enabled: bool,
    pub is_populated: bool,
    pub needs_save: bool,
}

/// `CollectionSystemManager::init(window)`.
pub fn init() {
    todo!()
}
/// `CollectionSystemManager::deinit()`.
pub fn deinit() {
    todo!()
}
pub fn save_custom_collection(_sys: &SystemDataRef) -> bool {
    todo!()
}
/// `loadCollectionSystems(bool async = false)`.
pub fn load_collection_systems(_async: bool) {
    todo!("port CollectionSystemManager::loadCollectionSystems")
}
pub fn load_enabled_list_from_settings() {
    todo!()
}
/// `updateSystemsList()`.
pub fn update_systems_list() {
    todo!("port CollectionSystemManager::updateSystemsList")
}
/// `refreshCollectionSystems(FileData* file)`.
pub fn refresh_collection_systems(_file: &FileDataRef) {
    todo!("port CollectionSystemManager::refreshCollectionSystems")
}
pub fn update_collection_system(_file: &FileDataRef, _sys_data: &CollectionSystemData) {
    todo!()
}
pub fn delete_collection_files(_file: &FileDataRef) {
    todo!()
}
pub fn recreate_collection(_sys_data: &SystemDataRef) {
    todo!()
}
pub fn get_auto_collection_systems() -> BTreeMap<String, CollectionSystemData> {
    todo!()
}
pub fn get_custom_collection_systems() -> BTreeMap<String, CollectionSystemData> {
    todo!()
}
pub fn get_custom_collections_bundle() -> Option<SystemDataRef> {
    todo!()
}
pub fn get_random_collection() -> Option<SystemDataRef> {
    todo!()
}
pub fn get_unused_systems_from_theme() -> Vec<String> {
    todo!()
}
/// `addNewCustomCollection(name, needsSave = false)`.
pub fn add_new_custom_collection(_name: &str, _needs_save: bool) -> SystemDataRef {
    todo!()
}
pub fn is_theme_generic_collection_compatible(_generic_custom_collections: bool) -> bool {
    todo!()
}
pub fn is_theme_custom_collection_compatible(_string_vector: &[String]) -> bool {
    todo!()
}
/// `getValidNewCollectionName(name, index = 0)`.
pub fn get_valid_new_collection_name(_name: &str, _index: i32) -> String {
    todo!()
}
/// `setEditMode(collectionName, quiet = false)`.
pub fn set_edit_mode(_collection_name: &str, _quiet: bool) {
    todo!()
}
/// `exitEditMode(quiet = false)`.
pub fn exit_edit_mode(_quiet: bool) {
    todo!()
}
pub fn is_editing() -> bool {
    todo!()
}
pub fn get_editing_collection() -> String {
    todo!()
}
pub fn toggle_game_in_collection(_file: &FileDataRef) -> bool {
    todo!()
}
/// `getSystemToView(SystemData* sys)`.
pub fn get_system_to_view(_sys: &SystemDataRef) -> SystemDataRef {
    todo!("port CollectionSystemManager::getSystemToView")
}
pub fn update_collection_folder_metadata(_sys: &SystemDataRef) {
    todo!()
}
pub fn get_all_games_collection() -> Option<SystemDataRef> {
    todo!()
}
pub fn trim_collection_count(_root_folder: &FileDataRef, _limit: i32, _shuffle: bool) {
    todo!()
}

/// `getCustomCollectionConfigPath(collectionName)`.
pub fn get_custom_collection_config_path(_collection_name: &str) -> String {
    todo!()
}
/// `getCollectionsFolder()`.
pub fn get_collections_folder() -> String {
    todo!()
}
/// `systemSort(sys1, sys2)`: true if `sys1` sorts before `sys2`.
pub fn system_sort(_sys1: &SystemDataRef, _sys2: &SystemDataRef) -> bool {
    todo!()
}
