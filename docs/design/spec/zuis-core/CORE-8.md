---
title: Profiles, agent kinds and the typed command line
status: active
follows: [PRN-7]
---

A kind is one agent program: an implementation of `AgentKind` in a crate of its own. It gives the
expected process, the instruction file, the agent name the engine reports, the config directory
variable, the rules for a profile, the command and environment of a start, the exit command, the
keys that are refused and, if it has them, the saved conversations (`CORE-10`). It may also ask for
the screen to be read where the engine's hint is not enough. `TerminalAgent` picks the kind by the
name stored in the bot's record and knows no program itself; `zuisd` builds the list of kinds.

| Kind | Crate | Process | Instruction file | Sessions | Model and permission mode |
| --- | --- | --- | --- | --- | --- |
| `claude-code` | `zuis-claude` | `claude` | `CLAUDE.md` | yes | yes, permission mode defaults to `manual` |
| `grok` | `zuis-grok` | `grok` | `AGENTS.md` | yes | yes, no default permission mode |

The behaviour of `manual` is not measured. The built-in profiles are `claude` (`claude`) and
`grok` (`grok --minimal --no-memory`).

A start of `grok` passes `-s <uuid>` for a new conversation and `-r <uuid>` to resume one, never
`-c`, and sets `GROK_PROMPT_SUGGESTIONS=false`. `GROK_HOME` follows the rule of the config
directory (`CORE-6`). A profile command with a flag that chooses the conversation is refused.

Every start of `claude-code` sets `CLAUDE_CODE_DISABLE_AGENT_VIEW=1`, over what a profile says.
With the agent view, one Left key in an empty prompt moves the conversation to a background
process that stop and remove do not reach, and the next message starts another conversation there
(measured on 2.1.353). A command that unsets the variable itself, with `env`, is not stopped.

Every start of every kind sets `ZUIS_BOT=<bot name>` as a leading `KEY=VALUE` word, so that the
CLI run by the agent names the bot it runs in (`SERVER-6`). A profile command that sets `ZUIS_BOT`
is refused.

Every start of every kind also sets `ZUIS_URL` and `ZUIS_HOME`, so that `zuis` in the pane reaches
this zuisd whatever the environment of the engine's server is. For the local runtime, `ZUIS_URL` is
`http://` and the address zuisd listens on, as the machine itself reaches it: `0.0.0.0` is said as
`127.0.0.1` and `[::]` as `[::1]`, any other address as it is, and with port 0 the port that was
really bound. The address is known before any bot can start. `ZUIS_HOME` is the home of zuisd
(`SERVER-3`), also when it was given with `--herdr-socket`. A runtime with its own filesystem sets
both itself, and zuisd's values do not reach its bots: for `docker`, `ZUIS_URL` is
`unix:/run/zuis/runner.sock` (`RUNNER-1`) and `ZUIS_HOME` is `/home/zuis/.zuis` (`DOCKER-1`).

A profile that already sets one of the two keeps its value for that one, for the local runtime. For
a runtime that sets them itself, such as `docker`, the runtime's value wins over the profile's.

In a runtime with its own filesystem, the default config folder of the agent (`~/.claude`,
`~/.grok`) is in the home of the user the agent runs as there, and the config-folder variables of
zuisd's own environment are not used (`CORE-6`). A profile of a `docker` bot may not hold a path of the machine of zuisd
(`profile_not_for_runtime`, `CORE-11`).

A command is split into words as a POSIX shell quotes them, but no shell runs it, so nothing is
expanded. Leading `KEY=VALUE` words are the environment. A value that starts with `~/` gets the
user's home. A profile is refused if it has a control character, no program, an unknown kind, a
model or permission mode its kind cannot take, a model both in the command and in `model`, the
permission flag in the command, `ZUIS_BOT` in the command, or, for `claude-code`, `--settings` in the command. zuis passes
`--settings` itself (`CLAUDE-1`), and Claude Code keeps only the last one (measured on 2.1.353).

A start types one line into a shell: the environment, then every argument in single quotes.
A control character anywhere refuses the line, since a newline would run a second command. A
variable that the runtime fills from a file (`CORE-6`) is written as `KEY="$(cat -- '<path>')"`,
with an absolute path, so that the shell reads the file and its content is never in the line. The
session spec sent to a runner carries these as `env_from_file` (`RUNNER-1`).

For `claude-code`, `CLAUDE_CONFIG_DIR` is given as a leading `KEY=VALUE` word. A profile that
sets it anywhere else in the command is refused, because zuis writes this variable itself
(`CORE-6`, `CLAUDE-3`).

## Where profiles come from

| Source | From | Removable |
| --- | --- | --- |
| `builtin` | the kinds | no |
| `config` | `config.toml`, read once | no |
| `stored` | made through `zuisd`, kept in its database (`SERVER-2`) | yes |

A stored profile has the fields of a `config.toml` one and passes the same checks, when it is made
and again at each start of `zuisd`, where one that fails stops `zuisd`, naming it (`SERVER-2`). It is kept as written; `~/` is expanded when it is used.

A name a built-in or config profile has cannot be created (`profile_exists`). If `config.toml`
gains a stored name, the config profile is the one listed and used; the stored one stays unseen,
cannot be removed, and returns when the file drops the name.

A stored profile that a bot names cannot be removed (`profile_in_use`). The core lets no bot be
made while a profile is being removed. There is
no edit.
