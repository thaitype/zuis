# Web UI

```sh
pnpm install
pnpm --filter web dev
```

The UI runs on a mock of zuisd held in the browser (`src/mock/`), with made-up
data. `VITE_API=real` sends requests to a zuisd on `127.0.0.1:7420` instead.
Some routes and fields the UI uses are not in zuisd yet; they are listed in
`src/api/pending.ts`.

`pnpm --filter web notices` rewrites the package list in `THIRD-PARTY-NOTICES.md`;
run it when the contents of the build change.
