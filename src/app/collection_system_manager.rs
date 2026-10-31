//! Port of `es-app/src/CollectionSystemManager.{h,cpp}`. TODO: not ported
//! yet (later wave, with the views). The entry points below are the
//! contract the data model (`FileData`, `SystemData`) codes against:
//! `CollectionSystemManager::get()->foo()` is `collection_system_manager::foo()`.

use super::file_data::FileDataRef;
use super::system_data::SystemDataRef;

/// `loadCollectionSystems(bool async = false)`.
pub fn load_collection_systems(_async: bool) {
    todo!("port CollectionSystemManager::loadCollectionSystems")
}

/// `updateSystemsList()`.
pub fn update_systems_list() {
    todo!("port CollectionSystemManager::updateSystemsList")
}

/// `refreshCollectionSystems(FileData* file)`.
pub fn refresh_collection_systems(_file: &FileDataRef) {
    todo!("port CollectionSystemManager::refreshCollectionSystems")
}

/// `getSystemToView(SystemData* sys)`.
pub fn get_system_to_view(_sys: &SystemDataRef) -> SystemDataRef {
    todo!("port CollectionSystemManager::getSystemToView")
}
