---
title: Bot homes
status: active
follows: [PRN-10]
---

A home is `<bots directory>/<name>` unless create names another path, which must be absolute and
have no control character. A path that is a file, or a directory with anything in it, is refused
with `home_not_empty`, and nothing is written.

zuisd runs `git init` there, then writes the instruction file of the kind, which tells the agent
its name and that messages come through zuis, and a `.gitignore` for `.env` and `*.log`.

zuis makes no commit and never deletes a home.
