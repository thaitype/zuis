---
title: The Docker runtime
status: draft
follows: [PRN-12, PRN-10]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

The Docker runtime runs one bot per container. A container image is added for it. The container
opens no port: the helper inside connects out to the node (`HELPER-1`).

## Proposed: the crate and Docker

`zuis-docker` speaks to the Docker Engine API on its socket: `DOCKER_HOST`, else
`/var/run/docker.sock`. At start zuisd asks Docker for its version. When Docker does not answer,
the runtime is unavailable: `GET /v1/runtimes` says why, a create with it is
`runtime_unavailable`, and zuisd still starts.

## Proposed: names

- A bot's container and its volume are named after its label, `zuis-<bot>-<8 hex digits>`
  (`CORE-2`). Both carry the Docker labels `zuis.bot` and `zuis.label`.
- zuisd touches no container or volume without both labels.
- `ZUIS_DOCKER_PREFIX` replaces the leading `zuis-`; the tests use `zuis-test-`.

## Proposed: the container

| What | How |
| --- | --- |
| Image | `ZUIS_DOCKER_IMAGE`, by default `zuis-runtime:<zuis version>` |
| Volume | one per bot, at `/zuis`: `home/` (the bot's home), `config/` (the agent's config directory), `hook.jsonl` (the hook log) |
| User | a user of the image that is not root |
| Rights | no privileged mode, all capabilities dropped, `no-new-privileges`, no Docker socket |
| Network | Docker's default network, out only; no port is published |
| Node socket | `node/state/helper.sock` mounted at `/run/zuis/node.sock` |
| Token | a file mounted read-only at `/run/zuis/token` (`HELPER-1`) |
| Limits | none set by zuis in 0.7 |

The bot's home in its record is `/zuis/home`, the path inside the container.

## Proposed: the lifecycle

- **Create** makes the volume, then the record, as `created`. A failure removes the volume again.
- **The first start** makes the container. zuisd waits up to 30 seconds for the helper's `hello`
  (`start_timeout` otherwise), asks it to make the home (`provision`, `HELPER-1`), then starts the
  agent as `CORE-6` says.
- **A later start** starts the container again. It is made again from the current image when its
  image is another.
- **Stop** stops the agent as `CORE-6` says, then the container, with 10 seconds to end.
- **Remove** removes the container and voids its token. Its volume is kept, as a home is kept
  (`PRN-10`). The answer names the volume, which the user can remove with Docker.

## Proposed: hooks

The hook of `claude-code` (`CORE-10`) appends to `/zuis/hook.jsonl` inside the container. The
node reads it through the helper (`read`), and empties it before a start (`clear_hook_log`).
Nothing in the container reaches the node except the helper.

## Proposed: the agent's sign-in

The agent's config directory is in the bot's volume, so it lasts while the container is made
again. The user signs the agent in once, in the bot's terminal in the web UI. Nothing of the
node's own config directory is mounted.

## Proposed: the image

- `docker/runtime/Dockerfile` in the repository.
- What it holds: a slim Debian base, `zuis-helper`, Herdr, `git`, `bash`, `ca-certificates`, and
  the agent programs Claude Code and Grok.
- The image is built from the source tree of the same zuis version, and tagged
  `zuis-runtime:<version>`.
- 0.7 publishes no image. The user builds it, with one documented `docker build`, because the
  terms of the agent programs and of Herdr must be checked before anyone hands one out.

## Proposed: later runtimes

Nothing here is needed by the node core: the volume is one claim of storage, the token one file,
and the helper reaches the node by `ZUIS_NODE_URL`. A runtime with one pod per bot can give the
same three things.

## Proposed: tests

| Runs | Without Docker | With Docker |
| --- | --- | --- |
| What | the adapter's contract against the Local runtime and a fake runtime; the helper and the node over a socket pair, the helper with a fake engine; the request sent to a fake Docker API; the migration of a 0.6 `zuis.db`; the `runtime` field in the API and the CLI | the image built; a bot made, started, sent a message, read, stopped and removed in a container; a helper that reconnects; a version gap |
| Agent | a fake agent | a fake agent program in the image, since a real one needs a sign-in |
| When | every test run | only when `ZUIS_TEST_DOCKER=1` |
| Leaves | nothing | nothing: names start with `zuis-test-`, and the clean-up removes only those |
