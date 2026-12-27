---
title: A shared container
status: draft
follows: [PRN-13]
---

Designed, not built. A container holds one bot today (`DOCKER-1`). This spec says how several bots
would share one; `DOCKER-1` lists what is already built so that this needs no migration.

- **Joining.** A create names a `docker` bot whose container the new bot joins. The field and the
  flag are left to that version.
- **Joining a running container.** zuisd adds the bot's token and credential files to the mounted
  folders.
- **The container lives while any bot is in it.** A stop stops the container only when no other bot
  in it is started. `zuis rm` keeps the bot's home folder, and only the last bot's `rm` removes the
  container. A missing volume or container makes every bot in it `gone`. A new image waits until no
  bot in it is started.
- **Shared things.** The agents' default config is shared, as it is between the bots of one node:
  a sign-in in one bot's terminal signs in every bot of that agent in the container. A send names
  its bot with `ZUIS_BOT`, which must be one of the runner's bots, so `from_bot` stays a label.
- **Shown.** A bot shows the other bots in its container. `sandboxed` then means kept apart from the
  node, not from those bots; every bot in a container runs as the same uid.
- **The limitation.** Bots that share a container can read and change each other's files, their
  agents' sign-in and their runner tokens: the user's choice and risk.
