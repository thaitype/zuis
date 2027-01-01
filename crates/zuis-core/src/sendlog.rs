//! What the core tells the send log (@ref SERVER-6). The core knows no database:
//! whoever builds it gives a [`SendLog`].

use async_trait::async_trait;

/// What became of a message that passed step 2 of the gate (@ref CORE-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogState {
    Delivered,
    Uncertain,
    Failed,
}

impl LogState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Delivered => "delivered",
            Self::Uncertain => "uncertain",
            Self::Failed => "failed",
        }
    }
}

/// One row to add to the send log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRecord {
    /// The way the sender came in by, as in the audit log (@ref SERVER-5).
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub bot: String,
    /// The text after cleaning, without the sender tag and the escape.
    pub text: String,
    pub state: LogState,
    /// The error code of a failed message.
    pub error: Option<String>,
    /// How the message was sent (@ref CORE-14).
    pub mode: crate::Mode,
}

#[async_trait]
pub trait SendLog: Send + Sync {
    /// Adds the row. A row that cannot be written is the log's to report: the
    /// delivery it describes has happened, or failed, all the same.
    async fn record(&self, record: SendRecord);
}

/// `text` as the engine gets it (@ref CORE-4): every `<sender>` and `</sender>`,
/// in any ASCII case, loses its `<` to `&lt;`, and a send from a bot starts
/// with the tag of that bot.
pub fn sender_text(text: &str, from_bot: Option<&str>) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    if let Some(name) = from_bot {
        out.push_str("<sender>");
        out.push_str(name);
        out.push_str("</sender>\n");
    }
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if is_sender_tag(tail) {
            out.push_str("&lt;");
        } else {
            out.push('<');
        }
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

fn is_sender_tag(tail: &str) -> bool {
    let starts = |tag: &str| {
        tail.as_bytes()
            .get(..tag.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(tag.as_bytes()))
    };
    starts("<sender>") || starts("</sender>")
}
