---
title: The shared core knows no terminal and no engine
status: active
---

**The layer every bot shares knows bots, profiles, locks and limits, and nothing about where an
agent runs.**

## Why

Agents that do not live in a terminal, and terminal programs other than the first one, have to
fit without rewriting the rules.

## What follows

- Only an engine's own crate knows that engine's words.
- Key names are zuis's own. Each engine maps them.
- Status values carry no engine term.

## Where it stops

The core still has one agent binding, the terminal one, and the database and the API describe
that one.
