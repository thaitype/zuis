---
title: Authentication
status: draft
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

All the ways that are turned on are accepted side by side. zuisd never swaps one for another,
also when the IdP is down. A request that matches none gets 401 `unauthenticated`. Which routes
need no credential is in `SERVER-1`.

The `Caller` of a command carries the way (`via`) and an `actor`: the client's name, or the IdP's
`sub`. The actor is written to the audit log and decides nothing.

## The local ways

The password and zuisd's own tokens are on unless `ZUIS_AUTH_LOCAL=false`, which is allowed only
with OIDC on.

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
`Authorization` header.

`POST /v1/auth/login` takes the password and starts a session; a wrong one is 401
`unauthenticated`. `POST /v1/auth/password` takes `current` and `new`, and needs the current
password even from a caller with a token. It ends every session but the one that made it; a token
has none, so it ends them all.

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
document and its JWKS. A token with an unknown `kid` makes zuisd fetch the JWKS again, at most
once a minute. A check that fails for any reason refuses the request; there is no fallback to
older keys.

**Login.** zuisd does the login itself, and the browser never holds a token.

- `GET /v1/auth/oidc/start?return=<path>` begins an authorization code login with PKCE `S256`,
  `state`, `nonce` and the `audience` parameter. The `redirect_uri` is `ZUIS_PUBLIC_URL` with
  `/v1/auth/oidc/callback`. The login is kept in memory for 10 minutes and bound to the browser by a `__Host-zuis_oidc`
  cookie that holds a hash of `state`.
- `GET /v1/auth/oidc/callback` checks that `state` matches the login and the cookie and is used
  once, exchanges the code with the verifier and the client secret, and checks the ID token: the
  signature, `iss` exactly, `aud` holding the client id, `azp` if present, `nonce`, and `exp` and
  `iat` with 60 seconds of leeway. The access token of the same exchange must hold
  `ZUIS_AUTH_OIDC_AUDIENCE` in `aud`. Then zuisd makes a session and redirects to the return
  path, which must be a local path.
- zuisd keeps no list of people. Any account for which the IdP issues a token with zuis's
  audience gets in. zuisd keeps no IdP token after the login.

**The IdP's tokens.** A bearer JWT from the issuer is accepted when its signature checks against
the JWKS, `iss` is exact, `aud` holds `ZUIS_AUTH_OIDC_AUDIENCE`, `exp` has not passed, and `typ`,
if the IdP sets it, is `at+jwt`. An opaque token is refused. Disabling a client at the IdP takes
effect when its tokens end.

**The JWKS file.** After each fetch, zuisd writes the issuer, the discovery document, the JWKS and
the time to the JWKS file (`SERVER-3`), by a temporary file and a rename. At start it reads the
file only if its issuer is `ZUIS_AUTH_OIDC_ISSUER`, and replaces a file for another issuer. The
file holds public keys only and makes no token pass a check it would fail.

**The IdP down.** zuisd starts when the IdP does not answer, warns, and keeps trying in the
background. Meanwhile the local ways work, IdP tokens are checked with the keys from the JWKS
file, and an OIDC login gets 503 `idp_unavailable`.

## Sessions

The cookie is `__Host-zuis_session`: `HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`, with
`Max-Age` set to the absolute lifetime. Its value is 32 random bytes, and zuisd stores only their
sha256. With `ZUIS_AUTH_ALLOW_INSECURE_HTTP=true` the cookie is `zuis_session` without `Secure`.

A session ends 12 hours after its last use, and 7 days after it began. Sessions are in `zuis.db`
and outlive a restart. Every login makes a new session. `POST /v1/auth/logout` ends one,
`POST /v1/auth/sign-out-all` ends all, and a password change ends all but the one that made it.

A session is the row in `web_sessions`: `via` is `web-password` and there is no actor, since
the password has no user name. A request that has an `Authorization` header is judged by it alone,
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
from 1 second doubling to 60 seconds, and there are at most 30 tries a minute in all. The
password counts as one name for this: a try of `POST /v1/auth/login` or `/v1/auth/password` is a
try, whoever sends it, and the answer in the wait is 429 with `Retry-After`. Answers in
that time are 429 `too_many_attempts`. Addresses are not used: behind a proxy they are all the
proxy's.

## Audit

Every `POST`, `PUT` and `DELETE` that reaches a handler adds a row to `audit_log`, also when it
fails, and so do failed logins and token requests. A row has the time, `via` (`web-password`,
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
