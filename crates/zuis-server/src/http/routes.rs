use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, LazyLock};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, middleware, routing};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use time::format_description::well_known::Rfc3339;
use utoipa::{IntoParams, OpenApi, ToSchema};
use zuis_api::*;
use zuis_core::{
    AgentBinding, BotName, BotView, Command, CommandOutput, CoreError, ErrorCode, Input, Key, Mode,
    PaneSize, ProfileEdit, ProfileName, ProfileSpec, RuntimeName, ScreenRequest, SessionId,
    StartMode, Timestamp,
};

use super::App;
use super::error::Failure;
use super::events::events;

/// Room for the largest message with every byte escaped in JSON.
const MAX_BODY: usize = 4 * 1024 * 1024;
const DEFAULT_LINES: u16 = 80;

type Shared = State<Arc<App>>;
type Answer<T> = Result<Json<T>, Failure>;

/// A JSON body, with failures in the same shape as every other error.
pub(super) struct Body<T>(pub(super) T);

/// A [`Body`] that may be left out altogether.
pub(super) struct Optional<T>(pub(super) T);

impl<T: DeserializeOwned + Default, S: Send + Sync> FromRequest<S> for Optional<T> {
    type Rejection = Failure;

    async fn from_request(request: Request, state: &S) -> Result<Self, Failure> {
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|e| Failure::invalid(e.body_text()))?;
        if bytes.is_empty() {
            return Ok(Self(T::default()));
        }
        serde_json::from_slice(&bytes)
            .map(Self)
            .map_err(|e| Failure::invalid(format!("invalid body: {}", without_values(&e))))
    }
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Failure;

    async fn from_request(request: Request, state: &S) -> Result<Self, Failure> {
        let bytes = Bytes::from_request(request, state).await.map_err(|e| {
            if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                CoreError::new(ErrorCode::MessageTooLarge, "the request is too large").into()
            } else {
                Failure::invalid(e.body_text())
            }
        })?;
        serde_json::from_slice(&bytes)
            .map(Body)
            .map_err(|e| Failure::invalid(format!("invalid body: {}", without_values(&e))))
    }
}

/// Why a body was refused, without what it held: serde quotes a value of the
/// wrong type, and that can be a command or a password.
fn without_values(error: &serde_json::Error) -> String {
    let said = error.to_string();
    if said.starts_with("invalid type") || said.starts_with("invalid value") {
        let (line, column) = (error.line(), error.column());
        return format!("a value of the wrong type at line {line} column {column}");
    }
    said
}

/// Query parameters, with the same error shape.
pub(super) struct Params<T>(pub(super) T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Params<T> {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        Query::from_request_parts(parts, state)
            .await
            .map(|Query(value)| Params(value))
            .map_err(|e| Failure::invalid(e.body_text()))
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    /// Only bots whose name contains this.
    q: Option<String>,
    /// The `next` of the page before.
    after: Option<String>,
    /// At most 50.
    limit: Option<u32>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct RemoveQuery {
    /// Stop a running bot first.
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ScreenQuery {
    /// 1 to 1000, 80 by default.
    lines: Option<u16>,
    /// `visible` reads only what the pane shows now; `recent`, the default,
    /// goes back `lines` rows.
    #[param(inline)]
    source: Option<ScreenSource>,
    /// `ansi` keeps the colour codes and the pane's row breaks, and tells the
    /// pane's size. `text` by default.
    #[param(inline)]
    format: Option<ScreenFormat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum ScreenSource {
    Recent,
    Visible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum ScreenFormat {
    Text,
    Ansi,
}

fn bot_name(name: String) -> Result<BotName, Failure> {
    Ok(BotName::new(name)?)
}

pub(super) struct Name(pub(super) BotName);

impl<S: Send + Sync> FromRequestParts<S> for Name {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let Path(name) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|e| Failure::invalid(e.body_text()))?;
        bot_name(name).map(Name)
    }
}

/// A bot and the id of a message in its queue.
struct QueuedPath(BotName, i64);

impl<S: Send + Sync> FromRequestParts<S> for QueuedPath {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let Path((name, id)) = Path::<(String, i64)>::from_request_parts(parts, state)
            .await
            .map_err(|e| Failure::invalid(e.body_text()))?;
        Ok(QueuedPath(bot_name(name)?, id))
    }
}

struct ProfilePath(ProfileName);

impl<S: Send + Sync> FromRequestParts<S> for ProfilePath {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let Path(name) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|e| Failure::invalid(e.body_text()))?;
        Ok(ProfilePath(ProfileName::new(name)?))
    }
}

fn time(at: Timestamp) -> Result<String, Failure> {
    at.format(&Rfc3339)
        .map_err(|e| CoreError::new(ErrorCode::Internal, e.to_string()).into())
}

fn bot_info(view: BotView, detail: Option<String>) -> Result<BotInfo, Failure> {
    let binding = view.binding;
    let agent_session = match &binding.agent {
        AgentBinding::Terminal(t) => t.agent_session.clone(),
        _ => None,
    };
    let agent = match &binding.agent {
        AgentBinding::Terminal(t) => AgentInfo {
            engine: Some(t.engine.0.into()),
            label: Some(t.label.0.clone()),
            expect_process: Some(t.expect_process.clone()),
        },
        _ => AgentInfo {
            engine: None,
            label: None,
            expect_process: None,
        },
    };
    Ok(BotInfo {
        name: binding.bot.to_string(),
        profile: binding.profile.to_string(),
        home: binding.home.to_string_lossy().into_owned(),
        provider: binding.agent.provider().into(),
        kind: binding.kind.0,
        agent,
        status: zuis_api::BotStatus::from_wire(view.reason.status().as_str()),
        reason: zuis_api::StatusReason::from_wire(view.reason.as_str()),
        runtime: view.runtime.name.to_string(),
        sandboxed: view.runtime.sandboxed,
        run_as: run_as_info(&view.runtime.run_as),
        volume: view.volume,
        missing: view.missing.map(|m| m.as_str().to_owned()),
        waiting_for: view.waiting_for.map(|w| w.as_str().to_owned()),
        waiting: view.waiting,
        while_working: Some(binding.while_working.as_str().to_owned()),
        can_steer: binding.can_steer,
        epoch: binding.epoch,
        created_at: time(binding.created_at)?,
        last_active_at: view.last_active_at.map(time).transpose()?,
        started_at: binding.started_at.map(time).transpose()?,
        machine: machine(),
        agent_session,
        cancelled: (view.cancelled > 0).then_some(view.cancelled),
        detail,
        sent: None,
        not_sent: None,
    })
}

fn run_as_info(run_as: &zuis_core::RunAs) -> zuis_api::RunAsInfo {
    zuis_api::RunAsInfo {
        uid: run_as.uid,
        same_user: run_as.same_user,
        user_namespace: zuis_docker::namespace_name(run_as.user_namespace).into(),
    }
}

#[utoipa::path(get, path = "/v1/runtimes", responses(
    (status = 200, body = zuis_api::RuntimeList), (status = "default", body = ErrorEnvelope)))]
async fn runtimes(State(app): Shared) -> Answer<zuis_api::RuntimeList> {
    match app.execute(Command::ListRuntimes).await? {
        CommandOutput::Runtimes(list) => Ok(Json(zuis_api::RuntimeList {
            items: list
                .into_iter()
                .map(|r| {
                    let (available, reason) = match r.availability {
                        zuis_core::Availability::Available => (true, None),
                        zuis_core::Availability::Unavailable(why) => (false, Some(why)),
                    };
                    zuis_api::RuntimeInfo {
                        name: r.name.to_string(),
                        sandboxed: r.sandboxed,
                        run_as: run_as_info(&r.run_as),
                        available,
                        reason,
                    }
                })
                .collect(),
        })),
        other => Err(unexpected(other)),
    }
}

/// The host name, read once: it is the same for every bot.
fn machine() -> String {
    static NAME: LazyLock<String> = LazyLock::new(|| {
        let system = rustix::system::uname();
        system.nodename().to_string_lossy().into_owned()
    });
    NAME.clone()
}

fn unexpected(output: CommandOutput) -> Failure {
    CoreError::new(
        ErrorCode::Internal,
        format!("unexpected output: {output:?}"),
    )
    .into()
}

async fn one_bot(app: &App, command: Command) -> Answer<BotInfo> {
    match app.execute(command).await? {
        CommandOutput::Bot(view) => bot_info(view, None).map(Json),
        other => Err(unexpected(other)),
    }
}

/// Public: it says only that zuisd serves.
#[utoipa::path(get, path = "/v1/health", responses((status = 200, body = Alive)))]
async fn health() -> Json<Alive> {
    Json(Alive {
        status: "ok".into(),
    })
}

#[utoipa::path(get, path = "/v1/health/engines", responses((status = 200, body = Health)))]
async fn health_engines(State(app): Shared) -> Json<Health> {
    let mut engines = Vec::new();
    for engine in &app.engines {
        let version = engine.check().await.ok().map(|info| info.version);
        engines.push(EngineHealth {
            kind: engine.kind().0.into(),
            available: version.is_some(),
            engine_version: version,
        });
    }
    Json(Health {
        version: env!("CARGO_PKG_VERSION").into(),
        engines,
    })
}

#[utoipa::path(get, path = "/v1/profiles", responses((status = 200, body = ProfileList)))]
async fn profiles(State(app): Shared) -> Answer<ProfileList> {
    match app.execute(Command::ListProfiles).await? {
        CommandOutput::Profiles(list) => Ok(Json(ProfileList {
            items: list.into_iter().map(profile_info).collect(),
        })),
        other => Err(unexpected(other)),
    }
}

fn profile_info(p: zuis_core::ProfileInfo) -> ProfileInfo {
    let source = match p.source {
        zuis_core::ProfileSource::Builtin => ProfileSource::Builtin,
        zuis_core::ProfileSource::Config => ProfileSource::Config,
        zuis_core::ProfileSource::Stored => ProfileSource::Stored,
    };
    ProfileInfo {
        name: p.name.to_string(),
        kind: p.kind.0,
        description: p.description,
        model: p.model,
        permission_mode: p.permission_mode,
        while_working: WhileWorking::from_wire(p.while_working.as_str()),
        source,
    }
}

#[utoipa::path(post, path = "/v1/profiles", request_body = CreateProfile, responses(
    (status = 201, body = ProfileInfo), (status = "default", body = ErrorEnvelope)))]
async fn create_profile(
    State(app): Shared,
    Body(body): Body<CreateProfile>,
) -> Result<(StatusCode, Json<ProfileInfo>), Failure> {
    let copy_command_from = body.copy_command_from.map(ProfileName::new).transpose()?;
    if body.command.is_some() == copy_command_from.is_some() {
        return Err(Failure::invalid(
            "give command or copy_command_from, one of them".to_owned(),
        ));
    }
    let command = Command::CreateProfile {
        copy_command_from,
        profile: ProfileName::new(body.name)?,
        spec: ProfileSpec {
            kind: body.kind,
            command: body.command.unwrap_or_default(),
            description: body.description,
            model: body.model,
            permission_mode: body.permission_mode,
            while_working: body.while_working,
        },
    };
    match app.execute(command).await? {
        CommandOutput::ProfileCreated(made) => Ok((StatusCode::CREATED, Json(profile_info(made)))),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(put, path = "/v1/profiles/{name}", params(("name" = String, Path)),
    request_body = UpdateProfile, responses(
    (status = 200, body = UpdatedProfile), (status = "default", body = ErrorEnvelope)))]
async fn update_profile(
    State(app): Shared,
    ProfilePath(profile): ProfilePath,
    Body(body): Body<UpdateProfile>,
) -> Answer<UpdatedProfile> {
    if body.name.is_some_and(|name| name != profile.to_string()) {
        return Err(Failure::invalid(
            "a profile keeps its name, since its bots depend on it".to_owned(),
        ));
    }
    let edit = ProfileEdit {
        kind: body.kind,
        command: body.command,
        description: body.description,
        model: body.model,
        permission_mode: body.permission_mode,
        while_working: body.while_working,
    };
    match app
        .execute(Command::UpdateProfile { profile, edit })
        .await?
    {
        CommandOutput::ProfileUpdated { profile, bots } => Ok(Json(UpdatedProfile {
            profile: profile_info(profile),
            bots: bots.iter().map(ToString::to_string).collect(),
        })),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(get, path = "/v1/settings", responses(
    (status = 200, body = Settings), (status = "default", body = ErrorEnvelope)))]
async fn get_settings(State(app): Shared) -> Answer<Settings> {
    match app.execute(Command::GetSettings).await? {
        CommandOutput::Settings(now) => Ok(Json(Settings {
            auto_trust: now.auto_trust,
        })),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(put, path = "/v1/settings", request_body = Settings, responses(
    (status = 200, body = Settings), (status = "default", body = ErrorEnvelope)))]
async fn put_settings(State(app): Shared, Body(body): Body<Settings>) -> Answer<Settings> {
    let settings = zuis_core::Settings {
        auto_trust: body.auto_trust,
    };
    match app.execute(Command::PutSettings(settings)).await? {
        CommandOutput::Settings(_) => Ok(Json(body)),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(delete, path = "/v1/profiles/{name}", params(("name" = String, Path)), responses(
    (status = 204), (status = "default", body = ErrorEnvelope)))]
async fn remove_profile(
    State(app): Shared,
    ProfilePath(profile): ProfilePath,
) -> Result<StatusCode, Failure> {
    match app.execute(Command::RemoveProfile { profile }).await? {
        CommandOutput::ProfileRemoved => Ok(StatusCode::NO_CONTENT),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(get, path = "/v1/bots", params(ListQuery), responses(
    (status = 200, body = BotList), (status = "default", body = ErrorEnvelope)))]
async fn list(State(app): Shared, Params(query): Params<ListQuery>) -> Answer<BotList> {
    let command = Command::ListBots {
        query: query.q,
        after: query.after.map(bot_name).transpose()?,
        // The core turns 0 and anything over a page into a full page.
        limit: query
            .limit
            .map_or(0, |l| u8::try_from(l).unwrap_or(u8::MAX)),
    };
    match app.execute(command).await? {
        CommandOutput::Bots { items, next } => Ok(Json(BotList {
            items: items
                .into_iter()
                .map(|view| bot_info(view, None))
                .collect::<Result<_, _>>()?,
            next: next.map(|n| n.to_string()),
        })),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}", params(("name" = String, Path)), responses(
    (status = 200, body = BotInfo), (status = "default", body = ErrorEnvelope)))]
async fn get_bot(State(app): Shared, Name(bot): Name) -> Answer<BotInfo> {
    one_bot(&app, Command::GetBot { bot }).await
}

#[utoipa::path(post, path = "/v1/bots", request_body = CreateBot, responses(
    (status = 201, body = BotInfo), (status = "default", body = ErrorEnvelope)))]
async fn create(
    State(app): Shared,
    Body(body): Body<CreateBot>,
) -> Result<(StatusCode, Json<BotInfo>), Failure> {
    let command = Command::CreateBot {
        bot: bot_name(body.name)?,
        profile: ProfileName::new(body.profile)?,
        home: body.home.map(Into::into),
        runtime: body.runtime.map(RuntimeName::new),
    };
    let info = one_bot(&app, command).await?;
    Ok((StatusCode::CREATED, info))
}

#[utoipa::path(post, path = "/v1/bots/{name}/start", params(("name" = String, Path)),
    request_body = StartBot, responses(
    (status = 200, body = BotInfo), (status = "default", body = ErrorEnvelope)))]
async fn start(State(app): Shared, Name(bot): Name, Body(body): Body<StartBot>) -> Answer<BotInfo> {
    let mode = match (body.resume, body.session) {
        (true, Some(_)) => return Err(Failure::invalid("continue and session exclude each other")),
        (true, None) => StartMode::Continue,
        (false, Some(id)) => StartMode::Resume(SessionId::new(id)?),
        (false, None) => StartMode::Fresh,
    };
    let message = body.message;
    let from_bot = from_bot(body.from_bot)?;
    let command = Command::StartBot {
        bot,
        mode,
        message,
        from_bot,
    };
    match app.execute(command).await? {
        CommandOutput::Bot(view) => bot_info(view, None).map(Json),
        CommandOutput::StartedWithMessage { bot, message } => {
            let mut info = bot_info(bot, None)?;
            match message {
                Ok(sent) => info.sent = Some(send_result(sent)?),
                Err(error) => info.not_sent = Some(Failure::from(error).into_error()),
            }
            Ok(Json(info))
        }
        other => Err(unexpected(other)),
    }
}

/// The label a sender gives: a bot name, and not checked against the bots.
fn from_bot(name: Option<String>) -> Result<Option<BotName>, Failure> {
    Ok(name.map(BotName::new).transpose()?)
}

#[utoipa::path(get, path = "/v1/logs", params(LogsQuery), responses(
    (status = 200, body = LogPage), (status = "default", body = ErrorEnvelope)))]
async fn logs(State(app): Shared, Params(query): Params<LogsQuery>) -> Answer<LogPage> {
    // The waiting ones first: a message that leaves the queue between the two
    // reads is then in the page, and not in neither.
    let waiting = waiting(&app, &query).await?;
    let mut page = app.logs.read(&query).await?;
    page.queued = without_rows(waiting, &page.entries);
    Ok(Json(page))
}

/// Without the messages that have their row in the page by now.
fn without_rows(mut waiting: Vec<QueuedEntry>, entries: &[LogEntry]) -> Vec<QueuedEntry> {
    let told: HashSet<i64> = entries.iter().filter_map(|e| e.queue_id).collect();
    waiting.retain(|message| !told.contains(&message.queue_id));
    waiting
}

/// The waiting messages of a page of the log, each with its place and what its
/// bot's worker saw last. No agent is asked: the log answers when one hangs.
async fn waiting(app: &App, query: &LogsQuery) -> Result<Vec<QueuedEntry>, Failure> {
    let rows = app.logs.waiting(query).await?;
    let mut bots = BTreeMap::new();
    for row in &rows {
        if bots.contains_key(&row.bot) {
            continue;
        }
        let command = Command::StampQueue {
            bot: BotName::new(row.bot.as_str())?,
        };
        // A bot that is being removed has no queue to tell about.
        if let Ok(CommandOutput::QueueStamp(stamp)) = app.execute(command).await {
            bots.insert(row.bot.clone(), stamp);
        }
    }
    Ok(rows
        .into_iter()
        .map(|row| {
            let stamp = bots.get(&row.bot);
            let position = stamp.and_then(|stamp| {
                let waiting = stamp.places.iter().filter(|(_, sending)| !sending);
                let place = waiting.map(|(id, _)| *id).position(|id| id == row.id);
                place.and_then(|index| i64::try_from(index + 1).ok())
            });
            QueuedEntry {
                queue_id: row.id,
                position,
                reason: stamp
                    .and_then(|stamp| stamp.reason)
                    .map(|r| zuis_api::StatusReason::from_wire(r.as_str())),
                waiting_for: stamp
                    .and_then(|stamp| stamp.waiting_for)
                    .map(|w| w.as_str().to_owned()),
                bot: row.bot,
                via: row.via,
                actor: row.actor,
                from_bot: row.from_bot,
                text: row.text,
                mode: row.mode.as_str().to_owned(),
                queued_at: row.queued_at,
            }
        })
        .collect())
}

fn queue_of(view: zuis_core::QueueView) -> Queue {
    let mut next = 0;
    let messages = view
        .messages
        .into_iter()
        .map(|message| {
            let position = (!message.sending).then(|| {
                next += 1;
                next
            });
            QueueMessage {
                id: message.id,
                text: message.text,
                via: message.via,
                actor: message.actor,
                from_bot: message.from_bot,
                mode: message.mode.as_str().to_owned(),
                state: if message.sending {
                    "sending".to_owned()
                } else {
                    "waiting".to_owned()
                },
                queued_at: message.queued_at,
                position,
            }
        })
        .collect();
    Queue {
        bot: view.bot.to_string(),
        messages,
        reason: zuis_api::StatusReason::from_wire(view.reason.as_str()),
        waiting_for: view.waiting_for.map(|w| w.as_str().to_owned()),
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}/queue", params(("name" = String, Path)), responses(
    (status = 200, body = Queue), (status = "default", body = ErrorEnvelope)))]
async fn queue(State(app): Shared, Name(bot): Name) -> Answer<Queue> {
    match app.execute(Command::ListQueue { bot }).await? {
        CommandOutput::Queue(queue) => Ok(Json(queue_of(queue))),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(delete, path = "/v1/bots/{name}/queue", params(("name" = String, Path)),
    responses((status = 204), (status = "default", body = ErrorEnvelope)))]
async fn clear_queue(State(app): Shared, Name(bot): Name) -> Result<StatusCode, Failure> {
    delete(&app, bot, None).await
}

#[utoipa::path(delete, path = "/v1/bots/{name}/queue/{id}",
    params(("name" = String, Path), ("id" = i64, Path)),
    responses((status = 204), (status = "default", body = ErrorEnvelope)))]
async fn delete_queued(
    State(app): Shared,
    QueuedPath(bot, id): QueuedPath,
) -> Result<StatusCode, Failure> {
    delete(&app, bot, Some(id)).await
}

async fn delete(app: &App, bot: BotName, id: Option<i64>) -> Result<StatusCode, Failure> {
    match app.execute(Command::DeleteQueued { bot, id }).await? {
        CommandOutput::QueueChanged => Ok(StatusCode::NO_CONTENT),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(post, path = "/v1/bots/{name}/queue/{id}/move",
    params(("name" = String, Path), ("id" = i64, Path)), request_body = QueueMove,
    responses((status = 200, body = Queue), (status = "default", body = ErrorEnvelope)))]
async fn move_queued(
    State(app): Shared,
    QueuedPath(bot, id): QueuedPath,
    Body(body): Body<QueueMove>,
) -> Answer<Queue> {
    let command = Command::MoveQueued {
        bot,
        id,
        before: body.before,
    };
    match app.execute(command).await? {
        CommandOutput::Queue(queue) => Ok(Json(queue_of(queue))),
        other => Err(unexpected(other)),
    }
}

pub(super) fn mode(word: &str) -> Result<Mode, CoreError> {
    Mode::parse(word)
        .ok_or_else(|| CoreError::new(ErrorCode::InvalidRequest, "mode is queue, steer or now"))
}

pub(super) fn send_result(sent: zuis_core::SendResult) -> Result<SendResult, Failure> {
    Ok(SendResult {
        bot: sent.bot.to_string(),
        outcome: SendOutcome::from_wire(sent.outcome.as_str()),
        bytes: sent.bytes,
        removed_chars: sent.removed_chars,
        at: time(sent.at)?,
        detail: sent.detail,
        mode: Some(sent.mode.as_str().to_owned()),
        queue_id: sent.queued.as_ref().map(|q| q.id),
        position: sent.queued.as_ref().map(|q| q.position),
        reason: sent
            .queued
            .as_ref()
            .map(|q| zuis_api::StatusReason::from_wire(q.reason.as_str())),
        waiting_for: sent
            .queued
            .as_ref()
            .and_then(|q| q.waiting_for)
            .map(|w| w.as_str().to_owned()),
    })
}

#[utoipa::path(post, path = "/v1/bots/{name}/stop", params(("name" = String, Path)), responses(
    (status = 200, body = BotInfo), (status = "default", body = ErrorEnvelope)))]
async fn stop(State(app): Shared, Name(bot): Name) -> Answer<BotInfo> {
    match app.execute(Command::StopBot { bot }).await? {
        CommandOutput::Stopped { bot, detail } => bot_info(bot, detail).map(Json),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(delete, path = "/v1/bots/{name}",
    params(("name" = String, Path), RemoveQuery), responses(
    (status = 204, description = "Removed, and nothing was left behind"),
    (status = 200, body = zuis_api::BotRemoved, description = "Removed; the detail says what was left behind"),
    (status = "default", body = ErrorEnvelope)))]
async fn remove(
    State(app): Shared,
    Name(bot): Name,
    Params(query): Params<RemoveQuery>,
) -> Result<Response, Failure> {
    let command = Command::RemoveBot {
        bot,
        force: query.force,
    };
    match app.execute(command).await? {
        CommandOutput::Removed { left: None } => Ok(StatusCode::NO_CONTENT.into_response()),
        CommandOutput::Removed { left: Some(left) } => Ok(Json(zuis_api::BotRemoved {
            detail: left.detail,
            volume: left.volume.map(|v| zuis_api::VolumeLeft {
                name: v.name,
                kept: v.kept,
            }),
        })
        .into_response()),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(post, path = "/v1/bots/{name}/messages", params(("name" = String, Path)),
    request_body = SendMessage, responses(
    (status = 200, body = SendResult), (status = "default", body = ErrorEnvelope)))]
async fn send(
    State(app): Shared,
    Name(bot): Name,
    Body(body): Body<SendMessage>,
) -> Answer<SendResult> {
    super::audit::note_size(body.text.len());
    let mode = body.mode.as_deref().map(mode).transpose()?;
    if let Some(mode) = mode {
        super::audit::note_mode(mode);
    }
    let command = Command::SendMessage {
        bot,
        text: body.text,
        from_bot: from_bot(body.from_bot)?,
        mode,
    };
    match app.execute(command).await? {
        CommandOutput::Sent(sent) => {
            super::audit::note_mode(sent.mode);
            send_result(sent).map(Json)
        }
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(post, path = "/v1/bots/{name}/keys", params(("name" = String, Path)),
    request_body = SendKeys, responses(
    (status = 204), (status = "default", body = ErrorEnvelope)))]
async fn keys(
    State(app): Shared,
    Name(bot): Name,
    Body(body): Body<SendKeys>,
) -> Result<StatusCode, Failure> {
    super::audit::note_size(
        body.keys
            .iter()
            .map(|item| match item {
                KeyItem::Name(name) => name.len(),
                KeyItem::Text(text) => text.text.len(),
            })
            .sum(),
    );
    let keys = body
        .keys
        .into_iter()
        .map(|item| match item {
            KeyItem::Name(name) => name.parse::<Key>().map(Input::Key),
            KeyItem::Text(text) => Ok(Input::Text(text.text)),
        })
        .collect::<Result<Vec<Input>, _>>()?;
    let command = Command::SendKeys {
        bot,
        keys,
        epoch: body.epoch,
    };
    match app.execute(command).await? {
        CommandOutput::KeysSent => Ok(StatusCode::NO_CONTENT),
        other => Err(unexpected(other)),
    }
}

/// Ends the turn under way with the key of the bot's kind of agent. A ready
/// agent is given nothing.
#[utoipa::path(post, path = "/v1/bots/{name}/interrupt", params(("name" = String, Path)),
    request_body = Option<Interrupt>, responses(
    (status = 204), (status = "default", body = ErrorEnvelope)))]
async fn interrupt(
    State(app): Shared,
    Name(bot): Name,
    Optional(body): Optional<Interrupt>,
) -> Result<StatusCode, Failure> {
    if let Some(asker) = from_bot(body.from_bot)? {
        super::audit::note_from(asker.as_str());
    }
    match app.execute(Command::Interrupt { bot }).await? {
        CommandOutput::KeysSent => Ok(StatusCode::NO_CONTENT),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(post, path = "/v1/bots/{name}/resize", params(("name" = String, Path)),
    request_body = ResizePane, responses(
    (status = 204), (status = "default", body = ErrorEnvelope)))]
async fn resize(
    State(app): Shared,
    Name(bot): Name,
    Body(body): Body<ResizePane>,
) -> Result<StatusCode, Failure> {
    let size = PaneSize {
        cols: body.cols,
        rows: body.rows,
    };
    match app.execute(Command::ResizeBot { bot, size }).await? {
        CommandOutput::Resized => Ok(StatusCode::NO_CONTENT),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}/screen", params(("name" = String, Path), ScreenQuery),
    responses((status = 200, body = Screen), (status = "default", body = ErrorEnvelope)))]
async fn screen(
    State(app): Shared,
    Name(bot): Name,
    Params(query): Params<ScreenQuery>,
) -> Answer<Screen> {
    let ansi = query.format == Some(ScreenFormat::Ansi);
    let command = Command::PeekBot {
        bot,
        screen: ScreenRequest {
            lines: query.lines.unwrap_or(DEFAULT_LINES),
            visible: query.source == Some(ScreenSource::Visible),
            ansi,
            size: ansi,
        },
    };
    match app.execute(command).await? {
        CommandOutput::Screen {
            bot,
            text,
            size,
            epoch,
            at,
        } => Ok(Json(Screen {
            cols: size.map(|s| s.cols),
            rows: size.map(|s| s.rows),
            bot: bot.to_string(),
            text,
            epoch,
            at: time(at)?,
        })),
        other => Err(unexpected(other)),
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct TranscriptQuery {
    /// At most this many turns, counted from the newest. All without it.
    limit: Option<usize>,
    /// Leave out this many of the newest.
    #[serde(default)]
    offset: usize,
    /// All turns from this index on; wins over `limit` and `offset`.
    since: Option<usize>,
}

fn turn(t: zuis_core::Turn) -> Turn {
    Turn {
        role: t.role.as_str().into(),
        timestamp: t.timestamp,
        text: t.text,
        thinking: t.thinking,
        tools: t
            .tools
            .into_iter()
            .map(|c| ToolCall {
                id: c.id,
                name: c.name,
                input: c.input,
                is_task: c.is_task,
                result: c.result,
                is_error: c.is_error,
            })
            .collect(),
        usage: t.usage.map(|u| Usage {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            cache_creation_input_tokens: u.cache_creation_input_tokens,
            cache_read_input_tokens: u.cache_read_input_tokens,
        }),
        mid_work: t.mid_work,
        origin: t.origin,
        kind: t.kind,
        tool_use_id: t.tool_use_id,
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}/transcript",
    params(("name" = String, Path), TranscriptQuery), responses(
    (status = 200, body = Transcript),
    (status = 422, body = ErrorEnvelope, description =
        "`unsupported`: zuis reads no transcript of this kind of agent. \
         `transcript_unreadable`: the agent's session store cannot be read."),
    (status = "default", body = ErrorEnvelope)))]
async fn transcript(
    State(app): Shared,
    Name(bot): Name,
    Params(query): Params<TranscriptQuery>,
) -> Answer<Transcript> {
    let window = zuis_core::Window {
        limit: query.limit,
        offset: query.offset,
        since: query.since,
    };
    match app.execute(Command::GetTranscript { bot, window }).await? {
        CommandOutput::Transcript(found) => Ok(Json(Transcript {
            session_id: found.session_id,
            turns: found.turns.into_iter().map(turn).collect(),
            total: found.total as u64,
        })),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(get, path = "/v1/bots/{name}/sessions", params(("name" = String, Path)), responses(
    (status = 200, body = SessionList), (status = "default", body = ErrorEnvelope)))]
async fn sessions(State(app): Shared, Name(bot): Name) -> Answer<SessionList> {
    match app.execute(Command::ListSessions { bot }).await? {
        CommandOutput::Sessions(found) => Ok(Json(SessionList {
            items: found
                .into_iter()
                .map(|s| {
                    Ok(SessionInfo {
                        id: s.id,
                        name: s.name,
                        last_activity: time(s.last_activity)?,
                        is_active: s.is_active,
                    })
                })
                .collect::<Result<_, Failure>>()?,
        })),
        other => Err(unexpected(other)),
    }
}

fn teams_doc(teams: zuis_core::Teams) -> TeamsDoc {
    TeamsDoc {
        version: TEAMS_VERSION,
        rev: teams.rev,
        teams: teams
            .teams
            .into_iter()
            .map(|t| Team {
                id: t.id,
                name: t.name,
                members: t.members.iter().map(ToString::to_string).collect(),
            })
            .collect(),
    }
}

const TEAMS_VERSION: u32 = 1;

#[utoipa::path(get, path = "/v1/teams", responses(
    (status = 200, body = TeamsDoc), (status = "default", body = ErrorEnvelope)))]
async fn get_teams(State(app): Shared) -> Answer<TeamsDoc> {
    match app.execute(Command::GetTeams).await? {
        CommandOutput::Teams(teams) => Ok(Json(teams_doc(teams))),
        other => Err(unexpected(other)),
    }
}

#[utoipa::path(put, path = "/v1/teams", request_body = ReplaceTeams, responses(
    (status = 200, body = TeamsDoc), (status = "default", body = ErrorEnvelope)))]
async fn put_teams(State(app): Shared, Body(body): Body<ReplaceTeams>) -> Answer<TeamsDoc> {
    if body.version != TEAMS_VERSION {
        return Err(Failure::invalid(format!("version must be {TEAMS_VERSION}")));
    }
    let teams = body
        .teams
        .into_iter()
        .map(|t| {
            let members = t.members.into_iter().map(bot_name);
            Ok(zuis_core::Team {
                id: t.id,
                name: t.name,
                members: members.collect::<Result<_, Failure>>()?,
            })
        })
        .collect::<Result<_, Failure>>()?;
    let teams = zuis_core::Teams {
        rev: body.rev,
        teams,
    };
    match app.execute(Command::ReplaceTeams { teams }).await? {
        CommandOutput::Teams(stored) => Ok(Json(teams_doc(stored))),
        other => Err(unexpected(other)),
    }
}

#[derive(OpenApi)]
#[openapi(
    info(title = "zuisd", description = "Run and talk to agent bots."),
    paths(
        queue,
        clear_queue,
        delete_queued,
        move_queued,
        health,
        health_engines,
        super::token::status,
        super::token::token,
        super::clients::list_clients,
        super::clients::add_client,
        super::clients::disable_client,
        super::clients::enable_client,
        super::clients::rotate_client,
        super::session::setup,
        super::session::login,
        super::session::logout,
        super::session::sign_out_all,
        super::session::change_password,
        super::session::setup_code,
        super::session::get_session,
        super::oidc::oidc_start,
        super::oidc::oidc_callback,
        super::session::audit_log,
        runtimes,
        profiles,
        create_profile,
        remove_profile,
        update_profile,
        get_settings,
        put_settings,
        list,
        get_bot,
        create,
        start,
        stop,
        remove,
        send,
        logs,
        keys,
        resize,
        screen,
        interrupt,
        transcript,
        sessions,
        get_teams,
        put_teams,
        crate::http::events::events
    )
)]
struct Document;

/// The OpenAPI document, as committed in `api/openapi.json`.
pub fn openapi() -> String {
    let mut json = Document::openapi()
        .to_pretty_json()
        .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
    json.push('\n');
    json
}

async fn document() -> ([(&'static str, &'static str); 1], String) {
    ([("content-type", "application/json")], openapi())
}

async fn no_route() -> Failure {
    Failure::new(StatusCode::NOT_FOUND, "not_found", "no such route")
}

async fn no_method() -> Failure {
    Failure::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "the route does not take this method",
    )
}

/// What no route took: a page of the web UI, unless it is under the API.
async fn elsewhere(State(app): State<Arc<App>>, method: Method, uri: Uri) -> Response {
    let path = uri.path();
    let api = path == "/v1" || path.starts_with("/v1/");
    if api || !matches!(method, Method::GET | Method::HEAD) {
        return no_route().await.into_response();
    }
    app.ui.answer(path).await
}

/// No CORS headers are sent, so browsers keep other sites from reading answers.
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/health", routing::get(health))
        .route("/v1/health/engines", routing::get(health_engines))
        .route("/v1/teams", routing::get(get_teams).put(put_teams))
        .route("/v1/bots/{name}/transcript", routing::get(transcript))
        .route("/v1/bots/{name}/sessions", routing::get(sessions))
        .route("/v1/runtimes", routing::get(runtimes))
        .route("/v1/profiles", routing::get(profiles).post(create_profile))
        .route(
            "/v1/profiles/{name}",
            routing::delete(remove_profile).put(update_profile),
        )
        .route("/v1/settings", routing::get(get_settings).put(put_settings))
        .route("/v1/bots", routing::get(list).post(create))
        .route("/v1/bots/{name}", routing::get(get_bot).delete(remove))
        .route("/v1/bots/{name}/start", routing::post(start))
        .route("/v1/bots/{name}/stop", routing::post(stop))
        .route("/v1/bots/{name}/messages", routing::post(send))
        .route("/v1/logs", routing::get(logs))
        .route(
            "/v1/bots/{name}/queue",
            routing::get(queue).delete(clear_queue),
        )
        .route("/v1/bots/{name}/queue/{id}", routing::delete(delete_queued))
        .route(
            "/v1/bots/{name}/queue/{id}/move",
            routing::post(move_queued),
        )
        .route("/v1/bots/{name}/keys", routing::post(keys))
        .route("/v1/bots/{name}/interrupt", routing::post(interrupt))
        .route("/v1/bots/{name}/resize", routing::post(resize))
        .route("/v1/bots/{name}/screen", routing::get(screen))
        .route("/v1/bots/{name}/events", routing::get(events))
        .route("/openapi.json", routing::get(document))
        .route("/v1/auth/status", routing::get(super::token::status))
        .route("/v1/auth/token", routing::post(super::token::token))
        .route(
            "/v1/auth/clients",
            routing::get(super::clients::list_clients).post(super::clients::add_client),
        )
        .route(
            "/v1/auth/clients/{name}/disable",
            routing::post(super::clients::disable_client),
        )
        .route(
            "/v1/auth/clients/{name}/enable",
            routing::post(super::clients::enable_client),
        )
        .route(
            "/v1/auth/clients/{name}/rotate",
            routing::post(super::clients::rotate_client),
        )
        .route("/v1/auth/setup", routing::post(super::session::setup))
        .route("/v1/auth/login", routing::post(super::session::login))
        .route("/v1/auth/logout", routing::post(super::session::logout))
        .route(
            "/v1/auth/sign-out-all",
            routing::post(super::session::sign_out_all),
        )
        .route(
            "/v1/auth/password",
            routing::post(super::session::change_password),
        )
        .route(
            "/v1/auth/setup-code",
            routing::post(super::session::setup_code),
        )
        .route(
            "/v1/auth/session",
            routing::get(super::session::get_session),
        )
        .route("/v1/auth/log", routing::get(super::session::audit_log))
        .route("/v1/auth/oidc/start", routing::get(super::oidc::oidc_start))
        .route(
            "/v1/auth/oidc/callback",
            routing::get(super::oidc::oidc_callback),
        )
        .fallback(elsewhere)
        .method_not_allowed_fallback(no_method)
        .layer(middleware::from_fn_with_state(
            Arc::clone(&app),
            super::audit::audit,
        ))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&app),
            super::guard::authenticate,
        ))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&app),
            super::guard::guard,
        ))
        .with_state(app)
}
