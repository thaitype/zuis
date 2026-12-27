# Specs

A spec says what a reader of the code has to know about one crate: its contracts, states, error
codes and rules. Write only the important parts. What the code already shows does not belong in
a spec.

## One folder and one code per crate

| Crate | Folder | Keys |
| --- | --- | --- |
| `zuis-core` | `spec/zuis-core/` | `CORE-<n>` |
| `zuis-herdr` | `spec/zuis-herdr/` | `HERDR-<n>` |
| `zuis-api` | `spec/zuis-api/` | `API-<n>` |
| `zuis-server` | `spec/zuis-server/` | `SERVER-<n>` |
| `zuis-cli` | `spec/zuis-cli/` | `CLI-<n>` |
| `zuis-claude` | `spec/zuis-claude/` | `CLAUDE-<n>` |
| `zuis-grok` | `spec/zuis-grok/` | `GROK-<n>` |
| `zuis-runner` | `spec/zuis-runner/` | `RUNNER-<n>` |
| `zuis-docker` | `spec/zuis-docker/` | `DOCKER-<n>` |

`zuis-store`, the database, has no folder of its own: it is in `SERVER-2`. Nor have
`zuis-runner-proto`, the runner's wire types (`RUNNER-1`), and `zuis-botfiles`, the files of a bot on
a disk (`CORE-13`).

## Frontmatter

- `title`
- `status`: `draft`, `active` or `superseded`. A superseded spec names its replacement in
  `superseded_by`.
- `follows`: the principles the spec keeps, such as `[PRN-1, PRN-2]`.

## Creating one

`typdoc new CORE "<title>" --set status=draft` picks the next number. A spec is updated in the
same change as the behaviour it describes.

## Pointing to one from code

A comment names a key with a tag in its sentence, such as
`/// A client for one zuisd (@ref API-2).` This is how code points to any design document, a
principle as well as a spec. Each key has its own tag: `(@ref CORE-11, @ref CORE-12)`. A key is
never reused, so the pointer stays valid.

- A tag may name a draft, since a spec is a draft while its code is being built. It may not name a
  superseded document: that document names its replacement, and the code points to the
  replacement.
- A test fails when a tag names a key that has no document or a superseded one, when a key stands
  in a comment without a tag, and when a tag cannot be read. A word is a key when it starts with
  the code of a folder of documents, so `UTF-8` and `SHA-256` are not keys.
- A doc comment that becomes text of the public API, such as a description in
  `api/openapi.json`, names no key: the tag stands in a plain comment beside it.
- The schema files of the database have no tag and are not checked. A shipped file must never
  change, not even in a comment (`SERVER-2`).

A test that proves a guarantee of a catalog names the guarantee's id with `// @proves <id>` above
it (`PRN-15`).
