---
title: Start, continue, stop and remove
status: active
follows: [PRN-2, PRN-3, PRN-4, PRN-10]
---

## Create

The name must be free (`bot_exists`), the profile known (`profile_unknown`) and its kind known
(`profile_unknown_kind`). The home is made, then the record is stored as `created`.

## Start

While a start of a bot is under way, another start of it is refused at once (`bot_busy`). It does
not wait, because it would run a second time if the first failed. Once the first has ended, also
by failing, a new start is taken.

A started bot can be started again only if its reason is `not_running`, `missing` or
`unavailable`. Otherwise the error is `bot_running` or `bot_ambiguous`.

A fresh start makes a new session id. Continue passes the newest conversation of the bot that
was saved (`CORE-10`); without one the error is `no_session`. A start can instead name a session id to resume (`PRN-4`); if the bot's home has no
such conversation the error is `session_not_found`. A kind without session flags is
`unsupported`. The profile must still be of the kind the bot was made with.

An agent saves a conversation only once something is said in it. A bot that was started and sent
nothing has nothing to continue (`no_session`).

The engine is started if needed. The pane is reused if only a shell is in it. Then zuis watches
the pane:

| What is seen | Result |
| --- | --- |
| Ready or blocked | success, with that reason |
| The process was there and has left, the pane is gone, or only a shell for 5 seconds | `start_failed`, or `continue_failed`, with the screen |
| 30 seconds pass | `start_timeout` with the screen; the record is stored as `started` |

A start that fails in any other way than a timeout leaves the record as it was.

### A first message

A start can carry a message. An empty or oversize one is refused before anything starts. Once the
agent is ready or at a question, it goes through the send gate (`CORE-4`) while the bot is still
locked, so it never answers a question. The start succeeds whether or not the message went out,
and the answer says which. After `start_timeout` nothing was sent.

### The config directory

Claude Code keeps settings and conversations in a config directory. At a start zuis takes
`CLAUDE_CONFIG_DIR` from the profile, else from zuisd's own environment, else none. It writes the
choice into the typed command, because the pane has the environment of the engine, which may
have been started by somebody else: `CLAUDE_CONFIG_DIR=<dir>` when there is one, and
`env -u CLAUDE_CONFIG_DIR` when there is none.

Setting the variable to `~/.claude` is not the same as leaving it unset. Measured on Claude Code
2.1.353: unset, the user's settings file is `~/.claude.json`; set to `~/.claude`, it is
`~/.claude/.claude.json`, and MCP servers and trust recorded in the first are not seen.

The record keeps the directory and whether the variable was set. Continue and resume use the
kept one, so a conversation is looked for where it was written. A fresh start chooses again.

## Stop

Before a stop, a started bot of a kind whose screen tells its conversation is asked which one it is in
(`CORE-10`). If the agent is ready or working, zuis types its exit command and waits up to 20 seconds. Then it
closes the pane. A blocked or unknown agent gets nothing typed. If the pane cannot be closed, the
stop still succeeds and says so in `detail`.

The lifecycle becomes `stopped`, except for a bot that was never started, which stays `created`.
Stopping twice is not an error.

## Remove

A running bot needs `force`, which stops it first. An ambiguous bot cannot be removed. A started
bot whose engine does not answer cannot be removed either, because its agent might live on
unknown; one whose engine has no server can. If the pane cannot be closed, the record is kept
(`engine_failed`). The home is never removed.
