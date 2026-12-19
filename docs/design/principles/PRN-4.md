---
title: zuis resumes only a conversation of the bot's own home
status: active
---

**zuis resumes a conversation for a bot only if it made the id itself, or if the user names the
id and it was saved for that bot's home.**

## Why

An agent program can resume a conversation that belongs to another directory without a warning,
and then writes into it. "The latest conversation" may not be the bot's.

## What follows

- A fresh start makes a new session id and passes it to the agent.
- Continue passes the stored id. Without one, it fails.
- A start may name a session id. It must be a UUID, and the agent's saved file for it must be in
  the directory of this bot's home. Otherwise nothing is started. The id is then the stored one.
- zuis looks only for that file's name. It does not read the agent's files and never picks a
  conversation itself.

## Where it stops

- A kind of agent with no known way to set a session id cannot be continued or resumed.
- A conversation that somebody else started in the bot's home counts as the bot's.
- Claude Code names the directory of a home by replacing every character that is not an ASCII
  letter or digit with `-`. Two homes such as `/x/a.b` and `/x/a-b` therefore share one
  directory, and zuis cannot tell their conversations apart. Default homes cannot collide in
  this way; a home given at create can.
