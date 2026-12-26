---
title: Following a Grok conversation and reading it
status: active
follows: [PRN-4]
---

This page is about Grok, in `zuis-grok`. What every kind keeps is in `CORE-10`.

## Which conversation

Grok keeps a folder per conversation under `agent-host/sessions/<id>/` in its config directory. A
conversation is the bot's when `meta.json` is a regular file under 64 KiB with `schemaVersion` 1,
its `sessionId` is the folder's name and its one workspace path is the bot's home. A link is passed
over.

A kind whose screen alone tells the conversation is asked: `zuis` types `/session-info` at a ready
Grok before a stop, and after a `/new` or `/clear` it sent, and reads the id off the screen. When it
cannot ask or gets no answer, and while a started bot is read, the newest conversation of the home
is taken: by the later of `updatedAtMs` and the time `meta.json` was written, since a resume changes
only the latter. Once stopped, the stored id stands. Continue resumes the stored id if Grok saved
it, else the newest.

The transcript is read from `session.sqlite`, read-only and in one transaction. The manifest must
have version 1 and the same session id, else the answer is `transcript_unreadable`, as it is for a
`meta.json` of an unknown shape or a database that cannot be opened. A blob counts only if its
SHA-256 is its key. What cannot be read leaves a mark in its place.

## Sessions

In the session list the `name` of a Grok conversation is the `title` in its `meta.json`, cut to 80
characters; with no title, or a blank one, it is the date and time of `last_activity` (UTC,
`YYYY-MM-DD HH:MM`). A conversation that `meta.json` marks as archived is left out of the list and
is never the newest one (`crates/zuis-grok/src/sessions.rs`).

## The start text

Proposed. Every start of Grok has `--rules` with the start text of `CLI-4` on one line, the sentences
joined by spaces. Grok takes `--rules` into its system prompt when a conversation begins, and
ignores new ones when the conversation is continued (measured on 2.0.25: begun with one text and
continued with another, it knew the first). So a changed start text, or changed `--rules` of the
profile, reaches a Grok bot only in a new conversation; a start with `--continue` or `--session`
keeps the text the conversation began with, and a bot of 0.5 that is continued has none. Grok keeps only the last `--rules` it is given, so when the command of
the profile has one, zuis reads it (as `--rules TEXT` or `--rules=TEXT`; of two the last counts,
as it does for Grok) and gives one `--rules` that holds the text of the profile, a space, and ours.
`--rules` of Grok takes text only; its `--help` names no file form.
