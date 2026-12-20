---
title: Following the conversation and reading it
status: active
follows: [PRN-4]
---

A kind that saves conversations gives zuis a `SessionStore`; for a kind without one, reading a
transcript or the sessions is `unsupported`. The rest of this page is about `claude-code`, in
`zuis-claude`.

## The hook

Every start of a `claude-code` agent has `--settings` with inline JSON that sets one
`SessionStart` hook: `{ cat; echo; } >> '<log>'`. Claude Code gives the hook the session id when a
conversation starts, is resumed, cleared, compacted or branched (measured on 2.1.353). The log is
emptied before each start (`SERVER-3`).

Of a line only `session_id` is taken, and only if it is a UUID, because it becomes a file name and
an argument. Anything that runs as the user can write the log.

## Which conversation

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
the end; `total` counts all of them. Without a file the transcript is empty.

A turn is `human`, `agent`, `event` or `compact_summary`. Records of subagents, lines that are not
JSON and records of an unknown type are passed over. The format is internal to Claude Code and can
change with any version.

## Sessions

The list holds the newest 100 conversations saved for the bot's home. `name` is the first thing a
person typed in one, commands left out, cut to 80 characters; it is looked for in the first
256 KiB of the file and can be empty. `last_activity` is when the file was last written.
