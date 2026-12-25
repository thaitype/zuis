---
title: Loopback by default
status: superseded
superseded_by: PRN-11
---

**Without auth, zuisd serves only this machine unless the user asks for more.**

## Why

Anyone who can reach the address can drive every bot.

## What follows

- The default address is a loopback address.
- Another address needs `--allow-remote-without-auth`.
- A request with an unexpected `Host` header is refused, and every `POST` must be JSON. This
  keeps a web page open on the same machine from driving the bots.

## Where it stops

There is no auth. Every local user and process that can open the port can use it.
