//! The native updater: Downloader's databases installed by MiSTerStation,
//! with Downloader's store kept in Downloader's format.

pub mod clock;
pub mod config;
pub mod db;
pub mod fetch;
pub mod filter;
pub mod importer;
pub mod json;
pub mod paths;
pub mod space;
pub mod store;
#[cfg(test)]
mod tests;
pub mod zip;
