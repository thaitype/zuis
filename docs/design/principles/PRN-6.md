---
title: Every channel becomes a Command
status: active
---

**A channel turns its input into a request, the daemon turns that into a `Command`, and only the
core runs it.**

## Why

The rules about bots must hold the same way for every way of reaching them.

## What follows

- The HTTP layer converts types and status codes. It holds no rule about bots.
- The command line talks to the daemon over HTTP and to nothing else.
- A new channel uses the same API, so it gets the same checks.

## Where it stops

What only one channel can get wrong stays in that channel, such as the `Host` header of HTTP.
