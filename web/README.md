# Web UI

```sh
pnpm install
pnpm --filter web dev
```

The dev server sends `/v1` to a `zuisd` on `127.0.0.1:7420`. `VITE_API=mock pnpm --filter web dev`
runs on a mock held in the browser instead, with made-up data.

`pnpm --filter web notices` rewrites the package list in `THIRD-PARTY-NOTICES.md`;
run it when the contents of the build change.

`pnpm --filter web e2e` builds the UI and `zuisd` and drives them in headless Chromium against a
Herdr session of its own, with a stand-in for the agent. It needs `herdr`, `python3` and Chromium
(set `CHROMIUM` to its path if it is not found). `SHOTS=<dir>` keeps pictures.

`pnpm --filter web e2e:logs <dir>` builds the UI on the mock (no `zuisd`, no Herdr) and takes pictures of the
account menu and the logs page at 390 and 1280 px, dark and light, checking the layout as it goes. It needs
Chromium. `?as=sso` or `?as=password` on a mock build opens it signed in that way.

`pnpm --filter web e2e:oidc` does the single sign-on flow against Hydra in docker
(`oryd/hydra:v2.3.0`, a container of its own that it removes). `pnpm --filter web dev:oidc` starts
the same provider and keeps it running, with a login page that asks for a name, and prints the
variables to start `zuisd` and `zuis` with, to try single sign-on by hand.
