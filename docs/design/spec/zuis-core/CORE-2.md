---
title: Bot records, names, lifecycle and epoch
status: active
follows: [PRN-10]
---

A bot name and a profile name match `[a-z][a-z0-9-]{0,31}`.

A record's kind of agent, `claude-code` or `grok` (`CORE-8`), is the one of the profile the bot
was made with. Its provider is `terminal`.

The time a bot was last active through zuis is set by a start that reaches its agent or times out, by a message that goes to the
agent, and by keys. A refused message does not set it. A bot is shown with `last_active_at`: the
newer of it and the last write to the file of the conversation the bot is in, or none if there was
neither.

The lifecycle is what the user asked for last: `created`, `started` or `stopped`. It is not the
live state, which is the status and its reason (`CORE-3`).

The epoch starts at 0 and goes up by one on every successful start. A start that times out stores
the record as `started` and leaves the epoch as it was.

A record also holds its runtime, `local` or `docker` (`CORE-11`), chosen at create and never
changed, and for a `docker` bot the name of its container and volume (`DOCKER-1`). A bot of 0.6 is
`local`.

A terminal binding holds the engine name, the label, the expected process and, after a start, the
session id and the config directory (`CORE-6`). The label is `zuis-<bot>-<8 hex digits>` and is made at create. No pane id is
ever stored.

A list is sorted by name and returns at most 50 bots. `next` is the name to pass as `after`.
The query matches part of a name.

## Teams

A team is a named group of bots, only for listing them. All teams are one document with a `rev`
that goes up with every change, and it is replaced as a whole. A write made from another `rev` is
refused (`stale_rev`).

A team has an id of 1 to 64 characters, made by the client, and a name of 1 to 60 characters that
is trimmed and unique, ignoring case. A member is a bot that exists, and a bot is in one team at
most. There can be 200 teams, also empty ones. Their order and that of the members are kept.

Removing a bot takes it out of its team. If it was in one, `rev` goes up, so a write made before
cannot bring it back.
