---
title: The Docker runtime
status: draft
follows: [PRN-12, PRN-10, PRN-13, PRN-14]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

The Docker runtime runs one bot per container in 0.7. A base image is added for it. The
container opens no port: the runner inside connects out to the node (`RUNNER-1`).

## The crate and Docker

`zuis-docker` speaks to the Docker Engine API on its socket: `DOCKER_HOST`, else
`/var/run/docker.sock`. At start zuisd asks Docker for its version. When Docker does not answer,
the runtime is unavailable: `GET /v1/runtimes` says why, a create with it is
`runtime_unavailable`, and zuisd still starts.

## Names

- A container and its volume have their own name, `zuis-box-<8 hex digits>`, made with the bot.
  Both carry the Docker labels `zuis.box`, `zuis.bot`, `zuis.label` and `zuis.prefix` (the prefix
  the names were made with, below), so the bot's labels find them as the lifecycle rules say
  (`CORE-11`).
- The record keeps the name in the column `box`, added in `0004_runtime.sql` with `runtime`
  (`CORE-11`).
- zuisd touches no container or volume without these labels.

## The prefix

`ZUIS_DOCKER_PREFIX` replaces the leading `zuis-` of every name zuisd gives in Docker; the tests use
`zuis-test-`.

## Proposed: the container

| What | How |
| --- | --- |
| Image | `ZUIS_DOCKER_IMAGE`, the user's image built from the base image; there is no default (see the image below) |
| Volume | one per container, holding the home folder of the container's user (see the layout below) |
| User, rights, network | see the hardening below |
| Node socket | the folder `node/state/runner/`, which holds only zuisd's `node.sock`, mounted at `/run/zuis/node/`; `ZUIS_NODE_URL` is `unix:/run/zuis/node/node.sock` (`RUNNER-1`) |
| Tokens | the container's own folder `node/state/boxes/<box>/tokens/`, with a file per bot of that container, mounted read-only at `/run/zuis/tokens/` (`RUNNER-1`), so no container sees another bot's token |
| Credentials | the container's own folder `node/state/boxes/<box>/secrets/`, mounted read-only at `/run/secrets/` (below) |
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

## The layout of the volume

The volume is mounted at the home folder of the container's user, its `HOME`, so that what the
agent keeps in its default places, such as `~/.claude` and `~/.claude.json`, is kept with the
volume. Inside it, zuis keeps the layout of a node, with `ZUIS_HOME` at `~/.zuis`:

| What | Where in the container |
| --- | --- |
| Each bot's home | `~/.zuis/node/bots/<name>`, stored in the record as the absolute path |
| Each bot's hook log | `~/.zuis/node/state/sessions/<label>.jsonl` (folder `0700`, file `0600`); the Docker runtime gives this folder as `hook_log_dir` (`CORE-11`) |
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
sees its container's volume, the mounts in the table above and nothing else of the node's disk, and
runs as a user without rights. It shares the host's kernel with the default Docker runtime. The
agent can read what is handed into its own container, such as its credential.

## The Docker runtime to use

`ZUIS_DOCKER_RUNTIME` names the runtime Docker runs the containers with, such as `runsc` (gVisor)
or a Kata runtime, for a stronger wall around the kernel. Unset, Docker's default is used. zuis
passes the name to Docker as it is and installs nothing. When Docker does not list it, the Docker
runtime is unavailable, and `GET /v1/runtimes` says why.

## A volume that can be copied whole

The sockets of zuis and Herdr live under `/run/zuis`, outside the volume. Everything else of the
bot is under its `HOME`, which is the volume. So a `tar` of the volume is the whole bot, which a
later export and import can use. Real Claude Code and Grok homes were checked: they hold no
sockets, and their links point inside `HOME`. A later export may skip what is not a plain file or
folder.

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

## One bot per container

0.7 builds one bot per container: a container is a sandbox that 0.7 gives to one bot, while the
Local runtime is already a shared sandbox (`PRN-13`, `CORE-11`). Several bots in one container are
designed below and not built in 0.7, and nothing in 0.7 needs a migration to add them.

## What 0.7 keeps so that sharing needs no migration

- **The volume is the container user's `HOME`, with the layout of a node** (above): each bot has its
  own `~/.zuis/node/bots/<name>` and its own hook log under `~/.zuis/node/state/sessions/`. A second
  bot gets folders beside the first, so no path of the first bot moves.
- **The container has its own name and label**: `zuis-box-<8 hex digits>` and the label `zuis.box`
  (see names above), and the record keeps the name in a column `box` in `0004_runtime.sql`. A
  container that outlives its first bot then needs no rename, and no new column is added later.
- **One runner per container**, and every message carries `bot` (`RUNNER-1`). A second bot is one
  more connection to the same runner, with no change to the protocol.
- **Tokens in a mounted folder**, one file per bot (`RUNNER-1`). A file can be added to a running
  container; a mount cannot. Where the credentials are kept is still proposed (below).

## Proposed: designed, not built in 0.7: a shared sandbox

- **Joining.** A create names a `docker` bot whose container the new bot joins. The field and the
  flag are left to that version.
- **Joining a running container**: zuisd adds the bot's token and credential files to the mounted
  folders.
- **The container lives while any bot is in it.** A stop stops the container only when no other bot
  in it is started. `zuis rm` keeps the bot's home folder, and only the last bot's `rm` removes the
  container. A missing volume or container makes every bot in it `gone`. A new image waits until no
  bot in it is started.
- **Shared things.** The agents' default config is shared, as it is between the bots of one node:
  a sign-in in one bot's terminal signs in every bot of that agent in the container. A send names
  its bot with `ZUIS_BOT`, which must be one of the runner's bots, so `from_bot` stays a label.
- **Shown.** A bot shows the other bots in its container. `sandboxed` then means kept apart from the
  node, not from those bots; every bot in a container runs as the same uid.
- **The limitation.** Bots that share a container can read and change each other's files, their
  agents' sign-in and their runner tokens: the user's choice and risk.

## Not in 0.7

- Export and import of a bot's home. The volume can already be copied whole (above), so that it can
  be added later.
- Limits on where a container connects out.

## Hooks

The hook of `claude-code` (`CORE-10`) appends to the bot's hook log, in the folder the Docker
runtime gives as `hook_log_dir` (`CORE-11`), in zuis's state inside the container (above). The node
reads only the bytes added since its last read (`files.read`), and empties the log before a start
(`files.clear_hook_log`). Nothing in the container reaches the node except the runner.

## The agent's sign-in

Both ways are supported:

- **A credential handed into the container.** The agent starts signed in, with no sign-in in the
  terminal.
- **A sign-in in the terminal.** The user signs the agent in once per bot, in the bot's terminal
  in the web UI. The agent's config directory is in the bot's volume, so the sign-in lasts
  while the container is made again.

The node's own config directory is never mounted into a container.

What was tried in a container:

| | Claude Code | Grok |
| --- | --- | --- |
| Credential | `CLAUDE_CODE_OAUTH_TOKEN`, made with `claude setup-token`, and a seeded `.claude.json` | `XAI_API_KEY` |
| Result | proven with a real token: one prompt answered, and the terminal UI starts signed in with no sign-in or trust screen; two containers that share one read-only token file answer at the same time; the token is in neither `docker inspect` nor any file under the home | works, tried with a stand-in key |
| Subscription sign-in | through the token above | a sign-in handed into the container did not work; it is done in the terminal |
| Not proven | sharing one token for days (expiry, revocation, rate limits), tool use and long sessions | a real key |

## Handing in the credential

- A credential is a file per profile, which a bot can override with its own.
- The file is mounted read-only into the container, and read into the agent's variable right
  before the agent starts. It is never given with `docker run -e`.
- This keeps the credential out of `docker inspect`, not from the bot: the agent can read the
  mounted file and its own environment.
- When zuis hands Claude Code a token, it also sets `hasCompletedOnboarding` in the agent's
  `.claude.json`, through `bot.prepare` at every start (`RUNNER-1`): an option of the provider,
  which zuis may set (`PRN-14`). Trusting a folder stays the user's answer (`PRN-3`).

## Proposed: where the credential is kept

- The files are kept in `ZUIS_HOME/node/state/secrets/<profile>/` (folder `0700`, files `0600`),
  and a bot's own in a folder of the bot.
- A container gets its own folder, `node/state/boxes/<box>/secrets/`, mounted read-only at
  `/run/secrets/`, with a file per credential it needs, so that a later shared container can add a
  file without a new mount (see above).

## The image

0.7 publishes no image, and zuis installs no agent program in one. `docker/runtime/Dockerfile` is
in the repository, and the user builds the base image from it with one `docker build`. The user
then writes a Dockerfile `FROM` the base image that installs the agent programs they use, and sets
`ZUIS_DOCKER_IMAGE` to the image it builds.

- zuis has no default image. Until `ZUIS_DOCKER_IMAGE` is set, the Docker runtime is unavailable,
  and `GET /v1/runtimes` says why.
- A start whose agent command is not in the image fails with an error that says so.
- The node accepts only a runner of its own version (`RUNNER-1`), so both images are built again
  after an upgrade.

## Proposed: what the image holds

- What the base image holds: a slim Debian base, `zuis-runner`, Herdr, `git`, `bash`,
  `ca-certificates`, and the user `zuis`, whose home folder `/home/zuis` is its `HOME`.
- The base image is built from the source tree of the same zuis version, and tagged
  `zuis-runtime-base:<version>`.

## Proposed: later runtimes

Nothing here is needed by the node core: the volume is one claim of storage, the token one file,
and the runner reaches the node by `ZUIS_NODE_URL`. A runtime with one pod per bot can give the
same three things.

## Tests

| Runs | Without Docker | With Docker |
| --- | --- | --- |
| What | the adapter's contract against the Local runtime and a fake runtime; the runner and the node over a socket pair, the runner with a fake engine; the request sent to a fake Docker API; the migration of a 0.6 `zuis.db`; the `runtime` field in the API and the CLI | the base image built, and a test image from it with a fake agent program; a bot made, started, sent a message, read, stopped and removed in a container; a runner that reconnects; a version gap |
| Agent | a fake agent | a fake agent program in the test image, since a real one needs a sign-in |
| When | every test run | only when `ZUIS_TEST_DOCKER=1` |
| Leaves | nothing | nothing: names start with `zuis-test-`, and the clean-up removes only those |
