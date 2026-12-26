# Profiles, model and permission mode

A profile is a recipe for a bot: which agent program, with which flags and environment. `zuis
create NAME --profile P` picks one, and the bot keeps it for every start.

```console
$ zuis profiles
NAME    KIND         SOURCE   MODEL  DESCRIPTION
claude  claude-code  builtin  -      Claude Code
grok    grok         builtin  -      Grok
```

`SOURCE` says where it comes from: `builtin` (always there), `config` (the file `config.toml` of
`zuisd`) or `stored` (made over the HTTP API of `zuisd` and kept in its database).

## A profile

| Field | Meaning |
| --- | --- |
| `kind` | `claude-code` or `grok` |
| `command` | what runs: leading `KEY=VALUE` words are the environment, then the program and its flags; no shell runs it, so nothing is expanded |
| `description` | shown in lists |
| `model` | passed to the agent as its model flag |
| `permission_mode` | passed to the agent as its permission flag |

`zuisd` refuses a profile with a control character in the command, a model or permission mode in
both the command and its own field, `ZUIS_BOT` in the command, or, for Claude Code, `--settings`.
For Grok it refuses flags that choose the conversation (`-s`, `-r`, `-c`, `--fork` and their long
forms): zuis chooses it.

A profile named `claude` or `grok` in `config.toml` replaces the built-in one. The file is read once,
so a change needs a restart of `zuisd`. A stored profile is added and removed over HTTP with a
token; it can be removed only if no bot uses it.

## Model and permission mode

- `model` is the name the agent takes (for example `haiku` or `sonnet`).
- `permission_mode` for Claude Code is its own flag: `manual` (the default; the agent asks before it
  acts), `auto` and the other modes `claude --help` lists. With a looser mode the agent runs
  commands without asking the person.

Both decide what an agent may do without a human looking. Choosing or changing them, for yourself
or another bot, is the person's decision. A bot cannot change a profile with the `zuis` command.

## What every start adds

- `ZUIS_BOT=<name>` in the environment (a profile may not set it), so the `zuis` command run by the
  agent says who sends.
- For Claude Code, `CLAUDE_CODE_DISABLE_AGENT_VIEW=1`: the agent view would move a conversation
  to a background process that zuis cannot see.
- A short text for the agent, with its name and how to answer a `<sender>` message: for Claude Code
  through a `SessionStart` hook (so also after `/clear` and compaction), for Grok through its
  `--rules` flag, joined with the `--rules` of the profile if it has one; Grok takes it only when a
  conversation begins, so a continued Grok bot keeps the text it began with. `zuis guide` prints more.
