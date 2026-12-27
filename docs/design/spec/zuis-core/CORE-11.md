---
title: The Runtime adapter
status: active
follows: [PRN-12, PRN-13, PRN-14]
---

A runtime is where a bot runs. The node reaches every runtime through the Runtime adapter, and
the adapter hides from the rest of the node which runtime a bot is in (`PRN-12`).

| Runtime | Where the bot runs | How the node reaches it |
| --- | --- | --- |
| `local` | a Herdr pane on the node's own machine | directly: Herdr's socket and the disk |
| `docker` | its own container, one bot per container (`DOCKER-1`) | the runner in the container (`RUNNER-1`) |

The runtime is chosen per bot, when the bot is made, not per profile, and never changes: the home
would have to move. The profile still picks the agent (`CORE-8`). The Local runtime is the terminal
of 0.6 run through the adapter: a local bot behaves as before. Nothing here may block a later
runtime with one pod per bot.

What a bot shows of its runtime is in `CORE-12`; how an agent's files are read through it is in
`CORE-13`.

## Shared and single sandboxes

The Local runtime is already a shared sandbox: all local bots share one machine and one OS user. A
`docker` container is a sandbox given to one bot. A later version can put several bots in one
container without a migration (`PRN-13`, `DOCKER-5`).

## What a runtime gives the node

For each bot, whatever the runtime:

- its terminal: submit, keys, peek, resize, and what the web terminal needs to follow it live;
- its files: the transcript, the hook log and the files of its home (`CORE-13`);
- its status: whether the place it runs in is running or has exited;
- whether it is sandboxed, and the OS user its agent really runs as (`CORE-12`).

## Three traits, and what is written once

`zuis-core` has three traits: `Runtime` (the lifecycle, and the bot's engine, files and readers),
`TerminalEngine` (the terminal, `CORE-9`) and `BotFiles` (raw access to files, `CORE-13`).

The terminal, the files and the readers of each agent's files are written once: `HerdrEngine`,
`DiskFiles` and the `SessionStore` of `zuis-claude` and `zuis-grok`. The node uses them directly
for `local`, and `zuis-runner` uses the same code inside the container for `docker`. Per runtime
only two things are written:

- the lifecycle: `LocalRuntime` and `DockerRuntime`;
- for a runtime with a runner, its transport: the remote engine, files and readers in the node, a
  dispatcher in the runner, and wire types that both share (`RUNNER-1`).

The core picks the implementation by the runtime in the bot's record. Each method can fail as an
engine call fails, and the core maps it the same way (`CORE-9`).

## Lifecycle rules

- `status` only reads. It never starts, makes or repairs a container, a volume, a home or a
  runner. Only `provision`, `start`, `stop` and `destroy` change anything.
- `destroy` lets go of what was made for the bot, except its home (`PRN-10`), and says what it
  left, such as a `docker` volume, kept or already gone.
- The truth about what exists is in the runtime, not in the record. For `docker`, zuisd finds a
  bot's container and volume by their Docker labels every time (`DOCKER-1`). The box name kept in
  the record is a shortcut only: when it names nothing, or a container without those labels, it is
  dropped and the labels decide.
- A runtime status `gone` means that the container or the volume of a `docker` bot was removed
  outside zuis: its volume is not there, or its container is not there although the bot was
  started before. A bot whose reason is `gone` carries `missing`: `volume` or `container`
  (`CORE-3`).
- `start` on a `gone` bot is refused with 409 `runtime_gone`, naming what is missing. It never
  makes an empty home in its place. `zuis rm` still works, and removes what is left.
- The runtime adds its values to the agent's environment over zuisd's (`agent_env`), and checks
  that the agent's program is there after `start` and before the agent is typed (`CORE-6`).

## One way in, one way to read

- One module is the only caller of `submit`. Its `message()`, the delivery of a
  `Message { from, text }`, is the only writer of the sender tag (`CORE-4`). Its `command()` sends
  the agent's own commands, such as `/exit` and the session query, with no tag.
- `bot_state(bot)` is the only reader of the hook log and of the terminal's text for deciding a
  bot's state. `GET /v1/bots/{name}/screen` and the screen of a failed start read the terminal's
  text for display only, through a `screen()` in the same module.
- A test scans the source and fails when `submit` is called, or the terminal's text is read,
  outside that module.

## No "screen" in public names

No name in the public API or the web UI that fits every kind of bot, such as the bot's state or
its conversation, says "screen". A route that exists only for terminal bots may use terminal
words, so `GET /v1/bots/{name}/screen` (`SERVER-1`) stays as it is.

## A provider keeps its own structure

In every runtime the agent keeps its default config directory, unless the profile names one, and
what zuis needs of its own, such as the hook log, lives in zuis's own state (`PRN-14`).

## A profile that fits the runtime

A runtime with a home of its own (`agent_home`, such as `docker`) cannot see the paths of zuisd's
machine. `AgentProvider::check_profile(profile, runtime)` checks the profile at create and at
start; it is not a method of `Runtime`. For such a runtime it refuses, with 422
`profile_not_for_runtime`:

- a config-directory variable of any kind (`CLAUDE_CONFIG_DIR`, `GROK_HOME`) whose value is
  absolute;
- any variable whose value lies under zuisd's user home or under `ZUIS_HOME`, which is where a value
  that starts with `~/` goes. Paths are compared by their parts; `/` is not taken as such a root, and
  a list such as `PATH` is not split.

Any other absolute value passes: it may be a path in the image. The message names the profile, the
variable and the runtime, and says to use a path relative to the bot's home or to leave it out.

## Not in 0.7

- A trait for an agent session, and drivers that speak to an agent through its SDK or an agent
  protocol instead of a terminal.
- A web UI for approvals.
- Switching a live bot from one kind to another.
