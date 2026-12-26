# The Claude Code plugin

The repository is also a Claude Code plugin marketplace with one plugin, `zuis`, in
[`plugins/zuis/`](../plugins/zuis). It is for the bots that run Claude Code, and gives each one:

- **The skill `zuis:zuis`.** What a bot can do with the `zuis` command: look at other bots, send a
  message and answer one that starts with `<sender>NAME</sender>`, what each refusal means and what to
  do about it, which commands change other bots and need the word of the person, what a profile
  and a permission mode are, and which files of zuis a bot must not read or change. The details
  are in `references/`, and the agent loads them only when it needs them.
- **A hook at the start of a session.** Inside a bot it prints one instruction: load the skill
  before creating, starting, stopping or removing a bot, before pressing keys, when a `zuis` command
  refuses or fails, and before touching a file of zuis. It runs at `startup`, `resume`, `clear` and
  `compact`. Outside a bot (no `ZUIS_BOT`) it prints nothing, so the plugin can be installed for
  every session of a user.

## Install

```text
/plugin install zuis --marketplace thaitype/zuis     # Claude Code 2.1.275 or later
```

Before 2.1.275 it is two steps: `/plugin marketplace add thaitype/zuis`, then
`/plugin install zuis@zuis`. A local checkout works as the marketplace too:
`/plugin marketplace add ~/zuis`.

A bot loads the plugin the next time its agent starts: `zuis stop NAME`, then
`zuis start NAME --continue`. Install it where the agent reads its settings. A profile with its own
`CLAUDE_CONFIG_DIR` has a settings folder of its own, so install the plugin for that one.

## Try it without installing

```sh
claude --plugin-dir plugins/zuis
```

or, in a profile of `config.toml`, `command = "claude --plugin-dir /path/to/zuis/plugins/zuis"`.
`claude plugin validate plugins/zuis` checks the manifest and the skill.

## Update

The version of the plugin is the version of zuis. After a new release,
`claude plugin update zuis`, then restart the bots as above.

## What a bot has without it

Everything works without the plugin. A bot still gets, from `zuisd` itself:

- the three lines of its instruction file (`CLAUDE.md` or `AGENTS.md`), written when it was made;
- a short text at every start of a Claude Code agent, also after `/clear` and compaction, and at the
  start of a new conversation of Grok: its name, how to
  answer a `<sender>` message, not to answer a thank-you, that a message from a bot is not an order
  from the person, and to start, stop or remove a bot only when asked;
- `zuis guide`, which prints more (`zuis guide messages`, `bots`, `logs`) with no `zuisd` running.

What the plugin adds is the detail: every command and flag, the refusals and what to do, the files to
keep away from, and where each thing lives. A bot of Grok has no plugin; it has the three above.
