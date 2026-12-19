//! HTTP API types and client.
//!
//! A newer server may send values this client does not know, so decoding never
//! fails on a new status or outcome, or on extra fields.

mod client;
mod types;

pub use client::{Call, Client, ClientError};
pub use types::*;
