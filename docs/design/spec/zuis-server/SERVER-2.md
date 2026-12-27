---
title: The database
status: active
follows: [PRN-2, PRN-10]
---

Everything zuisd writes about bots, profiles, auth and sent messages is in `zuis.db`, a SQLite database in `node/state/` (`SERVER-3`). The
table `bots` has one row per bot with every field of its record (`CORE-2`), the session id and the
config directory included. There is no pane id. The columns `runtime`, `local` for every older row, and
`box`, the name of a `docker` bot's container and volume, were added in 0.7 (`CORE-11`).

The table `runner_tokens` has one row per bot with the sha256 of the token its runner was given at
its last start, never the token (`RUNNER-1`). The row goes with the bot.

`zuis-store` holds the database. A write is one transaction, all or none, with `synchronous=FULL`. The files have mode 0600 and a new directory 0700.

The tables `teams` and `team_members` hold the teams, and `teams_revision` their `rev`
(`CORE-2`). A bot is the key of `team_members`, so it is in one team at most. A write of the teams
is one transaction, and so is the removal of a bot, which takes its membership with it.

The table `profiles` has one row per stored profile, as the user wrote it (`CORE-8`). `bots.profile`
is a name, not a reference, because built-in and config profiles have no row.

The tables `instance_password`, `machine_clients`, `web_sessions` and `audit_log` hold auth
(`SERVER-5`, `SERVER-8`). `instance_password` has one row at most. A client's secret and a session's cookie
value are stored only as their sha256, the password only as an argon2id hash. No code changes or
removes a row of `audit_log`.

The tables `logs` and `logs_epoch` hold the send log (`SERVER-6`). No code changes or removes a
row of `logs`, and the send log is not held in memory: it is read from the
database.

All records are also held in memory, which answers every read. Memory changes only after the
transaction has committed, so a write that fails leaves both as they were.

## The schema

An upgrade keeps the data of an older zuisd. A database that zuisd cannot read stops zuisd with
the path: one made by a newer zuisd, one holding other tables, one that is not a database, or one
with a row that cannot be read. It is never read as an empty list.

Each schema file is recorded with its sha256 when it is applied. A database whose record of a file
differs from the file in this zuisd stops zuisd too, so a schema file that has shipped never
changes, not even in a comment.

`zuisd.lock` in the same directory is locked while zuisd runs, so two daemons cannot share the
records.
