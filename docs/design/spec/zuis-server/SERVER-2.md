---
title: The database
status: active
follows: [PRN-2, PRN-10]
---

Everything zuisd writes about bots and profiles is in `zuis.db`, a SQLite database in the state directory. The
table `bots` has one row per bot with every field of its record (`CORE-2`), the session id and the
config directory included. There is no pane id.

`zuis-store` holds the database: `Db` is the seam (`query` reads; `batch` runs statements in one
transaction, all or none), and `SqliteDb` is SQLite behind it, with one writer, read-only readers,
write-ahead logging and `synchronous=FULL`. The files have mode 0600 and a new directory 0700.

The tables `teams` and `team_members` hold the teams, and `teams_revision` their `rev`
(`CORE-2`). A bot is the key of `team_members`, so it is in one team at most. A write of the teams
is one transaction, and so is the removal of a bot, which takes its membership with it.

The table `profiles` has one row per stored profile, as the user wrote it (`CORE-8`). `bots.profile`
is a name, not a reference, because built-in and config profiles have no row.

All records are also held in memory, which answers every read. Memory changes only after the
transaction has committed, so a write that fails leaves both as they were.

## The schema

`zuis-store/schema/0001_init.sql` is the whole schema, and each database records its hash. Until
zuis is launched the file is edited in place and no data is moved: a database made from another
version of it, holding other tables, or not a database at all stops zuisd with the path, and the
user deletes it, losing the bot records, teams and stored profiles. Bot homes stay. A row that cannot be read, or a stored profile that no
longer passes its checks, does the same. It is never read as an empty list.

`zuisd.lock` in the same directory is locked while zuisd runs, so two daemons cannot share the
records.
