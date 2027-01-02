# Limitations

What `zuis` does not do, what to watch out for, and what nobody has tried yet. Behaviour of Claude
Code, Grok and Herdr described here was measured on Claude Code 2.1.353, Grok 2.0.25 and Herdr
0.9.5, on Linux.

## Security

- **Every call needs a credential,** a few public routes aside, but a bot is not kept from asking
  for one. A bot runs as the same user as `zuisd` and can read the client file, the signing key,
  `zuis.db` and the file with the OIDC client secret, so it can drive the API. Auth tells callers
  from non-callers, not people from each other: everyone who is in has the same rights. With the
  password there is one password and no user names; with OIDC the audit log names the person (the
  provider's `sub`), but a person the provider lets in is not told from another by what they may do.
  A bot can also read `zuis.db`, where the password hash and the hashes of sessions are.
- **`zuisd` does no TLS of its own.** From another machine, put it behind an HTTPS proxy and set
  `ZUIS_PUBLIC_URL`. (It does speak https to an identity provider, with the system's root
  certificates.) `ZUIS_AUTH=false` turns auth off and is accepted only on a loopback address.
- **OIDC: a session outlives the provider's.** `zuisd` keeps no token of the provider, so signing
  out there, or removing the user there, does not end a web session here: it ends at 12 hours idle
  or 7 days, or with Sign out or `zuis auth sign-out-all`. A bearer token of the provider is
  checked by its signature and its expiry only, so one stays good until it expires (ask the
  provider for short ones). A key the provider takes away is dropped at the next refresh, within
  5 minutes. Only RS256 and ES256 JWTs are read; an opaque token is refused. The access token of
  the provider must carry the audience in `ZUIS_AUTH_OIDC_AUDIENCE`, which must not be the client
  id.
- **The first password can be set by a browser that signed in through the provider.** With OIDC and
  the password both on and no password set, whoever the provider lets in can set the password in
  Settings, without the setup code, and so gets the password way for everyone. Turn the password
  off (`ZUIS_AUTH_LOCAL=false`) if the provider should be the only way in.
- **OIDC: only one provider,** set at start; changing it needs a restart. With it down at start,
  `zuisd` starts, tokens are checked with the keys it saved in `oidc-jwks.json`, and a browser
  login answers 503 until the provider is back. A failed login shows a plain error, not a page.
- **`ZUIS_AUTH_LOCAL=false` leaves no way in but the provider.** If the provider is down and has
  never been reached from this state directory, nobody gets in until it is back; start `zuisd`
  once without the variable to get in with the password or a local token.
- **Messages are kept as they were sent, after cleaning.** The send log holds the text of every
  message in `zuis.db`, a secret pasted into one included; nothing is masked. A bot can read `zuis.db`.
- **With auth on, any `Host` is accepted.** The credential decides. The `Host` check that stops DNS
  rebinding runs only with `ZUIS_AUTH=false`.
- **The sending bot is a label.** `from_bot` is a label: zuisd puts the bot's name in the bot's
  environment, the CLI sends it, and zuisd records it as given. It is not proof of who sent the
  message.
- **A bot made before 0.6 has no word about the sender tag in its instruction file,** which was
  written when it was made. It learns what `<sender>NAME</sender>` means from the start text that
  zuisd gives: at its next start for Claude Code, and for Grok only in a new conversation (start it
  without `--continue`).
- **`zuisd` does not find the `zuis` command for a bot.** It sets `ZUIS_URL` and `ZUIS_HOME` in each
  bot, but `zuis` must be on the `PATH` of the Herdr server, which `zuisd` starts with its own
  environment.
- **Bots of the local runtime are not sandboxed.** An agent runs as you and can reach `zuisd` on
  loopback too. Two local bots run as the same user, so one can read and change the other's files
  and drive it. Keep your agents asking before they act.
- **There is no cap on tries by default.** A wrong secret makes the next try of that client wait
  longer (1 to 60 seconds), but a client with the right secret may ask for tokens as often as it
  likes. `[auth] tries_per_minute` in `config.toml` sets a cap for all clients together.

## The Docker runtime

- **A container shares the host's kernel** with Docker's default runtime. It is a boundary that
  helps, not one to trust against a hostile program. Set `ZUIS_DOCKER_RUNTIME` to a sandboxing
  runtime if you have one.
- **The agent can read its own runner token and its credential.** Both are files in the container,
  and the agent runs as the same user as the runner. Use a token made for this, and revoke it when
  a bot is not yours any more. With its token the agent can act as its own runner: it can show
  zuisd a false screen, false files or a false status of its own bot, but never act as another bot.
  A bot cannot read another bot's token or credential: each container has its own folders.
- **A sandboxed bot can send text to a local bot, which is not sandboxed.** The text is typed into
  an agent that runs as you. The escape of the sender tag stops the text from naming a false
  sender, not the request it makes. Keep local agents asking before they act.
- **A bot in a container can stop, or join, the turn of any bot,** a local one too: its `zuis` may
  send with `--steer` or `--now`, and may interrupt. Who may do what is a later topic.
- **zuis sets no CPU, memory or process limit on a container,** so a bot can load the machine.
- **The agent can reach the network** the way any program in a default Docker container can. If
  `zuisd` listens on an address the container can reach, such as `0.0.0.0`, it can reach `zuisd`
  there too, and needs a credential for it as any client does.
- **A bot's credential must be a token or a key you give it.** There is no sign-in inside the
  container, and a login the agent keeps in the volume stays in that volume only.
- **After the first start the agent in a bot's volume can update itself.** Building the image again
  does not change it; see [the Docker page](docker.md#where-the-agent-lives).
- **Removing a bot keeps its volume,** and a volume nobody removes stays on the disk.
- **Docker must be reachable on a unix socket.** A `tcp://` `DOCKER_HOST` makes the runtime
  unavailable.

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

- **The plugin is optional and only for Claude Code.** Without it a bot has the instruction file,
  the start text and `zuis guide`, which say how to answer and what the commands are, but not the
  skill with the details, the refusals and the files to keep away from. A Grok bot has no plugin.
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
- **The text a bot is told about zuis comes through the same hook** (see `zuis guide`). With hooks
  turned off, the bot has only the three lines in its `CLAUDE.md`. A bot that runs when `zuisd` is
  upgraded has the new text at its next start.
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
- **The text a bot is told about zuis is given with `--rules`.** If the profile command has its own
  `--rules`, `zuis` joins the two into one, the profile's first. Grok takes `--rules` when a
  conversation begins and ignores new ones when it is continued, so a Grok bot has a changed text,
  or the text at all if it was made before 0.6, only in a new conversation: start it without
  `--continue`. A bot that is continued keeps the text its conversation began with, and a bot of 0.5
  may answer another bot in its own pane instead of with `zuis send`.
- **`zuis` does not stop Grok from updating itself.** Grok's own setting applies.
- **A narrow terminal** has not been tried with real Grok.

## Waiting messages

- **A message that waited is cancelled when its bot stops,** is removed, or its agent exits, and
  its sender is not told. `zuis logs` shows it as `cancelled`.
- **While an agent looks gone, a send is refused** (`bot_not_running` or `bot_missing`). zuis
  ends the run only after two looks 5 seconds apart, and until then types and cancels nothing. It
  is safe to send again.
- **A message that may have arrived is not typed again.** It is `uncertain` in the send log, for
  example after `zuisd` was ended while it typed.
- **A second message right after a first one waits** until the bot was seen busy, or 2 seconds,
  so that it does not land in the turn the first one began.
- **A stop of a container can outlast the 90 seconds `zuis` waits** when each call to its runner
  runs out. `zuis` then gives up without knowing whether the bot stopped: look with `zuis ls`.
- **A steered message can change the turn it joins.** Claude Code may move a long shell command
  to the background to read it, and go on without its result.
- **A question that appears in the instant of a steer gets its Enter.** zuis reads the screen right
  before it types into a turn, and cannot close the moment between the two.
- **A message that cannot be steered waits as any other,** and the answer says the mode `queue`.
  Grok takes text while it works only with `follow_up_behavior = "steer"` in its `config.toml`,
  read at the start of the bot. `/new` and `/clear` are never steered into a Grok turn.
- **Grok cannot be interrupted while text stands in its input box,** since its `Ctrl+C` would take
  the text and leave the turn running: send or clear the text first. Text typed in the instant
  between zuis's look and its key is lost.
- **A steered line can outlive a Send now, or be lost to it.** It may still run afterwards, be cut
  off, or never be acted on. It stays `delivered` in `zuis logs`. A plain interrupt can cut off a
  line that had joined the turn early.
- **Send now stops only a line that zuis steered.** A line someone typed into the turn in the
  terminal is not stopped, and the message waits first in line.
- **Send now can leave the turn stopped and the message still waiting,** for example when the bot
  is not ready 10 seconds after the key. The message is typed once it is ready.
- **An interrupt of Claude Code can clear what you typed.** When the input box was empty before the
  key, what is in it once the turn has ended counts as the prompt the key brought back, and is
  cleared, also text typed in the terminal in between.
- **What an interrupt brought back can stay.** zuis looks for 3 seconds after the key. If the turn
  goes on for longer, nothing is cleared, and what waits is not typed over that text: the queue
  stands until you clear the box in the terminal.
- **An interrupt does nothing to a bot whose state cannot be told** (`bot_not_ready`). Look with
  `zuis peek`, and press the key with `zuis keys`.

## Auto trust

- **The file is replaced, not edited in place,** so another owner, an access control list and hard
  links of it are not carried over. Its mode stays, and a symbolic link stays a link.
- **Only one `zuisd` writes one after the other.** Two of them, or an agent that writes the same
  file, are only guarded by a last read right before the replace. zuis then writes nothing, and
  the bot asks.
- **A profile command that sets `HOME`** is not followed: without `CLAUDE_CONFIG_DIR` the entry
  goes to `~/.claude.json` of the user of `zuisd`.
- **A Docker image built from an older zuis** ignores the setting, and no line says so: the bot
  asks. Build the images again after an upgrade.

## Status and live view

- **A badge can lag.** The web UI's list refreshes every 5 seconds. `zuisd` checks the live state
  again before it types a message.
- **Keys are typed whatever the status is,** so that you can answer a dialog. Look at the screen
  before you press them.

## Data

- **A `zuis.db` is upgraded, never downgraded.** An older database is upgraded at start and keeps
  its bots, profiles and teams; 0.6 adds the send log. One from a newer `zuisd`, or one
  that has been changed by hand, stops `zuisd`, naming the file. Copy `zuis.db` before you upgrade, because you cannot go back.
- **Stop your bots before you upgrade.** A bot whose record is lost (a deleted database) keeps its
  pane running in Herdr, unknown to `zuis`.
- **The send log is never emptied.** `zuis.db` grows with every message. Past
  `ZUIS_LOGS_WARN_SIZE` (1 GiB by default) zuisd logs a warning for each new message, and still
  deletes nothing.
- **The move from 0.5 is one way.** zuisd 0.6 moves the files of 0.5 into `~/.zuis` at its first
  start; 0.5 does not find them there. Bot homes stay where they were. The move code goes at 1.0.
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
- **A Claude Code token in a container for days,** with its expiry, its revocation and its rate
  limits, and long sessions with tools. One prompt and the signed-in terminal were tried.
- **Grok in a container with a real key.** It was tried with a stand-in key only.
