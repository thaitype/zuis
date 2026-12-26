---
title: The runner and its protocol
status: draft
follows: [PRN-12]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

The runner is a small program that runs inside a runtime, one in each container; in 0.7 a container
holds one bot (`DOCKER-1`). It gives the node its bot's terminal (submit, keys, peek, resize, and
what the web terminal needs to follow it live), its files (the transcript, the hook log, the files
of its home) and its status (running or exited). There is no shared disk between the node and the
runtime.

The runner has no UI, no user auth, no database and no send log. It only does what the node asks,
and passes its bot's sends to the node (below).

It connects out to the node with its bot's token, which is good for that bot only. The container
opens no port.

The Local runtime has no runner (`CORE-11`).

## A send from the bot

When a bot in a runtime with a runner runs `zuis send` to another bot, the send goes through its
runner. The node sets `from_bot` to the bot the send comes from, and stores it as `from_bot`,
as for a bot of the Local runtime (`SERVER-6`). 0.7 adds no column for a verified sender, and
`from_bot` stays a label for every bot. A later design of who a sender is may use this path.

## The code

Inside the runtime, the runner uses `HerdrEngine` and `DiskFiles`, the same code the node uses for
the Local runtime (`CORE-11`), so panes, keys, hints and file reads behave as they do on the node
(`HERDR-1`, `HERDR-2`). The runner adds a dispatcher, which turns each message into a call of
them. The node's side is `RemoteEngine` and `RemoteFiles`. The wire types are shared by both.

## Messages

The protocol is two-way from the start.

- Every message is framed `{ bot, kind, id?, seq? }`, with its own fields beside them.
- `kind` names the message, in groups: `term.*` for the terminal, `files.*` for files, `bot.*`
  for the bot and the runner. A group `session.*` can be added later without changing the others.
- An answer carries the `id` of its request. The runner may also send a message nobody asked for.
- `seq` numbers the messages a side sends unasked, so that the other side can see a gap.
- On a reconnect, `bot.hello` carries `resume_from`.

## Proposed: the crate

`zuis-runner` is the binary. The wire types are in `zuis-runner-proto`, which the node uses too
(`CORE-11`).

## Transport

- One WebSocket per bot, opened by the runner to the node.
- The runner takes the node's address from `ZUIS_NODE_URL`: `unix:<path>` for a socket that the
  runtime puts in the container, or `wss://<host>` for a runtime that can reach the node only
  over a network, such as a later pod.
- For `docker`, zuisd listens on `node/state/runner.sock` for runners only. This listener serves
  the runner route and nothing else: a runner token is refused on the API, and an API credential
  is refused here.
- Every frame is one JSON text message, framed as above.
- The runner sends `bot.hello` first. Later it may send `term.changed` unasked.
- A file is sent as base64, at most 16 MiB a request, the limit of a Herdr answer (`HERDR-1`).

## Proposed: what the node can ask

| Request | Does |
| --- | --- |
| `term.find`, `term.check`, `term.ensure_running`, `term.start_session`, `term.stop_session`, `term.submit`, `term.send_keys`, `term.resize`, `term.peek` | the `TerminalEngine` call of the same name (`CORE-9`), on the Herdr in the runtime |
| `bot.provision` | make the home: `git init`, the instruction file, `.gitignore` (`SERVER-4`) |
| `files.realpath`, `files.stat`, `files.list`, `files.read` | the `BotFiles` calls (`CORE-11`): a resolved path; an lstat with a type; entries with their stat; a part of a file from an offset, at most 16 MiB |
| `files.clear_hook_log` | empty the hook log before a start (`CORE-10`) |
| `bot.status` | the runner's version, and whether Herdr answers |

The runner also sends one request of its own, `bot.send`: a send of its bot's `zuis send`, which the
node runs as `POST /v1/bots/{name}/messages` with `from_bot` set to the bot (above), and answers.
The bot's `zuis` reaches the runner on a socket inside the runtime, `/run/zuis/runner.sock`, given
in `ZUIS_URL`. There the runner takes a send and nothing else; any other command is refused.

A path must lie in the home, the agent's config directory or the hook log, after links are
resolved; anything else is refused. The runner writes nothing else.

## The token

- zuisd makes a new token for a bot at each start of the bot: 32 random bytes.
- It keeps only their sha256, in a table `runner_tokens` with one row per bot. A new token
  replaces the old one.
- The runtime hands the token to the runner as a read-only file, one per bot in a folder, never in
  the environment or on a command line, so that it is not in `docker inspect`.
- The runner sends it in `Authorization: Bearer` when it connects.
- zuisd finds the bot by the token. A `bot.hello` that names another bot closes the connection.
- The token is void when the bot is removed or started again. It is never accepted on the API.

The agent runs as the same user as the runner, so it can read the token. With it, it can only be
its own runner: show the node its own screen and files. This goes in `docs/limitations.md`.

## Connecting and reconnecting

- `bot.hello` holds the protocol version, the runner's version, the bot's name and the uid the
  runner runs as (`CORE-11`). On a reconnect, its `resume_from` is the next `seq` the runner will
  send; a gap since the last one the node saw makes the node read the bot's state again.
- zuisd keeps one connection per bot. A new one replaces the old, which is closed.
- A runner that loses the connection tries again after 1 second, then twice as long each time,
  up to 30 seconds, for as long as it runs.
- A request waits 5 seconds for its answer, as a Herdr request does (`HERDR-1`).

While no runner is connected and the runtime runs:

- every call is the engine error `Unavailable` (`CORE-9`): the bot's reason is `unavailable` and
  its status `unknown`;
- a send is refused before anything is typed, with `engine_unavailable`, and the send log records
  it as `failed` (`SERVER-6`). Nothing is queued: 0.7 writes no `queued` row either.
- A send whose connection breaks after the request was written is `Lost`. Its outcome is
  `uncertain`, and so is its row in the send log (`CORE-4`).

## Versions

- The protocol has a version, a whole number. The node speaks exactly its own.
- A `bot.hello` with another protocol version gets a close that names the version wanted. The bot is
  `unavailable`, with the reason in `detail`.
- The node starts every container from the image of its own version (`DOCKER-1`). So a version
  gap comes only from a container made before an upgrade.
- A stop and a start make the container again from the new image. The home is kept, since it is
  in the volume.
- A runner of another zuis version that speaks the same protocol is accepted, and zuisd logs both
  versions.

## Following the terminal live

The events socket keeps its contract (`SERVER-1`). For a bot with a runner, zuisd looks every
250 ms through the runner, as it looks at Herdr today. A `term.changed` message from the runner may
replace this later; it is not needed in 0.7.

## Proposed: what the spike before R2 adds

A throwaway spike ran the engine and the files through a dispatcher over a socket pair, with this
frame. It adds:

- **The body is nested**: `{ bot, kind, id?, seq?, body }`. Fields put flat beside `kind` collided
  with a field of a stat that is also named `kind`.
- **The gap rule**: the node sees a gap when `resume_from` is not the last `seq` it saw plus one.
  This also catches a runner that restarted and counts from 1 again. A node that restarted has no
  last `seq`, so it treats the first `bot.hello` as a gap. A gap is counted once per connection.
- **One error for an unknown bot**: a terminal call and a file call for a bot the runner does not
  have get the same `unknown_bot` error.
- **Timeouts on the real clock**: the 5 seconds a request waits are measured on the wall clock, not
  on a clock that tests can pause.
- **Engine types on the wire**: the engine kind travels as an owned value (or a closed list), and
  each `Key` has a wire name, so that the `TerminalEngine` calls can cross the connection.
- **An alternative to several stats**: `files.stamp(paths)` gives the sizes and times of several
  files in one request, in place of one `files.stat` each, for the status tick (`CORE-11`).

Still Proposed: the names of the messages in each group, the fields beside the frame, the uid in
`bot.hello` (`CORE-11`), and what the node does with a gap. The frame and the groups are decided
(above).
