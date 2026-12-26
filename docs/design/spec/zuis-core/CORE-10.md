---
title: Following the conversation and reading it
status: active
follows: [PRN-4]
---

A kind that saves conversations gives zuis a `SessionStore`; for a kind without one, reading a
transcript or the sessions is `unsupported`. The conversation files of `claude-code` are
in `CLAUDE-1`, those of Grok in `GROK-1`.

## Which conversation

The stored id is brought up to date before a start and a stop, and when the bot, its transcript or
its sessions are read. A read that finds the bot busy answers with the id but does not store it.

## Transcript

The current session is read whole and then cut to a window. With `limit` it is that
many turns before the `offset` newest; with `since` all turns from that index, unless it is past
the end; `total` counts all of them. Without a conversation the transcript is empty; one that is
there and cannot be read is `transcript_unreadable`.

A turn is `human`, `agent`, `event` or `compact_summary`.

## Sessions

The list holds the newest 100 conversations saved for the bot's home, each with a `name`, cut to
80 characters, and a `last_activity`.
