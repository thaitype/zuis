---
title: Authentication
status: active
follows: [PRN-11]
---

For each request zuisd asks one question: is the caller authenticated, and by which way.
Handlers check nothing else, and every authenticated caller has the same rights (`PRN-11`).

## Callers

| Caller | Comes in with | Checked against |
| --- | --- | --- |
| A browser, password | a session cookie after `POST /v1/auth/login` | `web_sessions` |
| A browser, OIDC | a session cookie after the OIDC login | `web_sessions` |
| A program, zuisd's token | `Authorization: Bearer`, from `POST /v1/auth/token` | zuisd's signature and `machine_clients` |
| A program, the IdP's token | `Authorization: Bearer`, from the IdP's `client_credentials` grant | the IdP's keys, `iss`, `aud`, `exp` |

All the ways that are turned on are accepted side by side. A bearer token is handed to one checker,
chosen by the `iss` it says and by nothing else: `iss` `zuisd` goes to the check of zuisd's own
tokens, which takes HS256 with zuisd's key only and only while the local ways are on; `iss`
exactly the issuer goes to the check of the IdP's tokens, which takes RS256 and ES256 with the
keys of its JWKS only; any other `iss` is refused. A token whose algorithm is not its checker's
(HS256 with the IdP's `iss`, RS256 or ES256 with `iss` `zuisd`, `none`, any other algorithm) is
refused, and so is a key of one kind used for the other. zuisd never swaps one for another,
also when the IdP is down. A request that matches none gets 401 `unauthenticated`. Which routes
need no credential is in `SERVER-1`.

The `Caller` of a command carries the way (`via`) and an `actor`: the client's name, or the IdP's
`sub`. The actor is written to the audit log and decides nothing.

## The local ways

The password and zuisd's own tokens are on unless `ZUIS_AUTH_LOCAL=false`, which is allowed only
with OIDC on. With it, the routes `POST /v1/auth/token`, `login`, `setup`, `setup-code` and
`password` are not there (404 `not_found`, also for a caller with a credential), no setup code is
printed and no password is read, a token of zuisd and a session that began with the password are
refused, and a browser without a credential gets plain 401 `unauthenticated`, never `setup_needed`.
The password, the clients and the signing key stay in `zuis.db` untouched, so that turning the
local ways on again brings them back. `GET /v1/auth/status` then has no `token_url` and its `ways`
is `["oidc"]`.

**The instance password.** There is one, stored as an argon2id hash. It is at least 12 characters
and at most 1024 bytes. While none is set, zuisd prints a setup code to standard error at start:
8 characters of Crockford base32, kept in memory as a hash. A code works once, ends after 30
minutes or a restart, and is void after 5 wrong tries, when a new one is printed.
`POST /v1/auth/setup` takes a code and a password, sets the password and signs the browser in.
Only one code is live at a time, and a wrong password costs no try of the code. The code is
accepted in any case, and without dashes or spaces, with `O` read as 0 and `I` and `L` as 1.
A wrong code is 400 `setup_code_invalid`. When a code ends, by its 30 minutes or by 5 wrong tries,
and no password is set, zuisd makes a new one and prints it; with a password set it makes none, and
a setup with no code in play is 409 `setup_done`.

A new code from `POST /v1/auth/setup-code`, which needs a credential and answers 200 with the code,
sets a new password the same way. A successful setup ends every session that was made before it.
Until a password is set, a browser gets 401 `setup_needed`; a browser is a request with no
`Authorization` header. The web UI then shows the page that sets the password. With OIDC on, that
page shows "Sign in with SSO" first (the same link as the login page) and only a small "Set a
password instead" link, which reveals the setup form: `setup_needed` only says that no password is
set, not that the browser cannot come in, and with a provider the provider is the way in. Without
OIDC the page is the setup form alone.

`POST /v1/auth/login` takes the password and starts a session; a wrong one is 401
`unauthenticated`. `POST /v1/auth/password` takes `current` and `new`. While a password is set it
needs `current`, even from a caller with a token (a missing one is 400, a wrong one too). It ends
every session but the one that made it; a token has none, so it ends them all.

While **no password is set**, a signed-in browser (a session, `web-password` cannot exist then, so
`web-oidc`, with its CSRF value and own `Origin` as for any write) may set the first password with
`new` alone: no `current` and no setup code. Any setup code in play ends, and every other session
ends. A bearer token may not: it gets 400 and must use a setup code. The write is audited like
any other (`POST /v1/auth/password`, with the session's `via` and actor). `GET /v1/auth/session`
tells such a session whether a password is set (`password_set`; `null` for a token, and while the
local ways are off), which is what the web UI's Settings page reads to show "Set a password" (no
current-password field) or "Change the password".

**Machine clients.** A client has a name, a secret and a `generation`. The name is its id: the user chooses it, it is
unique, and it is 1 to 32 characters of `[a-z][a-z0-9-]*`. zuisd stores the
sha256 of the secret and shows the secret once, when it is made or rotated. Rotating adds 1 to
`generation`. A client is disabled, never deleted. The client `local` can be disabled only while
another client is enabled or OIDC is on.
Clients are made, listed, disabled, enabled and rotated by name through `/v1/auth/clients`
(`SERVER-1`); a name that is taken is `client_exists`, one that is not known `client_not_found`, and
disabling `local` when it is the only way in is `client_in_use`. Disabling and rotating take
effect at once. Rotating `local` writes the client file again, by the same rules as at start;
disabling it leaves the file.

At its first start zuisd makes the client `local` and writes its name and secret to the client
file (`SERVER-3`) as two lines, `client_id=local` and `client_secret=<secret>`. When the file is
gone and `local` exists, zuisd rotates `local` at start and writes the file again. It writes the
file by a temporary file made with `O_EXCL` and mode 0600, then a rename, and refuses a file or
folder that is a link, and a folder that another user owns. A folder of the user's own that others
can open is closed to mode 0700, and zuisd says so at start.

**The token endpoint.** `POST /v1/auth/token` is the OAuth 2.0 client credentials grant:
`grant_type=client_credentials`, form-encoded, with the client name (`client_id`) and secret in HTTP Basic auth
or in the form. The answer is `{"access_token", "token_type": "Bearer", "expires_in": 900}`. Bad
credentials or a disabled client get 401 `invalid_client`.

**zuisd's tokens.** A token is a JWT signed with HS256 by the signing key (`SERVER-3`), with the
header `typ` set to `at+jwt`. Its claims are `iss` = `zuisd`, `aud` = `zuis`, `sub` = the client's
name, `gen` = the client's generation, `iat`, `exp` (15 minutes later) and `jti`. On every request
zuisd checks the signature, the header, `iss`, `aud` and `exp`, then reads the client, cached
for at most one second. A disabled client, or a `gen` other than the client's, is refused, so
disabling and rotating take effect at the next request.

## OIDC

OIDC is on when `ZUIS_AUTH_OIDC_ISSUER` is set (`SERVER-3`). zuisd reads the issuer's discovery
document (`<issuer>/.well-known/openid-configuration`, whose `issuer` must be the configured one to
the letter) and its JWKS. Every address in the discovery document must be `https`, or `http` on a
loopback address. Only RS256 keys (RSA of 2048 bits or more) and ES256 keys (P-256) are used; a key
for encryption or for another algorithm is left out. A token with an unknown `kid` makes zuisd fetch
the JWKS again, at most once a minute. The keys of a fetch replace the old ones. A check that fails
for any reason refuses the request; there is no fallback to older keys. Each request to the IdP is
given 5 seconds, is never redirected, and its answer is at most 1 MiB. `GET /v1/auth/status` gives
`oidc` with the IdP's `token_endpoint` as `token_url` and zuis's audience, and `ways` has `oidc`;
`oidc` is `null` while the discovery document is not known, from a fetch or from the JWKS file.

**Login.** zuisd does the login itself, and the browser never holds a token.

- `GET /v1/auth/oidc/start?return=<path>` begins an authorization code login with PKCE `S256`,
  `state`, `nonce`, the scope `openid` and the `audience` parameter, and answers 302 to the IdP's
  authorization endpoint. The `redirect_uri` is `ZUIS_PUBLIC_URL` with
  `/v1/auth/oidc/callback`. The login is kept in memory for 10 minutes, at most 64 at a time (the
  oldest is dropped), and bound to the browser by a `__Host-zuis_oidc` cookie that holds a hash of
  `state` (`HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`, `Max-Age=600`; `zuis_oidc` without
  `Secure` with the insecure opt-in). The return path is kept with the login: it is used only if it
  is a path of this site, which starts with one `/` and holds only visible ASCII characters and no
  `\`; anything else, a missing one included, is `/`.
- `GET /v1/auth/oidc/callback` checks that `state` matches the login and the cookie and is used
  once, exchanges the code with the verifier and the client secret, and checks the ID token: the
  signature, `iss` exactly, `aud` holding the client id, `azp` if present, `nonce`, and `exp` and
  `iat` with 60 seconds of leeway. The client authenticates with its secret in HTTP Basic auth
  (`client_secret_basic`). The access token of the same exchange must be a JWT that passes the
  checks of an IdP bearer token (below), with `aud` holding `ZUIS_AUTH_OIDC_AUDIENCE`, and
  its `sub` must be the ID token's. Then zuisd makes a session with `via` `web-oidc` and the
  `sub` as actor, clears the login cookie and redirects (302) to the return path. A callback that
  fails (an unknown or used `state`, a cookie that is not this login's, an `error` from the IdP,
  a refused code, a token that does not check) is 502 `oidc_failed` as an ordinary error
  body, with none of the IdP's text in it; an IdP that does not answer is 503 `idp_unavailable`.
  The login is used up by the first callback, whatever its outcome.
- zuisd keeps no list of people. Any account for which the IdP issues a token with zuis's
  audience gets in. zuisd keeps no IdP token after the login.

**The IdP's tokens.** A bearer JWT from the issuer is accepted when its signature checks against
the JWKS, `iss` is exact, `aud` holds `ZUIS_AUTH_OIDC_AUDIENCE`, `exp` has not passed, `nbf` if
present is not more than 60 seconds ahead, `sub` is a text of 1 to 256 bytes, there is no `nonce`
claim (that is an ID token's), and `typ`, if the IdP sets it, is `at+jwt`,
`application/at+jwt` or `JWT`, in any case; any other `typ` is refused. `JWT` is let in because
Ory Hydra and Keycloak put it on their JWT access tokens, and it costs nothing: what keeps an ID
token from passing as an access token is the audience, since an ID token's `aud` is the client
(`ZUIS_AUTH_OIDC_CLIENT_ID`), and zuisd does not start when that is also
`ZUIS_AUTH_OIDC_AUDIENCE` (`SERVER-3`). An opaque token is refused. Its `via` is `client-oidc` and
its actor the `sub`. Disabling a client at the IdP takes
effect when its tokens end.

**The JWKS file.** After each fetch, zuisd writes the issuer, the discovery document, the JWKS and
the time to the JWKS file (`SERVER-3`), by a temporary file and a rename. At start it reads the
file only if its issuer is `ZUIS_AUTH_OIDC_ISSUER`, and replaces a file for another issuer. The
file holds public keys only and makes no token pass a check it would fail. A file that is a link,
is bigger than 1 MiB or does not parse is ignored.

**The IdP down.** zuisd tries the IdP once at start. When it does not answer, or sends a document
that does not do, zuisd starts all the same, warns, and keeps trying in the background: after 30
seconds, then twice as long each time up to 5 minutes. While it answers, zuisd fetches again every 5
minutes. Meanwhile the local ways work, IdP tokens are checked with the keys from the JWKS file, and
an OIDC login gets 503 `idp_unavailable`; so does a callback whose code exchange cannot reach the
IdP. `oidc` in the status keeps the token URL of the file.

## Sessions

The cookie is `__Host-zuis_session`: `HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`, with
`Max-Age` set to the absolute lifetime. Its value is 32 random bytes, and zuisd stores only their
sha256. With `ZUIS_AUTH_ALLOW_INSECURE_HTTP=true` the cookie is `zuis_session` without `Secure`.

A session ends 12 hours after its last use, and 7 days after it began. Sessions are in `zuis.db`
and outlive a restart. Every login makes a new session. `POST /v1/auth/logout` ends one,
`POST /v1/auth/sign-out-all` ends all, and a password change ends all but the one that made it.

A session is the row in `web_sessions`: `via` is `web-password` and there is no actor, since
the password has no user name, or `web-oidc` and the IdP's `sub` is the actor. A session of a way
that is off (the local ways with `ZUIS_AUTH_LOCAL=false`, or OIDC after it is turned off) is not
accepted, and ending a session of `web-oidc` does not end the IdP's own session. A request that has an `Authorization` header is judged by it alone,
also when it sends the cookie too. The last use of a session is written at most once a minute.

**CSRF.** `GET /v1/auth/session` gives the session's CSRF value. A `POST`, `PUT` or `DELETE`
made with the cookie needs it in `X-Zuis-CSRF`, and an `Origin` of zuisd's own (the host of the
request, or `ZUIS_PUBLIC_URL`); otherwise it gets 403 `csrf_failed`. A bearer request needs
neither. The setup and the login refuse an `Origin` that is not zuisd's own the same way.

**The WebSocket.** The events socket takes the session cookie, with an `Origin` of zuisd's own
that it must send, or a bearer token in `Authorization`, which needs no `Origin`. A token is never
taken from the URL. zuisd looks again at the credential of an open socket at each look, and closes
it when the session or token ends. A socket does not count as use of the session: the page reads
what changed over HTTP, which keeps the session alive.

**Attempts.** Each failed password or client secret makes the next try of the same wait longer,
from 1 second doubling to 60 seconds. This wait is always on. By default there is no other limit;
`[auth] tries_per_minute = N` in `config.toml` (`SERVER-3`) adds one: at most N tries a minute in
all, N a whole number of 1 or more. The password counts as one name for this: a try of
`POST /v1/auth/login` or `/v1/auth/password` is a try, whoever sends it, and the answer in the wait
is 429 with `Retry-After`. Answers in that time are 429 `too_many_attempts`. Addresses are not used:
behind a proxy they are all the proxy's.

Two rules keep the wait from being got around when there is no cap:

- *One check of the password at a time.* A try of the password holds a lock from the moment it is
  taken until its outcome is written (`failed` or `succeeded`), so tries that arrive together do not
  all pass before the first one fails. The time of a try is read before it queues; a try that waited
  for a failure is therefore not later than the wait that failure began, and is refused with 429
  without a check. At most 4 tries wait; a fifth is refused at once with 429. This also bounds the
  memory the checks use (about 19 MiB each), a burst being one check at a time.
- *Made-up names push out no other.* Client ids are chosen by the caller, so the failures are kept
  in three places: the password's own, the clients that exist, and names no client has. Each is
  bounded (4096 names; a name that has not failed for 10 minutes goes first, then the one that
  failed longest ago), and a name made up pushes out only another made-up name. A burst of ids
  that nobody has leaves the wait of the password and of every client as it was. Whether a client
  exists is looked up only when its secret was refused.

Client secrets are not checked one at a time: a secret is 256 random bits, so the number of guesses
that are possible in parallel is no danger; each is a hash compared in the database and costs
no memory worth bounding.

## Audit

Every `POST`, `PUT` and `DELETE` that reaches a handler adds a row to `audit_log`, also when it
fails, and so do failed logins and token requests, and so does the end of an OIDC login
(`GET /v1/auth/oidc/callback`). A row has the time, `via` (`web-password`,
`web-oidc`, `client-local`, `client-oidc`, `setup`, `none`), the actor, the action, the target, the
size of a message or keys, and the outcome. Message text and keys are never written: only the
action, the bot and the size. zuis
has no code that changes or removes a row. `GET /v1/auth/log` reads them, newest first, `limit`
rows (1 to 1000, 50 by default). A login has `via` `web-password` and a setup `setup`; both have
no actor, and a failed login is a row with outcome `failed:401`. The password, the code and the
CSRF value are never written.

## Auth off

With `ZUIS_AUTH=false` every route is open, as before auth, and no credential is read. zuisd
refuses this unless it listens on a loopback address, and warns at every start, naming the other
`ZUIS_AUTH_*` values it ignores. `GET /v1/auth/status` says that auth is off.
Writes are still audited, with `via` `none` and no actor.

## Secrets kept from bots

- The `ZUIS_AUTH_*` and `ZUIS_CLIENT_*` variables are not passed on to Herdr (`HERDR-3`).
- Every secret can come from a file (`*_SECRET_FILE`). A secret in a plain variable works, and
  zuisd warns at every start. A secret file that is a link or that others can read is refused.
- The client file and the signing key are outside every bot home (`SERVER-4`). No path of them
  goes into a bot's environment, its instruction file or its command line.
