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
| `docker` | its own container, one bot per container in 0.7 (`DOCKER-1`) | the runner in the container (`RUNNER-1`) |

There is no Kubernetes runtime in 0.7. Nothing here may block a later runtime with one pod per
bot.

The runtime is chosen per bot, when the bot is made, not per profile. The profile still picks the
agent (`CORE-8`).

The Local runtime is the terminal of 0.6 run through the adapter: a local bot behaves as before.

## Shared and single sandboxes

The Local runtime is already a shared sandbox: all local bots share one machine and one OS user. A
`docker` container is a sandbox that 0.7 gives to one bot. 0.7 builds one bot per container; the
design lets a later version put several bots in one container without a migration (`PRN-13`,
`DOCKER-1`).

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
- The web UI shows it on the bot page and in its details, and in the list when the runtime line is
  turned on (see the web UI below); a row's tooltip always says it.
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

## The fields and the log line

- The Runtime and `GET /v1/runtimes` give `run_as`: `uid` (a number, or null while it is not
  known), `same_user` (true, false, or null when it cannot be told), and `user_namespace` (`none`,
  `userns-remap` or `rootless`), given for every runtime and `none` for `local`. A bot carries the
  `run_as` of its runtime.
- `docker` reads the uid from the image's user before any container runs, also for a user given by
  name, which is looked up in the image's own files (`DOCKER-1`), and again at each start, since the
  image may have been built again. The runner sends its uid in `bot.hello` (`RUNNER-1`); 0.7 does
  not use it.
- `same_user` for `docker`: with `none`, true when the uid equals zuisd's; with `userns-remap`,
  false; with `rootless`, null.
- `zuis ls` has a column `USER`: the uid, followed by `(you)` when `same_user` is true, as in
  `1000 (you)`, and `-` while the uid is not known (`CLI-2`).
- The log line, one per runtime, with the values filled in: `runtime <name>: available` or
  `unavailable (<why>)`, `sandboxed` or `not sandboxed`, `bots run as uid <uid>` (or `unknown`),
  `user namespace <namespace>`, `same user as zuisd: yes|no|unknown`.

## A provider keeps its own structure

zuis may set a provider's options for convenience, but it does not change how the provider's agent
is laid out (`PRN-14`). This holds in every runtime.

- The agent keeps its default config directory, unless the profile names one (`CORE-6`). zuis does
  not move the agent's paths or split Claude Code's one home directory.
- What zuis needs of its own, such as the hook log, lives in zuis's own state, never in the agent's
  folders.
- zuis may set an option, such as `hasCompletedOnboarding` and `lastOnboardingVersion` in
  `.claude.json` when it hands in a token (`DOCKER-1`), and may turn off a provider's feature through the agent's environment when
  zuis offers its own.
- Trusting a folder stays the user's answer (`PRN-3`).

## Lifecycle rules

- `status` only reads. It never starts, makes or repairs a container, a volume, a home or a
  runner. Only `provision`, `start`, `stop` and `destroy` change anything.
- The truth about what exists is in the runtime, not in the record. For `docker`, zuisd finds a
  bot's container and volume by their Docker labels every time: all four of `DOCKER-1`, its own
  prefix, and the bot's `zuis.label`. The box name kept in the record is a shortcut only: when it
  names nothing, or a container without those labels, it is dropped and the labels decide.
- A runtime status `gone` means that the container or the volume was removed outside zuis.
- `start` on a bot whose runtime is `gone` is refused with a clear error that names what is
  missing. It never makes an empty home in its place.

## The details of `sandboxed` and `gone`

- `docker` is sandboxed, whatever Docker runtime it uses (`DOCKER-1` says what it keeps apart).
- `gone` is for `docker` only in 0.7: its volume is not there, or its container is not there
  although the bot was started before (it is not `created`).
- The error of a `start` on a `gone` bot is 409 `runtime_gone`, and its message names what is
  missing. `zuis rm` still works, and removes what is left.
- A bot whose reason is `gone` carries `missing`: `volume` or `container`.
- `gone` is a new reason with the status `stopped` (see the table below).

## The code: three traits

`zuis-core` has three traits:

| Trait | Gives |
| --- | --- |
| `Runtime` | the lifecycle, `sandboxed`, `run_as`, `engine(bot)`, `files(bot)` and `sessions(bot)` |
| `TerminalEngine` | the terminal, as it is today (`CORE-9`) |
| `BotFiles` | raw access to files, inside the home, the agent's config directory and the folder of the hook logs only (below) |

The terminal, the files and the readers of each agent's files are written once: `HerdrEngine`,
`DiskFiles` and the `SessionStore` of `zuis-claude` and `zuis-grok`. The node uses them directly
for `local`, and `zuis-runner` uses the same code inside the container for `docker`.

Per runtime only two things are written:

- the lifecycle: `LocalRuntime` and `DockerRuntime`;
- the runner's transport, for a runtime with a runner: `RemoteEngine`, `RemoteFiles` and
  `RemoteSessions` in the node, a dispatcher in the runner, and wire types that both share
  (`RUNNER-1`).

An agent's files are read where they live, and only the result crosses (see below).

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

## The crates

`BotFiles` is in `zuis-core`. `DiskFiles` is in a crate `zuis-botfiles`, with the code that makes a
home, and the wire types in a crate `zuis-runner-proto`, so that the node and `zuis-runner` share
them without depending on each other. `HerdrEngine` stays in `zuis-herdr`. `zuis-runner` uses
`zuis-claude` and `zuis-grok` for the readers. `LocalRuntime` is in `zuis-server`, and
`DockerRuntime` in `zuis-docker`.

## The methods of `Runtime`

The core picks the implementation by the runtime in the bot's record.

| Group | Method | Must do |
| --- | --- | --- |
| Lifecycle | `provision` | make what a new bot needs: its home, with `git init`, the instruction file and `.gitignore` (`SERVER-4`), and for `docker` its volume |
| | `start` | make the place the agent runs in ready, then start the agent as `CORE-6` says |
| | `stop` | stop the agent as `CORE-6` says, then the place it runs in |
| | `destroy` | forget the bot: what was made for it is let go, except its home (`PRN-10`); it says what it left, such as a `docker` volume, kept or already gone |
| | `status` | `running`, `exited`, `missing`, `gone` (with what is missing) or `unavailable`; it only reads (see the lifecycle rules) |
| | `sandboxed` | true or false, fixed for the runtime |
| | `run_as` | the uid the agent runs as, and whether it is zuisd's user (see above) |
| | `availability` | whether the runtime can be used now, and why not (`GET /v1/runtimes`) |
| | `has_runner` | whether the bot runs behind a runner, which gets a new token at each start (`RUNNER-1`) |
| | `kept_name` | the name of what `destroy` keeps, such as the volume, shown on the bot as `volume` |
| | `engine_kind` | the engine kind of the runtime, which binding a bot needs before the bot exists |
| Start | `agent_env` | what the runtime puts in the agent's environment over zuisd's: values, and variables the shell fills from a file right before the agent starts (`CORE-6`) |
| | `agent_home` | the home of the user the agent runs as, when it is not zuisd's: the place of the agent's default config folder; none for `local` |
| | `check_command` | whether the agent's program is in the runtime, asked after `start` and before the agent is typed; for `docker` a missing one is `start_failed`, naming it |
| Terminal | `engine` | the bot's `TerminalEngine`, with the contract of `CORE-9` |
| Files | `files` | the bot's `BotFiles` (see what `BotFiles` gives below) |
| | `hook_log_dir` | the folder of the bot's hook log, as a path in the runtime, asked before the agent is launched |
| | `sessions` | the bot's `SessionStore`: the kind's own over `DiskFiles` for `local`, `RemoteSessions` for `docker` |

The Local runtime gives `HerdrEngine`, `DiskFiles` and the kind's `SessionStore`; the Docker runtime
gives `RemoteEngine`, `RemoteFiles` and `RemoteSessions`, whose calls go through the runner to the
same code inside the container.

Each method can fail as an engine call fails (`CORE-9`), and the core maps it the same way.

The status adds to the reason of a started bot (`CORE-3`), before the engine is asked:

| Runtime status | Reason |
| --- | --- |
| `running` | asked of the engine, as today |
| `exited`, `missing` | `missing` |
| `unavailable` | `unavailable` |
| `gone` | `gone`, a new reason with the status `stopped` |

So a bot whose container has exited is `stopped` and can be started again, and one whose runner is
not connected is `unknown`, since every call through it is `Unavailable`. `gone` is checked for a `docker` bot also when its stored lifecycle is
`created` or `stopped`, since its start would be refused.

## An agent's files are read where they live

- The runner opens the Claude Code transcript and Grok's `session.sqlite` inside the container,
  with the same `SessionStore` as the node, and sends back only the result: the turns of the window
  asked for, the list of sessions, and the facts the status needs. No whole file crosses the link.
- Every call of `SessionStore` (`exists`, `list`, `transcript`, `stamp`, `current`, `resumable`)
  goes through these reader messages (`RUNNER-1`), not through `BotFiles`.
- On the node, for `local`, a reader reads only what it needs: a transcript from its end for the
  newest turns, then only the bytes added since, as the hook log is read. A JSONL transcript only
  grows. The first read of a transcript is the exception below.
- `current` and `resumable` read the hook log themselves, where the reader runs. No hook log text
  crosses the runner as an argument.
- `SessionStore` becomes async. The spike before R2 showed that this is required, also for the
  hook log reads on the way to a bot's status.

**The exception for large transcripts.**

- The rule: the first read of a transcript is one streamed pass, with bounded memory, that builds
  an index of where each turn starts. The index is kept by the file's size and time, and is reset
  when the file is rotated. Later reads take only the new bytes, and seek to the turns of the window
  asked for. `total` and `since` keep their meaning.
- Why: `total` and `since` are absolute turn indices, so the reader must know how many turns come
  before the window, which reading from the end alone cannot tell.
- What would end it: an API that pages by a cursor instead of by turn index.

## What `BotFiles` gives

`BotFiles` is for what is still raw access to files: the hook log, and the files of the home.

- `realpath(path)`: the path with links resolved.
- `stat(path)`: an lstat, which does not follow a link, with the size, the time and a type: file,
  folder, link or other.
- `list(path)`: each entry with its name and its stat.
- `read(path, offset, max)`: a part of a file. Each read stays within the 16 MiB cap; a larger file
  is read by a loop of such reads. The hook log is read this way, only the bytes added since.
- `clear_hook_log(path)`: empty the hook log before a start, with folder `0700` and file `0600`.
  It is the only write.
- `local_path(path)`: the checked real path, when the file is on this disk, so that a file such as
  Grok's `session.sqlite` can be opened as a file. `DiskFiles` gives it; `RemoteFiles` gives none,
  since the runner opens the database in place.

Every path lies in the home, the agent's config directory or the folder of the hook logs, after
links are resolved: a link inside them to a file outside is refused, while `stat` of the link itself
answers.

The node keeps the realpath of a bot's home, read once, at the first read that finds it, since a
home does not move. There is no call that stats several files at once.

## The hook log belongs to the runtime

The runtime owns the path of the hook log: `Runtime::hook_log_dir(bot)` gives it, as a path in the
runtime, before the agent is launched, and the kind puts that path in the hook command. The kind
does not build it. In the spike before R2, a kind that built the path itself and a runtime that read
another one left hook logs in the wrong place.

The hook log is emptied before each start. When the bot is removed, the Local runtime removes its
hook log (`destroy`); a `docker` bot's stays in its volume, which is kept.

`Runtime::engine_kind()` gives the engine kind of the runtime, since binding a bot needs it before
the bot exists.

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

Any other absolute value passes: it may be a path in the image. The message is: `profile <p> sets
<VAR> to a path on the zuisd machine, which a <runtime> bot cannot see; use a path relative to the
bot's home, or leave it out`.

## What the spike before R2 measured

A throwaway spike ran the adapter through a fake runner on a socket pair, release build:

- Grok's `session.sqlite`, read as bytes, had to be copied whole on every change, with its WAL, or
  the rows still in the WAL were missing: 338 MB took 1.82 s through the pair, against 0.49 s on
  disk. This is why the runner reads an agent's files where they live (above).
- A status tick made about 1.4 file round trips per `term.find`, most of them for the realpath of
  the home, which the node now keeps.
- A call over the pair added about 25 to 30 µs, against 0.2 to 0.3 ms for a Herdr call. A real
  WebSocket and a container network were not measured.

## What moved behind it

| In 0.6 | In 0.7 |
| --- | --- |
| `TerminalAgent` picks its engine by the engine kind in the binding | the engine of the bot's runtime |
| `HomeMaker` in `zuis-server` makes the home on the node's disk | `provision` |
| `HookLog` reads `sessions/<label>.jsonl` in `node/state/` | `files`, at the path of `hook_log_dir` |
| `SessionStore` of `zuis-claude` and `zuis-grok` reads the disk | the same store, async: in the node for `local`, in the runner for `docker` |
| starting the Herdr server (`HERDR-3`) | the Local runtime |

The send gate, the send log, auth and the registry stay where they are.


## The record

A bot's record gains `runtime`, `local` or `docker`, set at create and never changed. The table
`bots` gets the column `runtime` in the schema file after the one of 0.6; every bot of 0.6 gets
`local`. A `docker` bot's container and volume have their own name (`DOCKER-1`), kept in the column
`box` of the same schema file, so that a later shared container needs no migration (`PRN-13`).
They are still found by their Docker labels; the name is a shortcut (see the lifecycle rules).

A bot cannot change its runtime in 0.7: its home would have to move.

## API, CLI and web UI

- `POST /v1/bots` takes an optional `runtime`, `local` by default. An unknown one is 422
  `runtime_unknown`; one that this node does not offer now is 503 `runtime_unavailable`. `home`
  with `docker` is `invalid_request`, since the home is in the container.
- A bot carries `runtime`, an open string like `provider` (`API-1`), `sandboxed`, `run_as`,
  `volume` and `missing`.
- `start` can answer 409 `runtime_gone`, and create and start 422 `profile_not_for_runtime`.
- A remove answers 204, or 200 with `{detail, volume: {name, kept}}` when the runtime left
  something (`SERVER-1`).
- `GET /v1/runtimes` lists the runtimes of the node, each with `sandboxed`, `run_as`, whether it is
  available and why not.
- `zuis create <name> --profile <p> [--runtime local|docker]`. `zuis ls` gets the columns
  `RUNTIME`, `SANDBOX` and `USER`.
- The web UI shows the runtimes as below.

## The web UI

**The bot list.** One "List options" menu replaces the buttons Group by team and Manage teams. It
holds the toggles Group by team, Show profile and Show runtime, a separator, and Manage teams….
A toggle keeps the menu open, so several can be changed at once. Show profile puts the profile's name
under each name, such as `claude-auto`, and Show runtime the runtime with its shield; with both, the
line is `<profile> · <shield> <runtime>`. The agent kind is in the row's tooltip and in Details. A
row's tooltip names the status, the reason, the kind and the runtime whatever is shown.

The choices are kept in the browser's `localStorage`: `zuis-bots-show-profile` and
`zuis-bots-show-runtime`, off by default, and `zuis-bots-group-by-team`, on by default as before.
When the storage cannot be used, the defaults apply and a choice is not kept.

**Add bot.** The dialog has a Runtime choice, from `GET /v1/runtimes`, asked each time it opens:

- Local is first and picked by default. While it is picked, a note says that it is not sandboxed:
  the agent runs as the same OS user as zuis, with the machine's files in reach, and the bot can
  still be made.
- Docker can be picked only while it is available. Otherwise it is disabled with the reason the
  node gives. While the list is asked for it says it is checking; when the list cannot be read it
  says it was not checked, with Retry.
- A create answered with 503 `runtime_unavailable` keeps the dialog open with the error, and the
  list of runtimes is read again.

**The bot page.** The header has a runtime chip, with the shield and the runtime, which opens
Details. Details has the rows Runtime, Sandboxed, Runs as and, for a bot with a volume, Volume. Runs
as is the uid, with whether it is zuisd's user and the user namespace when there is one; with no
uid it is `unknown`, with "zuis could not tell the user from the image".

**A `gone` bot.** Its row shows a `gone` tag in place of the status dot, and on a wide screen the
page's header shows it too. The
page says which part was removed outside zuis, the container or the volume, and that zuis makes no
empty one in its place. Start and Continue are disabled, with the reason; Remove stays. A start
answered with 409 `runtime_gone` shows the error, and the page is read again.

**Remove.** The question says what the remove does, by the runtime: for a `local` bot that the home
folder is kept; for a `docker` bot that the container goes and the volume, named, is kept with the
home in it, or is already gone. After a `DELETE` answered with 200, a status notice names the
volume and whether it was kept or already gone. It stays until it is dismissed. A `local` bot's 204
is as before.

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

Steps 1 to 4 are done, and so is the part of step 5 for the API, the CLI and the web UI; the docs
are still to come. The spike of step 2 showed that the three traits are enough, with what this
spec now says of `BotFiles`, the readers and the hook log, and the frame and the gap rule of
`RUNNER-1`.

## The active specs that changed with it

`CORE-2` (the record), `CORE-3` (the runtime's status and the reason `gone`), `CORE-6` (create,
start, stop and remove through the runtime), `CORE-8` (`ZUIS_URL`, `ZUIS_HOME` and the config folder
in a runtime of its own), `CORE-10` and `CLAUDE-1` (reading a window, through the runtime's reader),
`SERVER-1` (`/v1/runtimes`, the new codes, the answer of a remove), `SERVER-2` (the columns and
`runner_tokens`), `SERVER-3` (the Docker variables, the folders, the start-up), `SERVER-4` (homes of
`docker` bots), `API-1`, `CLI-1`, `CLI-2` and `CLI-4` (what the skill covers).
