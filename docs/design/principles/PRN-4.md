---
title: zuis resumes only sessions it created
status: active
---

**The only conversation zuis resumes for a bot is one whose id zuis made for that bot.**

## Why

An agent program can resume a conversation that belongs to another directory without a warning,
and then writes into it. "The latest conversation" may not be the bot's.

## What follows

- A fresh start makes a new session id and passes it to the agent.
- Continue passes the stored id. Without one, it fails.
- No request, flag or config field takes a session id.
- zuis does not read the agent's own files to find a conversation.

## Where it stops

A kind of agent with no known way to set a session id cannot be continued.
