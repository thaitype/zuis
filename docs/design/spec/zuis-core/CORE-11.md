---
title: The Runtime adapter
status: draft
follows: [PRN-12]
---

A draft for 0.7. Sections whose heading starts with "Proposed" are open; the rest is decided.

A runtime is where a bot runs. The node reaches every runtime through the Runtime adapter, and
the adapter hides from the rest of the node which runtime a bot is in (`PRN-12`).

| Runtime | Where the bot runs | How the node reaches it |
| --- | --- | --- |
| `local` | a Herdr pane on the node's own machine | directly: Herdr's socket and the disk |
| `docker` | its own container, one bot per container in 0.7 (`DOCKER-1`) | the runner in the container (`RUNNER-1`) |

There is no Kubernetes runtime in 0.7. Nothing here may block a later runtime with one pod per
bot.

The runtime is chosen per bot, when the bot is made, not per profile. The profile still picks the
agent (`CORE-8`).

The first step is a refactor: today's terminal runs through the adapter as the Local runtime,
and nothing changes that a user can see.

## Shared and single sandboxes

The Local runtime is already a shared sandbox: all local bots share one machine and one OS user. A
`docker` container is a sandbox that 0.7 gives to one bot. 0.7 builds one bot per container; the
design lets a later version put several bots in one container without a migration (`DOCKER-1`).

## What a runtime gives the node

For each bot, whatever the runtime:

- its terminal: submit, keys, peek, resize, and what the web terminal needs to follow it live;
- its files: the transcript, the hook log and the files of its home;
- its status: whether the place it runs in is running or has exited;
- whether it is sandboxed;
- the OS user its agent really runs as.

## Every bot shows whether it is sandboxed

Each runtime says whether it is sandboxed, and every bot shows it, so that a user never has to
guess where an agent can reach.

- The Runtime gives a field `sandboxed`, true or false. `local` is false.
- A bot carries `sandboxed` from its runtime, and `GET /v1/runtimes` gives it for each runtime.
- `zuis ls` has a column `SANDBOX`, `yes` or `no`.
- The web UI shows a badge on the bot page, in its details and in the list: sandboxed or not
  sandboxed.
- Creating a `local` bot warns that the agent runs as the same user as zuisd, with the node's
  files in reach: `zuis create` prints it on stderr, and the new-bot dialog shows it when `local` is
  picked. The warning does not stop the create.

## Every bot shows which OS user its agent runs as

A bot that runs as the same OS user as zuisd can read zuisd's secrets. Running bots as another OS
user is the fix (`PRN-11`). Each runtime reports what is true on this node, so that nobody has to
guess it.

- Each runtime reports the uid the agent really runs as, and whether that is the same OS user as
  zuisd.
  - `local`: always the same user as zuisd.
  - `docker`: the uid in the container, and whether Docker maps users away from the host, with
    `userns-remap` or as rootless Docker, as Docker's own info says.
- It is shown with `sandboxed`: in a bot's details, in `GET /v1/runtimes` and in `zuis ls`.
- At every start zuisd logs one line per runtime that says it. The line is always written, at the
  normal log level, since how a node is set up decides what it says.

## Proposed: the fields and the log line

- The Runtime and `GET /v1/runtimes` give `run_as`: `uid` (a number), `same_user` (true, false,
  or null when it cannot be told), and for `docker` also `user_namespace` (`none`,
  `userns-remap` or `rootless`). A bot carries the `run_as` of its runtime.
- `docker` reads the uid from the image's user before any container runs, and the runner reports
  the uid it really has in `hello` (`RUNNER-1`); when the two differ, the bot shows the runner's.
- `same_user` for `docker`: with `none`, true when the uid equals zuisd's; with `userns-remap`,
  false; with `rootless`, null.
- `zuis ls` has a column `USER`, such as `1000 same`, `1000 other` or `1000 ?`.
- The log lines, with `<uid>` and `<namespace>` filled in:
  - `local: bots run as uid <uid>, same user as zuisd`
  - `docker: bots run as uid <uid> in the container, user namespace <namespace>, same user as
    zuisd: yes|no|unknown`
  - `docker: unavailable, <why>` when Docker does not answer.

## A provider behaves as it does on its own

zuis does not change how a provider's agent behaves unless it must. It does not move the agent's
paths: the agent keeps its default config directory, unless the profile names one (`CORE-6`). This
holds in every runtime. What zuis needs of its own, such as the hook log, lives in zuis's own state,
never in the agent's folders.

## Lifecycle rules

- `status` only reads. It never starts, makes or repairs a container, a volume, a home or a
  runner. Only `provision`, `start`, `stop` and `destroy` change anything.
- The truth about what exists is in the runtime, not in the record. For `docker`, zuisd finds a
  bot's container and volume by their Docker labels `zuis.bot` and `zuis.label` every time. A
  container id that zuisd keeps is a shortcut only: when it names nothing, or a container without
  those labels, it is dropped and the labels decide.
- A runtime status `gone` means that the container or the volume was removed outside zuis.
- `start` on a bot whose runtime is `gone` is refused with a clear error that names what is
  missing. It never makes an empty home in its place.

## Proposed: the details of `sandboxed` and `gone`

- `docker` is sandboxed, whatever Docker runtime it uses (`DOCKER-1` says what it keeps apart).
- `gone` is for `docker` only in 0.7: its volume is not there, or its container is not there
  although the bot was started before (it is not `created`).
- The error of a `start` on a `gone` bot is 409 `runtime_gone`. `zuis rm` still works, and removes
  what is left.
- `gone` is a new reason with the status `stopped` (see the table below).

## The code: three traits

`zuis-core` has three traits:

| Trait | Gives |
| --- | --- |
| `Runtime` | the lifecycle, `sandboxed`, `run_as`, `engine(bot)` and `files(bot)` |
| `TerminalEngine` | the terminal, as it is today (`CORE-9`) |
| `BotFiles` | reads with a size limit, inside the home, the agent's config directory and the hook log only |

The terminal and the files are written once: `HerdrEngine` and `DiskFiles`. The node uses them
directly for `local`, and `zuis-runner` uses the same code inside the container for `docker`.

Per runtime only two things are written:

- the lifecycle: `LocalRuntime` and `DockerRuntime`;
- the runner's transport, for a runtime with a runner: `RemoteEngine` and `RemoteFiles` in the
  node, a dispatcher in the runner, and wire types that both share (`RUNNER-1`).

The parsing of transcripts and hook logs stays in the node, over `BotFiles`. The runner hands over
bytes.

## One way in, one way to read

- `deliver(bot, Message { from, text })` is the only caller of `submit`, and the only writer of the
  sender tag (`CORE-4`).
- `bot_state(bot)` is the only reader of the hook log and of the terminal's text.

## No "screen" in public names

No name in the public API or the web UI that fits every kind of bot, such as the bot's state or
its conversation, says "screen". A route that exists only for terminal bots may use terminal
words, so `GET /v1/bots/{name}/screen` (`SERVER-1`) stays as it is.

## Proposed: the crates

`BotFiles` is in `zuis-core`. `DiskFiles` is in a crate `zuis-botfiles`, and the wire types in a
crate `zuis-runner-proto`, so that the node and `zuis-runner` share them without depending on each
other. `HerdrEngine` stays in `zuis-herdr`.

## Proposed: the methods of `Runtime`

The core picks the implementation by the runtime in the bot's record.

| Group | Method | Must do |
| --- | --- | --- |
| Lifecycle | `provision` | make what a new bot needs: its home, with `git init`, the instruction file and `.gitignore` (`SERVER-4`), and for `docker` its volume |
| | `start` | make the place the agent runs in ready, then start the agent as `CORE-6` says |
| | `stop` | stop the agent as `CORE-6` says, then the place it runs in |
| | `destroy` | forget the bot: what was made for it is let go, except its home (`PRN-10`) |
| | `status` | `running`, `exited`, `missing`, `gone` or `unavailable`; it only reads (see the lifecycle rules) |
| | `sandboxed` | true or false, fixed for the runtime |
| | `run_as` | the uid the agent runs as, and whether it is zuisd's user (see above) |
| | `engine_kind` | the engine kind of the runtime, which binding a bot needs before the bot exists |
| Terminal | `engine` | the bot's `TerminalEngine`, with the contract of `CORE-9` |
| Files | `files` | the bot's `BotFiles` (see what `BotFiles` gives below) |
| | `hook_log_dir` | the folder of the bot's hook log, as a path in the runtime, asked before the agent is launched |

The Local runtime gives `HerdrEngine` and `DiskFiles`; the Docker runtime gives `RemoteEngine` and
`RemoteFiles`, whose calls go through the runner to the same `HerdrEngine` and `DiskFiles` inside
the container.

Each method can fail as an engine call fails (`CORE-9`), and the core maps it the same way.

The status adds to the reason of a started bot (`CORE-3`), before the engine is asked:

| Runtime status | Reason |
| --- | --- |
| `running` | asked of the engine, as today |
| `exited`, `missing` | `missing` |
| `unavailable` | `unavailable` |
| `gone` | `gone`, a new reason with the status `stopped` |

So a bot whose container has exited is `stopped` and can be started again, and one whose runner is
not connected is `unknown`. `gone` is checked for a `docker` bot also when its stored lifecycle is
`created` or `stopped`, since its start would be refused.

## Proposed: what `BotFiles` gives

A throwaway spike before R2 moved the file reads of Claude Code and Grok onto `BotFiles`. They need:

- `realpath(path)`: the path with links resolved (Claude's slug of the resolved home, Grok's
  roots).
- `stat(path)`: an lstat, which does not follow a link, with the size, the time and a type: file,
  folder, link or other.
- `list(path)`: each entry with its name and its stat.
- `read(path, offset, max)`: a part of a file. Each read stays within the 16 MiB cap; a larger file
  is read by a loop of such reads.
- `clear_hook_log(path)`: empty the hook log before a start, with folder `0700` and file `0600`.
  It is the only write.

Every path lies in the home, the agent's config directory or the hook log, after links are
resolved: a link inside them to a file outside is refused, while `stat` of the link itself
answers.

## Proposed: the hook log belongs to the runtime

The runtime owns the path of the hook log: `Runtime::hook_log_dir(bot)` gives it, as a path in the
runtime, before the agent is launched, and the kind puts that path in the hook command. The kind
does not build it. In the spike, a kind that built the path itself and a runtime that read
another one left hook logs in the wrong place.

## Proposed: known costs

A throwaway spike before R2 measured, through a fake runner on a socket pair, release build:

- Grok's `session.sqlite` is copied whole on every change, since its stamp changes with each write.
  The WAL must be copied too, or the rows still in it are missing. 338 MB took 1.82 s through the
  pair, against 0.49 s on disk; 43 MB took 0.29 s against 0.07 s.
- A status tick makes about 1.4 file round trips per `term.find`, for the realpath of the home and
  stats.
- A call over the pair adds about 25 to 30 µs, against 0.2 to 0.3 ms for a Herdr call. A real
  WebSocket and a container network were not measured.

What to do about the first two is open: the copy is fine for small sessions; the round trips can be
cut by keeping the realpath of a home, which does not move, or by one call `files.stamp(paths)` that
gives the sizes and times of several files at once (`RUNNER-1`).

## Proposed: what moves behind it

| Today | Moves to |
| --- | --- |
| `TerminalAgent` picks its engine by the engine kind in the binding | the engine of the bot's runtime |
| `HomeMaker` in `zuis-server` makes the home on the node's disk | `provision` |
| `HookLog` reads `sessions/<label>.jsonl` in `node/state/` | `files` |
| `SessionStore` of `zuis-claude` and `zuis-grok` reads the disk | `files`; the store becomes async, which the spike before R2 showed is required |
| starting the Herdr server (`HERDR-3`) | the Local runtime |

The send gate, the send log, auth and the registry stay where they are.

## Files cross as bytes

What a kind reads stays in the kind, in the node, over `BotFiles` (above). A runner hands over
bytes, at most 16 MiB a read (`RUNNER-1`). Grok's `session.sqlite` is read from a copy of the
database and its WAL file.

## The record

A bot's record gains `runtime`, `local` or `docker`, set at create and never changed. The table
`bots` gets the column `runtime` in the schema file after the one of 0.6; every bot of 0.6 gets
`local`. The container and the volume of a `docker` bot are named after its label (`CORE-2`) and
found by their Docker labels, so nothing else needs to be stored (see the lifecycle rules).

A bot cannot change its runtime in 0.7: its home would have to move.

## API, CLI and web UI

- `POST /v1/bots` takes an optional `runtime`, `local` by default. An unknown one is 422
  `runtime_unknown`; one that this node does not offer now is 503 `runtime_unavailable`. `home`
  with `docker` is `invalid_request`, since the home is in the container.
- A bot carries `runtime`, an open string like `provider` (`API-1`), and `sandboxed`.
- `start` can answer 409 `runtime_gone`.
- `GET /v1/runtimes` lists the runtimes of the node, each with whether it is available and why
  not.
- `zuis create <name> --profile <p> [--runtime local|docker]`. `zuis ls` gets the columns
  `RUNTIME` and `SANDBOX`.
- The web UI's new-bot dialog offers the runtimes the node has, `local` first. The bot page and
  its details show the runtime.

## Not in 0.7

- A trait for an agent session, and drivers that speak to an agent through its SDK or an agent
  protocol instead of a terminal.
- A web UI for approvals.
- Switching a live bot from one kind to another.

## The order of work

1. R1: these specs.
2. Before R2, a throwaway spike by a builder: the adapter and a fake runtime that goes through a
   runner over a socket pair, without Docker, to see whether the trait is enough.
3. R2: the Local runtime through the adapter, with no change a user can see.
4. R3: the runner and the Docker runtime.
5. R4: end-to-end tests and the docs.

Step 2 is done: a throwaway spike showed that the three traits are enough, with the additions in the
Proposed sections on `BotFiles`, the hook log and the costs, and in `RUNNER-1`.

## Proposed: the active specs that change when this is built

`CORE-2` (the record), `CORE-3` (the runtime's status and the reason `gone`), `CORE-6` (start and
stop through the runtime), `CORE-10` (the hook log and the conversations are read through `files`),
`SERVER-1` (`/v1/runtimes`, the new codes, `runtime_gone`, `run_as`), `SERVER-2` (the column),
`SERVER-3` (the Docker variables, the log line at start), `SERVER-4` (homes of `docker` bots),
`API-1`, `CLI-1` and `CLI-2`. They stay as they are until then, so that they keep saying what the
code does.
