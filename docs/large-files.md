# Reading large files: where zuis does not read only the part it needs

zuis reads files that grow: the transcript of a Claude Code conversation, and the log its hook
writes. The rule it follows is to read only the part that is needed, to read in chunks, to keep
the offset of a file that only grows and read only the new bytes, and to cache an answer by the
size and modification time of the file. This page says where it falls short, why, and what would
end that.

## The first read of a transcript goes over the whole file

**Which rule.** Read only the part you need: a request for the newest turns should seek to the
end of the file and read no more.

**Why it cannot.** `GET /v1/bots/{name}/transcript` answers with `total`, the number of turns in
the whole conversation, and `since` is the index of a turn counted from the first one. A turn is
made by reading records: a tool's result belongs to the call that came earlier, a record Claude
Code adds by itself joins the turn before it, a finished background task makes an event. So the
number of turns before the newest ones is only known by reading them.

**What zuis does instead.**

- The first read of a transcript goes over the file once, in chunks of 1 MiB, and keeps only
  where each turn starts (8 bytes a turn) and a table of the tool calls it has seen (a hash of the
  id, and where the call is). Nothing of the text is kept. Memory does not follow the size of the
  file: for a transcript of 100 MiB, with 107 600 turns and 21 500 tool calls, the peak memory of
  the process grew by about 9 MiB (measured in a test).
- A later read looks at the size and time of change. When they are the same, nothing is read.
  When the file grew, only the new bytes are read, and a check of the last 64 bytes that were read
  before them tells a file that was replaced from one that grew. A replaced or shorter file is read
  again from the start.
- A window of turns is read from the byte where its first turn starts, so the newest turns cost
  the end of the file. An answer of at most 200 turns is kept for as long as the file does not
  change.
- A record longer than 16 MiB is passed over, and `zuisd` says so once on its standard error.
- A record that is half written is not read until its line is whole, and a character cut at the
  end of a chunk is not read until the rest of it is there.

**What a same-size, same-time replacement does.** A file that is replaced by another of the same
size and with the same modification time, and that differs only before the last 64 bytes it had,
is not noticed. No program of the agent does this.

**What would end the exception.** An API with a cursor in place of an index: the answer would say
where it ended, and the next request would start there, so `total` and the absolute index of a
turn would not be needed.

## The index is in the node's memory

The index of a transcript is kept for the 256 transcripts read most lately, and is made again
after a restart of `zuisd`. Each one costs 8 bytes a turn and a few tens of bytes a tool call.
