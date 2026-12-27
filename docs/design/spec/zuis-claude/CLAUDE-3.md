---
title: The config directory of Claude Code
status: active
follows: [PRN-2, PRN-3, PRN-4, PRN-10]
---

The config directory variable of `claude-code` is `CLAUDE_CONFIG_DIR`. How zuis takes and keeps a
config directory is in `CORE-6`. In the typed command of a start it is `CLAUDE_CONFIG_DIR=<dir>`
when there is a directory, and `env -u CLAUDE_CONFIG_DIR` when there is none.

Setting the variable to `~/.claude` is not the same as leaving it unset. Measured on Claude Code
2.1.353: unset, the user's settings file is `~/.claude.json`; set to `~/.claude`, it is
`~/.claude/.claude.json`, and MCP servers and trust recorded in the first are not seen.

So when zuis hands a `docker` bot a token and sets the onboarding keys, it writes them to the
settings file this rule picks: `~/.claude.json` when the variable is unset, `<dir>/.claude.json`
when the profile sets it (`DOCKER-1`).
