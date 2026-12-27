---
title: HTTP routes, status codes, guards and limits
status: active
follows: [PRN-6, PRN-11]
---

| Route | Command | Success |
| --- | --- | --- |
| `GET /v1/health` | `{"status": "ok"}` while zuisd serves; nothing else, and no credential | 200 |
| `GET /v1/health/engines` | the version of zuisd, and asks each engine | 200 |
| `GET /v1/profiles` | list profiles | 200 |
| `POST /v1/profiles` | store a profile | 201 |
| `DELETE /v1/profiles/{name}` | remove a stored profile | 204 |
| `GET /v1/bots` | list, with `q`, `after`, `limit` | 200 |
| `POST /v1/bots` | create; `runtime` is optional, `local` by default (`CORE-11`) | 201 |
| `GET /v1/bots/{name}` | get | 200 |
| `DELETE /v1/bots/{name}` | remove, with `force`; 204, or 200 with `{detail, volume: {name, kept}}` when the runtime left something, such as a `docker` bot's volume (`CORE-6`) | 204 or 200 |
| `POST /v1/bots/{name}/start` | start; `continue`, `session` and `message` are optional | 200 |
| `POST /v1/bots/{name}/stop` | stop | 200 |
| `POST /v1/bots/{name}/messages` | send, with an optional `from_bot` (`SERVER-6`) | 200 |
| `POST /v1/bots/{name}/keys` | keys | 204 |
| `POST /v1/bots/{name}/interrupt` | end the turn under way (`CORE-5`) | 204 |
| `POST /v1/bots/{name}/resize` | resize, `{cols, rows}` | 204 |
| `GET /v1/bots/{name}/events` | a WebSocket that says what changed | 101 |
| `GET /v1/bots/{name}/screen` | peek, `lines` 1 to 1000, 80 by default | 200 |
| `GET /v1/bots/{name}/transcript` | read the conversation, with `limit`, `offset`, `since` | 200 |
| `GET /v1/bots/{name}/sessions` | list the conversations of the home | 200 |
| `GET /v1/runtimes` | the runtimes of the node, each with `name`, `sandboxed`, `run_as`, `available` and, when it is not, `reason` (`CORE-11`) | 200 |
| `GET /v1/logs` | read the send log (`SERVER-6`) | 200 |
| `GET /v1/teams` | read the teams | 200 |
| `PUT /v1/teams` | replace them | 200 |
| `GET /openapi.json` | the API document | 200 |
| `GET /v1/auth/status` | whether auth is on, which ways, the token URLs and audience | 200 |
| `POST /v1/auth/token` | the client credentials grant, form-encoded | 200 |
| `GET /v1/auth/clients` | list the machine clients, without secrets | 200 |
| `POST /v1/auth/clients` | make a client, `{name}`; the answer holds its secret once | 201 |
| `POST /v1/auth/clients/{name}/disable` | turn a client off | 200 |
| `POST /v1/auth/clients/{name}/enable` | turn a client on | 200 |
| `POST /v1/auth/clients/{name}/rotate` | give a client a new secret, shown once | 200 |
| `POST /v1/auth/setup` | set the password with a setup code, and sign in | 200 |
| `POST /v1/auth/login` | sign in with the password | 200 |
| `GET /v1/auth/oidc/start` | begin an OIDC login, `return` is a path of this site; 404 with OIDC off, 503 `idp_unavailable` | 302 |
| `GET /v1/auth/oidc/callback` | end an OIDC login; `oidc_failed` or `idp_unavailable` | 302 |
| `POST /v1/auth/logout` | end this session | 204 |
| `POST /v1/auth/sign-out-all` | end every session | 204 |
| `POST /v1/auth/password` | change the password, `{current, new}`; a signed-in browser may leave `current` out while none is set | 204 |
| `POST /v1/auth/setup-code` | a new setup code, `{code}` | 200 |
| `GET /v1/auth/session` | who this is, the CSRF value of a session, and whether a password is set | 200 |
| `GET /v1/auth/log` | the audit log, newest first, `limit` 1 to 1000 | 200 |

| Status | Codes |
| --- | --- |
| 400 | `invalid_request`, `invalid_key`, `setup_code_invalid` |
| 401 | `unauthenticated`, `setup_needed`, `invalid_client` |
| 403 | `forbidden_host`, `forbidden_origin`, `csrf_failed` |
| 404 | `bot_not_found`, `profile_not_found`, `client_not_found`, `not_found` |
| 405 | `method_not_allowed` |
| 409 | `setup_done`, `home_not_allowed`, `client_exists`, `client_in_use`, `bot_exists`, `profile_exists`, `profile_read_only`, `profile_in_use`, `home_not_empty`, `bot_running`, `bot_not_started`, `stale_epoch`, `stale_rev`, `logs_reset`, `key_not_allowed`, `bot_missing`, `bot_ambiguous`, `bot_not_running`, `bot_blocked`, `bot_not_ready`, `bot_working`, `no_session`, `session_not_found`, `runtime_gone` |
| 413 | `message_too_large` |
| 415 | `unsupported_media_type` |
| 422 | `profile_unknown`, `profile_unknown_kind`, `profile_not_for_runtime`, `runtime_unknown`, `unsupported`, `transcript_unreadable` |
| 429 | `bot_busy`, `too_many_attempts` |
| 500 | `internal` |
| 502 | `engine_failed`, `start_failed`, `continue_failed`, `oidc_failed` |
| 503 | `engine_unavailable`, `idp_unavailable`, `runtime_unavailable` |
| 504 | `start_timeout` |

Every error uses the same body, also for a bad query, a bad body or an unknown route.

With `ZUIS_AUTH=false`, the `Host` header must name the served port and be `localhost` or a
loopback address, which stops DNS rebinding. With auth on, every `Host` is accepted and the
credential decides. There is no list of allowed hosts. Every `POST` needs
`content-type: application/json`, with or without a body, except `POST /v1/auth/token`, which
takes `application/x-www-form-urlencoded` as OAuth clients send it. No CORS headers are sent.

These checks come first. Then every route needs a credential (`SERVER-5`), except the web UI's
files, `GET /openapi.json`, `GET /v1/health`, `GET /v1/auth/status`, `POST /v1/auth/token`, `POST /v1/auth/setup`,
`POST /v1/auth/login` and the two OIDC routes. Without one the answer is 401 `unauthenticated`,
or `setup_needed` to a browser while no password is set. A write made with the session cookie
also needs `X-Zuis-CSRF`. With `ZUIS_AUTH=false` no route needs a credential.

The events socket sends `{"channel": "terminal"}` or `{"channel": "transcript"}` when that part
of the bot changed, and nothing of what it holds: the page then reads it over HTTP. zuisd looks
every 250 ms. A request with an `Origin` that is not zuisd's own is refused with
`forbidden_origin`; a program that sends no `Origin` is let in (with a credential, `SERVER-5`). The socket closes when zuisd stops.

A request body is at most 4 MiB. Each command runs in its own task, so a client that goes away
does not cut it off.
