//! `backend::fbdev`: Linux framebuffer display (software renderer only) with
//! evdev input. Not an ES file. TODO: not implemented yet.

use super::{Platform, VideoConfig};

pub fn create(_config: &VideoConfig) -> Result<Platform, String> {
    Err("fbdev backend not implemented yet".into())
}
