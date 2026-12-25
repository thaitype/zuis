---
title: The database
status: active
follows: [PRN-2, PRN-10]
---

Everything zuisd writes about bots, profiles and auth is in `zuis.db`, a SQLite database in the state directory. The
table `bots` has one row per bot with every field of its record (`CORE-2`), the session id and the
config directory included. There is no pane id.

`zuis-store` holds the database. A write is one transaction, all or none, with `synchronous=FULL`. The files have mode 0600 and a new directory 0700.

The tables `teams` and `team_members` hold the teams, and `teams_revision` their `rev`
(`CORE-2`). A bot is the key of `team_members`, so it is in one team at most. A write of the teams
is one transaction, and so is the removal of a bot, which takes its membership with it.

The table `profiles` has one row per stored profile, as the user wrote it (`CORE-8`). `bots.profile`
is a name, not a reference, because built-in and config profiles have no row.

The tables `instance_password`, `machine_clients`, `web_sessions` and `audit_log` hold auth
(`SERVER-5`). `instance_password` has one row at most. A client's secret and a session's cookie
value are stored only as their sha256, the password only as an argon2id hash. No code changes or
removes a row of `audit_log`.

All records are also held in memory, which answers every read. Memory changes only after the
transaction has committed, so a write that fails leaves both as they were.

## The schema

The schema is the numbered files in `zuis-store/schema/`: `0001_init.sql` and
`0002_auth.sql`. Each runs once, in order, and the database records the name and hash of each.
A file that has been released is never edited: a change is a new file, so the data of an older
zuisd is kept. A database with a file whose hash differs, with a file this zuisd does not have,
holding other tables, or not a database at all stops zuisd with the path. A row that cannot be
read, or a stored profile that no longer passes its checks, does the same. It is never read as
an empty list.

`zuisd.lock` in the same directory is locked while zuisd runs, so two daemons cannot share the
records.
