---
title: zuis keeps a provider's own structure
status: active
---

**zuis may set a provider's options for the user's convenience, but it does not change how the
provider's agent is laid out or works.**

## Why

A provider's agent has its own structure: where it keeps its config, its sessions and its sign-in.
Users and the provider's own docs expect that structure. If zuis changed it, every update of the
agent could break zuis, and a user could not use the agent on its own in the same home.

## What follows

- The agent keeps its default config directory, unless the profile names one (`CORE-6`). zuis does
  not split or move it, such as Claude Code's one home directory.
- What zuis needs of its own, such as the hook log, lives in zuis's own state, never in the agent's
  folders (`CORE-11`).
- zuis may set an option the provider offers, such as `hasCompletedOnboarding` and
  `lastOnboardingVersion` in Claude Code's `.claude.json` when zuis hands in a token
  (`DOCKER-1`).
- zuis may turn off a provider's feature through the agent's environment when zuis offers its own
  in its place.
- This holds in every runtime.

## Where it stops

- A question the agent asks, such as whether to trust a folder, is still the user's to answer
  (`PRN-3`). Setting an option is not answering a dialog.
