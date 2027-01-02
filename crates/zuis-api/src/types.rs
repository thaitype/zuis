use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, Schema, Type};
use utoipa::{IntoParams, PartialSchema, ToSchema};

/// Text on the wire. A value this version does not know is kept as it came, in
/// `Other`.
macro_rules! open_enum {
    ($(#[$doc:meta])* $type:ident: $schema:literal { $($variant:ident => $wire:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[non_exhaustive]
        pub enum $type {
            $($variant,)+
            Other(String),
        }

        impl $type {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $wire,)+
                    Self::Other(value) => value,
                }
            }

            pub fn from_wire(value: &str) -> Self {
                match value {
                    $($wire => Self::$variant,)+
                    other => Self::Other(other.to_owned()),
                }
            }
        }

        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer).map(|value| Self::from_wire(&value))
            }
        }

        // By hand, so that the document lists the known values and not `Other`.
        impl PartialSchema for $type {
            fn schema() -> RefOr<Schema> {
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .description(Some($schema))
                    .enum_values(Some([$($wire,)+]))
                    .into()
            }
        }

        impl ToSchema for $type {
            fn name() -> Cow<'static, str> {
                stringify!($type).into()
            }
        }
    };
}

open_enum! {
    /// The status at a glance. Treat a value you do not know like `unknown`.
    BotStatus: "The status at a glance. Treat a value you do not know like `unknown`." {
        Blocked => "blocked",
        Working => "working",
        Idle => "idle",
        Unknown => "unknown",
        Created => "created",
        Stopped => "stopped",
    }
}

impl BotStatus {
    /// Sorts what needs a person first. A status this build does not know
    /// ranks with `unknown`.
    pub fn rank(&self) -> u8 {
        match self {
            Self::Blocked => 0,
            Self::Working => 1,
            Self::Idle => 2,
            Self::Unknown | Self::Other(_) => 3,
            Self::Created => 4,
            Self::Stopped => 5,
        }
    }
}

open_enum! {
    /// `unknown` means the agent runs but its readiness cannot be told. Treat
    /// a value you do not know the same way.
    StatusReason: "`unknown` means the agent runs but its readiness cannot be told. Treat\na value you do not know the same way." {
        Created => "created",
        Stopped => "stopped",
        Ready => "ready",
        Working => "working",
        Blocked => "blocked",
        Unknown => "unknown",
        NotRunning => "not_running",
        Missing => "missing",
        Ambiguous => "ambiguous",
        Unavailable => "unavailable",
        Gone => "gone",
    }
}

open_enum! {
    /// `delivered` means written to the agent, not read by it. After
    /// `uncertain`, or a value you do not know, look before sending again.
    SendOutcome: "`delivered` means written to the agent, not read by it. After\n`uncertain`, or a value you do not know, look before sending again." {
        Delivered => "delivered",
        Uncertain => "uncertain",
        Queued => "queued",
        Unknown => "unknown",
    }
}

/// How to authenticate to this zuisd (`GET /v1/auth/status`). Open on the same
/// terms as the status of a bot: a client keeps a way it does not know.
// @ref API-1
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthStatus {
    /// `false` when auth is off and no route needs a credential.
    pub auth: bool,
    /// The ways that are on. Today `token`: a bearer token from `token_url`.
    pub ways: Vec<String>,
    /// Where `POST` gets a token of zuisd. `null` while auth is off.
    pub token_url: Option<String>,
    /// The identity provider, when OIDC is on.
    pub oidc: Option<OidcStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OidcStatus {
    /// Where the identity provider gives a token to a machine client.
    pub token_url: String,
    /// The audience zuis wants in that token.
    pub audience: String,
}

/// The client credentials grant, form-encoded (`POST /v1/auth/token`). The
/// client may send its name and secret in HTTP Basic auth instead.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TokenRequest {
    /// Must be `client_credentials`.
    pub grant_type: String,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TokenResponse {
    pub access_token: String,
    /// `Bearer`.
    pub token_type: String,
    /// Seconds.
    pub expires_in: u64,
}

/// A machine client, without its secret.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClientInfo {
    /// What the user called it: 1 to 32 characters of `[a-z][a-z0-9-]*`. It is
    /// the client's id too.
    pub name: String,
    /// Added to at each rotation; a token of an older generation ends.
    pub generation: u32,
    /// A client is turned off, never deleted.
    pub disabled: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClientList {
    pub items: Vec<ClientInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateClient {
    pub name: String,
}

/// A client made or rotated, with its secret. The secret is shown this once.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClientWithSecret {
    #[serde(flatten)]
    pub client: ClientInfo,
    pub secret: String,
}

/// `POST /v1/auth/setup`: the setup code that zuisd printed, and the password
/// to set: 12 characters to 1024 bytes.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub code: String,
    pub password: String,
}

/// `POST /v1/auth/login`.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub password: String,
}

/// `POST /v1/auth/password`.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    /// The password there is. Left out only by a signed-in browser while no
    /// password is set: it then sets the first one without a setup code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// The one to set: 12 characters to 1024 bytes.
    pub new: String,
}

// A password must not show up in a log by `{:?}`.
macro_rules! hide {
    ($($t:ty),*) => {$(
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($t))
            }
        }
    )*};
}
hide!(SetupRequest, LoginRequest, PasswordChange);

/// Who the request is (`GET /v1/auth/session`), and what a login answers with.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthSession {
    /// `web-password`, `client-local`, ..., or `none` while auth is off.
    pub via: String,
    /// The client's name; none for a browser signed in by password.
    pub actor: Option<String>,
    /// For a session of a browser: the value to send in `X-Zuis-CSRF` with each
    /// write. `null` for a request that came in with a token, or with no auth.
    pub csrf: Option<String>,
    /// For a session of a browser, while the password way is on: whether a
    /// password is set. `null` otherwise.
    #[serde(default)]
    pub password_set: Option<bool>,
}

/// A new setup code (`POST /v1/auth/setup-code`).
#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct SetupCode {
    pub code: String,
}
hide!(SetupCode);

/// One row of the audit log. Never holds the text of a message or keys.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuditRow {
    pub at: String,
    pub via: String,
    pub actor: Option<String>,
    /// The method and route, such as `POST /v1/bots/{name}/messages`.
    pub action: String,
    /// The bot, profile or client.
    pub target: Option<String>,
    /// Bytes of a message or keys.
    pub size: Option<u64>,
    /// `ok`, or `failed:<status>`.
    pub outcome: String,
}

/// The newest rows first.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuditList {
    pub items: Vec<AuditRow>,
}

/// What `GET /v1/health` says, to anyone.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Alive {
    pub status: String,
}

/// What `GET /v1/health/engines` says: the version and each engine.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Health {
    pub version: String,
    pub engines: Vec<EngineHealth>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EngineHealth {
    pub kind: String,
    pub available: bool,
    pub engine_version: Option<String>,
}

/// A profile without its command, which can hold account paths.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileInfo {
    pub name: String,
    pub kind: String,
    pub description: Option<String>,
    pub model: Option<String>,
    /// The mode in effect; null when the kind has none.
    pub permission_mode: Option<String>,
    pub while_working: WhileWorking,
    pub source: ProfileSource,
}

open_enum! {
    /// Where a profile comes from. Only a `stored` one can be removed.
    ProfileSource: "Where a profile comes from. Only a stored one can be removed." {
        Builtin => "builtin",
        Config => "config",
        Stored => "stored",
    }
}

open_enum! {
    /// What a send to a busy bot of the profile does when it names no mode.
    WhileWorking: "What a send to a busy bot does when it names no mode." {
        Queue => "queue",
        Steer => "steer",
    }
}

/// A profile as `config.toml` has it. The command goes in and is never sent
/// back.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProfile {
    pub name: String,
    pub kind: String,
    /// Left out only with `copy_command_from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// A profile of any source and the same kind, whose command this one takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_command_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// `queue` or `steer`; left out, it is `queue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub while_working: Option<String>,
}

/// A stored profile as it is to be (`PUT`). An optional field that is left out
/// is emptied. Without `command` the profile keeps its command.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateProfile {
    /// The name and the kind cannot change. When named, they must be the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub while_working: Option<String>,
}

/// The profile as it is now, and the bots that use it. The change holds from
/// their next start.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdatedProfile {
    pub profile: ProfileInfo,
    pub bots: Vec<String>,
}

/// The settings of zuisd.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// zuis records the trust of each bot's home before a start.
    pub auto_trust: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileList {
    pub items: Vec<ProfileInfo>,
}

/// How the bot's agent is held. These are the fields of the `terminal`
/// provider; others may come with other fields.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AgentInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect_process: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BotInfo {
    pub name: String,
    pub profile: String,
    pub home: String,
    /// How the bot runs: `terminal`.
    pub provider: String,
    /// The agent program, such as `claude-code`.
    pub kind: String,
    pub agent: AgentInfo,
    /// Where the bot runs: `local` or `docker`.
    pub runtime: String,
    /// Whether the runtime keeps the agent from the rest of the machine.
    pub sandboxed: bool,
    /// Who the agent runs as.
    pub run_as: RunAsInfo,
    /// What the runtime keeps after a remove (the name of a docker volume), or
    /// `null` when it keeps nothing.
    #[schema(required)]
    pub volume: Option<String>,
    /// `volume` or `container`: what a bot whose reason is `gone` is missing.
    /// `null` for any other bot.
    #[schema(required)]
    pub missing: Option<String>,
    pub status: BotStatus,
    /// The detail behind `status`.
    pub reason: StatusReason,
    /// What a bot that is `blocked` or `unknown` waits for: `trust`, `sign_in`,
    /// `permission`, `picker`, `draft` or `other`. `null` for any other bot.
    #[schema(required)]
    pub waiting_for: Option<String>,
    /// How many messages wait in the queue.
    #[serde(default)]
    pub waiting: usize,
    /// What a send without a mode does while the bot is busy: `queue` or
    /// `steer`, as it was started with.
    #[serde(default)]
    pub while_working: Option<String>,
    /// Whether a message can be typed into a turn; null while not known.
    #[serde(default)]
    pub can_steer: Option<bool>,
    pub epoch: u32,
    /// RFC 3339.
    pub created_at: String,
    /// RFC 3339: when the last start began, after the messages that the run
    /// before left waiting were cancelled. `null` if there was none.
    #[serde(default)]
    #[schema(required)]
    pub started_at: Option<String>,
    /// RFC 3339: the newest of the last start, message or keys through zuisd and
    /// the agent's last write to its conversation. `null` if there was none.
    #[schema(required)]
    pub last_active_at: Option<String>,
    /// The host name of the machine zuisd runs on.
    pub machine: String,
    /// The conversation that continue would resume. Absent until a start of an
    /// agent that has sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    /// In the answer to a start or a stop that cancelled waiting messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<usize>,
    /// Set when stopping left something behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Only in the answer to a start with a message that went out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<SendResult>,
    /// Only in the answer to a start with a message that did not: the bot is
    /// started all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_sent: Option<ApiError>,
}

/// Who an agent runs as, as its runtime knows it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RunAsInfo {
    /// The user id, or `null` while it is not known.
    #[schema(required)]
    pub uid: Option<u32>,
    /// Whether it is the user of zuisd, or `null` if that is not known.
    #[schema(required)]
    pub same_user: Option<bool>,
    /// `none`, `userns-remap` or `rootless`: whether the agent's user is mapped
    /// away from the users of the machine.
    pub user_namespace: String,
}

/// A place where bots can run.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RuntimeInfo {
    /// `local` or `docker`.
    pub name: String,
    pub sandboxed: bool,
    pub run_as: RunAsInfo,
    /// Whether a bot can be made or started there now.
    pub available: bool,
    /// Why not, when it is not available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RuntimeList {
    pub items: Vec<RuntimeInfo>,
}

/// The answer to a remove that left something behind.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BotRemoved {
    /// What was left, in words.
    pub detail: String,
    /// The volume of the bot, when the runtime has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<VolumeLeft>,
}

/// A volume after a remove.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VolumeLeft {
    pub name: String,
    /// `true` when it is kept for the user, `false` when it was already gone.
    pub kept: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BotList {
    pub items: Vec<BotInfo>,
    /// Pass as `after` to get the next page.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateBot {
    pub name: String,
    pub profile: String,
    /// An absolute path. The default is under the data directory of zuisd.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// Where the bot runs: `local` (the default) or `docker`. A `home` can be
    /// named only with `local`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartBot {
    /// Resume the conversation zuis started for this bot.
    #[serde(default, rename = "continue")]
    pub resume: bool,
    /// Resume this conversation of the bot's home. Not with `continue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Sent once the agent is ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The bot the message is from: a bot name, which is not checked against
    /// the bots there are. It tags the message and is kept in the send log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bot: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Interrupt {
    /// The bot that asks: a bot name, which is not checked against the bots
    /// there are. It is named in the audit log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bot: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendMessage {
    pub text: String,
    /// The bot the message is from: a bot name, which is not checked against
    /// the bots there are. It tags the message and is kept in the send log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bot: Option<String>,
    /// `queue`, `steer` or `now`. The bot's default if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// One row of the send log.
// @ref SERVER-6
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LogEntry {
    pub id: i64,
    /// UTC, RFC 3339 with nine decimals.
    pub ts: String,
    /// The way the sender came in by, as in the audit log.
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub bot: String,
    /// The text after cleaning, without the sender tag.
    pub text: String,
    /// `delivered`, `uncertain`, `failed` or `cancelled`.
    pub state: String,
    /// The error code of a failed message, or why one was cancelled:
    /// `deleted`, `bot_stopped` or `bot_removed`.
    pub error: Option<String>,
    /// How it was sent: `queue`, `steer` or `now`. Null for a row of an older
    /// zuisd.
    #[serde(default)]
    pub mode: Option<String>,
    /// Its id in the queue and when it was queued; null for a message that was
    /// typed at once.
    #[serde(default)]
    pub queue_id: Option<i64>,
    #[serde(default)]
    pub queued_at: Option<String>,
}

/// A message that waits in the queue of its bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct QueuedEntry {
    /// The row that tells its fate has the same one.
    pub queue_id: i64,
    pub bot: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub text: String,
    pub mode: String,
    pub queued_at: String,
    /// 1 is next. Null if it left the queue while the answer was made.
    pub position: Option<i64>,
    /// What the bot was, and what it waited for.
    pub reason: Option<StatusReason>,
    pub waiting_for: Option<String>,
}

/// What `GET /v1/logs` takes (@ref SERVER-6).
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LogsQuery {
    /// The `next` of the page before: the rows after it, the oldest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The newest rows before this id, or `latest`. Not with `after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// 1 to 1000; 50 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The epoch the reader holds; another one is 409 `logs_reset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Kinds of sender, `person`, `program` and `bot`, joined by commas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// A part of the text; ASCII letters match in either case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// RFC 3339; included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// RFC 3339; not included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// A page of the send log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LogPage {
    /// The id of the log. A reader that holds another one starts again.
    pub epoch: String,
    /// In ascending `id`.
    pub entries: Vec<LogEntry>,
    /// Whether more rows match in the direction asked.
    pub has_more: bool,
    /// What to pass as `after` for what comes after the last entry.
    pub next: String,
    /// The waiting messages that the filters match, the oldest first, at most
    /// `limit`. `state=queued` gives these alone.
    #[serde(default)]
    pub queued: Vec<QueuedEntry>,
}

/// `GET /v1/bots/{name}/queue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Queue {
    pub bot: String,
    /// The one being typed first, then the waiting ones, the next one first.
    pub messages: Vec<QueueMessage>,
    /// What the bot is, and so what the messages wait for.
    pub reason: StatusReason,
    pub waiting_for: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct QueueMessage {
    pub id: i64,
    pub text: String,
    pub via: String,
    pub actor: Option<String>,
    pub from_bot: Option<String>,
    pub mode: String,
    /// `waiting` or `sending`.
    pub state: String,
    pub queued_at: String,
    /// 1 is next; null for the one being typed.
    pub position: Option<i64>,
}

/// The body of a move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct QueueMove {
    /// The waiting message it is to go before; null for the end.
    #[serde(default)]
    pub before: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SendResult {
    pub bot: String,
    pub outcome: SendOutcome,
    /// Bytes written, after control characters were removed.
    pub bytes: usize,
    pub removed_chars: usize,
    pub at: String,
    pub detail: Option<String>,
    /// The mode the message took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// These are set when the outcome is `queued`: the message's id in the
    /// queue, its place (1 is next), and what the bot was and waited for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<StatusReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
}

/// One key by name, or a text.
///
/// The names are `Enter`, `Escape`, `Tab`, `BackTab` (Shift+Tab), `Up`,
/// `Down`, `Left`, `Right`, `Backspace`, `Delete`, `Home`, `End`, `PageUp`,
/// `PageDown`, `Insert`, `F1` to `F12`, `C-a` to `C-z`, `M-` (Alt) with a
/// printable character, `Enter`, `Backspace`, `Up`, `Down`, `Left` or
/// `Right`, and any one printable character. A `claude-code` bot refuses
/// `C-z`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum KeyItem {
    Name(String),
    Text(KeyText),
}

impl From<&str> for KeyItem {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}

/// Text typed as it is, with no paste markers around it. It holds no control
/// characters, and a request holds at most 10000 characters of it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyText {
    pub text: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResizePane {
    /// 40 to 300.
    pub cols: u16,
    /// 10 to 100.
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendKeys {
    /// 1 to 64 keys and texts, in the order to type them.
    pub keys: Vec<KeyItem>,
    /// Refuse the keys if the bot has been started again since this epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u32>,
}

/// A window on what was said in a bot's conversation.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Transcript {
    /// The conversation it was read from: the bot's `agent_session`.
    pub session_id: Option<String>,
    pub turns: Vec<Turn>,
    /// How many turns there are in all.
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Turn {
    /// `human`, `agent`, `event` or `compact_summary`.
    pub role: String,
    pub timestamp: Option<String>,
    pub text: Option<String>,
    pub thinking: Option<String>,
    pub tools: Vec<ToolCall>,
    pub usage: Option<Usage>,
    /// Sent while the agent was working.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mid_work: bool,
    /// Who the record says sent such a message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// What an `event` is: `task_notification`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// On an `event`: the tool call that started the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// As the agent gave it to the tool.
    pub input: serde_json::Value,
    /// Starts a subagent.
    pub is_task: bool,
    pub result: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_creation_input_tokens: Option<u64>,
    pub cache_read_input_tokens: Option<u64>,
}

/// Named groups of bots. Read and written as one document.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TeamsDoc {
    /// The shape of the document: 1.
    pub version: u32,
    /// Goes up with every change.
    pub rev: u64,
    pub teams: Vec<Team>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Team {
    /// Made by the client, up to 64 characters.
    pub id: String,
    pub name: String,
    /// Bot names. A bot is in one team or none.
    pub members: Vec<String>,
}

/// The body of a write: the whole document.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceTeams {
    /// 1.
    pub version: u32,
    /// The one of the document this was made from.
    pub rev: u64,
    pub teams: Vec<ReplaceTeam>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceTeam {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionList {
    /// The newest first.
    pub items: Vec<SessionInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionInfo {
    pub id: String,
    /// The first thing a person typed in it, cut short. Empty if nothing.
    pub name: String,
    /// RFC 3339.
    pub last_activity: String,
    /// The one `continue` resumes.
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Screen {
    pub bot: String,
    pub text: String,
    /// The pane's size, told with `format=ansi`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
    pub epoch: u32,
    pub at: String,
}

/// What changed for the bot whose events are being listened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EventChannel {
    Terminal,
    Transcript,
    /// The queue of the bot changed.
    Queue,
}

/// One message of `GET /v1/bots/{name}/events`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Event {
    pub channel: EventChannel,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    /// Whether the same request may be sent again. `engine_failed` with
    /// `false` means that what was being typed may have arrived.
    pub retry_safe: bool,
    /// Longer context, such as the screen of a failed start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorEnvelope {
    pub error: ApiError,
}
