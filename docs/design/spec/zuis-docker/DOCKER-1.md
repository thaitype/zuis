---
title: The Docker runtime
status: draft
follows: [PRN-12, PRN-10]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

The Docker runtime runs one bot per container. A container image is added for it. The container
opens no port: the runner inside connects out to the node (`RUNNER-1`).

## The crate and Docker

`zuis-docker` speaks to the Docker Engine API on its socket: `DOCKER_HOST`, else
`/var/run/docker.sock`. At start zuisd asks Docker for its version. When Docker does not answer,
the runtime is unavailable: `GET /v1/runtimes` says why, a create with it is
`runtime_unavailable`, and zuisd still starts.

## Proposed: names

- A bot's container and its volume are named after its label, `zuis-<bot>-<8 hex digits>`
  (`CORE-2`). Both carry the Docker labels `zuis.bot` and `zuis.label`.
- zuisd touches no container or volume without both labels.

## The prefix

`ZUIS_DOCKER_PREFIX` replaces the leading `zuis-` of every name zuisd gives in Docker; the tests use
`zuis-test-`.

## Proposed: the container

| What | How |
| --- | --- |
| Image | `ZUIS_DOCKER_IMAGE`, by default `zuis-runtime:<zuis version>` |
| Volume | one per bot, holding the home folder of the container's user (see the layout below) |
| User, rights, network | see the hardening below |
| Node socket | `node/state/runner.sock` mounted at `/run/zuis/node.sock` |
| Token | a file mounted read-only at `/run/zuis/token` (`RUNNER-1`) |
| The bot's `zuis` | `ZUIS_URL` names the runner's socket, `/run/zuis/runner.sock`, for sends only (`RUNNER-1`) |
| Limits | none set by zuis in 0.7 |

## The same rules as on the node

Inside a container a bot runs by the same rules as a bot of the Local runtime (`CORE-6`, `CORE-10`,
`SERVER-3`, `CORE-11`):

- The bot has an ordinary home, made as `SERVER-4` says.
- The agent uses its default config directory. For Claude Code, `CLAUDE_CONFIG_DIR` is set only
  when the profile names one; zuisd's own environment does not reach the container.
- The hook log is in zuis's own state inside the container, as `node/state/sessions/<label>.jsonl`
  is on the node, never in the agent's folders.

## Proposed: the layout of the volume

The volume is mounted at the home folder of the container's user, `/home/zuis`, so that what the
agent keeps in its default places, such as `~/.claude` and `~/.claude.json`, is kept with the
volume. Inside it, zuis keeps the layout of a node, with `ZUIS_HOME` at `~/.zuis`:

| What | Where in the container |
| --- | --- |
| The bot's home | `~/.zuis/node/bots/<name>`, stored in the record as the absolute path |
| The hook log | `~/.zuis/node/state/sessions/<label>.jsonl` (folder `0700`, file `0600`) |
| The agent's config | where the agent puts it by default, or the profile's directory |

## The hardening of the container

Every container zuisd makes has:

- a user of the image that is not root;
- all capabilities dropped, and no privileged mode;
- `no-new-privileges`;
- no published port, and no Docker socket.

The network is Docker's default network. The container is not limited in what it reaches outside.
zuis sets no CPU or memory limit in 0.7.

## What the container keeps apart

The Docker runtime is sandboxed, whatever Docker runtime it uses (`CORE-11`, Proposed): the agent
sees its own volume, the mounts in the table above and nothing else of the node's disk, and runs as
a user without rights. It shares the host's kernel with the default Docker runtime. The agent can
read what is handed into its own container, such as its credential.

## The Docker runtime to use

`ZUIS_DOCKER_RUNTIME` names the runtime Docker runs the containers with, such as `runsc` (gVisor)
or a Kata runtime, for a stronger wall around the kernel. Unset, Docker's default is used. zuis
passes the name to Docker as it is and installs nothing. When Docker does not list it, the Docker
runtime is unavailable, and `GET /v1/runtimes` says why.

## A volume that can be copied whole

zuis puts plain files and folders only in the volume: no sockets, no device files and no links that
point outside it. The sockets of zuis and Herdr live under `/run/zuis`, outside the volume. So a
`tar` of the volume is a whole bot, which a later export and import can use. What an agent writes
in its own folders is the agent's (`CORE-11`), and has not been checked.

## Proposed: the lifecycle

- **Create** makes the volume, then the record, as `created`. A failure removes the volume again.
- **The first start** makes the container. zuisd waits up to 30 seconds for the runner's `bot.hello`
  (`start_timeout` otherwise), asks it to make the home (`bot.provision`, `RUNNER-1`), then starts
  the agent as `CORE-6` says.
- **A later start** starts the container again. It is made again from the current image when its
  image is another.
- **Stop** stops the agent as `CORE-6` says, then the container, with 10 seconds to end.

## Removing a bot

`zuis rm` on a `docker` bot removes its container and its runner token. Its volume is kept, as a
home is kept (`PRN-10`), and the answer names the volume. There is no `--purge` in 0.7.

## Not in 0.7

- Export and import of a bot's home. The volume can already be copied whole (above), so that it can
  be added later.
- Limits on where a container connects out.

## Proposed: hooks

The hook of `claude-code` (`CORE-10`) appends to the bot's hook log in zuis's state inside the
container (above). The node reads it through the runner (`files.read`), and empties it before a
start (`files.clear_hook_log`). Nothing in the container reaches the node except the runner.

## The agent's sign-in

Both ways are supported:

- **A credential handed into the container.** The agent starts signed in, with no sign-in in the
  terminal.
- **A sign-in in the terminal.** The user signs the agent in once per bot, in the bot's terminal
  in the web UI. The agent's config directory is in the bot's volume, so the sign-in lasts while
  the container is made again.

The node's own config directory is never mounted into a container.

What was tried in a container:

| | Claude Code | Grok |
| --- | --- | --- |
| Credential | `CLAUDE_CODE_OAUTH_TOKEN`, made with `claude setup-token`, and a seeded `.claude.json` | `XAI_API_KEY` |
| Result | proven with a real token: one prompt answered, and the terminal UI starts signed in with no sign-in or trust screen; two containers that share one read-only token file answer at the same time; the token is in neither `docker inspect` nor any file under the home | works, tried with a stand-in key |
| Subscription sign-in | through the token above | a sign-in handed into the container did not work; it is done in the terminal |
| Not proven | sharing one token for days (expiry, revocation, rate limits), tool use and long sessions | a real key |

## Proposed: handing in the credential

- One file per profile, which a bot can override with its own, kept in
  `ZUIS_HOME/node/state/secrets/<profile>/` (folder `0700`, files `0600`).
- The file is mounted read-only at `/run/secrets/<name>`, and read into the agent's variable right
  before the agent starts. It is never given with `docker run -e`.
- This keeps the credential out of `docker inspect`, not from the bot: the agent can read the
  mounted file and its own environment.

## The image

0.7 publishes no image. `docker/runtime/Dockerfile` is in the repository, and the user builds the
image with one `docker build`. Before zuis hands out an image, the terms of each agent program in
it and of Herdr are checked.

## Proposed: what the image holds

- What it holds: a slim Debian base, `zuis-runner`, Herdr, `git`, `bash`, `ca-certificates`, and
  the agent programs Claude Code and Grok.
- The image is built from the source tree of the same zuis version, and tagged
  `zuis-runtime:<version>`.

## Proposed: later runtimes

Nothing here is needed by the node core: the volume is one claim of storage, the token one file,
and the runner reaches the node by `ZUIS_NODE_URL`. A runtime with one pod per bot can give the
same three things.

## Tests

| Runs | Without Docker | With Docker |
| --- | --- | --- |
| What | the adapter's contract against the Local runtime and a fake runtime; the runner and the node over a socket pair, the runner with a fake engine; the request sent to a fake Docker API; the migration of a 0.6 `zuis.db`; the `runtime` field in the API and the CLI | the image built; a bot made, started, sent a message, read, stopped and removed in a container; a runner that reconnects; a version gap |
| Agent | a fake agent | a fake agent program in the image, since a real one needs a sign-in |
| When | every test run | only when `ZUIS_TEST_DOCKER=1` |
| Leaves | nothing | nothing: names start with `zuis-test-`, and the clean-up removes only those |
