//! RomM, a self-hosted server of games (not in ES): Batocera's
//! integration, re-implemented from its behavior. The menus are
//! `guis::gui_romm_*`; the notes, `docs/porting/batocera-romm.md`.
//!
//! * the server: [`config`], [`client`], [`auth`];
//! * its library: [`sync`] reads it with [`mapping`], [`platforms`],
//!   [`names`] and [`media`] into the files of [`snapshot`], on the thread
//!   of [`service`]; [`library`] puts its games among ES's, [`cache`]
//!   keeps their media, [`collections`] its collections;
//! * the games: [`download`], [`queue`], [`play_sessions`], [`bios`] and
//!   [`saves`] (a Batocera installation only for the last two).
//!
//! Nothing runs, is read or is asked for until the user turned the
//! integration on and paired a server; the network is never waited for on
//! the UI thread.

pub mod auth;
pub mod bios;
pub mod cache;
pub mod client;
pub mod collections;
pub mod config;
pub mod download;
pub mod library;
pub mod mapping;
pub mod media;
pub mod names;
pub mod platforms;
pub mod play_sessions;
pub mod qr;
pub mod queue;
pub mod saves;
pub mod service;
pub mod snapshot;
pub mod sync;
#[cfg(test)]
pub mod testing;
