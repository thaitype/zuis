---
title: What a bot shows of its runtime
status: active
follows: [PRN-12, PRN-11]
---

Every bot shows whether it is sandboxed and which OS user its agent runs as, so that a user never
has to guess where an agent can reach. A bot that runs as the same OS user as zuisd can read
zuisd's secrets; running bots as another OS user is the fix (`PRN-11`). Each runtime reports what
is true on this node.

## `sandboxed`

- Each runtime says whether it is sandboxed: `local` is not, `docker` is (`DOCKER-2`).
- A bot carries `sandboxed` from its runtime, and `GET /v1/runtimes` gives it for each runtime.
- Creating a `local` bot warns that the agent runs as the same user as zuisd, with the node's
  files in reach: `zuis create` prints it on stderr, and the new-bot dialog shows it when `local` is
  picked. The warning does not stop the create.

## `run_as`

- Each runtime reports `run_as`: `uid` (a number, or null while it is not known), `same_user`
  (whether that is zuisd's OS user: true, false, or null when it cannot be told), and
  `user_namespace` (`none`, `userns-remap` or `rootless`). A bot carries the `run_as` of its
  runtime.
- `local`: always zuisd's user, with `none`.
- `docker`: the uid of the image's user, read before any container runs and again at each start,
  since the image may have been built again (`DOCKER-2`). Docker's own info says whether it maps
  users away from the host. `same_user` is true when the uid equals zuisd's with `none`, false with
  `userns-remap`, and null with `rootless`.
- The uid the runner sends in `bot.hello` is not used (`RUNNER-1`).

## Where it is shown

- `GET /v1/runtimes`, and every bot in the API (`API-1`).
- `zuis ls`, in the columns `SANDBOX` and `USER` (`CLI-2`).
- At every start zuisd logs one line per runtime, at the normal log level, with whether it is
  available, sandboxed, the uid, the user namespace and whether it is zuisd's user. It is always
  written, since how a node is set up decides what it says.
- The web UI, by these rules:
  - A bot's page shows its runtime and whether it is sandboxed, and its details show `run_as`. A
    row's tooltip always names the status, the reason, the kind and the runtime. Whether the list
    shows the profile's name and the runtime under each bot is the user's choice.
  - The new-bot dialog offers the runtimes the node has. One that is not available cannot be
    picked, and shows why.
  - A `gone` bot says which part was removed outside zuis, and that zuis makes no empty one in its
    place. It cannot be started; it can be removed.
  - The question before a remove says what is kept: the home folder of a `local` bot, the volume of
    a `docker` bot, named. After the remove, the volume is named again, kept or already gone.
