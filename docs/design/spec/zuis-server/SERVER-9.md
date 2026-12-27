---
title: Configuration
status: active
follows: [PRN-8, PRN-11]
---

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

It is the number of tries a minute that zuisd takes in all, whoever tries (`SERVER-8`). Left out,
there is no such limit. The growing wait after wrong secrets does not depend on it.

zuisd stops before it listens, naming the variable, on:

- a bad value;
- an OIDC variable without the issuer, or the issuer without the others, `ZUIS_PUBLIC_URL`
  included (the login returns to it);
- `ZUIS_AUTH_OIDC_AUDIENCE` equal to `ZUIS_AUTH_OIDC_CLIENT_ID`: an ID token would then pass for an
  access token (`SERVER-7`);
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

An IdP that does not answer does not stop it; zuisd warns, and keeps trying (`SERVER-7`). A secret
file is read at start, and a file that is a link, that is not a plain file or that others can
read stops zuisd.

zuisd reads its own config directory variable of each kind once (`CORE-6`, `CORE-8`). Only bots
of the local runtime use it.
