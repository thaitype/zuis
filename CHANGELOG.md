# Changelog

All notable changes to zuis are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the versions follow
[Semantic Versioning](https://semver.org/). Until 1.0, a minor version may change the command line,
the HTTP API or the web UI.

## [Unreleased]

### Added

- The database gets a second schema file for authentication: the instance password, machine
  clients, web sessions and an audit log. A 0.4 database upgrades and keeps its bots, profiles and
  teams; a database that `zuisd` cannot read stops it, naming the file.

## [0.4.0] - 2026-12-21

The first tagged release.

### Added

- The web UI, served by `zuisd` itself. A bot list with its status, a transcript, a live
  Terminal view with the keyboard captured, teams (named groups of bots), earlier sessions of a
  bot, and a light and a dark theme.
- The HTTP API tells when a bot was last active and which machine it is on, and takes every
  keystroke, literal text, and a resize of a bot's pane.
- `zuisd` tells of a bot's changes over a WebSocket.
- Grok as a second kind of agent, next to Claude Code, with its own built-in profile. Every
  bot now has a kind, and the web UI and the API show it.
- A security policy, and the README lists the supported programs and what was tried with.
- One version number for everything. `zuis --version`, `zuisd --version`, `/v1/health` and
  the web UI show it. `scripts/bump-version.sh` changes it, and CI checks that it agrees.
- [releasing](docs/releasing.md) and "Build from source" in the README.

### Changed

- The web UI follows the size of its window, and resizes the pane of a bot to fit.
- A transcript that cannot be read is told apart from a bot that has none (the API answers
  `transcript_unreadable`).

### Fixed

- A bot is started with Claude Code's agent view off, and Ctrl+Z is refused for a Claude Code
  bot, since it would suspend the program.
- The terminal scrolls back to earlier output.
- Escape closes a dialog opened from a menu, and a message typed while another is being sent
  is kept.
- Interrupt sends the key of the bot's own kind.

[Unreleased]: https://github.com/thaitype/zuis/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/thaitype/zuis/tree/v0.4.0
