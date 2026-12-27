# The Docker runtime

A bot can run in a Docker container instead of on your machine. Each bot gets its own container
and its own volume, and the container has no network port: a small program inside it, the
runner, connects out to `zuisd`. Everything else works as for a local bot: the web UI, `zuis`,
messages, the Terminal view.

zuis publishes no image. You build a base image from this repository, then write your own
image `FROM` it that installs the agent program you want. This page shows how.

## What you need

- Docker on the machine that runs `zuisd`, with Engine API 1.41 or newer, and the right to use its
  socket (`DOCKER_HOST`, or `/var/run/docker.sock`). Only a unix socket is accepted.
- The source tree of zuis, to build the base image from.

## 1. Build the base image

From the root of the source tree:

```sh
docker build -f docker/runtime/Dockerfile -t zuis-runtime-base:0.7.0 .
```

The base image has the runner, the `zuis` command, Herdr (a pinned release, checked by its
sha256), `git`, `bash` and a user `zuis` (uid 1000) whose home is `/home/zuis`. It has **no agent
program**. The runner in it is built from the same source as your `zuisd`, so build it again
after every upgrade of zuis.

## 2. Write your own image

Put the agent programs you want in an image of your own. For example:

```dockerfile
FROM zuis-runtime-base:0.7.0
USER 1000:1000
RUN curl -fsSL https://claude.ai/install.sh | bash
RUN curl -fsSL https://x.ai/cli/unified/install.sh | bash
```

```sh
docker build -t my-zuis-agents:1 .
```

`USER 1000:1000` is the base image's own user. Give the user of your image as a number: zuis
then knows the uid of the agent from the image alone, which is the safest choice. A name (`USER
zuis`) works too: zuis reads `/etc/passwd` and `/etc/group` of the image, without running anything
from it, and remembers the answer for that image. A user that it cannot look up shows as unknown,
and a user that is root is refused.

The install scripts put the programs in `/home/zuis/.local/bin`, which is first on the `PATH` of
the image. Install only what you use, and read what an install script does before you pipe it to a
shell. A start fails with an error that names the program and the image when the program of the
bot's profile is not in the image.

## 3. Tell zuisd about it

| Variable | What it does |
| --- | --- |
| `ZUIS_DOCKER_IMAGE` | The image your bots run. There is no default. |
| `DOCKER_HOST` | Docker's socket, as `unix:///path`. Default `/var/run/docker.sock`. |
| `ZUIS_DOCKER_PREFIX` | The start of the names of the containers and volumes zuis makes. Default `zuis-`. |
| `ZUIS_DOCKER_RUNTIME` | A Docker runtime to run containers with, such as `runsc`, when your Docker has one. Default: Docker's own. |

```sh
ZUIS_DOCKER_IMAGE=my-zuis-agents:1 zuisd
```

At start `zuisd` says on its error output whether the runtime is usable. It stays **unavailable**,
and says why, until `ZUIS_DOCKER_IMAGE` is set and the image is on the host, or when Docker does
not answer, when the image runs as root, or when `ZUIS_DOCKER_RUNTIME` is not one of Docker's. `zuisd`
itself starts anyway, local bots work, and a new Docker bot is refused with `runtime_unavailable`
until the cause is gone. Docker is asked again at the next request that needs it, once 10 seconds have passed since it failed, so one that comes up later is noticed without a restart.

## Make a bot in Docker

```sh
zuis create alice --profile docker-claude --runtime docker
zuis start alice
```

(If `zuisd` listens on another address than `127.0.0.1:7420`, `zuis` needs `ZUIS_URL` or `--url`
too; `ZUIS_HOME` gives only the client file, not the address.)

`--runtime` is `local` unless you say `docker`; a local bot prints a warning that it runs as you
with no sandbox. `zuis ls` shows each bot's `RUNTIME`, whether it is a `SANDBOX` (a container is)
and the `USER` it runs as. `GET /v1/runtimes` lists the runtimes of this `zuisd` and, for one that is
unavailable, why.

## The credential

A Docker bot does not see your home folder, so it needs its own sign-in. Give it a token as a file:

```
<ZUIS_HOME>/node/state/secrets/<profile>/claude-oauth-token   (for Claude Code)
<ZUIS_HOME>/node/state/secrets/<profile>/xai-api-key          (for Grok)
```

The folder is named after the bot's profile. The file holds only the token and must be mode
`0600`; a file others can read stops the start. For Claude Code, `claude setup-token` makes a token
for this. A bot can have a token of its own in
`node/state/secrets/bots/<label>/`, which then wins over the profile's. The files are read at each
start, so a new token is used at the next start.

The agent gets the token as the variable it expects (`CLAUDE_CODE_OAUTH_TOKEN`, `XAI_API_KEY`). The
file is mounted read-only in the container, the shell reads it just before the agent starts, and the
value is not in `docker inspect`, in the container's settings or in the line typed into the pane.

With a Claude token, zuis also sets `hasCompletedOnboarding` and `lastOnboardingVersion` in the
bot's `.claude.json` at each start (nothing else in it is changed; a `lastOnboardingVersion` that is
there stays), so that Claude Code does not stop at its theme and notes screens. The file is the one
Claude reads: in the bot's `CLAUDE_CONFIG_DIR` when the profile sets one, else `~/.claude.json`. The
question whether to trust the folder stays, as for any bot: answer it as you would for a local one.

## Where the agent lives

The bot's home is the container's volume. At the **first start**, Docker copies what the image has
in `/home/zuis` into the empty volume, so the agent your image installed is there. After that the
agent lives in the bot's volume and **can update itself there**.

- Building the image again changes the runner and Herdr of the bots you have, because they are
  not in the volume. It does **not** change the agent of a bot that already exists.
- A **new** bot gets the agent that the image has.
- When the image changes, the next start makes the container again from the new image and keeps the
  volume.

## Upgrading zuis

1. Build the base image again with the new tag: `docker build -f docker/runtime/Dockerfile -t zuis-runtime-base:<new> .`
2. Change the `FROM` of your image to that tag.
3. Build your image again and restart the bots.

## What the container is

- It runs as the image's user (not root), with every Linux capability dropped, with
  `no-new-privileges`, with no port published, without the Docker socket, and with Docker's init as
  its first process.
- **A profile that you use for Docker bots must not name paths on the host.** Its command runs
  inside the container, where those paths do not exist. For `CLAUDE_CONFIG_DIR` (or `GROK_HOME`)
  a path relative to the bot's home is right: it is taken from the bot's home in the container,
  and an absolute value is refused. Any value under zuisd's own home folder or `ZUIS_HOME` is
  refused, `~/...` values included (they are expanded on the machine of `zuisd`). Other absolute
  paths are allowed, since they are paths inside the image, such as a CA file at
  `/etc/ssl/certs/x.pem`; a list such as `PATH` is not split. A refused profile is a 422
  `profile_not_for_runtime` when you create or start the bot: "profile P sets VAR to a path on the
  zuisd machine, which a docker bot cannot see; use a path relative to the bot's home, or leave it
  out". Make a profile of its own for Docker bots; its name is also the folder of its credential
  files.
- For a Docker bot, `ZUIS_URL` and `ZUIS_HOME` are the container's own (the runner's socket, and
  `/home/zuis/.zuis`). A profile's own values for them do not apply.
- It sees the volume (its home), a read-only folder with the socket of `zuisd`, a read-only folder
  with its runner token, and, when there are credentials, a read-only folder with them.
- It shares the host's kernel unless you set `ZUIS_DOCKER_RUNTIME` to a sandboxing runtime. Read the
  [limitations](limitations.md#the-docker-runtime).

## In the web UI

- **Add bot** has a **Runtime** choice: **Local** (the default; it says that the agent is not
  sandboxed) or **Docker**. Docker is greyed out, with the reason zuisd gives, when the runtime is
  unavailable, and while zuis checks. If the check itself fails you can press **Retry**. If Docker
  stops answering after the check, Create keeps the dialog open and says so; you can then make a
  local bot.
- **List options** (the sliders button above the list) holds **Group by team**, **Show profile**,
  **Show runtime** and **Manage teams…**. Show profile and Show runtime are off by default and are
  remembered by the browser. Show profile adds the bot's profile under its name; Show runtime adds where it runs (`docker`,
  with a shield). Hold the pointer over a row to see all of it: status, reason, kind of agent and
  runtime.
- The **bot's page** has a chip by the name, a shield with `docker · sandboxed` or
  `local · not sandboxed` (the shield alone on a phone). It opens **Details**, which now has
  **Runtime**, **Sandboxed**, **Runs as** (the uid, and whether it is the user of zuisd; `unknown`
  when zuis could not tell it from the image) and, for a Docker bot, **Volume**.
- A bot that is **gone** shows a `gone` tag in the list and on its page, the page says what was
  removed (the container or the volume), and Start and Continue stay off. **Remove** clears it from
  the list.
- **Remove** says first what it does to the volume. After a Docker bot is removed, a notice names
  the volume that is kept (or says it was already gone). It stays until you press Dismiss, so that
  you can copy the name.

## Stop, remove and what is kept

- **Stop** stops the container (it gets 10 seconds to end). The volume, the home, stays.
- **Remove** takes the container away and **keeps the volume**, so nothing a bot wrote is lost by
  mistake. The answer names the volume; remove it yourself with `docker volume rm <name>` when you
  are sure.
- A bot whose container or volume was removed in Docker, not through zuis, is shown as **gone**
  and stopped. Remove it with `zuis rm`; it is not made again by itself.
- `zuisd` touches only containers and volumes that carry its labels and its prefix.
