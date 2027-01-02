use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use serde_json::{Value, json};
use zuis_api::{
    AuditList, AuthStatus, BotInfo, BotList, Call, Client, ClientError, ClientInfo,
    ClientWithSecret, CreateBot, CreateClient, KeyItem, PasswordChange, SendKeys, SendOutcome,
    SendResult, StartBot,
};
use zuis_api::{LogPage, LogsQuery};

use crate::address::{self, Unknown};
use crate::output::{self, clean, print, print_open, warn, word};
use crate::prompt::Passwords;
use crate::token::{self, Failed, Identity, Problem};
use crate::{Action, Args, AuthAction, ClientAction, QueueAction};

pub(crate) const OK: u8 = 0;
pub(crate) const REFUSED: u8 = 1;
pub(crate) const USAGE: u8 = 2;
const UNREACHABLE: u8 = 3;
const UNSURE: u8 = 4;

/// More than zuisd takes; it says what is too large.
const MAX_STDIN: u64 = 5 * 1024 * 1024;

pub(crate) enum Failure {
    Client(ClientError),
    /// A read made before typing: nothing was typed.
    Lookup(ClientError),
    Usage(String),
    /// Nothing was sent: there is no credential to send.
    Refused(String),
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        Self::Client(error)
    }
}

/// What the person can do about a refusal.
fn hint(code: &str, name: &str) -> Option<String> {
    Some(match code {
        "bot_not_started" | "no_session" => format!("zuis start {name}"),
        "bot_not_running" | "bot_missing" => format!("zuis start {name} --continue"),
        "bot_blocked" | "bot_not_ready" | "start_timeout" => format!("zuis peek {name}"),
        "client_in_use" => "make or enable another client first: zuis client add <name>".into(),
        "client_not_found" => "zuis client ls".into(),
        "queue_item_gone" => format!("zuis queue {name}"),
        _ => return None,
    })
}

/// Prints a failure and picks the exit code (@ref CLI-1). `writes` is set when the
/// request that failed would have typed into a bot.
pub(crate) fn report(
    failure: Failure,
    url: &str,
    json: bool,
    name: &str,
    writes: bool,
    who: Option<&Identity>,
) -> u8 {
    let mut writes = writes;
    let error = match failure {
        Failure::Usage(message) => {
            warn(&format!("error: {}", clean(&message)));
            return USAGE;
        }
        Failure::Refused(message) => {
            warn(&format!("error: {}", clean(&message)));
            return REFUSED;
        }
        Failure::Client(error) => error,
        Failure::Lookup(error) => {
            writes = false;
            error
        }
    };
    match error {
        ClientError::Api { error, body, .. } => {
            // engine_failed is safe to retry, except when zuisd cannot tell
            // whether what it was typing arrived.
            let unsure = writes && error.code == "engine_failed" && !error.retry_safe;
            let code = if unsure { UNSURE } else { REFUSED };
            if json {
                warn(&body);
                return code;
            }
            warn(&format!(
                "error: {}: {}",
                word(&error.code),
                clean(&error.message)
            ));
            if let Some(detail) = &error.detail {
                warn(&clean(detail));
            }
            if let (Some(who), "unauthenticated" | "invalid_client") = (who, error.code.as_str()) {
                warn(&format!(
                    "the credential of client {} was refused",
                    who.describe()
                ));
                if let Some(hint) = who.unset_hint() {
                    warn(hint);
                }
            }
            if unsure {
                warn(&format!(
                    "hint: zuis peek {}, before trying again",
                    word(name)
                ));
            } else if let Some(hint) = hint(&error.code, &word(name)) {
                warn(&format!("hint: {hint}"));
            }
            code
        }
        ClientError::Unreachable(_) => {
            warn(&format!("error: {}", clean(&error.to_string())));
            warn(&format!("hint: is zuisd running at {}?", word(url)));
            UNREACHABLE
        }
        ClientError::Issuer(_) => {
            warn(&format!("error: {}", clean(&error.to_string())));
            if let Some(who) = who {
                warn(&format!(
                    "the token of client {} was not got",
                    who.describe()
                ));
            }
            UNREACHABLE
        }
        ClientError::Lost(_) => {
            warn(&format!("error: {}", clean(&error.to_string())));
            warn("the request may have been carried out: look before trying again");
            if writes { UNSURE } else { UNREACHABLE }
        }
        ClientError::Url(_) | ClientError::Name(_) => {
            warn(&format!("error: {}", clean(&error.to_string())));
            USAGE
        }
    }
}

async fn show<T>(call: Call<T>, json: bool, human: impl FnOnce(T)) -> Result<(), ClientError>
where
    T: serde::de::DeserializeOwned,
{
    let body = call.body().await?;
    if json {
        print(&body);
    } else {
        human(Call::<T>::parse(&body)?);
    }
    Ok(())
}

fn say_bot(bot: BotInfo) {
    let reason = output::reason(&bot).map_or_else(String::new, |r| format!("{}, ", word(r)));
    print(&format!(
        "{}: {} ({reason}epoch {})",
        word(&bot.name),
        word(bot.status.as_str()),
        bot.epoch
    ));
    if let Some(count) = bot.cancelled {
        print(&format!("cancelled {count} waiting messages"));
    }
    if let Some(detail) = bot.detail {
        warn(&format!("warning: {}", clean(&detail)));
    }
}

/// Every page. A single page is printed as it was sent.
async fn list(client: &Client, search: Option<&str>, json: bool) -> Result<(), ClientError> {
    let mut after: Option<String> = None;
    let mut bodies = Vec::new();
    let mut bots = Vec::new();
    loop {
        let body = client.bots(search, after.as_deref(), None).body().await?;
        let page = Call::<BotList>::parse(&body)?;
        bots.extend(page.items);
        bodies.push(body);
        // A cursor that does not move would never end.
        if page.next.is_none() || page.next == after {
            break;
        }
        after = page.next;
    }
    if !json {
        print(&output::bots(&bots));
    } else if let [body] = bodies.as_slice() {
        print(body);
    } else {
        let mut items = Vec::new();
        for body in &bodies {
            let mut page: Value = Call::parse(body)?;
            if let Some(more) = page["items"].as_array_mut() {
                items.append(more);
            }
        }
        print(&json!({ "items": items, "next": null }).to_string());
    }
    Ok(())
}

pub(crate) fn message(text: String) -> Result<String, Failure> {
    if text != "-" {
        return Ok(text);
    }
    let mut text = String::new();
    std::io::stdin()
        .take(MAX_STDIN)
        .read_to_string(&mut text)
        .map_err(|e| Failure::Usage(format!("cannot read the message: {e}")))?;
    Ok(text)
}

async fn send(
    client: &Client,
    name: &str,
    text: &str,
    from_bot: Option<&str>,
    mode: Option<&str>,
    json: bool,
) -> Result<u8, ClientError> {
    let body = client.send_as(name, text, from_bot, mode).body().await?;
    let sent = Call::<SendResult>::parse(&body)?;
    if json {
        print(&body);
    }
    Ok(say_sent(name, &sent, json))
}

/// Where a queued message stands, and what its sender has to know.
fn queued(name: &str, sent: &SendResult) -> String {
    let place = sent
        .position
        .map_or_else(String::new, |p| format!("place {p}, "));
    let waits = match (&sent.waiting_for, &sent.reason) {
        (Some(waiting_for), _) => format!("waiting for {}", word(waiting_for)),
        (None, Some(reason)) => format!("while {} is {}", word(name), word(reason.as_str())),
        (None, None) => "waiting".to_owned(),
    };
    format!("{place}{waits}. If the bot stops first, the message is cancelled; see zuis logs.")
}

/// What became of a message, and the exit code that says so.
pub(crate) fn say_sent(name: &str, sent: &SendResult, json: bool) -> u8 {
    if !json {
        print(&format!(
            "{} ({} bytes)",
            word(sent.outcome.as_str()),
            sent.bytes
        ));
        if sent.removed_chars > 0 {
            warn(&format!(
                "warning: {} control characters were removed",
                sent.removed_chars
            ));
        }
        if let Some(detail) = &sent.detail {
            warn(&clean(detail));
        }
    }
    if sent.outcome == SendOutcome::Delivered {
        return OK;
    }
    if sent.outcome == SendOutcome::Queued {
        if !json {
            print(&queued(name, sent));
        }
        return OK;
    }
    warn(&format!(
        "the message may or may not have arrived: run zuis peek {} before sending it again",
        word(name)
    ));
    UNSURE
}

async fn start(client: &Client, name: &str, how: &StartBot, json: bool) -> Result<u8, ClientError> {
    let body = client.start(name, how).body().await?;
    let mut bot = Call::<BotInfo>::parse(&body)?;
    let (sent, not_sent) = (bot.sent.take(), bot.not_sent.take());
    if json {
        print(&body);
    } else {
        say_bot(bot);
    }
    if let Some(sent) = sent {
        return Ok(say_sent(name, &sent, json));
    }
    let Some(error) = not_sent else {
        // A zuisd too old to know of messages at start says nothing of it.
        if how.message.is_some() {
            warn("error: zuisd did not say whether the message was sent");
            return Ok(UNSURE);
        }
        return Ok(OK);
    };
    warn(&format!(
        "started, but the message was not sent: {}: {}",
        word(&error.code),
        clean(&error.message)
    ));
    if let Some(hint) = hint(&error.code, &word(name)) {
        warn(&format!("hint: {hint}"));
    }
    Ok(REFUSED)
}

/// The home is made by zuisd, which may run from another directory.
fn absolute(home: &Path) -> Result<String, Failure> {
    std::path::absolute(home)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .ok_or_else(|| Failure::Usage("--home is not a usable path".into()))
}

/// `ZUIS_BOT`, when set and not empty, names the bot this program runs in. It
/// is sent as it is: zuisd refuses a bad one (@ref CLI-1).
fn from_bot(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    env("ZUIS_BOT").filter(|name| !name.is_empty())
}

/// Entries of one page, then the waiting messages not printed before, as lines:
/// a table, or one JSON object each. Says whether the reader is still there.
fn show_page(
    body: &str,
    page: &LogPage,
    json: bool,
    header: bool,
    seen: &mut HashSet<i64>,
) -> Result<bool, ClientError> {
    let new: Vec<i64> = page
        .queued
        .iter()
        .map(|message| message.queue_id)
        .filter(|id| seen.insert(*id))
        .collect();
    if page.entries.is_empty() && new.is_empty() && !(header && !json) {
        return Ok(true);
    }
    if json {
        let whole: Value = Call::parse(body)?;
        let rows = whole["entries"].as_array().into_iter().flatten().cloned();
        // A waiting message has no row yet, and so no id.
        let waiting = whole["queued"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["queue_id"].as_i64().is_some_and(|id| new.contains(&id)))
            .cloned()
            .map(|mut message| {
                message["id"] = Value::Null;
                message["state"] = "queued".into();
                message
            });
        for line in rows.chain(waiting) {
            if !print_open(&line.to_string()) {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    let waiting: Vec<_> = page
        .queued
        .iter()
        .filter(|message| new.contains(&message.queue_id))
        .collect();
    let text = output::logs(&page.entries, &waiting, header);
    Ok(text.is_empty() || print_open(&text))
}

/// What it takes to get a token again (@ref CLI-3).
struct Renew<'a> {
    /// The client as it was before it had a token.
    base: Client,
    identity: &'a Identity,
    status: &'a AuthStatus,
}

impl Renew<'_> {
    /// A client with a fresh token, or none when auth is off.
    async fn client(&self) -> Result<Option<Client>, ClientError> {
        match token::get(self.identity, self.status).await {
            Ok(None) => Ok(None),
            Ok(Some(token)) => Ok(Some(self.base.clone().with_bearer(token))),
            Err(Failed::Issuer(error)) => Err(error),
            Err(Failed::Problem(Problem::Usage(m) | Problem::Refused(m))) => {
                Err(ClientError::Issuer(m))
            }
        }
    }
}

/// One page. A token that ran out while following is got again, once for this
/// request: a second refusal in a row is the answer.
async fn fetch(
    client: &mut Client,
    query: &LogsQuery,
    renew: &Renew<'_>,
) -> Result<String, ClientError> {
    match client.logs(query).body().await {
        Err(ClientError::Api { status: 401, .. }) => {
            let Some(fresh) = renew.client().await? else {
                return client.logs(query).body().await;
            };
            *client = fresh;
            client.logs(query).body().await
        }
        other => other,
    }
}

const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// The messages that wait for a bot: list them, delete, move.
async fn queue(
    client: &Client,
    name: Option<String>,
    action: Option<QueueAction>,
    json: bool,
) -> Result<(), ClientError> {
    match action {
        None => {
            let name = name.unwrap_or_default();
            show(client.queue(&name), json, |queue| {
                print(&output::queue(&queue));
            })
            .await
        }
        Some(QueueAction::Rm { name, id, all: _ }) => client.delete_queued(&name, id).await,
        Some(QueueAction::Move { name, id, before }) => {
            let call = client.move_queued(&name, id, before);
            show(call, json, |queue| print(&output::queue(&queue))).await
        }
    }
}

/// A zuisd of 0.7 has no queue, and answers that there is no such page.
fn needs_0_8(error: ClientError) -> ClientError {
    match error {
        ClientError::Api {
            status: 404,
            mut error,
            body,
        } if error.code == "not_found" => {
            error.message = "zuisd 0.8 or newer is needed for the queue".into();
            ClientError::Api {
                status: 404,
                error,
                body,
            }
        }
        other => other,
    }
}

/// The newest rows, and with `follow` what comes after them, by `next`.
async fn logs(
    client: &Client,
    mut query: LogsQuery,
    follow: bool,
    json: bool,
    renew: &Renew<'_>,
) -> Result<(), ClientError> {
    let mut client = client.clone();
    let client = &mut client;
    let filters = query.clone();
    let newest = |filters: &LogsQuery| LogsQuery {
        epoch: None,
        after: None,
        before: None,
        ..filters.clone()
    };
    let body = fetch(client, &query, renew).await?;
    let mut page = Call::<LogPage>::parse(&body)?;
    let mut header = true;
    let mut seen = HashSet::new();
    if !show_page(&body, &page, json, header, &mut seen)? || !follow {
        return Ok(());
    }
    header = false;
    // Only the first request has the number of rows the person asked for.
    query = LogsQuery {
        limit: Some(1000),
        ..filters.clone()
    };
    loop {
        let mut next = LogsQuery {
            after: Some(page.next.clone()),
            epoch: Some(page.epoch.clone()),
            ..query.clone()
        };
        // Rows that were already there are read at once, not after a pause.
        if !page.has_more {
            tokio::time::sleep(FOLLOW_EVERY).await;
        }
        let body = match fetch(client, &next, renew).await {
            Ok(body) => body,
            // Another log: start again from the newest page.
            Err(ClientError::Api { error, .. }) if error.code == "logs_reset" => {
                next = newest(&filters);
                fetch(client, &next, renew).await?
            }
            Err(e) => return Err(e),
        };
        page = Call::<LogPage>::parse(&body)?;
        if !show_page(&body, &page, json, header, &mut seen)? {
            return Ok(());
        }
    }
}

async fn perform(
    client: &Client,
    command: Action,
    json: bool,
    bot: Option<String>,
    renew: &Renew<'_>,
) -> Result<u8, Failure> {
    match command {
        Action::Create {
            name,
            profile,
            home,
            runtime,
        } => {
            let home = home.as_deref().map(absolute).transpose()?;
            if runtime == "local" {
                // Said, and nothing more: the bot is made.
                eprintln!("{}", output::LOCAL_WARNING);
            }
            let bot = CreateBot {
                name,
                profile,
                home,
                runtime: Some(runtime),
            };
            show(client.create(&bot), json, |bot| {
                print(&format!(
                    "created {} (profile {}, runtime {})\nhome: {}",
                    word(&bot.name),
                    word(&bot.profile),
                    word(&bot.runtime),
                    word(&bot.home)
                ));
            })
            .await?;
        }
        Action::Start {
            name,
            message: text,
            resume,
            session,
        } => {
            let has_message = text.is_some();
            let how = StartBot {
                resume,
                session,
                message: text.map(message).transpose()?,
                from_bot: bot.filter(|_| has_message),
            };
            return Ok(start(client, &name, &how, json).await?);
        }
        Action::Stop { name } => show(client.stop(&name), json, say_bot).await?,
        Action::Interrupt { name } => {
            client.interrupt(&name, bot.as_deref()).await?;
        }
        Action::Rm { name, force } => {
            let left = client.remove(&name, force).await?;
            if json {
                // As zuisd sent it; a remove that left nothing says nothing.
                if let Some((_, body)) = left {
                    print(&body);
                }
            } else {
                print(&format!("removed {}; its home is kept", word(&name)));
                if let Some((removed, _)) = left {
                    print(&word(&removed.detail));
                }
            }
        }
        Action::Ls { search } => list(client, search.as_deref(), json).await?,
        Action::Send { name, text, how } => {
            let text = message(text)?;
            return Ok(send(client, &name, &text, bot.as_deref(), how.mode(), json).await?);
        }
        Action::Logs {
            bot,
            from_bot,
            sender,
            rows,
            follow,
        } => {
            let query = LogsQuery {
                limit: Some(rows.unwrap_or(50)),
                bot,
                from_bot,
                sender,
                ..LogsQuery::default()
            };
            logs(client, query, follow, json, renew).await?;
        }
        Action::Queue { name, action } => {
            queue(client, name, action, json).await.map_err(needs_0_8)?;
        }
        Action::Peek { name, lines } => {
            show(client.screen(&name, lines), json, |screen| {
                print(&clean(&screen.text));
            })
            .await?;
        }
        Action::Keys { name, keys, epoch } => {
            let epoch = match epoch {
                Some(epoch) => epoch,
                None => client.bot(&name).await.map_err(Failure::Lookup)?.epoch,
            };
            let request = SendKeys {
                keys: keys.into_iter().map(KeyItem::Name).collect(),
                epoch: Some(epoch),
            };
            client.keys(&name, &request).await?;
        }
        Action::Guide { .. } => unreachable!("answered before zuisd is asked"),
        Action::Profiles => {
            show(client.profiles(), json, |list| {
                print(&output::profiles(&list.items));
            })
            .await?;
        }
        Action::Auth(action) => auth(client, action, json).await?,
        Action::Client(action) => clients(client, action, json).await?,
    }
    Ok(OK)
}

async fn auth(client: &Client, action: AuthAction, json: bool) -> Result<(), Failure> {
    match action {
        AuthAction::Status => unreachable!("answered before a token is got"),
        AuthAction::SetupCode => {
            show(client.setup_code(), json, |made| {
                print(&format!("setup code: {}", word(&made.code)));
                warn("it works once and for 30 minutes: enter it in the browser to set a password");
            })
            .await?;
        }
        AuthAction::Password {
            current_file,
            new_file,
        } => {
            let passwords = Passwords::new();
            let current = passwords
                .current(current_file.as_deref())
                .map_err(Failure::Usage)?;
            let new = passwords
                .new_one(new_file.as_deref())
                .map_err(Failure::Usage)?;
            client
                .change_password(&PasswordChange {
                    current: Some(current),
                    new,
                })
                .await?;
            if !json {
                print("password changed; every browser session ended");
            }
        }
        AuthAction::SignOutAll => {
            client.sign_out_all().await?;
            if !json {
                print("every browser session ended");
            }
        }
        AuthAction::Log { rows } => {
            show(client.audit_log(rows), json, |log: AuditList| {
                print(&output::audit(&log.items));
            })
            .await?;
        }
    }
    Ok(())
}

/// A client with its secret: shown once, so it is said so.
fn say_secret(made: ClientWithSecret, what: &str) {
    print(&format!(
        "{what} {}\nsecret: {}",
        word(&made.client.name),
        word(&made.secret)
    ));
    warn("the secret is shown only now: keep it");
}

fn say_client(client: &ClientInfo, what: &str) {
    print(&format!("{}: {what}", word(&client.name)));
}

async fn clients(client: &Client, action: ClientAction, json: bool) -> Result<(), ClientError> {
    match action {
        ClientAction::Add { name } => {
            show(client.add_client(&CreateClient { name }), json, |made| {
                say_secret(made, "made client");
            })
            .await
        }
        ClientAction::Ls => {
            show(client.clients(), json, |list| {
                print(&output::clients(&list.items));
            })
            .await
        }
        ClientAction::Disable { name } => {
            show(client.disable_client(&name), json, |c| {
                say_client(&c, "disabled");
            })
            .await
        }
        ClientAction::Enable { name } => {
            show(client.enable_client(&name), json, |c| {
                say_client(&c, "enabled");
            })
            .await
        }
        ClientAction::Rotate { name } => {
            show(client.rotate_client(&name), json, |made| {
                say_secret(made, "new secret for client");
                warn("its old tokens stop working");
            })
            .await
        }
    }
}

/// `auth status`: what zuisd says and which client this is.
fn say_status(status: &AuthStatus, identity: &Identity, body: &str, json: bool) {
    if json {
        print(body);
        return;
    }
    if !status.auth {
        print("auth: off");
        return;
    }
    print("auth: on");
    print(&format!("ways: {}", word(&status.ways.join(", "))));
    if let Some(url) = &status.token_url {
        print(&format!("token url: {}", word(url)));
    }
    print(&format!("client: {}", word(&identity.describe())));
}

fn target(command: &Action) -> (String, bool) {
    match command {
        Action::Send { name, .. }
        | Action::Keys { name, .. }
        | Action::Interrupt { name }
        | Action::Start {
            name,
            message: Some(_),
            ..
        } => (name.clone(), true),
        Action::Create { name, .. }
        | Action::Start { name, .. }
        | Action::Stop { name }
        | Action::Rm { name, .. }
        | Action::Peek { name, .. } => (name.clone(), false),
        Action::Queue { name, action } => {
            let named = match action {
                Some(QueueAction::Rm { name, .. } | QueueAction::Move { name, .. }) => Some(name),
                None => name.as_ref(),
            };
            (named.cloned().unwrap_or_default(), false)
        }
        Action::Client(
            ClientAction::Disable { name }
            | ClientAction::Enable { name }
            | ClientAction::Rotate { name },
        ) => (name.clone(), false),
        Action::Ls { .. }
        | Action::Logs { .. }
        | Action::Profiles
        | Action::Guide { .. }
        | Action::Auth(_)
        | Action::Client(_) => (String::new(), false),
    }
}

fn fail_early(error: ClientError, url: &str, json: bool) -> u8 {
    report(error.into(), url, json, "", false, None)
}

/// `zuis guide` is fixed text (@ref CLI-4): it reads nothing from zuisd.
fn guide(topic: Option<&str>) -> u8 {
    match topic {
        None => {
            print!("{}", zuis_core::guide::index());
            OK
        }
        Some(name) => match zuis_core::guide::topic(name) {
            Some(text) => {
                print!("{text}");
                OK
            }
            None => {
                warn(&format!(
                    "error: no topic {:?}\nhint: zuis guide lists them",
                    clean(name)
                ));
                USAGE
            }
        },
    }
}

pub async fn run(args: Args) -> u8 {
    let Args { url, json, command } = args;
    // Before the address is looked for: the guide reads nothing.
    if let Action::Guide { topic } = &command {
        return guide(topic.as_deref());
    }
    let env = |name: &str| std::env::var(name).ok();
    let found = match address::find(url, &env) {
        Ok(found) => found,
        Err(Unknown::Usage(message)) => {
            warn(&format!("error: {}", clean(&message)));
            return USAGE;
        }
        Err(Unknown::Broken(message)) => {
            warn(&format!("error: {}", clean(&message)));
            return UNREACHABLE;
        }
    };
    let code = talk(found.url, json, command).await;
    if let (UNREACHABLE, Some(file)) = (code, found.file) {
        warn(&format!(
            "hint: that address is from {}: {}",
            clean(&file.display().to_string()),
            address::WAY_OUT
        ));
    }
    code
}

async fn talk(url: String, json: bool, command: Action) -> u8 {
    if url.starts_with("unix:") {
        return crate::unix::run(&url, json, command).await;
    }
    let (name, writes) = target(&command);
    let client = match Client::new(&url) {
        Ok(client) => client,
        Err(error) => return report(error.into(), &url, json, "", false, None),
    };
    // A name that cannot be sent is the person's mistake, whatever zuisd says.
    if let Err(error) = Client::check_name(&name) {
        return fail_early(error, &url, json);
    }
    let env = |name: &str| std::env::var(name).ok();
    let identity = match token::identity(&env) {
        Ok(identity) => identity,
        Err(Problem::Usage(message) | Problem::Refused(message)) => {
            return report(Failure::Usage(message), &url, json, "", false, None);
        }
    };
    let fail = |failure, who: Option<&Identity>| report(failure, &url, json, &name, writes, who);
    // Open to everyone: how to authenticate.
    let body = match client.auth_status().body().await {
        Ok(body) => body,
        Err(error) => return fail(error.into(), None),
    };
    let status = match Call::<AuthStatus>::parse(&body) {
        Ok(status) => status,
        Err(error) => return fail(error.into(), None),
    };
    if let Action::Auth(AuthAction::Status) = command {
        say_status(&status, &identity, &body, json);
        return OK;
    }
    let renew = Renew {
        base: client.clone(),
        identity: &identity,
        status: &status,
    };
    let client = match token::get(&identity, &status).await {
        Ok(None) => client,
        Ok(Some(token)) => {
            if let Some(warning) = identity.warning() {
                warn(warning);
            }
            client.with_bearer(token)
        }
        Err(Failed::Problem(Problem::Usage(message))) => {
            return fail(Failure::Usage(message), None);
        }
        Err(Failed::Problem(Problem::Refused(message))) => {
            return fail(Failure::Refused(message), None);
        }
        Err(Failed::Issuer(error)) => return fail(error.into(), Some(&identity)),
    };
    match perform(&client, command, json, from_bot(&env), &renew).await {
        Ok(code) => code,
        Err(failure) => fail(failure, Some(&identity)),
    }
}
