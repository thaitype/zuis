---
title: Directories, start-up and shutdown
status: active
follows: [PRN-11]
---

How zuisd is configured is in `SERVER-9`; how it moves the files of 0.5 is in `SERVER-10`.

## Directories

Everything of zuisd is under `ZUIS_HOME`, by default `~/.zuis`. It has two parts, `control-plane/`
and `node/`. There is no control plane yet: zuisd uses `node/` only.

| What | Where |
| --- | --- |
| Config | `node/config/config.toml` |
| Database, lock, Herdr log, hook logs, signing key, JWKS file, client file | `node/state/`: `zuis.db`, `zuisd.lock`, `herdr.log`, `sessions/`, `token-key`, `oidc-jwks.json`, `client` |
| The socket of runners, the folders of each container, the credential files (`RUNNER-1`, `DOCKER-2`, `DOCKER-3`) | `node/state/`: `runner/node.sock`, `boxes/<box>/`, `secrets/` |
| Homes of new bots | `node/bots/` |

`ZUIS_HOME` must be an absolute path; a relative one stops zuisd, naming the variable. `HOME` must
be absolute. zuisd and `zuis` look for their own files under `ZUIS_HOME` only. A bot keeps the
absolute home path stored in its record, so a bot made before 0.6 keeps its home where it is.

The signing key is `token-key` in `node/state/`: 32 random bytes, mode 0600, made at the
first start and kept. Removing it ends every token of zuisd at the next start. The JWKS file and the
client file are there too, mode 0600, in a directory of mode 0700 (`SERVER-5`).

The folder of a bot's hook log comes from its runtime (`CORE-13`). For the local runtime the hook log
is `sessions/<pane label>.jsonl` in `node/state/`: the directory has mode 0700 and the file 0600;
a `docker` bot's is in its container (`DOCKER-1`). It is emptied at each start, and the Local
runtime removes it when the bot is removed (`CORE-6`).

## Start-up and shutdown

At start-up zuisd checks the flags and the auth variables (`SERVER-9`), moves the files of 0.5
(`SERVER-10`), loads the profiles, locks `node/state/` and loads the database (`SERVER-2`), makes
the signing key and the client `local` if they are missing (`SERVER-5`), asks each engine for its
version, makes the socket of runners (`RUNNER-1`), asks Docker (`DOCKER-1`), writes one line for
each runtime (`CORE-12`) and listens. An engine that does not answer does not stop it.

The socket of runners needs `node/state/` to be 0700. zuisd makes it so when the folder is its own,
and says so once. When it cannot, or the socket cannot be made, zuisd says why and starts without
it: every runtime with a runner is unavailable, and local bots work as before.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
