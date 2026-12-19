---
title: Profiles, agent kinds and the typed command line
status: active
follows: [PRN-7]
---

A kind describes one agent program: the expected process, the instruction file, the agent name
the engine reports, and the flags for session, model, permission mode and exit.

| Kind | Process | Instruction file | Sessions | Model and permission mode |
| --- | --- | --- | --- | --- |
| `claude-code` | `claude` | `CLAUDE.md` | yes | yes, permission mode defaults to `manual` |
| `codex` | `codex` | `AGENTS.md` | no | no |

The `codex` values are not measured with a real agent. A wrong process or agent name only makes
zuis refuse to write. The behaviour of `manual` is not measured either.

The built-in profiles are `claude` and `codex`.

A command is split into words as a POSIX shell quotes them, but no shell runs it, so nothing is
expanded. Leading `KEY=VALUE` words are the environment. A value that starts with `~/` gets the
user's home. A profile is refused if it has a control character, no program, an unknown kind, a
model or permission mode its kind cannot take, a model both in the command and in `model`, or
the permission flag in the command.

A start types one line into a shell: the environment, then every argument in single quotes.
A control character anywhere refuses the line, since a newline would run a second command.

For `claude-code`, `CLAUDE_CONFIG_DIR` is given as a leading `KEY=VALUE` word. A profile that
sets it anywhere else in the command is refused, because zuis writes this variable itself
(`CORE-6`).

A profile's command is never shown, because it can hold account paths.
