//! Port of `es-app`: systems, gamelists, views, menus, scrapers.

pub mod animations;
pub mod api_system;
pub mod collection_system_manager;
pub mod components;
pub mod content_installer;
#[cfg(not(feature = "mister-system"))]
pub mod control_center;
// (of the control center only; a feature cannot leave a dependency out)
#[cfg(feature = "mister-system")]
use qrcodegen as _;
pub mod custom_features;
pub mod diagnostics;
pub mod emulation_station;
pub mod es_main;
pub mod file_data;
pub mod file_filter_index;
pub mod file_sorts;
pub mod file_tag;
pub mod gamelist;
pub mod genres;
pub mod guis;
pub mod hasher;
pub mod keyboard_mapping;
pub mod lang_parser;
pub mod library_index;
pub mod meta_data;
pub mod mister;
pub mod personal_home;
pub mod platform_id;
pub mod retro_achievements;
pub(crate) mod romm;
pub mod save_states;
pub mod scraper_cmd_line;
pub mod scrapers;
pub mod services;
pub mod system_data;
pub mod system_random_playlist;
pub mod system_screen_saver;
pub mod threaded_bluetooth;
pub mod update_check;
pub mod user_logos;
pub mod views;
pub mod volume_control;
pub mod zaparoo;
