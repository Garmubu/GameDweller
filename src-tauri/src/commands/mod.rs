//! Tauri commands, grouped by feature. Commands only translate between the interface and
//! the business crates: no business rule lives here.

pub mod activity;
pub mod app;
pub mod client;
pub mod crossseed;
pub mod discover;
pub mod dlc;
pub mod downloads;
pub mod indexers;
pub mod install;
pub mod library;
pub mod prerequisites;
pub mod sandbox;
pub mod search;
pub mod security;
pub mod services;
pub mod settings;
pub mod testing;
pub mod updates;
