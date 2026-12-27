---
title: Authentication
status: active
follows: [PRN-11]
---

For each request zuisd asks one question: is the caller authenticated, and by which way.
Handlers check nothing else, and every authenticated caller has the same rights (`PRN-11`).

OIDC is in `SERVER-7`, and sessions and the limits on tries in `SERVER-8`.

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
`Authorization` header. `setup_needed` only says that no password is set, not that the browser
cannot come in: with OIDC on, the web UI offers the provider first, and setting a password second.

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
local ways are off).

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
