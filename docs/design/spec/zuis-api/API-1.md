---
title: Wire types, open values and the contract
status: active
follows: [PRN-9]
---

`zuis-api` holds the types of the HTTP API.

A bot carries `status` and `reason` (`CORE-3`). They and the outcome of a send are strings on
the wire. A value this build does not know is kept as it came,
in `Other`, and is to be treated like `unknown`. The OpenAPI document lists only the known values.
Answers may carry new fields. Request bodies refuse unknown fields.

A profile is created from the fields of a `config.toml` profile and a `name`. No answer holds its
command, errors included. `source` is `builtin`, `config` or `stored`, open like the values above.

A bot carries `provider`, how it runs (`terminal`), and `kind`, the agent program (`claude-code` or `grok`, `CORE-8`),
both open like the values above. `agent` has the details of the provider.

A bot carries where it runs (`CORE-11`): `runtime`, an open string like the values above (`local`
or `docker`); `sandboxed`; `run_as`, with `uid` and `same_user`, each `null` while it is not known,
and `user_namespace` (`none`, `userns-remap` or `rootless`, `none` for `local`); `volume`, the name
of what the runtime keeps after a remove, or `null`; and `missing`, `volume` or `container` for a
bot whose reason is `gone`, else `null`. `POST /v1/bots` takes an optional `runtime`; `home` goes
only with `local`. `GET /v1/runtimes` is `{"items"}`, each with `name`, `sandboxed`, `run_as`,
`available` and, when it is not available, `reason`. A remove that left something answers
`{"detail", "volume": {"name", "kept"}}` (`SERVER-1`).

A bot also carries `last_active_at` (RFC 3339, or `null`; `CORE-2`) and `machine`, the host name
zuisd runs on, which is the same for every bot.

After the first start a bot also carries `agent_session`, the conversation its agent is in
(`CORE-10`). Without a saved conversation, `continue` fails with `no_session` (`CORE-6`).

A transcript is `{"session_id", "turns", "total"}` and a session list `{"items"}`. The `role` of a
turn and the `name` of a tool are strings, and a client should show one it does not know.

A start takes `continue`, `session` and `message`, each optional; `continue` and `session`
exclude each other. With a message, the answer is the bot with either `sent`, the send result, or
`not_sent`, the error that kept it back. The status is 200 in both cases. A send and the message
of a start may carry `from_bot` (`SERVER-6`).

A send log entry's `state` (`SERVER-6`) is a string, open like the values above.

Teams are one document, `{"version": 1, "rev", "teams": [{"id", "name", "members"}]}`, read with
`GET /v1/teams` and written whole with `PUT`. A write sends the `rev` it was made from; an old one
is `stale_rev` and stores nothing. The answer has the stored document, its `rev` one higher.

An error is `{"error": {"code", "message", "retry_safe", "detail"}}`, where `detail` is left out
when there is none.

`api/openapi.json` is what `zuisd openapi` prints, and a test fails if the committed file
differs. `api/schema.d.ts` is generated from it. `api/types.d.ts` is what a TypeScript client
should use: it leaves status, reason and outcome open.

An API change regenerates these files in the same commit.
