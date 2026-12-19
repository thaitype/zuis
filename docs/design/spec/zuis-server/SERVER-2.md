---
title: The state file
status: active
follows: [PRN-2, PRN-10]
---

The records are in `bots.json` in the state directory, with `"version": 2`. Each bot has `name`,
`profile`, `home`, `agent`, `lifecycle`, `epoch` and `created_at`. `agent` has `kind`, `engine`,
`label`, `expect_process` and, after a start, `agent_session` and `config_dir` (`path`, and
`explicit`: whether the variable is set to it). There is no pane id.

A missing file means no bots. A file that is broken, has another version, names an unknown kind
or engine, or lists a bot twice stops zuisd with the path. It is never read as an empty list.

A save writes a temporary file, syncs it, renames it over the old one and syncs the directory.
The file has mode 0600 and a new directory 0700. If a save fails, the records in memory stay as
they were.

`zuisd.lock` in the same directory is locked while zuisd runs, so two daemons cannot share the
records.
