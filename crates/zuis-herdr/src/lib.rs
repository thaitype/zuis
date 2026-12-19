//! Herdr as a terminal engine, over its socket API.

mod client;
mod config;
mod engine;
mod keys;
mod resize;
mod server;
mod wire;

pub use config::HerdrConfig;
pub use engine::HerdrEngine;

/// The engine name stored with a bot.
pub const ENGINE: zuis_core::terminal::EngineKind = zuis_core::terminal::EngineKind("herdr");
