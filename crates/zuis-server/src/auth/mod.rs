//! Who may call zuisd (@ref PRN-11, @ref SERVER-5, @ref SERVER-7, @ref SERVER-8): zuisd's own
//! tokens for machine clients, and the password with its sessions for browsers. and OIDC, where an
//! identity provider lets browsers and machines in.

pub mod browser;
pub mod clients;
pub mod config;
pub mod crypto;
pub mod files;
pub mod jwt;
pub mod limit;
pub mod oidc;
pub mod password;
pub mod setup;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, header};
use zuis_core::{Caller, CoreError, ErrorCode};
use zuis_store::SqliteDb;
use zuis_store::auth::{self as store, Client};

use crate::registry::RegistryError;
use limit::Attempts;

/// The id of the client that zuisd makes for the command line.
pub const LOCAL_CLIENT: &str = "local";
/// `via` of a caller that came in with a token of zuisd.
pub const VIA_LOCAL: &str = "client-local";
/// `via` of a write made while auth is off.
pub const VIA_NONE: &str = "none";
/// How long a client is read from memory before the database is asked again.
const CLIENT_CACHE: Duration = Duration::from_secs(1);

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each change leaves the data whole, so a panic elsewhere does not spoil it.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn internal(what: &str, error: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorCode::Internal, format!("{what}: {error}"))
}

/// A token as OAuth hands it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub value: String,
    pub expires_in: i64,
}

/// Why a token was not handed out.
#[derive(Debug)]
pub enum TokenRefusal {
    /// 401 `invalid_client`: a wrong id or secret, or a client that is off.
    InvalidClient,
    /// 429 `too_many_attempts`, after this long.
    TooMany(Duration),
    Failed(CoreError),
}

struct On {
    key: Vec<u8>,
    clients: Mutex<HashMap<String, (Instant, Option<Client>)>>,
    /// Sessions by the sha256 of their cookie, read from memory for at most as
    /// long as clients are.
    sessions: Mutex<HashMap<String, (Instant, Option<store::Session>)>>,
    /// Tries of passwords and of client secrets share the limit of the minute.
    attempts: Mutex<Attempts>,
    /// One check of the password at a time, from the try to its outcome
    /// (@ref SERVER-8).
    password_check: tokio::sync::Mutex<()>,
    /// How many are waiting for it.
    password_queue: std::sync::atomic::AtomicUsize,
    setup: Mutex<setup::Setup>,
    /// `ZUIS_AUTH_ALLOW_INSECURE_HTTP`: a cookie without `Secure` and without the
    /// `__Host-` prefix.
    insecure: bool,
    /// The password and zuisd's own tokens are on (`ZUIS_AUTH_LOCAL`).
    local: bool,
}

/// A browser session a request came in with.
#[derive(Clone)]
pub struct Live {
    /// The value of its cookie.
    pub cookie: String,
    pub csrf: String,
}

/// Who a request is, and the session it came with, if it came with one.
#[derive(Clone)]
pub struct Identity {
    pub caller: Caller,
    pub session: Option<Live>,
}

/// The auth of one zuisd: off, or on with its key and database.
pub struct Auth {
    /// The database is here also while auth is off: clients and the audit log
    /// are kept either way.
    db: Arc<SqliteDb>,
    on: Option<On>,
    oidc: Option<Arc<oidc::Oidc>>,
    /// The state directory, where the client file is kept, so that rotating
    /// `local` can write it.
    state: Option<PathBuf>,
}

impl Auth {
    /// `ZUIS_AUTH=false`: every route is open and no credential is read.
    pub fn off(db: Arc<SqliteDb>) -> Self {
        Self {
            db,
            on: None,
            oidc: None,
            state: None,
        }
    }

    pub fn on(key: Vec<u8>, db: Arc<SqliteDb>) -> Self {
        Self {
            db,
            oidc: None,
            state: None,
            on: Some(On {
                key,
                clients: Mutex::default(),
                sessions: Mutex::default(),
                attempts: Mutex::default(),
                password_check: tokio::sync::Mutex::new(()),
                password_queue: std::sync::atomic::AtomicUsize::new(0),
                setup: Mutex::default(),
                insecure: false,
                local: true,
            }),
        }
    }

    /// Rotating `local` through the API then writes the client file there.
    pub fn with_state(mut self, state: PathBuf) -> Self {
        self.state = Some(state);
        self
    }

    /// `ZUIS_AUTH_ALLOW_INSECURE_HTTP=true`: sessions over plain http.
    pub fn with_insecure_http(mut self, insecure: bool) -> Self {
        if let Some(on) = &mut self.on {
            on.insecure = insecure;
        }
        self
    }

    /// `[auth] tries_per_minute` of `config.toml`: at most this many tries in
    /// a minute in all. `None`: no cap.
    pub fn with_tries_per_minute(self, cap: Option<usize>) -> Self {
        if let Some(on) = &self.on {
            *lock(&on.attempts) = Attempts::with_cap(cap);
        }
        self
    }

    /// `ZUIS_AUTH_LOCAL=false`: no password and no tokens of zuisd.
    pub fn with_local(mut self, local: bool) -> Self {
        if let Some(on) = &mut self.on {
            on.local = local;
        }
        self
    }

    /// OIDC on, against this identity provider.
    pub fn with_oidc(mut self, oidc: Arc<oidc::Oidc>) -> Self {
        if self.on.is_some() {
            self.oidc = Some(oidc);
        }
        self
    }

    /// The password and zuisd's own tokens are on.
    pub fn local(&self) -> bool {
        self.on.as_ref().is_some_and(|o| o.local)
    }

    pub fn enabled(&self) -> bool {
        self.on.is_some()
    }

    /// The ways to authenticate that are turned on.
    pub fn ways(&self) -> Vec<&'static str> {
        let mut ways = Vec::new();
        if self.local() {
            ways.extend(["token", "password"]);
        }
        if self.oidc.is_some() {
            ways.push("oidc");
        }
        ways
    }

    async fn client(&self, on: &On, id: &str) -> Result<Option<Client>, CoreError> {
        if let Some((at, client)) = lock(&on.clients).get(id)
            && at.elapsed() < CLIENT_CACHE
        {
            return Ok(client.clone());
        }
        let client = store::client(&*self.db, id)
            .await
            .map_err(|e| internal("cannot read the client", e))?;
        let mut cache = lock(&on.clients);
        if cache.len() >= 256 {
            cache.retain(|_, (at, _)| at.elapsed() < CLIENT_CACHE);
        }
        cache.insert(id.to_owned(), (Instant::now(), client.clone()));
        Ok(client)
    }

    /// Who the request is: from its `Authorization: Bearer` header, or, when it
    /// has none, from its session cookie. Every way that fails is 401, and none
    /// leads to another. A request with no `Authorization` header is a browser:
    /// it gets `setup_needed` while no password is set. `touch` says that this
    /// use keeps the session alive.
    pub async fn authenticate(
        &self,
        headers: &HeaderMap,
        touch: bool,
    ) -> Result<Identity, CoreError> {
        let Some(on) = &self.on else {
            return Ok(Identity {
                caller: Caller::Local,
                session: None,
            });
        };
        let refused = || CoreError::new(ErrorCode::Unauthenticated, "no valid credential");
        let Some(header) = headers.get(header::AUTHORIZATION) else {
            if let Some(cookie) = browser::cookie(headers, browser::cookie_name(on.insecure))
                && let Some(session) = self.session(on, &cookie, touch).await?
                // A session of a way that is off since it began is not one.
                && self.way_is_on(&session.via, on)
            {
                return Ok(Identity {
                    caller: Caller::Client {
                        via: session.via,
                        actor: session.actor,
                    },
                    session: Some(Live {
                        cookie,
                        csrf: session.csrf,
                    }),
                });
            }
            let password = store::password_hash(&*self.db)
                .await
                .map_err(|e| internal("cannot read the password", e))?;
            return Err(if password.is_none() && on.local {
                CoreError::new(
                    ErrorCode::SetupNeeded,
                    "no password is set: use the setup code",
                )
            } else {
                refused()
            });
        };
        let token = header
            .to_str()
            .ok()
            .and_then(|v| {
                let (scheme, token) = v.split_once(' ')?;
                scheme
                    .eq_ignore_ascii_case("bearer")
                    .then_some(token.trim())
            })
            .ok_or_else(refused)?;
        // The checker is chosen by who the token says issued it, and each one
        // takes its own algorithm only: zuisd's tokens are HS256 with its key,
        // the provider's are RS256 or ES256 with its keys. No other pair passes.
        let issuer = oidc::keys::claimed_issuer(token).ok_or_else(refused)?;
        if let Some(oidc) = &self.oidc
            && issuer == oidc.idp.settings.issuer
        {
            let actor = self.oidc_bearer(token).await.ok_or_else(refused)?;
            return Ok(Identity {
                caller: Caller::Client {
                    via: oidc::VIA_CLIENT_OIDC.into(),
                    actor: Some(actor),
                },
                session: None,
            });
        }
        if issuer != jwt::ISSUER || !on.local {
            return Err(refused());
        }
        let claims = jwt::verify(&on.key, token, unix_now()).ok_or_else(refused)?;
        let client = self.client(on, &claims.sub).await?.ok_or_else(refused)?;
        // Disabling and rotating take effect at the next request: a token of an
        // older generation, or of a client that is off, ends here.
        if client.disabled || claims.generation != client.generation {
            return Err(refused());
        }
        Ok(Identity {
            caller: Caller::Client {
                via: VIA_LOCAL.into(),
                actor: Some(client.name),
            },
            session: None,
        })
    }

    /// The client credentials grant: a token for `id` if `secret` is its
    /// secret. `now` is the clock of the attempts limit.
    pub async fn token(&self, id: &str, secret: &str, now: Instant) -> Result<Token, TokenRefusal> {
        let Some(on) = &self.on else {
            return Err(TokenRefusal::InvalidClient);
        };
        lock(&on.attempts)
            .take(id, now)
            .map_err(TokenRefusal::TooMany)?;
        let found = store::client_with_secret(&*self.db, id, secret)
            .await
            .map_err(|e| TokenRefusal::Failed(internal("cannot read the client", e)))?;
        let Some(client) = found else {
            // Only a name that is a client keeps its wait out of the reach of
            // names made up (@ref SERVER-8).
            let exists = store::client(&*self.db, id).await.ok().flatten().is_some();
            lock(&on.attempts).failed(id, exists, now);
            return Err(TokenRefusal::InvalidClient);
        };
        lock(&on.attempts).succeeded(id);
        if client.disabled {
            return Err(TokenRefusal::InvalidClient);
        }
        let jti = crypto::random_text(16)
            .map_err(|e| TokenRefusal::Failed(internal("no random bytes", e)))?;
        let claims = jwt::Claims::new(&client.name, client.generation, unix_now(), jti);
        Ok(Token {
            value: jwt::sign(&on.key, &claims),
            expires_in: jwt::LIFETIME,
        })
    }

    /// Adds a row to the audit log. A row that cannot be written is said on
    /// standard error: the request has been answered by then.
    pub async fn audit(&self, entry: &store::Audit) {
        if let Err(e) = store::audit_append(&*self.db, entry).await {
            eprintln!("zuisd: cannot write the audit log: {e}");
        }
    }
}

/// What start-up made of the keys and the client `local`.
pub struct Local {
    pub key: Vec<u8>,
    /// Lines to tell the user.
    pub notes: Vec<String>,
}

/// Makes the signing key and the client `local` if they are missing, and writes
/// the client file (@ref SERVER-5). A new `local` gets a secret and the file. When
/// the file is gone and `local` exists, `local` is rotated, since its secret
/// was only ever in that file.
pub async fn start_local(db: &SqliteDb, state: &Path) -> Result<Local, RegistryError> {
    let failed = |reason: String| RegistryError::Invalid {
        path: state.to_owned(),
        reason,
    };
    let key = files::signing_key(state).map_err(|e| failed(e.to_string()))?;
    let secret = || crypto::random_text(32).map_err(|e| failed(format!("no random bytes: {e}")));
    let now = unix_now();
    let mut notes = Vec::new();
    let exists = store::client(db, LOCAL_CLIENT)
        .await
        .map_err(|e| failed(e.to_string()))?
        .is_some();
    let file = files::client_file_exists(state).map_err(|e| failed(e.to_string()))?;
    let new_secret = match (exists, file) {
        (false, _) => {
            let secret = secret()?;
            store::add_client(db, LOCAL_CLIENT, &secret, now)
                .await
                .map_err(|e| failed(e.to_string()))?;
            Some(secret)
        }
        (true, false) => {
            let secret = secret()?;
            store::rotate_client(db, LOCAL_CLIENT, &secret)
                .await
                .map_err(|e| failed(e.to_string()))?;
            notes.push("the client file was gone: the client local has a new secret".into());
            Some(secret)
        }
        (true, true) => None,
    };
    if let Some(secret) = new_secret {
        let said = files::write_client_file(state, LOCAL_CLIENT, &secret)
            .map_err(|e| failed(e.to_string()))?;
        notes.extend(said);
    }
    Ok(Local { key, notes })
}
