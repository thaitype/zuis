---
title: The runner and its protocol
status: draft
follows: [PRN-12, PRN-13]
---

A draft for 0.7, now built. The rest of this page says what the code does.

The runner is a small program that runs inside a runtime, one in each container; in 0.7 a container
holds one bot (`DOCKER-1`, `PRN-13`). It gives the node its bot's terminal (submit, keys, peek,
resize, and what the web terminal needs to follow it live), what the agent's files say (the turns of
a conversation, the list of sessions, the facts the status needs), the hook log and the files of
its home, and its status (running or exited). There is no shared disk between the node and the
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

Inside the runtime, the runner uses `HerdrEngine`, `DiskFiles` and the `SessionStore` of
`zuis-claude` and `zuis-grok`, the same code the node uses for the Local runtime (`CORE-11`), so
panes, keys, hints, file reads and the reading of transcripts behave as they do on the node
(`HERDR-1`, `HERDR-2`). The runner adds a dispatcher, which turns each message into a call of
them. The node's side is `RemoteEngine`, `RemoteFiles` and `RemoteSessions`. The wire types are
shared by both.

## Messages

The protocol is two-way from the start.

- Every message is framed `{ bot, kind, id?, seq?, body }`. What the message carries always sits in
  `body`, never beside the fields of the frame: in the spike before R2, a stat's own field `kind`
  collided with the frame's.
- `kind` names the message, in groups: `term.*` for the terminal, `files.*` for raw files,
  `session.*` for what the agent's files say, and `bot.*` for the bot and the runner.
- An answer carries the `id` of its request. The runner may also send a message nobody asked for.
- `seq` numbers the messages a side sends unasked, so that the other side can see a gap.
- On a reconnect, `bot.hello` carries `resume_from`.
- A call for a bot the runner does not have gets one error, `unknown_bot`, in every group.
- The engine kind is sent as a closed list of names, and each `Key` of `CORE-9` has a name on the
  wire, so that every `TerminalEngine` call can cross.

## The crate

`zuis-runner` is the binary. The wire types are in `zuis-runner-proto`, which the node uses too
(`CORE-11`).

## Transport

- One WebSocket per bot, opened by the runner to the node.
- The runner takes the node's address from `ZUIS_NODE_URL`: `unix:<path>` for a socket that the
  runtime puts in the container, or `wss://<host>` for a runtime that can reach the node only
  over a network, such as a later pod. 0.7 serves only `unix:`; a `wss://` address is refused.
- For `docker`, zuisd listens on `node/state/runner/node.sock` for runners only. This listener
  serves the runner route and nothing else: a runner token is refused on the API, and an API
  credential is refused here.
- The folder `node/state/runner/` is mounted into the container at `/run/zuis/node/`, and
  `ZUIS_NODE_URL` is `unix:/run/zuis/node/node.sock`. A folder is mounted, not the socket file: a
  socket file mounted on its own keeps its old inode, so a runner could never reconnect after zuisd
  restarts. The folder holds nothing else.
- The socket is `0666` and its folder `0755`, so that the container's user can reach it whatever
  its uid; `node/state/` stays `0700`, which keeps the other users of the node out (`SERVER-3`).
- Every frame is one JSON text message, framed as above.
- The runner sends `bot.hello` first. Later it may send `term.changed` unasked.
- A part of a file (`files.read`) is sent as base64, at most 16 MiB a request, the limit of a Herdr
  answer (`HERDR-1`). No whole file of the agent crosses: a `session.*` answer carries only its
  result.

## What the node can ask

Each name is the call it makes, in its group.

| Request | Does |
| --- | --- |
| `term.find`, `term.check`, `term.ensure_running`, `term.start_session`, `term.stop_session`, `term.submit`, `term.send_keys`, `term.resize`, `term.peek` | the `TerminalEngine` call of the same name (`CORE-9`), on the Herdr in the runtime |
| `session.exists`, `session.list`, `session.transcript`, `session.stamp`, `session.current`, `session.resumable` | the `SessionStore` call of the same name, run in the runtime by the agent's reader (`CORE-11`); the answer is the result. `session.current` and `session.resumable` read the hook log in the runtime themselves, and take no log in their body |
| `files.realpath`, `files.stat`, `files.list`, `files.read` | the `BotFiles` calls (`CORE-11`): a resolved path; an lstat with a type; entries with their stat; a part of a file from an offset, at most 16 MiB |
| `files.clear_hook_log` | empty the hook log before a start (`CORE-10`) |
| `bot.provision` | make the home: `git init`, the instruction file, `.gitignore` (`SERVER-4`) |
| `bot.prepare { config_dir, seed_claude_onboarding }` | sent by zuisd at every start, before the agent starts. `config_dir` is the agent's config directory for this start, which the file calls may then reach. `seed_claude_onboarding` is the path of the `.claude.json` to merge into, or absent: the sender names the file (`<config dir>/.claude.json` when the profile sets the folder, else `~/.claude.json`), and the runner writes the file it is given and takes no other path. It merges `hasCompletedOnboarding: true` and, when there is none, a `lastOnboardingVersion`, keeping every other key; it sets no folder trust (`PRN-3`, `PRN-14`) |
| `bot.status` | the runner's version, and whether Herdr answers |

The runner also sends one request of its own, `bot.send { to, text }`: a send of its bot's
`zuis send`, which the node runs as `POST /v1/bots/{name}/messages` with `from_bot` set to the bot
(above). The answer is `{ status, body }`, the node's HTTP answer as it is, which the runner hands to
`zuis`.
The bot's `zuis` reaches the runner on a socket inside the runtime, `/run/zuis/runner.sock`, given
in `ZUIS_URL` as `unix:/run/zuis/runner.sock` (`CLI-1`). There the runner takes
`POST /v1/bots/{name}/messages` with a `text`, and nothing else: any other request is 403. A
`from_bot` in the body is not taken.

A path must lie in the home, the agent's config directory or the folder of the hook logs, after
links are resolved; anything else is refused. The runner writes only three things: the emptied hook
log (`files.clear_hook_log`), the home at the first start (`bot.provision`), and the merge of
`bot.prepare`, in the file the node names, which may lie outside the home (`~/.claude.json`).

## The runner's environment

The runner reads its settings from its environment, all named in `zuis_runner_proto::paths`:
`ZUIS_BOT`, `ZUIS_NODE_URL`, `ZUIS_TOKEN_FILE` (the path of its token file) and `ZUIS_HOME` (the zuis
home in the runtime, `DOCKER-1`) are required; `ZUIS_RUNTIME_DIR` (by default `/run/zuis`) is for
tests. The runner's own socket and the folder of Herdr's sockets are in the runtime folder, never
under the home.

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

- `bot.hello` is the runner's first frame, within 10 seconds of connecting. It holds the protocol
  version, the runner's version, the bot's name, the uid the runner runs as, and `resume_from`, the
  next `seq` the runner will send. Its answer is empty. 0.7 does not use the uid (`CORE-11`).
- The node sees a gap when `resume_from` is not the last `seq` it saw plus one. This also catches a
  runner that restarted and counts from 1 again. A node that restarted has no last `seq`, so it
  treats the first `bot.hello` as a gap. A gap makes the node read the bot's state again, and is
  counted once per connection.
- After a gap the node asks `bot.status` again, and nothing else: it keeps no state of the runner
  to refresh, since every call asks the runner.
- zuisd keeps one connection per bot. A new one replaces the old, which is closed.
- A runner that loses the connection tries again after 1 second, then twice as long each time,
  up to 30 seconds, for as long as it runs.
- A request waits 5 seconds for its answer, as a Herdr request does (`HERDR-1`), and
  `bot.provision` 30 seconds. The wait is measured on the wall clock, not on a clock that tests can
  pause.

While no runner is connected and the runtime runs:

- every call is the engine error `Unavailable` (`CORE-9`): the bot's reason is `unavailable` and
  its status `unknown`;
- a send is refused before anything is typed, with `engine_unavailable`, and the send log records
  it as `failed` (`SERVER-6`). Nothing is queued: 0.7 writes no `queued` row either.
- A send whose connection breaks after the request was written is `Lost`. Its outcome is
  `uncertain`, and so is its row in the send log (`CORE-4`).

## Versions

- The protocol has a version, a whole number. The node speaks exactly its own.
- The node accepts only a runner of its own zuis version. A `bot.hello` with another protocol
  version or another runner version gets an error that names the version wanted, then a close. The
  bot is `unavailable` until a runner of the right version says hello, and a start that meets it
  fails with `start_timeout`, naming the reason.
- 0.7 publishes no image: the user builds it from the same source (`DOCKER-1`), and the node starts
  every container from the image of its own version. So a version gap comes only from a container
  made before an upgrade, or an image not built again.
- A stop and a start make the container again from the new image. The home is kept, since it is
  in the volume.

## Following the terminal live

The events socket keeps its contract (`SERVER-1`). For a bot with a runner, zuisd looks every
250 ms through the runner, as it looks at Herdr today. A `term.changed` message from the runner may
replace this later; it is not needed in 0.7.

## The bodies

The fields in the `body` of each message are the types of `crates/zuis-runner-proto/src/calls.rs`,
one request and one answer type per `kind`. A body is always an object; one with nothing in it is
`{}`.
