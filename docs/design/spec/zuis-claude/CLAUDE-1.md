---
title: Following a Claude Code conversation and reading it
status: active
follows: [PRN-4]
---

This page is about `claude-code`, in `zuis-claude`. What every kind keeps is in `CORE-10`.

## The hook

Every start of a `claude-code` agent has `--settings` with inline JSON that sets one `SessionStart`
hook that appends its input to the bot's hook log, at the path the bot's runtime gives
(`CORE-11`); the kind does not choose it. Claude Code gives the hook the session id when a
conversation starts, is resumed, cleared, compacted or branched (measured on 2.1.353). The log is
emptied before each start (`SERVER-3`).

The same hook prints the start text of `CLI-4` as the context of the hook, so that the agent is told
about zuis at each of those events. Its output is not in the log, and the log is as it was.

Of a line only `session_id` is taken, and only if it is a UUID, because it becomes a file name and
an argument. Anything that runs as the user can write the log.

## Which conversation

A conversation of Claude Code is `<config dir>/projects/<slug>/<id>.jsonl`. zuisd reads these files
and never writes them. The slug is the resolved path of the home with every UTF-16 unit that is not
an ASCII letter or digit replaced by `-`, so an emoji gives two. Measured on Claude Code 2.1.353.
Claude Code cuts a slug over 200 characters and adds a hash that zuis does not copy, so for such a
home a named session is refused, `continue` finds nothing and the transcript is empty.

The session of a bot is the last id in its log. With no line in the log, as when hooks are turned
off, zuis follows what Claude Code notes about `/clear`: a `derived-from` record with `via` `clear`
near the start of a file written since the current one. This record is not documented.

Continue takes the newest id from the log, then the stored one, that has a transcript file. Claude
Code writes no file until something is said, and cannot resume a conversation without one, so a bot
that was started and sent nothing has nothing to continue (`no_session`).

## Transcript

The first read of the current session's file is one pass, 1 MiB at a time, that keeps where each
turn starts; later reads take only the bytes added since, and a window is read from where its first
turn starts (`CORE-10`, and the exception for large transcripts in `CORE-11`). A file that got
smaller or was replaced is read again from the start. A record over 16 MiB is passed over. Without
a file the transcript is empty; a file that is there and cannot be read is `transcript_unreadable`.

Records of subagents, lines that are not JSON and records of an unknown type are passed over. The
format is internal to Claude Code and can change with any version.

## Sessions

`name` is the first thing a person typed in the conversation, commands left out; it is looked for in
the first 256 KiB of the file, read again only when the file's size or time changed, and can be
empty. `last_activity` is when the file was last written.
