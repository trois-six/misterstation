//! The MiSTer system screens of SYSTEM SETTINGS (not part of ES):
//! Batocera-like menus with ES's menu look, built with the `GuiSettings`
//! framework on the backends of `app::mister::system`. Compiled with the
//! `mister-system` feature; the main menu shows them only when
//! `mister::system::enabled()`. See `docs/porting/mister-system-menus.md`.
//! [`game_drives`] is not a menu: Batocera's drive prompts, in MiSTer
//! mode; nor is [`physical_discs`] (a game disc in an optical drive).

pub mod artwork_databases;
pub mod backup;
pub mod bluetooth;
pub mod controllers;
pub mod core_updates;
pub(crate) mod countries;
pub mod date_time;
pub mod display;
pub mod game_drives;
pub mod info;
pub mod ini_settings;
pub(crate) mod live;
pub mod network;
pub mod optional_databases;
pub mod physical_discs;
pub mod retro_achievements_main;
pub mod scripts;
pub mod security;
pub mod services;
pub mod sinden_cores;
pub mod storage;
pub mod support;
pub mod system_screen;
pub mod systems_catalogue;
pub mod updates;
