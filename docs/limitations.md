# Limitations

What `zuis` does not do, what to watch out for, and what nobody has tried yet. Behaviour of Claude
Code, Grok and Herdr described here was measured on Claude Code 2.1.353, Grok 2.0.25 and Herdr
0.9.5, on Linux.

## Security

- **Every call needs a token,** but a bot is not kept from asking for one. A bot runs as the same
  user as `zuisd` and can read the client file, the signing key and `zuis.db`, so it can drive the
  API. Auth tells callers from non-callers, not people from each other: there is one password and
  no user names, and everyone who is in has the same rights. A bot can also read `zuis.db`, where
  the password hash and the hashes of sessions are.
- **`zuisd` does no TLS.** From another machine, put it behind an HTTPS proxy and set
  `ZUIS_PUBLIC_URL`. `ZUIS_AUTH=false` turns auth off and is accepted only on a loopback address.
- **Bots are not sandboxed.** An agent runs as you and can reach `zuisd` on loopback too, so one
  bot can drive another. Keep your agents asking before they act.

## Terminal

- **The web UI resizes a bot's pane to fit its Terminal view,** when the view opens and when its
  size changes. There is no way to turn this off. The CLI cannot resize; the API can
  (`POST /v1/bots/{name}/resize`).
- **Keyboard capture sends only keys that zuis has a name for.** Ctrl with an arrow, for one, stays
  with the browser. F1 to F12 go to the bot while the terminal has the focus, so F5 does not
  reload the page then. Alt is sent with a letter, an arrow, Enter or Backspace; on a Mac, Option
  with a letter types another character, which is not sent. Escape goes to the bot: to leave the
  terminal, click elsewhere or turn capture off.
- **A pane has 40 to 300 columns and 10 to 100 rows.** A view too small for that shows the screen
  scaled down, to 60% at most, and then scrolls. A phone 390 px wide gets about 50 columns and
  does not scroll sideways (tried in a desktop browser at that size).
- **A resize repeats lines in the terminal history,** because Claude Code draws again. The visible
  screen and the transcript are fine.
- **An attached `herdr` window decides the size.** A resize does not last while one is attached.
- **The last resize wins,** also between two browsers. A browser does not take the size back
  until its own view changes or is opened again.
- **A restart of `zuisd` forgets the size it set.** The screen then reports the pane's layout
  size until the next resize. An open web UI sends its size again when it reconnects.
- **At most 1000 rows of history are read back.** Read the transcript for the conversation.
- **Resizing uses a Herdr command outside its API** (`herdr terminal session control`). A new
  Herdr version may change it.

## Claude Code

- **The agent view is always off.** With it, one Left key moves the conversation to a background
  process that `zuis` does not see. A profile command that unsets
  `CLAUDE_CODE_DISABLE_AGENT_VIEW` itself is not stopped.
- **Ctrl+Z is refused** (`key_not_allowed`), because it suspends Claude Code and the bot takes no
  more input.
- **A profile command with its own `--settings` is refused.** `zuis` passes `--settings`, and
  Claude Code keeps only the last one. Use a settings file of the agent.
- **A start that meets a question ends `blocked`,** for example whether to trust the folder or to
  try another renderer. Look with `zuis peek`, answer with `zuis keys`, then send your message.
- **The conversation is followed through a `SessionStart` hook.** With hooks turned off, only
  `/clear` is followed, through a record Claude Code does not document.
- **The transcript format is internal to Claude Code.** A new version may change what is shown.

## Grok

- **Only the minimal mode is supported.** `zuis` reads Grok's screen, and knows the screens of
  `grok --minimal`. A profile without `--minimal` stays `unknown` and takes no messages.
- **The screen decides the status.** Herdr calls Grok idle while it works, asks for trust or
  waits for a sign-in. A new Grok version may change the words `zuis` looks for, and the bot then
  shows `unknown`. `zuis` sends no message to a screen
  it does not know.
- **A draft in the composer blocks messages.** Clear it in the terminal first. Ctrl+Z at an empty
  composer brings the last message back as a draft.
- **`zuis` types `/session-info`** before a stop, and after a `/new` or `/clear` it sent, to learn
  which conversation the bot is in. It shows in the terminal.
- **A `/new` or `/resume` typed in the terminal** is followed through Grok's session files, by
  which was written last. Another Grok run in the same folder can be taken for the bot's.
- **The transcript format is internal to Grok.** A new version may change what is shown, or the
  transcript is refused.
- **The transcript of a bot with a permission card** can miss the step that waits.
- **`zuis` does not stop Grok from updating itself.** Grok's own setting applies.
- **A narrow terminal** has not been tried with real Grok.

## Status and live view

- **A badge can lag.** The web UI's list refreshes every 5 seconds. `zuisd` checks the live state
  again before it types a message.
- **Keys are typed whatever the status is,** so that you can answer a dialog. Look at the screen
  before you press them.

## Data

- **There are no migrations before 1.0.** A `zuis.db` from another schema is refused. Delete it:
  bot records, teams and stored profiles are forgotten, bot homes are kept.
- **Stop your bots before you upgrade.** Deleting the database leaves their panes running in
  Herdr, unknown to `zuis`.
- **A new bot does not take an old home.** A directory with files in it is refused, so move the
  old home away or use another name.

## Not tried

- **A message that starts with `&`.** It may create a cloud session on your account. Do not send
  one.
- **A project `env` setting that overrides the agent-view variable.**
- **The `unknown` status in the web UI.**
- **A real phone,** and **Thai input methods.**
- **The cost of a long transcript.** The whole file is read on each request.
- **macOS and other systems.**
