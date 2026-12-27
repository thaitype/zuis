---
title: Bot homes
status: active
follows: [PRN-10]
---

A home is `<bots directory>/<name>` (`SERVER-3`) unless create names another path, which must be absolute and
have no control character. A path that is a file, or a directory with anything in it, is refused
with `home_not_empty`, and nothing is written. A home that is the user's home directory, or that
is, holds or lies inside `node/config/` or `node/state/` (`SERVER-3`), is refused with
`home_not_allowed`, so a bot is never given the client file or the signing key (`SERVER-5`). The
bots directory, `node/bots/`, is outside both. The check uses the
resolved paths. A bot made before 0.5 with such a home is kept, and zuisd warns at every start,
naming it.

zuisd runs `git init` there, then writes the instruction file of the kind, which tells the agent
its name, that messages come through zuis, and that a message that starts with
`<sender>NAME</sender>` comes from the bot `NAME`, to be answered with `zuis send NAME "..."`
(`CORE-4`), and a `.gitignore` for `.env` and `*.log`.

The agent is also given a longer text at each start of Claude Code, and at the start of a new conversation of Grok (`CLI-4`). The instruction file stays the same, for
a kind that is not given it.

A `docker` bot's home is `~/.zuis/node/bots/<name>` in its container, on its volume (`DOCKER-1`).
Create cannot name it (`invalid_request`). The runner makes it at the bot's first start, with the same
code and the same files as zuisd uses on its own disk.

zuis makes no commit and never deletes a home.
