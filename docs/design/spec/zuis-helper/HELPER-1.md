---
title: The helper and its protocol
status: draft
follows: [PRN-12]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

The helper is a small program that runs inside a runtime, one per bot. It gives the node that
bot's terminal (submit, keys, peek, resize, and what the web terminal needs to follow it live),
that bot's files (the transcript, the hook log, the files of its home) and its status (running or
exited). There is no shared disk between the node and the runtime.

The helper has no UI, no user auth, no database and no send log. It only does what the node asks.

It connects out to the node, with a token that is good for that one bot only. The container opens
no port.

The Local runtime has no helper (`CORE-11`).

## Proposed: the crate

`zuis-helper` is the binary and the protocol types, which the node uses too. Inside the runtime,
the helper drives a Herdr server with `zuis-herdr`, the same code the Local runtime uses, so
panes, keys and hints behave as they do on the node (`HERDR-1`, `HERDR-2`).

## Proposed: transport

- One WebSocket per bot, opened by the helper to the node.
- The helper takes the node's address from `ZUIS_NODE_URL`: `unix:<path>` for a socket that the
  runtime puts in the container, or `wss://<host>` for a runtime that can reach the node only
  over a network, such as a later pod.
- For `docker`, zuisd listens on `node/state/helper.sock` for helpers only. This listener serves
  the helper route and nothing else: a helper token is refused on the API, and an API credential
  is refused here.
- Every frame is one JSON text message.
- The node sends requests, each with an `id`, and the helper answers each one with that `id`.
- The helper also sends notices of its own: `hello` first, then `changed`.
- A file is sent as base64, at most 16 MiB a request, the limit of a Herdr answer (`HERDR-1`).

## Proposed: what the node can ask

| Request | Does |
| --- | --- |
| `find`, `start_session`, `stop_session`, `submit`, `send_keys`, `resize`, `peek` | the `TerminalEngine` call of the same name (`CORE-9`), on the Herdr in the runtime |
| `provision` | make the home: `git init`, the instruction file, `.gitignore` (`SERVER-4`) |
| `read`, `stat`, `list` | a file up to a size, its size and time, a folder's entries |
| `clear_hook_log` | empty the hook log before a start (`CORE-10`) |
| `status` | the helper's version, and whether Herdr answers |

A path must lie in the home, the agent's config directory or the hook log, after links are
resolved; anything else is refused. The helper writes nothing else.

## Proposed: the token

- zuisd makes a new token for a bot at each start of its runtime: 32 random bytes.
- It keeps only their sha256, in a table `helper_tokens` with one row per bot. A new token
  replaces the old one.
- The runtime hands the token to the helper as a read-only file, never in the environment or on
  a command line, so that it is not in `docker inspect`.
- The helper sends it in `Authorization: Bearer` when it connects.
- zuisd finds the bot by the token. A `hello` that names another bot closes the connection.
- The token is void when the bot is removed or started again. It is never accepted on the API.

The agent runs as the same user as the helper, so it can read the token. With it, it can only be
its own helper: show the node its own screen and files. This goes in `docs/limitations.md`.

## Proposed: connecting and reconnecting

- `hello` holds the protocol version, the helper's version and the bot's name.
- zuisd keeps one connection per bot. A new one replaces the old, which is closed.
- A helper that loses the connection tries again after 1 second, then twice as long each time,
  up to 30 seconds, for as long as it runs.
- A request waits 5 seconds for its answer, as a Herdr request does (`HERDR-1`).

While no helper is connected and the runtime runs:

- every call is the engine error `Unavailable` (`CORE-9`): the bot's reason is `unavailable` and
  its status `unknown`;
- a send is refused before anything is typed, with `engine_unavailable`, and the send log records
  it as `failed` (`SERVER-6`). Nothing is queued: 0.7 writes no `queued` row either.
- A send whose connection breaks after the request was written is `Lost`. Its outcome is
  `uncertain`, and so is its row in the send log (`CORE-4`).

## Proposed: versions

- The protocol has a version, a whole number. The node speaks exactly its own.
- A `hello` with another protocol version gets a close that names the version wanted. The bot is
  `unavailable`, with the reason in `detail`.
- The node starts every container from the image of its own version (`DOCKER-1`). So a version
  gap comes only from a container made before an upgrade.
- A stop and a start make the container again from the new image. The home is kept, since it is
  in the volume.
- A helper of another zuis version that speaks the same protocol is accepted, and zuisd logs both
  versions.

## Proposed: following the terminal live

The events socket keeps its contract (`SERVER-1`). For a bot with a helper, zuisd looks every
250 ms through the helper, as it looks at Herdr today. A `changed` notice from the helper may
replace this later; it is not needed in 0.7.
