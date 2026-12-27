---
title: "The Docker runtime: availability, names and lifecycle"
status: active
follows: [PRN-12, PRN-10, PRN-13, PRN-14]
---

The Docker runtime runs one bot per container. The container opens no port: the runner inside
connects out to the node (`RUNNER-1`). The rest of the runtime is in its own specs:

- `DOCKER-2`: the container and what it keeps apart;
- `DOCKER-3`: credentials and sign-in in a container;
- `DOCKER-4`: the image;
- `DOCKER-5`: a container shared by several bots (draft).

## When the runtime can be used

`zuis-docker` speaks to the Docker Engine API on its socket: `DOCKER_HOST`, else
`/var/run/docker.sock`. Only a unix socket is taken. At start zuisd asks Docker for its version, its
info and the image. The runtime is unavailable when any of these is true:

- Docker does not answer, or is too old;
- `ZUIS_DOCKER_IMAGE` is not set, or the image is not on the host;
- the image's user is root (`DOCKER-2`);
- `ZUIS_DOCKER_RUNTIME` names a runtime Docker does not have.

Then `GET /v1/runtimes` says why, a create or a start with it is `runtime_unavailable`, and zuisd
still starts (`SERVER-3`). A runtime that was unavailable is asked again at a later request, so
Docker that comes up later needs no restart of zuisd.

## Names and labels

- A container and its volume have their own name, made with the bot and kept in the record's
  column `box` (`CORE-11`). Both carry Docker labels for the box, the bot, its label and the
  prefix, and the bot's labels find them every time (`CORE-11`).
- zuisd touches no container or volume without these labels and its own prefix.
- `ZUIS_DOCKER_PREFIX` replaces the leading `zuis-` of every name zuisd gives in Docker.

## The volume

The volume is mounted at the home folder of the container's user, its `HOME`, so that what the
agent keeps in its default places is kept with the volume. Inside it, zuis keeps the layout of a
node, with `ZUIS_HOME` at `~/.zuis`: each bot's home is under `node/bots/`, and its hook log under
`node/state/sessions/`, which the runtime gives as `hook_log_dir` (`CORE-13`). The hook log is
never in the agent's folders.

A bot in a container runs by the same rules as a bot of the Local runtime: it has an ordinary home
(`SERVER-4`), and the agent uses its default config directory. For Claude Code,
`CLAUDE_CONFIG_DIR` is set only when the profile names one, as a path relative to the bot's home.
zuisd's own environment does not reach the container, and a profile that names a path of zuisd's
machine is refused at create and at start (`profile_not_for_runtime`, `CORE-11`).

The sockets of zuis and Herdr live outside the volume (`DOCKER-2`), and everything else of the bot
is under its `HOME`. So a `tar` of the volume is the whole bot, which a later export and import can
use. A later export may skip what is not a plain file or folder.

## The lifecycle

- **Create** makes the volume, then the record, as `created`. A failure removes the volume again.
- **The first start** makes the container and waits for the runner's `bot.hello`; without it in
  time the start is `start_timeout`, and the container is stopped. The runner then makes the home
  (`RUNNER-1`), and the agent starts as `CORE-6` says.
- **Every start** writes the container's token and credential folders again and prepares the agent
  through the runner (`RUNNER-1`, `DOCKER-3`).
- **A later start** starts the container again. A container made from another image than the one
  `ZUIS_DOCKER_IMAGE` now names is made again; the volume stays.
- Docker never restarts a container by itself.
- **Stop** stops the agent as `CORE-6` says, then the container, with 10 seconds to end.

## Removing a bot

`zuis rm` on a `docker` bot removes its container, its folders on the node and its runner token.
Its volume is kept, as a home is kept (`PRN-10`), and the answer names the volume and says whether
it was kept or was already gone. A bot whose runtime is `gone` can be removed (`CORE-3`). There is
no `--purge`.

## One bot per container

A container is a sandbox given to one bot, while the Local runtime is already a shared sandbox
(`PRN-13`, `CORE-11`). Several bots in one container are designed in `DOCKER-5`, and what is built
now needs no migration to add them:

- **The volume has the layout of a node** (above). A second bot gets folders beside the first, so
  no path of the first bot moves.
- **The container has its own name and label**, kept in `box`. A container that outlives its first
  bot needs no rename, and no column is added later.
- **One runner per container**, and every message carries `bot` (`RUNNER-1`). A second bot is one
  more connection to the same runner.
- **Tokens and credentials are files in mounted folders**, one per bot (`DOCKER-2`). A file can be
  added to a running container; a mount cannot.

## Not in 0.7

- Export and import of a bot's home. The volume can already be copied whole (above).
- Limits on where a container connects out.
- Other runtimes. The node core needs nothing more: the volume is one claim of storage, the token
  one file, and the runner reaches the node by `ZUIS_NODE_URL`. A runtime with one pod per bot can
  give the same three things.
