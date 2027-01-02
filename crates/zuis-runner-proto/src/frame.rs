use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ErrorBody;

/// The protocol has a version, a whole number; the node speaks exactly its own.
pub const PROTOCOL_VERSION: u32 = 1;

/// The most a `files.read` asks for: the limit of a Herdr answer (@ref HERDR-1).
pub const MAX_READ: u64 = zuis_core::MAX_READ;

/// The largest frame either side takes: a full read in base64, and a margin
/// for the frame around it.
pub const MAX_FRAME: usize = (MAX_READ as usize).div_ceil(3) * 4 + 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    /// Not JSON, not a frame, or a kind that is not in the list.
    Frame(String),
    /// A body that does not fit its kind.
    Body(String),
    TooLarge(usize),
    Data(String),
}

impl std::fmt::Display for ProtoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frame(why) => write!(f, "not a frame: {why}"),
            Self::Body(why) => write!(f, "the body does not fit its kind: {why}"),
            Self::TooLarge(n) => write!(f, "a frame of {n} bytes, at most {MAX_FRAME}"),
            Self::Data(why) => write!(f, "bad base64: {why}"),
        }
    }
}

impl std::error::Error for ProtoError {}

macro_rules! kinds {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// What a message is, named in groups: `term.*`, `session.*`, `files.*`, `bot.*`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Kind {
            $( #[serde(rename = $name)] $variant, )*
        }

        impl Kind {
            pub const ALL: &'static [Kind] = &[$(Kind::$variant),*];

            pub fn as_str(self) -> &'static str {
                match self { $( Kind::$variant => $name, )* }
            }
        }
    };
}

kinds! {
    TermFind => "term.find",
    TermCheck => "term.check",
    TermEnsureRunning => "term.ensure_running",
    TermStartSession => "term.start_session",
    TermStopSession => "term.stop_session",
    TermSubmit => "term.submit",
    TermSendKeys => "term.send_keys",
    TermResize => "term.resize",
    TermPeek => "term.peek",
    TermChanged => "term.changed",
    SessionExists => "session.exists",
    SessionList => "session.list",
    SessionTranscript => "session.transcript",
    SessionStamp => "session.stamp",
    SessionCurrent => "session.current",
    SessionResumable => "session.resumable",
    FilesRealpath => "files.realpath",
    FilesStat => "files.stat",
    FilesList => "files.list",
    FilesRead => "files.read",
    FilesClearHookLog => "files.clear_hook_log",
    BotHello => "bot.hello",
    BotProvision => "bot.provision",
    BotPrepare => "bot.prepare",
    BotStatus => "bot.status",
    BotSend => "bot.send",
    BotInterrupt => "bot.interrupt",
}

impl Kind {
    /// `term`, `session`, `files` or `bot`.
    pub fn group(self) -> &'static str {
        self.as_str().split_once('.').map_or("", |(group, _)| group)
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A message: who it is for, what it is, and its body. Nothing else sits beside
/// the body; a frame with another field is not a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub bot: String,
    pub kind: Kind,
    /// A request has one, and its answer carries the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Numbers what a side sends unasked, so that the other can see a gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    pub body: Value,
}

/// One call: its kind, the body of the request and the body of a good answer.
pub trait Call {
    const KIND: Kind;
    type Request: Serialize + DeserializeOwned;
    type Response: Serialize + DeserializeOwned;
}

fn to_body<T: Serialize>(value: &T) -> Value {
    // Every body is a struct of strings, numbers, lists and maps.
    serde_json::to_value(value).expect("a body is plain data")
}

impl Frame {
    /// A request with an id.
    pub fn request<C: Call>(bot: &str, id: u64, request: &C::Request) -> Self {
        Self {
            bot: bot.to_owned(),
            kind: C::KIND,
            id: Some(id),
            seq: None,
            body: to_body(request),
        }
    }

    /// A message nobody asked for, numbered with `seq`.
    pub fn unasked<C: Call>(bot: &str, seq: u64, request: &C::Request) -> Self {
        Self {
            bot: bot.to_owned(),
            kind: C::KIND,
            id: None,
            seq: Some(seq),
            body: to_body(request),
        }
    }

    /// The good answer to this request.
    pub fn ok<C: Call>(&self, response: &C::Response) -> Self {
        Self {
            bot: self.bot.clone(),
            kind: self.kind,
            id: self.id,
            seq: None,
            body: serde_json::json!({ "ok": to_body(response) }),
        }
    }

    /// The answer that says the call failed.
    pub fn fail(&self, error: &ErrorBody) -> Self {
        Self {
            bot: self.bot.clone(),
            kind: self.kind,
            id: self.id,
            seq: None,
            body: serde_json::json!({ "error": to_body(error) }),
        }
    }

    /// Whether this is an answer: it has an `id` and its body is `ok` or
    /// `error`, which no request body is.
    pub fn is_answer(&self) -> bool {
        self.id.is_some()
            && self
                .body
                .as_object()
                .is_some_and(|o| o.len() == 1 && (o.contains_key("ok") || o.contains_key("error")))
    }

    /// The body of a request.
    pub fn request_body<T: DeserializeOwned>(&self) -> Result<T, ProtoError> {
        serde_json::from_value(self.body.clone()).map_err(|e| ProtoError::Body(e.to_string()))
    }

    /// The answer to a call of `C`: what it returned or the error it gave.
    pub fn answer<C: Call>(&self) -> Result<Result<C::Response, ErrorBody>, ProtoError> {
        let object = self
            .body
            .as_object()
            .filter(|_| self.is_answer())
            .ok_or_else(|| ProtoError::Body("not an answer".into()))?;
        if let Some(error) = object.get("error") {
            return serde_json::from_value(error.clone())
                .map(Err)
                .map_err(|e| ProtoError::Body(e.to_string()));
        }
        serde_json::from_value(object["ok"].clone())
            .map(Ok)
            .map_err(|e| ProtoError::Body(e.to_string()))
    }

    /// One JSON text message.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).expect("a frame is plain data")
    }

    /// Reads one text message. A kind that is not in the list is an error.
    pub fn from_text(text: &str) -> Result<Self, ProtoError> {
        if text.len() > MAX_FRAME {
            return Err(ProtoError::TooLarge(text.len()));
        }
        serde_json::from_str(text).map_err(|e| ProtoError::Frame(e.to_string()))
    }
}

/// A part of a file as it crosses.
pub fn encode_data(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn decode_data(text: &str) -> Result<Vec<u8>, ProtoError> {
    STANDARD
        .decode(text)
        .map_err(|e| ProtoError::Data(e.to_string()))
}
