---
title: Start-up, configuration, directories and shutdown
status: active
follows: [PRN-11]
---

| What | Where |
| --- | --- |
| Config | `$XDG_CONFIG_HOME/zuis/config.toml`, default `~/.config` |
| State, lock, Herdr log, hook logs, signing key, JWKS file | `$XDG_STATE_HOME/zuis`, default `~/.local/state` |
| Client file | `$XDG_CONFIG_HOME/zuis/client` |
| Bot homes | `$XDG_DATA_HOME/zuis/bots`, default `~/.local/share` |

A relative path in one of these variables is ignored. `HOME` must be absolute.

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

The signing key is `token-key` in the state directory: 32 random bytes, mode 0600, made at the
first start and kept. Removing it ends every token of zuisd at the next start. The JWKS file is
`oidc-jwks.json` there, mode 0600. The client file has mode 0600 in a directory of mode 0700
(`SERVER-5`).

Auth is set by environment variables only, read once:

| Variable | Meaning | Default |
| --- | --- | --- |
| `ZUIS_AUTH` | `false` turns auth off; only with a loopback `--listen` | `true` |
| `ZUIS_PUBLIC_URL` | the address people use, such as `https://zuis.example.com`; its host joins the `Host` rule and it is the OIDC `redirect_uri` base | none |
| `ZUIS_AUTH_LOCAL` | `false` turns off the password and zuisd's tokens; only with OIDC on | `true` |
| `ZUIS_AUTH_OIDC_ISSUER` | turns OIDC on; `https`, or `http` on a loopback address | none |
| `ZUIS_AUTH_OIDC_CLIENT_ID` | the client of the browser login | needed with the issuer |
| `ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE`, `ZUIS_AUTH_OIDC_CLIENT_SECRET` | its secret, from a file or, with a warning, the variable; one of them | needed with the issuer |
| `ZUIS_AUTH_OIDC_AUDIENCE` | zuis's audience at the IdP | needed with the issuer |
| `ZUIS_AUTH_ALLOW_INSECURE_HTTP` | `true` drops `Secure` from the session cookie | `false` |

A boolean is `true` or `false`.

zuisd stops before it listens, naming the variable, on:

- a bad value;
- an OIDC variable without the issuer, or the issuer without the others, `ZUIS_PUBLIC_URL`
  included (the login returns to it);
- `ZUIS_AUTH_OIDC_AUDIENCE` equal to `ZUIS_AUTH_OIDC_CLIENT_ID`: an ID token would then pass for an
  access token (`SERVER-5`);
- a `ZUIS_PUBLIC_URL` with a path or query, or without `https` unless the insecure opt-in is set;
- `ZUIS_AUTH_LOCAL=false` without OIDC;
- `ZUIS_AUTH=false` with an address that is not loopback;
- an unknown `ZUIS_AUTH_*` name.

It warns at start:

- while auth is off;
- with the insecure opt-in;
- with a secret in a plain variable;
- for an address that is not loopback with neither `ZUIS_PUBLIC_URL` nor the opt-in;
- for each bot made before 0.5 whose home is not allowed (`SERVER-4`), naming it.

An IdP that does not answer does not stop it; zuisd warns, and keeps trying (`SERVER-5`). A secret
file is read at start, and a file that is a link, that is not a plain file or that others can
read stops zuisd.

zuisd reads its own config directory variable of each kind once (`CORE-6`, `CORE-8`).

The hook log of a bot is `sessions/<pane label>.jsonl` in the state directory: the directory has
mode 0700 and the file 0600. It is emptied at each start and removed with the bot.

At start-up zuisd checks the flags and the auth variables, loads the profiles, locks the state directory and loads the database (`SERVER-2`), makes the signing key and the client `local` if they are missing (`SERVER-5`), asks each
engine for its version and listens. An engine that does not answer does not stop it.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
