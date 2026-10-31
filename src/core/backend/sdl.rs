//! `backend::sdl`: SDL2 display + input, software or OpenGL renderer. Not an
//! ES file. TODO: not implemented yet.

use super::{Platform, VideoConfig};

pub fn create(_config: &VideoConfig) -> Result<Platform, String> {
    Err("sdl backend not implemented yet".into())
}
