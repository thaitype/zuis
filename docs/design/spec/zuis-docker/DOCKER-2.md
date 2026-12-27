---
title: The container and what it keeps apart
status: active
follows: [PRN-12, PRN-13]
---

## What every container has

- A user of the image that is not root. zuisd sets no user, and an image whose user is root, by
  name, by uid 0 or by none at all, makes the runtime unavailable (`DOCKER-1`).
- All capabilities dropped, no privileged mode, and `no-new-privileges`.
- An init as the first process, which passes the stop signal on to the runner.
- No published port, and no Docker socket: zuisd refuses to mount a path named like one.
- Docker's default network. The container is not limited in what it reaches outside.
- No CPU or memory limit set by zuis.

## What is handed in

- **The node's socket for runners**: its folder is mounted read-only, not the socket file
  (`RUNNER-1` says why).
- **Tokens and credentials**: read-only files in the container's own folders on the node, so that
  no container sees another bot's token or credential. Neither is ever in the environment Docker
  is given (`RUNNER-1`, `DOCKER-3`).
- **A tmpfs at `/run/zuis`**, owned by the image's user, mode `0700`, holds the sockets of the runner and of
  Herdr, outside the volume.
- **The runner's environment** names the node, its token file, the bot and `ZUIS_HOME`, and no
  credential (`RUNNER-1`). The bot's `zuis` gets `ZUIS_URL` naming the runner's socket, for sends
  only (`CORE-8`).

## The user of the image

The uid of the image's user is known before the first start, so that a bot shows it (`CORE-12`) and
the files zuisd hands in get the right modes. A user given by name is looked up in the image's own
files, through a container that is made and never started, so nothing of the image runs. The
answer is read again for an image built again under the same name. A name that cannot be resolved
leaves the uid unknown; a name that comes to uid 0 is root, and refused.

## The modes of what is handed in

The container's folders on the node are private (`0700` and `0600`) only when the image's uid is
zuisd's uid and Docker maps no user namespace. Otherwise they are `0755` and `0644`, so that the
container's user can read them. `node/state/` stays `0700` on the host, which keeps the other users
of the node out (`SERVER-3`).

## What the container keeps apart

The Docker runtime is sandboxed, whatever Docker runtime it uses (`CORE-12`): the agent sees its
container's volume, the folders handed in above and nothing else of the node's disk, and runs as a
user without rights. Nothing in the container reaches the node but the runner's connection. It
shares the host's kernel with the default Docker runtime. The agent can read what is handed into
its own container, such as its token and its credential (`docs/limitations.md`).

## The Docker runtime to use

`ZUIS_DOCKER_RUNTIME` names the runtime Docker runs the containers with, such as `runsc` (gVisor)
or a Kata runtime, for a stronger wall around the kernel. Unset, Docker's default is used. zuis
passes the name to Docker as it is and installs nothing. A name Docker does not list makes the
runtime unavailable (`DOCKER-1`).
