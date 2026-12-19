---
title: zuis resumes only a conversation of the bot's own home
status: active
---

**zuis resumes a conversation for a bot only if it made the id itself, if the bot's own agent
reported it, or if the user names it and it was saved for that bot's home.**

## Why

An agent program can resume a conversation that belongs to another directory without a warning,
and then writes into it. "The latest conversation" may not be the bot's. But a bot's agent does
move to a new conversation on its own, as after `/clear`, and then the old one is the wrong one.

## What follows

- A fresh start makes a new session id and passes it to the agent.
- For a supported kind, zuis reads the agent's session files to show the conversation and to
  follow the latest one of the bot (`CORE-10`). The stored id moves with it.
- To be told which one that is, zuis passes a `SessionStart` hook to Claude Code as JSON in
  `--settings`. No settings file of the user or of the home is changed.
- Continue passes the stored or a reported id. Without one that was saved, it fails.
- A start may name a session id, also to go back to an older one. It must be a UUID, and the
  agent's saved file for it must be in the directory of this bot's home. Otherwise nothing is
  started. The id is then the stored one.
- zuis never writes the agent's session files, never passes `claude --continue`, and never takes
  a conversation because its file is the newest.

## Where it stops

- A kind of agent with no known way to set a session id cannot be continued or resumed.
- A conversation that somebody else started in the bot's home counts as the bot's.
- Claude Code names the directory of a home by replacing every character that is not an ASCII
  letter or digit with `-`. Two homes such as `/x/a.b` and `/x/a-b` therefore share one
  directory, and zuis cannot tell their conversations apart. Default homes cannot collide in
  this way; a home given at create can.
