//! Port of `es-app/src/views/ViewController.{h,cpp}`. TODO: not ported yet
//! (later wave). Entry points other modules already code against are
//! declared here; `ViewController::get()->foo()` from code that may run
//! while the view controller is dispatching must go through these
//! functions, which run immediately when possible and otherwise defer to
//! the end of the current event (`window::defer`).

/// `ViewController::get()->ReloadAndGoToStart()`.
pub fn reload_and_go_to_start() {
    todo!("port ViewController::ReloadAndGoToStart")
}
