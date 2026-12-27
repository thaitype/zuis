//! HTTP API types and client.
//!
//! New agent kinds and engines add values, so decoding never fails on an unknown
//! status, reason or outcome, or on extra fields (@ref API-1).

mod client;
pub mod tls;
mod types;

pub use client::{Call, Client, ClientError};
pub use types::*;
