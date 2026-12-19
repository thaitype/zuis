---
title: zuis never answers a dialog
status: active
---

**A question on an agent's screen is answered by the user, never by zuis.**

## Why

A dialog can ask to trust a folder or to allow a command. The answer is a decision about the
user's machine.

## What follows

- A start that ends at a question succeeds and reports the bot as blocked.
- A message to a blocked bot is refused.
- The user reads the screen and presses keys.
- A stop does not type at a blocked or unknown agent. It closes the pane.

## Where it stops

The keys a user sends are passed on without judging what they will do.
