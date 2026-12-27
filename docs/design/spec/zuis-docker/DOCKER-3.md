---
title: Credentials and sign-in in a container
status: active
follows: [PRN-14, PRN-3]
---

## Two ways to sign in

- **A credential handed into the container.** The agent starts signed in, with no sign-in in the
  terminal.
- **A sign-in in the terminal.** The user signs the agent in once per bot, in the bot's terminal in
  the web UI. The agent's config directory is in the bot's volume, so the sign-in lasts when the
  container is made again.

The node's own config directory is never mounted into a container.

## Handing in the credential

- A credential is a file per profile, which a bot can override with its own.
- The file is mounted read-only into the container, and read into the agent's variable right
  before the agent starts (`CORE-6`). It is never given in the environment Docker is given.
- This keeps the credential out of `docker inspect`, not from the bot: the agent can read the
  mounted file and its own environment.
- When zuis hands Claude Code a token, it also marks the onboarding as done in the `.claude.json`
  the agent reads, at every start (`bot.prepare`, `RUNNER-1`; `CLAUDE-3`). These are options of the
  provider, which zuis may set (`PRN-14`). Trusting a folder stays the user's answer (`PRN-3`).

## Where the credential is kept

- The files are kept in `ZUIS_HOME/node/state/secrets/<profile>/`, and a bot's own in
  `node/state/secrets/bots/<label>/`, which overrides the profile's. The folders are `0700`, the
  files `0600`.
- zuis knows one file name per credential, each read into its agent's variable
  (`docs/docker.md` names them). A file that is not a plain file, or that others can read, fails
  the start, naming the file and never its value.
- A container gets its own folder of credentials, with a file for each one it needs, so that a later
  shared container can add a file without a new mount (`DOCKER-1`). It is written again before each
  start, and removed with the container.
