//! The messages between zuisd and a runner (@ref RUNNER-1).
//!
//! Every message is a [`Frame`]. What it carries sits in `body`, never beside
//! the fields of the frame. The calls of each group, with their bodies, are in
//! [`calls`]; what crosses is turned into the types of `zuis-core` and back in
//! [`convert`].

pub mod body;
pub mod calls;
pub mod convert;
mod error;
mod frame;
mod key;
pub mod paths;

pub use error::{Code, ErrorBody, Wanted};
pub use frame::{
    Call, Frame, Kind, MAX_FRAME, MAX_READ, PROTOCOL_VERSION, ProtoError, decode_data, encode_data,
};
pub use key::{WireInput, WireKey};
