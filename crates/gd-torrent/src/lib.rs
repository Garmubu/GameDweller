//! The integrated BitTorrent client of GameDweller: `librqbit` for the protocol, with a
//! storage of its own so that the files left out of a torrent are never written where the
//! torrent puts them, and file names that are safe on Windows.

mod client;
mod engine;
mod error;
mod metainfo;
mod storage;

pub use client::{
    Builtin, BuiltinConfig, BuiltinState, BuiltinView, check_proxy, check_settings, proxy_url,
};
pub use engine::{AddRequest, Engine, EngineConfig, EngineState, EngineStatus, delete_data};
pub use error::{TorrentError, TorrentResult};
pub use metainfo::{Metainfo, MetainfoFile};
