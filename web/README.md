# Web UI

```sh
pnpm install
pnpm --filter web dev
```

The dev server sends `/v1` to a `zuisd` on `127.0.0.1:7420`. `VITE_API=mock pnpm --filter web dev`
runs on a mock held in the browser instead, with made-up data.

`zuisd` does not serve every route the UI knows (those are listed in `src/api/pending.ts`). The UI
does not ask it for a transcript or a session list yet, though it serves both. Against `zuisd`, a
bot opens on its Terminal, the transcript and the session list are not there, and teams are kept in
the browser.

`pnpm --filter web notices` rewrites the package list in `THIRD-PARTY-NOTICES.md`;
run it when the contents of the build change.

`pnpm --filter web e2e` builds the UI and `zuisd` and drives them in headless Chromium against a
Herdr session of its own, with a stand-in for the agent. It needs `herdr`, `python3` and Chromium
(set `CHROMIUM` to its path if it is not found). `SHOTS=<dir>` keeps pictures.
