---
title: Keys and the epoch check
status: active
follows: [PRN-2, PRN-3, PRN-5]
---

A request holds 1 to 64 items, typed in order. An item is a key by name or a text.

The key names are `Enter`, `Escape`, `Tab`, `BackTab` (Shift+Tab), `Up`, `Down`, `Left`, `Right`,
`Backspace`, `Delete`, `Home`, `End`, `PageUp`, `PageDown`, `Insert`, `F1` to `F12`, `C-a` to
`C-z`, `M-` (Alt) with a printable character, `Enter`, `Backspace` or an arrow, and any one
printable character. Anything else is `invalid_key`.

A text, `{"text": "..."}`, is typed as it is, without paste markers. It is not empty and holds no
control character, so no newline or tab (`invalid_key`). A request holds at most 10000 characters
of text (`invalid_request`).

Herdr 0.9.5 has no name for Delete, Home, End, Page Up, Page Down or Insert. They are typed as the
bytes xterm sends, whatever modes the program has set. Its other keys follow those modes.

A `claude-code` bot refuses `C-z` (`key_not_allowed`), and nothing of that request is typed:
Ctrl+Z suspends Claude Code, after which the bot takes no more input. Other kinds take it.

The request may carry an epoch. If it differs from the epoch of the record, the keys are refused
with `stale_epoch`, so keys meant for an earlier start do not reach a later one. Without an
epoch, the current one is used.

Keys are typed only if exactly one pane has the label and the expected process is in the
foreground. The readiness hint is not checked.

If the engine does not answer, or the connection breaks after the request was written, the error
is `engine_failed` with `retry_safe` set to false.

## The size of the pane

A resize gives a bot's pane 40 to 300 columns and 10 to 100 rows (`invalid_request` outside
them). The agent has to be running (`bot_not_running`); the readiness hint is not checked. The
screen then says the size that was set. It is kept in memory, so after a restart of zuisd the
screen says the pane's layout until the next resize. A new pane has the engine's own size.

Three things to know:

- Each resize makes Claude Code draw again, and lines repeat in the history of the terminal
  (measured on 2.1.353). The transcript is not affected.
- A `herdr` window attached to the session decides the size: a resize does not last.
- The last resize wins, also between two browsers.

## Interrupt

An interrupt types the one key the bot's kind names for ending a turn: `Escape` for Claude Code,
`C-c` for Grok, which takes no notice of Escape then (measured on 2.0.25). A ready agent is given
nothing, because Grok quits on a second Ctrl+C at its composer. A bot whose agent is not running
is refused (`bot_not_running`). It takes no epoch.
