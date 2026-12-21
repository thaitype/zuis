# Changelog

All notable changes to zuis are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the versions follow
[Semantic Versioning](https://semver.org/). Until 1.0, a minor version may change the command line,
the HTTP API or the web UI.

## [Unreleased]

### Added

- 0.2: the web UI, served by `zuisd` itself. A bot list with its status, a transcript, a live
  Terminal view with the keyboard captured, teams (named groups of bots), earlier sessions of a
  bot, and a light and a dark theme.
- 0.2: the HTTP API tells when a bot was last active and which machine it is on, and takes every
  keystroke, literal text, and a resize of a bot's pane.
- 0.2: `zuisd` tells of a bot's changes over a WebSocket.
- 0.3: Grok as a second kind of agent, next to Claude Code, with its own built-in profile. Every
  bot now has a kind, and the web UI and the API show it.
- 0.3: a security policy, and the README lists the supported programs and what was tried with.
- 0.4: one version number for everything. `zuis --version`, `zuisd --version`, `/v1/health` and
  the web UI show it. `scripts/bump-version.sh` changes it, and CI checks that it agrees.
- 0.4: [releasing](docs/releasing.md) and "Build from source" in the README.

### Changed

- 0.2: the web UI follows the size of its window, and resizes the pane of a bot to fit.
- 0.3: a transcript that cannot be read is told apart from a bot that has none (the API answers
  `transcript_unreadable`).

### Fixed

- 0.2: a bot is started with Claude Code's agent view off, and Ctrl+Z is refused for a Claude Code
  bot, since it would suspend the program.
- 0.2: the terminal scrolls back to earlier output.
- 0.3: Escape closes a dialog opened from a menu, and a message typed while another is being sent
  is kept.
- 0.3: Interrupt sends the key of the bot's own kind.

## [0.1.0] - 2026-12-19

The first version: `zuisd`, the `zuis` command, profiles, bots kept in SQLite, a transcript and a
session list for Claude Code, and the HTTP API.

[Unreleased]: https://github.com/thaitype/zuis/compare/v0.1.0...HEAD
