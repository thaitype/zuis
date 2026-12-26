# Releasing

A release is a version in the code and a tag on `main`. There are no prebuilt binaries: people
build from source (see the README). Each tag has a GitHub Release with a note for users (step 5).

The version lives in `[workspace.package]` in `Cargo.toml`. `scripts/bump-version.sh` writes it
everywhere else, and `scripts/check-version.sh` (run by CI) fails when anything disagrees.

1. On the branch that holds the work, write the changes for users under `## [Unreleased]` in
   `CHANGELOG.md`, then run:

   ```sh
   scripts/bump-version.sh X.Y.Z
   ```

   It needs a clean tree and a version greater than the current one. It sets the workspace version,
   the versions of the `zuis-*` crates in `[workspace.dependencies]`, `Cargo.lock` (through
   `cargo`), `api/openapi.json` and `web/package.json`, turns `[Unreleased]` into `[X.Y.Z]` with
   today's date, and adds its link at the bottom.
   Commit the result.
2. Open a pull request into `main` and wait for green checks.
3. Merge it **without squashing** (a merge commit or a fast-forward), so the commit that is tagged
   stays in `main`'s history. CI on `main` fails when the newest `vX.Y.Z` tag is not in it. If a
   squash happened by mistake, record the tag with a merge commit that changes no file:
   `git checkout main && git merge -s ours vX.Y.Z && git push`.
4. Tag the merged commit on `main` and push the tag:

   ```sh
   git tag vX.Y.Z && git push origin vX.Y.Z
   ```
5. Write the GitHub Release for the tag, for users. `CHANGELOG.md` stays technical; the note is
   short and in plain words. Create it with
   `gh release create vX.Y.Z --title "zuis X.Y.Z" --notes-file <file>` (the note of v0.5.0 is the
   model). Its parts, in order:
   - One or two sentences on what changes for a person, and that there are no prebuilt binaries,
     with the link to the README build steps at that tag.
   - `## What's new`: a few bold headings, each with one to three short bullets. Say what a person
     can do now; name a variable or a route only when they have to type it.
   - `## Before you upgrade from X.Y`: what to do first (copy a database, have something ready),
     what stops working, what a bot or a setting does differently. Leave it out when nothing
     applies.
   - `## More`: a link to that version's section of `CHANGELOG.md` and one to
     `docs/limitations.md`, both on the tag (`blob/vX.Y.Z/...`), not on `main`.

   Do not paste the `CHANGELOG`. Open the links before publishing.

Tests for the scripts: `scripts/test-version.sh`.
