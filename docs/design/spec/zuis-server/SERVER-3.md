---
title: Start-up, configuration, directories and shutdown
status: active
follows: [PRN-11]
---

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

### Moving the files of 0.5

0.5 kept its files in `$XDG_CONFIG_HOME/zuis` (`config.toml`, `client`) and `$XDG_STATE_HOME/zuis`
(the rest), by default under `~/.config` and `~/.local/state`. zuisd moves them into `node/`
itself at start, before it reads `config.toml` or takes its lock. The move code is removed at 1.0.

- It first takes the lock of the old state directory. A 0.5 zuisd that still runs holds it, and
  zuisd stops without moving anything.
- It moves each file that exists by a rename. Across file systems it copies, syncs, then removes
  the old file.
- A file that is both in the old place and in the new one stops zuisd, naming both paths. Nothing
  is overwritten.
- The old hook logs (`sessions/*.jsonl` in the old state directory) are removed, not moved, since
  they are emptied at each start; so the old folder can be emptied.
- It prints one line for each file moved, and removes an old `zuis` folder that is left empty.
  Anything else left in one keeps the folder, and zuisd names it.
- Bot homes are never moved, also those under `$XDG_DATA_HOME/zuis/bots`.

The move reads `XDG_CONFIG_HOME` and `XDG_STATE_HOME` by the rules of 0.5 (a relative one is
ignored). Nothing else reads `XDG_STATE_HOME` or `XDG_DATA_HOME`. `XDG_CONFIG_HOME` still places
the socket of Herdr (`HERDR-3`).

## Configuration

`config.toml` has `[profiles.<name>]` tables with `kind`, `command`, and optionally
`description`, `model` and `permission_mode`. A table with the name of a built-in profile replaces
it. A missing file is fine. An unknown field or a bad profile stops zuisd. The file is read once.

| Flag | Default |
| --- | --- |
| `--listen` | `127.0.0.1:7420` |
| `--herdr-session` | `default` |
| `--herdr-socket` | none |
| `--no-start-herdr` | off |
| `--max-message` | 32 KiB, at most 512 KiB |

The signing key is `token-key` in `node/state/`: 32 random bytes, mode 0600, made at the
first start and kept. Removing it ends every token of zuisd at the next start. The JWKS file and the
client file are there too, mode 0600, in a directory of mode 0700 (`SERVER-5`).

Two more variables, read once:

| Variable | Meaning | Default |
| --- | --- | --- |
| `ZUIS_HOME` | where zuisd keeps its files; absolute | `~/.zuis` |
| `ZUIS_LOGS_WARN_SIZE` | the size of `zuis.db` above which each new message logs a warning (`SERVER-6`): a whole number with an optional `K`, `M` or `G` (times 1024; `KB`, `KiB` and the like read the same); `0` turns it off | `1G` |

A bad value of either stops zuisd, naming the variable.

The Docker runtime reads these, once (`DOCKER-1`):

| Variable | Meaning | Default |
| --- | --- | --- |
| `DOCKER_HOST` | the Docker Engine socket, `unix://<path>` or an absolute path; 0.7 takes only a unix socket | `/var/run/docker.sock` |
| `ZUIS_DOCKER_IMAGE` | the image a `docker` bot's container is made from: the user's own, built from the base image | none |
| `ZUIS_DOCKER_PREFIX` | replaces the leading `zuis-` of every name zuisd gives in Docker | `zuis-` |
| `ZUIS_DOCKER_RUNTIME` | the runtime Docker runs the containers with, such as `runsc` | Docker's default |

None of them stops zuisd. A missing image (`ZUIS_DOCKER_IMAGE is not set`), a bad value, or a Docker
that does not answer makes the Docker runtime unavailable, and `GET /v1/runtimes` says why.

Auth is set by these environment variables, read once, and one entry of `config.toml` (below):

| Variable | Meaning | Default |
| --- | --- | --- |
| `ZUIS_AUTH` | `false` turns auth off; only with a loopback `--listen` | `true` |
| `ZUIS_PUBLIC_URL` | the address people use, such as `https://zuis.example.com`; the base of the OIDC `redirect_uri`; it plays no part in the `Host` rule (`SERVER-1`) | none |
| `ZUIS_AUTH_LOCAL` | `false` turns off the password and zuisd's tokens; only with OIDC on | `true` |
| `ZUIS_AUTH_OIDC_ISSUER` | turns OIDC on; `https`, or `http` on a loopback address | none |
| `ZUIS_AUTH_OIDC_CLIENT_ID` | the client of the browser login | needed with the issuer |
| `ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE`, `ZUIS_AUTH_OIDC_CLIENT_SECRET` | its secret, from a file or, with a warning, the variable; one of them | needed with the issuer |
| `ZUIS_AUTH_OIDC_AUDIENCE` | zuis's audience at the IdP | needed with the issuer |
| `ZUIS_AUTH_ALLOW_INSECURE_HTTP` | `true` drops `Secure` from the session cookie | `false` |

A boolean is `true` or `false`.

`config.toml` (`node/config`) has one more setting for auth, read once:

```toml
[auth]
tries_per_minute = 30
```

It is the number of tries a minute that zuisd takes in all, whoever tries (`SERVER-5`). Left out,
there is no such limit. The growing wait after wrong secrets does not depend on it.

zuisd stops before it listens, naming the variable, on:

- a bad value;
- an OIDC variable without the issuer, or the issuer without the others, `ZUIS_PUBLIC_URL`
  included (the login returns to it);
- `ZUIS_AUTH_OIDC_AUDIENCE` equal to `ZUIS_AUTH_OIDC_CLIENT_ID`: an ID token would then pass for an
  access token (`SERVER-5`);
- a `ZUIS_PUBLIC_URL` with a path or query, or without `https` unless the insecure opt-in is set;
- `ZUIS_AUTH_LOCAL=false` without OIDC;
- `ZUIS_AUTH=false` with an address that is not loopback;
- an unknown `ZUIS_AUTH_*` name;
- `tries_per_minute` in `config.toml` that is not a whole number of 1 or more, naming `auth.tries_per_minute`.

It warns at start:

- while auth is off;
- with the insecure opt-in;
- with a secret in a plain variable;
- for an address that is not loopback with neither `ZUIS_PUBLIC_URL` nor the opt-in;
- for each bot made before 0.5 whose home is not allowed (`SERVER-4`), naming it.

An IdP that does not answer does not stop it; zuisd warns, and keeps trying (`SERVER-5`). A secret
file is read at start, and a file that is a link, that is not a plain file or that others can
read stops zuisd.

zuisd reads its own config directory variable of each kind once (`CORE-6`, `CORE-8`). Only bots
of the local runtime use it.

The folder of a bot's hook log comes from its runtime (`CORE-11`). For the local runtime the hook log
is `sessions/<pane label>.jsonl` in `node/state/`: the directory has mode 0700 and the file 0600;
a `docker` bot's is in its container (`DOCKER-1`). It is emptied at each start, and the runtime
removes it when the bot is removed (`CORE-6`).

At start-up zuisd checks the flags and the auth variables, moves the files of 0.5, loads the profiles, locks `node/state/` and loads the database (`SERVER-2`), makes the signing key and the client `local` if they are missing (`SERVER-5`), asks each
engine for its version, makes the socket of runners (`RUNNER-1`), asks Docker (`DOCKER-1`), writes
one line for each runtime (`CORE-11`) and listens. An engine that does not answer does not stop it.

The socket of runners needs `node/state/` to be 0700. zuisd makes it so when the folder is its own,
and says so once. When it cannot, or the socket cannot be made, zuisd says why and starts without
it: every runtime with a runner is unavailable, and local bots work as before.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
