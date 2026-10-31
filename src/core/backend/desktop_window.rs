//! `backend::desktop_window`: development window (software renderer).
//! Not an ES file. TODO: not implemented yet.

use super::{Platform, VideoConfig};

pub fn create(_config: &VideoConfig) -> Result<Platform, String> {
    Err("desktop backend not implemented yet".into())
}
