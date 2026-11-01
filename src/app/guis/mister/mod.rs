//! The MiSTer system screens of SYSTEM SETTINGS (not part of ES):
//! Batocera-like menus with ES's menu look, built with the `GuiSettings`
//! framework on the backends of `app::mister::system`. Compiled with the
//! `mister-system` feature; the main menu shows them only when
//! `mister::system::enabled()`. See `docs/porting/mister-system-menus.md`.

pub mod bluetooth;
pub mod controllers;
pub(crate) mod countries;
pub mod date_time;
pub mod info;
pub mod ini_settings;
pub(crate) mod live;
pub mod network;
pub mod security;
pub mod services;
pub mod storage;
pub mod system_screen;
pub mod updates;
