---
title: Settings and profiles on the web page
status: draft
follows: [PRN-3, PRN-14]
---

The rules of the web page for the settings and the profiles of 0.8. The routes and what the server
does are in `SERVER-11`.

## The Settings page

One Settings page, reached from the user menu, has three parts in this order:

1. **Bots**: auto trust (`SERVER-11`). The switch says that it takes effect at the next start of a
   bot, and that turning it off removes no trust that was given.
2. **Profiles**: the profiles, as the Profiles page shows them today.
3. **Sign-in**: the password, as the Settings page has it today.

Logs stays outside it.

## Editing a profile

- A stored profile has Edit. The name and the kind are shown and cannot be changed.
- The command of a profile is never sent to the browser, as in 0.7. Its field is empty: left
  empty, the edit keeps the command; filled in, it replaces it.
- A built-in profile, or one from `config.toml`, has no Edit. It says where it comes from, and for
  `config.toml` names the file, and it offers Duplicate.
- Duplicate makes a new profile that takes the command of the one it copies (`copy_command_from`).
  With another kind nothing is copied, and the form asks for a command.
- The field "while the bot works" is `queue` or `steer`. For a kind that cannot steer, the form
  says that messages will wait.
- After a save, the page says that the change holds from the next start, and names the bots that
  use the profile.

## Changes to other specs

- `CORE-8`, Where profiles come from: as in `SERVER-11`.
