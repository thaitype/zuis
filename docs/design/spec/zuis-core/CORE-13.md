---
title: Reading an agent's files through its runtime
status: active
follows: [PRN-12, PRN-14]
---

## Read where they live

- The runner opens the Claude Code transcript and Grok's `session.sqlite` inside the container,
  with the same `SessionStore` as the node, and sends back only the result: the turns of the window
  asked for, the list of sessions, and the facts the status needs. No whole file crosses the link.
- Every call of `SessionStore` goes through the runner's reader messages (`RUNNER-1`), not through
  `BotFiles`.
- On the node, for `local`, a reader reads only what it needs: a transcript from its end for the
  newest turns, then only the bytes added since, as the hook log is read. A JSONL transcript only
  grows. The first read of a transcript is the exception below.
- `current` and `resumable` read the hook log themselves, where the reader runs. No hook log text
  crosses the runner as an argument.

**The exception for large transcripts.**

- The rule: the first read of a transcript is one streamed pass, with bounded memory, that builds
  an index of where each turn starts. The index is kept by the file's size and time, and is reset
  when the file is rotated. Later reads take only the new bytes, and seek to the turns of the window
  asked for. `total` and `since` keep their meaning.
- Why: `total` and `since` are absolute turn indices, so the reader must know how many turns come
  before the window, which reading from the end alone cannot tell.
- What would end it: an API that pages by a cursor instead of by turn index.

## `BotFiles`

`BotFiles` is for what is still raw access to files: the hook log, and the files of the home.

- Every path lies in the home, the agent's config directory or the folder of the hook logs, after
  links are resolved: a link inside them to a file outside is refused, while a stat of the link
  itself answers.
- A read is a part of a file, within the 16 MiB cap; a larger file is read by a loop of such reads.
  The hook log is read this way, only the bytes added since.
- Emptying the hook log before a start is the only write.
- A file on the node's own disk can be opened as a file, such as Grok's `session.sqlite`. Through a
  runner none can: the runner opens it in place.
- The node keeps the realpath of a bot's home, read once, since a home does not move.

## The hook log belongs to the runtime

The runtime owns the path of the hook log: it gives it as a path in the runtime before the agent
is launched (`hook_log_dir`), and the kind puts that path in the hook command. The kind does not
build it, so the hook log is never left where the node does not read.

The hook log's folder is `0700` and the file `0600`, in every runtime. It is emptied before each
start. When the bot is removed, the Local runtime removes its hook log; a `docker` bot's stays in
its volume, which is kept.
