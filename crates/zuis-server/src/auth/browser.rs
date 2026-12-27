//! The password, the setup code and the sessions of browsers (@ref SERVER-5, @ref SERVER-8).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, header};
use zuis_core::{CoreError, ErrorCode};
use zuis_store::auth as store;

use super::setup::Refusal;
use super::{Auth, CLIENT_CACHE, On, crypto, internal, lock, password, unix_now};

/// A session ends this long after its last use, and this long after it began.
pub const IDLE: i64 = 12 * 60 * 60;
pub const ABSOLUTE: i64 = 7 * 24 * 60 * 60;
/// A session's last use is written at most this often.
const TOUCH_EVERY: i64 = 60;
use super::limit::PASSWORD as PASSWORD_TRIES;
/// At most this many password tries wait for the one that is being checked;
/// the others are refused at once.
const MAX_QUEUED: usize = 4;
/// `via` of a browser that signed in by password.
pub const VIA_PASSWORD: &str = "web-password";
/// `via` of the audit row of a setup.
pub const VIA_SETUP: &str = "setup";

pub fn cookie_name(insecure: bool) -> &'static str {
    if insecure {
        "zuis_session"
    } else {
        "__Host-zuis_session"
    }
}

/// The value of the cookie `name`, from the first `Cookie` header that has it.
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.to_owned())
        .filter(|v| !v.is_empty())
}

/// A session that was made, with the cookie to give the browser.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub cookie: String,
    pub csrf: String,
}

/// Why a password was not accepted.
#[derive(Debug)]
pub enum TryRefusal {
    /// No password is set.
    SetupNeeded,
    Wrong,
    /// 429, after this long.
    TooMany(Duration),
    Failed(CoreError),
}

/// Takes the place in the queue back when the try ends or is dropped.
struct Leave<'a>(&'a AtomicUsize);

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn failed(what: &str, error: impl std::fmt::Display) -> TryRefusal {
    TryRefusal::Failed(internal(what, error))
}

impl Auth {
    /// Whether the way that made a session is still on.
    pub(super) fn way_is_on(&self, via: &str, on: &On) -> bool {
        match via {
            VIA_PASSWORD => on.local,
            super::oidc::VIA_OIDC => self.oidc.is_some(),
            _ => true,
        }
    }

    fn turned_on(&self) -> Result<&On, CoreError> {
        self.on
            .as_ref()
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidRequest, "auth is off"))
    }

    /// The name of the session cookie, which depends on the opt-in for http.
    pub fn session_cookie(&self) -> &'static str {
        cookie_name(self.on.as_ref().is_some_and(|o| o.insecure))
    }

    pub fn insecure_http(&self) -> bool {
        self.on.as_ref().is_some_and(|o| o.insecure)
    }

    /// The session behind `cookie`, if it is there and has not ended. One that
    /// has ended is removed. `touch` writes its last use, at most once a minute.
    pub(super) async fn session(
        &self,
        on: &On,
        cookie: &str,
        touch: bool,
    ) -> Result<Option<store::Session>, CoreError> {
        let key = store::sha256_hex(cookie);
        let cached = lock(&on.sessions)
            .get(&key)
            .and_then(|(at, s)| (at.elapsed() < CLIENT_CACHE).then(|| s.clone()));
        let found = match cached {
            Some(found) => found,
            None => {
                let now = unix_now();
                let found = store::session(&*self.db, cookie)
                    .await
                    .map_err(|e| internal("cannot read the session", e))?;
                let found = match found {
                    Some(s) if now - s.created_at >= ABSOLUTE || now - s.last_used_at >= IDLE => {
                        store::end_session(&*self.db, cookie)
                            .await
                            .map_err(|e| internal("cannot end the session", e))?;
                        None
                    }
                    other => other,
                };
                let mut cache = lock(&on.sessions);
                if cache.len() >= 256 {
                    cache.retain(|_, (at, _)| at.elapsed() < CLIENT_CACHE);
                }
                cache.insert(key, (Instant::now(), found.clone()));
                found
            }
        };
        if let Some(session) = &found
            && touch
            && unix_now() - session.last_used_at >= TOUCH_EVERY
        {
            store::touch_session(&*self.db, cookie, unix_now())
                .await
                .map_err(|e| internal("cannot touch the session", e))?;
            // The next read comes from the database, with its new time.
            lock(&on.sessions).remove(&store::sha256_hex(cookie));
        }
        Ok(found)
    }

    fn forget_sessions(&self) {
        if let Some(on) = &self.on {
            lock(&on.sessions).clear();
        }
    }

    /// Ends the sessions that are past their time. Run at start and at each login.
    pub async fn sweep_sessions(&self) {
        let now = unix_now();
        if let Err(e) = store::end_old_sessions(&*self.db, now - ABSOLUTE, now - IDLE).await {
            eprintln!("zuisd: cannot end old sessions: {e}");
        }
    }

    async fn new_session(&self, via: &str) -> Result<NewSession, CoreError> {
        self.new_session_for(via, None).await
    }

    /// A session of this way, for this actor.
    pub(super) async fn new_session_for(
        &self,
        via: &str,
        actor: Option<&str>,
    ) -> Result<NewSession, CoreError> {
        let random = |what| crypto::random_text(32).map_err(|e| internal(what, e));
        let cookie = random("no random bytes")?;
        let csrf = random("no random bytes")?;
        store::add_session(&*self.db, &cookie, &csrf, via, actor, unix_now())
            .await
            .map_err(|e| internal("cannot make the session", e))?;
        Ok(NewSession { cookie, csrf })
    }

    pub async fn password_is_set(&self) -> Result<bool, CoreError> {
        store::password_hash(&*self.db)
            .await
            .map(|h| h.is_some())
            .map_err(|e| internal("cannot read the password", e))
    }

    /// At start: while no password is set, a setup code to print.
    pub async fn start_setup(&self, now: Instant) -> Result<Option<String>, CoreError> {
        let Some(on) = &self.on else {
            return Ok(None);
        };
        self.sweep_sessions().await;
        if !on.local || self.password_is_set().await? {
            return Ok(None);
        }
        lock(&on.setup)
            .issue(now)
            .map(Some)
            .map_err(|e| internal("no random bytes", e))
    }

    /// A new code, for `POST /v1/auth/setup-code`. It replaces any other.
    pub fn new_setup_code(&self, now: Instant) -> Result<String, CoreError> {
        let on = self.turned_on()?;
        lock(&on.setup)
            .issue(now)
            .map_err(|e| internal("no random bytes", e))
    }

    async fn verify(&self, password: &str) -> Result<Option<bool>, TryRefusal> {
        let stored = store::password_hash(&*self.db)
            .await
            .map_err(|e| failed("cannot read the password", e))?;
        let Some(stored) = stored else {
            return Ok(None);
        };
        let typed = password.to_owned();
        tokio::task::spawn_blocking(move || password::verify(&stored, &typed))
            .await
            .map(Some)
            .map_err(|e| failed("the password check failed", e))
    }

    /// Takes a try of the password, then checks it.
    async fn tried(&self, password: &str, now: Instant) -> Result<(), TryRefusal> {
        let on = self.turned_on().map_err(TryRefusal::Failed)?;
        // One check at a time, from the try to its outcome: tries that came
        // together would all pass before the first one failed. `now` was taken
        // before the queue, so a try that waited for a failure is not later
        // than the wait that failure started.
        let queued = on.password_queue.fetch_add(1, Ordering::SeqCst);
        let _leave = Leave(&on.password_queue);
        if queued >= MAX_QUEUED {
            let wait = lock(&on.attempts).wait_left(PASSWORD_TRIES, now);
            return Err(TryRefusal::TooMany(wait.unwrap_or(Duration::from_secs(1))));
        }
        let _one = on.password_check.lock().await;
        lock(&on.attempts)
            .take(PASSWORD_TRIES, now)
            .map_err(TryRefusal::TooMany)?;
        match self.verify(password).await? {
            None => Err(TryRefusal::SetupNeeded),
            Some(true) => {
                lock(&on.attempts).succeeded(PASSWORD_TRIES);
                Ok(())
            }
            Some(false) => {
                lock(&on.attempts).failed(PASSWORD_TRIES, true, now);
                Err(TryRefusal::Wrong)
            }
        }
    }

    /// `POST /v1/auth/login`: a new session if `password` is the password.
    pub async fn login(&self, password: &str, now: Instant) -> Result<NewSession, TryRefusal> {
        self.tried(password, now).await?;
        self.sweep_sessions().await;
        self.new_session(VIA_PASSWORD)
            .await
            .map_err(TryRefusal::Failed)
    }

    /// `POST /v1/auth/setup`: sets the password with the setup code and signs
    /// the browser in. Every other session ends, since the password they were
    /// made with is gone.
    pub async fn setup(
        &self,
        code: &str,
        new_password: &str,
        now: Instant,
    ) -> Result<NewSession, CoreError> {
        let on = self.turned_on()?;
        // The password is looked at first, so that a wrong one costs no try of the code.
        password::check(new_password).map_err(|m| CoreError::new(ErrorCode::InvalidRequest, m))?;
        let is_set = self.password_is_set().await?;
        let taken = lock(&on.setup).take(code, now, is_set);
        match taken {
            Ok(()) => {}
            Err(Refusal::None) => {
                return Err(if is_set {
                    CoreError::new(ErrorCode::SetupDone, "the password is set already")
                } else {
                    CoreError::new(ErrorCode::SetupCodeInvalid, "there is no setup code")
                });
            }
            Err(Refusal::Wrong) => {
                return Err(CoreError::new(
                    ErrorCode::SetupCodeInvalid,
                    "this is not the setup code",
                ));
            }
            Err(Refusal::Ended(fresh)) => {
                eprintln!("zuisd: the setup code ended; the new one is {fresh}");
                return Err(CoreError::new(
                    ErrorCode::SetupCodeInvalid,
                    "the setup code ended: zuisd printed a new one",
                ));
            }
        }
        let typed = new_password.to_owned();
        let hash = tokio::task::spawn_blocking(move || password::hash(&typed))
            .await
            .map_err(|e| internal("the password hash failed", e))?
            .map_err(|e| internal("cannot hash the password", e))?;
        store::set_password(&*self.db, &hash, unix_now())
            .await
            .map_err(|e| internal("cannot set the password", e))?;
        store::end_sessions_except(&*self.db, None)
            .await
            .map_err(|e| internal("cannot end the sessions", e))?;
        self.forget_sessions();
        self.new_session(VIA_PASSWORD).await
    }

    /// `POST /v1/auth/password`: a new password, if `current` is the one there
    /// is. Every session ends but `keep`, the one that made the change.
    pub async fn change_password(
        &self,
        current: &str,
        new_password: &str,
        keep: Option<&str>,
        now: Instant,
    ) -> Result<(), TryRefusal> {
        password::check(new_password)
            .map_err(|m| TryRefusal::Failed(CoreError::new(ErrorCode::InvalidRequest, m)))?;
        self.tried(current, now).await?;
        let typed = new_password.to_owned();
        let hash = tokio::task::spawn_blocking(move || password::hash(&typed))
            .await
            .map_err(|e| failed("the password hash failed", e))?
            .map_err(|e| failed("cannot hash the password", e))?;
        store::set_password(&*self.db, &hash, unix_now())
            .await
            .map_err(|e| failed("cannot set the password", e))?;
        store::end_sessions_except(&*self.db, keep)
            .await
            .map_err(|e| failed("cannot end the sessions", e))?;
        self.forget_sessions();
        Ok(())
    }

    /// `POST /v1/auth/password` from a signed-in browser while no password is
    /// set: the first password, without a setup code. The code, if one is in
    /// play, ends. Every session but `keep`, the one that made it, ends.
    pub async fn set_first_password(
        &self,
        new_password: &str,
        keep: &str,
    ) -> Result<(), TryRefusal> {
        let on = self.turned_on().map_err(TryRefusal::Failed)?;
        password::check(new_password)
            .map_err(|m| TryRefusal::Failed(CoreError::new(ErrorCode::InvalidRequest, m)))?;
        if self.password_is_set().await.map_err(TryRefusal::Failed)? {
            return Err(TryRefusal::Wrong);
        }
        let typed = new_password.to_owned();
        let hash = tokio::task::spawn_blocking(move || password::hash(&typed))
            .await
            .map_err(|e| failed("the password hash failed", e))?
            .map_err(|e| failed("cannot hash the password", e))?;
        // One statement checks and writes: of two browsers that both saw no
        // password, only one sets it, and the other does not end its sessions.
        let set = store::set_first_password(&*self.db, &hash, unix_now())
            .await
            .map_err(|e| failed("cannot set the password", e))?;
        if !set {
            return Err(TryRefusal::Wrong);
        }
        lock(&on.setup).drop_code();
        store::end_sessions_except(&*self.db, Some(keep))
            .await
            .map_err(|e| failed("cannot end the sessions", e))?;
        self.forget_sessions();
        Ok(())
    }

    /// `POST /v1/auth/logout`.
    pub async fn end_session(&self, cookie: &str) -> Result<(), CoreError> {
        store::end_session(&*self.db, cookie)
            .await
            .map_err(|e| internal("cannot end the session", e))?;
        self.forget_sessions();
        Ok(())
    }

    /// `POST /v1/auth/sign-out-all`.
    pub async fn end_all_sessions(&self) -> Result<(), CoreError> {
        store::end_sessions_except(&*self.db, None)
            .await
            .map_err(|e| internal("cannot end the sessions", e))?;
        self.forget_sessions();
        Ok(())
    }

    /// `GET /v1/auth/log`: the newest rows first.
    pub async fn log(&self, limit: u32) -> Result<Vec<store::Audit>, CoreError> {
        store::audit_newest(&*self.db, limit)
            .await
            .map_err(|e| internal("cannot read the audit log", e))
    }
}
