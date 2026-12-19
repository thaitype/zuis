---
title: A write that may have happened is not repeated
status: active
---

**When zuis cannot know whether text or keys arrived, it says so and does not send them again.**

## Why

A repeated message is a repeated instruction. Only the user, looking at the screen, can tell
whether the first one arrived.

## What follows

- A message whose answer was lost has the outcome `uncertain`, not `delivered`.
- Keys in the same case fail with an error that is marked as not safe to retry.
- Neither the daemon nor the client retries a write.
- `delivered` means written to the terminal. It does not mean the agent read it.

## Where it stops

A request that certainly did not arrive is an ordinary error, and the caller may send it again.
