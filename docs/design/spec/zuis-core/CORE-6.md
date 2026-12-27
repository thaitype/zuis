---
title: Start, continue, stop and remove
status: active
follows: [PRN-2, PRN-3, PRN-4, PRN-10]
---

## Create

The runtime must be one of the node's (`runtime_unknown`; `local` when none is named, `CORE-11`),
the name free (`bot_exists`), the profile known (`profile_unknown`), the profile fit for the runtime
(`profile_not_for_runtime`, `CORE-11`) and its kind known (`profile_unknown_kind`). Then the runtime
makes what a new bot needs (`provision`): for `local` the home, for `docker` its volume, whose home
the runner makes at the first start (`DOCKER-1`). A runtime that cannot be used now refuses with
`runtime_unavailable`. Then the record is stored as `created`; if it cannot be stored, what the
runtime made is let go again.

## Start

While a start of a bot is under way, another start of it is refused at once (`bot_busy`). It does
not wait, because it would run a second time if the first failed. Once the first has ended, also
by failing, a new start is taken.

A started bot can be started again only if its reason is `not_running`, `missing`, `unavailable` or
`gone`. Otherwise the error is `bot_running` or `bot_ambiguous`. The runtime then refuses the start
of a `gone` bot with `runtime_gone`, naming what is missing, as for a created or stopped bot (step 5
below).

A fresh start makes a new session id. Continue passes the newest conversation of the bot that
was saved (`CORE-10`); without one the error is `no_session`. A start can instead name a session id to resume (`PRN-4`); if the bot's home has no
such conversation the error is `session_not_found`. A kind without session flags is
`unsupported`. The profile must still be of the kind the bot was made with.

The profile is checked against the runtime again (`profile_not_for_runtime`). Then, in this order:

1. The line to type is made: the kind's command and environment, and the config directory (below).
2. The runtime adds its own values to the environment (`agent_env`): for `docker` its `ZUIS_URL`
   and `ZUIS_HOME` (`CORE-8`), and each credential as a file that the shell reads into the agent's
   variable right before the agent starts, so that no credential is in the typed line (`DOCKER-3`).
3. The line is checked (`CORE-8`).
4. For a runtime with a runner, a new runner token is made, which voids the one before
   (`RUNNER-1`).
5. The runtime makes the place the agent runs in ready (`start`), given the token and the profile.
   This starts the engine's server if needed: for `local` the Herdr of the node, for `docker` the
   container, its runner and the Herdr in it. A bot whose container or volume was removed outside
   zuis is refused with `runtime_gone`.
6. The runtime checks that the agent's program is there (`check_command`); for `docker` a program
   that is not in the image is `start_failed`, naming it.
7. The pane is reused if only a shell is in it. The hook log is emptied, and the line is typed.

Then zuis watches the pane:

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

A kind keeps settings and conversations in a config directory that a variable names (`CORE-8`;
for Claude Code `CLAUDE_CONFIG_DIR`, see `CLAUDE-3`). At a start zuis takes the variable from the
profile, else from zuisd's own environment, else none. A relative value is taken from the bot's
home. For a runtime whose agent runs as a user with a home of its own, such as `docker`, zuisd's own
variable is not used, and without the profile's the agent keeps its default folder in that user's
home (`CORE-8`, `CORE-11`). It writes the choice into the typed
command, because the pane has the environment of the engine, which may have been started by
somebody else: `<VAR>=<dir>` when there is one, and `env -u <VAR>` when there is none.

The record keeps the directory and whether the variable was set. Continue and resume use the
kept one, so a conversation is looked for where it was written. A fresh start chooses again.

## Stop

Before a stop, a started bot of a kind whose screen tells its conversation is asked which one it is in
(`CORE-10`, `GROK-1`). If the agent is ready or working, zuis types its exit command and waits up to 20 seconds. Then it
closes the pane, and then the runtime stops the place the agent ran in: for `docker` the container,
with 10 seconds to end. A blocked or unknown agent gets nothing typed. If the pane or the place
cannot be closed, the stop still succeeds and says so in `detail`.

The lifecycle becomes `stopped`, except for a bot that was never started, which stays `created`.
Stopping twice is not an error.

## Remove

A running bot needs `force`, which stops it first. An ambiguous bot cannot be removed. A started
bot whose engine does not answer cannot be removed either, because its agent might live on
unknown; one whose engine has no server can, and so can one whose runtime is `gone`. If the pane
cannot be closed, the record is kept (`engine_failed`). The home is never removed.

Once the record is removed, the runtime lets go of what it made for the bot (`destroy`): for `local`
the hook log, for `docker` the container and its folders of tokens and credentials. A `docker`
bot's volume is kept, since it holds the home, and the answer names it, or says it was already
gone. What the runtime cannot remove is said in the answer, and the bot is removed all the same.
The bot's runner token is void.
