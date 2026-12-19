---
title: zuis does not destroy the user's work
status: active
---

**zuis does not delete a bot's home, commit in it, or stop the terminal server.**

## Why

The home holds what the agent made. The server holds every agent in it, including ones zuis did
not start.

## What follows

- Removing a bot forgets its record and keeps its home.
- A home that already has files is refused, not taken over.
- zuisd starts a terminal server when it needs one and never stops one.
- A stop asks the agent to exit before closing its pane.

## Where it stops

A stop closes the bot's pane, and what was only on its screen is gone.
