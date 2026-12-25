---
title: Following the conversation and reading it
status: active
follows: [PRN-4]
---

A kind that saves conversations gives zuis a `SessionStore`; for a kind without one, reading a
transcript or the sessions is `unsupported`. The first part of this page is about `claude-code`,
in `zuis-claude`; Grok is at the end.

## The hook

Every start of a `claude-code` agent has `--settings` with inline JSON that sets one
`SessionStart` hook that appends its input to the bot's hook log. Claude Code gives the hook the session id when a
conversation starts, is resumed, cleared, compacted or branched (measured on 2.1.353). The log is
emptied before each start (`SERVER-3`).

Of a line only `session_id` is taken, and only if it is a UUID, because it becomes a file name and
an argument. Anything that runs as the user can write the log.

## Which conversation

A conversation of Claude Code is `<config dir>/projects/<slug>/<id>.jsonl`. zuisd reads these
files and never writes them. The slug is the resolved path of the home with every UTF-16 unit that is not an ASCII letter
or digit replaced by `-`, so an emoji gives two. Measured on Claude Code 2.1.353. Claude Code
cuts a slug over 200 characters and adds a hash that zuis does not copy, so for such a home a
named session is refused, `continue` finds nothing and the transcript is empty.

The session of a bot is the last id in its log. With no line in the log, as when hooks are turned
off, zuis follows what Claude Code notes about `/clear`: a `derived-from` record with `via`
`clear` near the start of a file written since the current one. This record is not documented.

The stored id is brought up to date before a start and a stop, and when the bot, its transcript or
its sessions are read. A read that finds the bot busy answers with the id but does not store it.

Continue takes the newest id from the log, then the stored one, that has a transcript file. Claude
Code writes no file until something is said, and cannot resume a conversation without one.

## Transcript

The whole file of the current session is read and then cut to a window. With `limit` it is that
many turns before the `offset` newest; with `since` all turns from that index, unless it is past
the end; `total` counts all of them. Without a file the transcript is empty; a file that is there and cannot be read is
`transcript_unreadable`.

A turn is `human`, `agent`, `event` or `compact_summary`. Records of subagents, lines that are not
JSON and records of an unknown type are passed over. The format is internal to Claude Code and can
change with any version.

## Sessions

The list holds the newest 100 conversations saved for the bot's home. `name` is the first thing a
person typed in one, commands left out, cut to 80 characters; it is looked for in the first
256 KiB of the file and can be empty. `last_activity` is when the file was last written.

## Grok

Grok keeps a folder per conversation under `agent-host/sessions/<id>/` in its config directory. A
conversation is the bot's when `meta.json` is a regular file under 64 KiB with `schemaVersion` 1,
its `sessionId` is the folder's name and its one workspace path is the bot's home. A link is
passed over.

A kind whose screen alone tells the conversation is asked: `zuis` types `/session-info` at a ready
Grok before a stop, and after a `/new` or `/clear` it sent, and reads the id off the screen. When
it cannot ask or gets no answer, and while a started bot is read, the newest conversation of the
home is taken: by the later of `updatedAtMs` and the time `meta.json` was written, since a resume
changes only the latter. Once stopped, the stored id stands. Continue resumes the stored id if
Grok saved it, else the newest.

The transcript is read from `session.sqlite`, read-only and in one transaction. The manifest must
have version 1 and the same session id, else the answer is `transcript_unreadable`, as it is
for a `meta.json` of an unknown shape or a database that cannot be opened. A blob counts only if
its SHA-256 is its key. What cannot be read leaves a mark in its place.
