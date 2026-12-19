use std::io::Read;
use std::path::Path;

use serde_json::{Value, json};
use zuis_api::{
    BotInfo, BotList, Call, Client, ClientError, CreateBot, KeyItem, SendKeys, SendOutcome,
    SendResult, StartBot,
};

use crate::output::{self, clean, print, warn, word};
use crate::{Action, Args};

const OK: u8 = 0;
const REFUSED: u8 = 1;
const USAGE: u8 = 2;
const UNREACHABLE: u8 = 3;
const UNSURE: u8 = 4;

/// More than zuisd takes; it says what is too large.
const MAX_STDIN: u64 = 5 * 1024 * 1024;

enum Failure {
    Client(ClientError),
    /// A read made before typing: nothing was typed.
    Lookup(ClientError),
    Usage(String),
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
        "bot_working" => "wait for the bot to finish, then try again".into(),
        _ => return None,
    })
}

/// Prints a failure and picks the exit code (CLI-1). `writes` is set when the
/// request that failed would have typed into a bot.
fn report(failure: Failure, url: &str, json: bool, name: &str, writes: bool) -> u8 {
    let mut writes = writes;
    let error = match failure {
        Failure::Usage(message) => {
            warn(&format!("error: {}", clean(&message)));
            return USAGE;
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

fn message(text: String) -> Result<String, Failure> {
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

async fn send(client: &Client, name: &str, text: &str, json: bool) -> Result<u8, ClientError> {
    let body = client.send(name, text).body().await?;
    let sent = Call::<SendResult>::parse(&body)?;
    if json {
        print(&body);
    }
    Ok(say_sent(name, &sent, json))
}

/// What became of a message, and the exit code that says so.
fn say_sent(name: &str, sent: &SendResult, json: bool) -> u8 {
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

async fn perform(client: &Client, command: Action, json: bool) -> Result<u8, Failure> {
    match command {
        Action::Create {
            name,
            profile,
            home,
        } => {
            let home = home.as_deref().map(absolute).transpose()?;
            let bot = CreateBot {
                name,
                profile,
                home,
            };
            show(client.create(&bot), json, |bot| {
                print(&format!(
                    "created {} (profile {})\nhome: {}",
                    word(&bot.name),
                    word(&bot.profile),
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
            let how = StartBot {
                resume,
                session,
                message: text.map(message).transpose()?,
            };
            return Ok(start(client, &name, &how, json).await?);
        }
        Action::Stop { name } => show(client.stop(&name), json, say_bot).await?,
        Action::Rm { name, force } => {
            client.remove(&name, force).await?;
            if !json {
                print(&format!("removed {}; its home is kept", word(&name)));
            }
        }
        Action::Ls { search } => list(client, search.as_deref(), json).await?,
        Action::Send { name, text } => {
            let text = message(text)?;
            return Ok(send(client, &name, &text, json).await?);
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
        Action::Profiles => {
            show(client.profiles(), json, |list| {
                print(&output::profiles(&list.items));
            })
            .await?;
        }
    }
    Ok(OK)
}

fn target(command: &Action) -> (String, bool) {
    match command {
        Action::Send { name, .. }
        | Action::Keys { name, .. }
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
        Action::Ls { .. } | Action::Profiles => (String::new(), false),
    }
}

pub async fn run(args: Args) -> u8 {
    let Args { url, json, command } = args;
    let client = match Client::new(&url) {
        Ok(client) => client,
        Err(error) => return report(error.into(), &url, json, "", false),
    };
    let (name, writes) = target(&command);
    match perform(&client, command, json).await {
        Ok(code) => code,
        Err(failure) => report(failure, &url, json, &name, writes),
    }
}
