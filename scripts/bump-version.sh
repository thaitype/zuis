#!/usr/bin/env bash
# Sets the version everywhere it is written: scripts/bump-version.sh X.Y.Z
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib-version.sh

die() { echo "error: $*" >&2; exit 1; }

[[ $# == 1 ]] || die "usage: scripts/bump-version.sh X.Y.Z"
new=$1
[[ $new =~ $SEMVER ]] || die "'$new' is not a version like 1.2.3"

old=$(workspace_version)
[[ $new != "$old" && $(printf '%s\n%s\n' "$old" "$new" | sort -V | tail -1) == "$new" ]] ||
  die "$new is not greater than the current version $old"

[[ -z $(git status --porcelain) ]] || die "the working tree is not clean"
grep -q '^## \[Unreleased\]' CHANGELOG.md || die "CHANGELOG.md has no [Unreleased] heading"
prev=$(newest_changelog_version)

sed -i -E '/^\[workspace\.package\]/,/^\[/ s/^version = "[^"]*"/version = "'"$new"'"/' Cargo.toml
sed -i -E 's/^(zuis-[a-z]+ = \{.*version = )"[^"]*"/\1"'"$new"'"/' Cargo.toml
sed -i -E '0,/^  "version": "[^"]*"/ s//  "version": "'"$new"'"/' web/package.json
sed -i -E '0,/^    "version": "[^"]*"/ s//    "version": "'"$new"'"/' api/openapi.json
sed -i -E "s/^## \[Unreleased\].*/## [Unreleased]\n\n## [$new] - $(date -u +%F)/" CHANGELOG.md

repo=$(sed -nE 's#^\[Unreleased\]: (https://[^ ]*)/compare/.*#\1#p' CHANGELOG.md)
if [[ -n $repo ]]; then
  if [[ -n $prev ]]; then link="compare/v$prev...v$new"; else link="tree/v$new"; fi
  sed -i -E "s#^\[Unreleased\]: .*#[Unreleased]: $repo/compare/v$new...HEAD\n[$new]: $repo/$link#" CHANGELOG.md
fi

cargo update --workspace --offline --quiet
scripts/check-version.sh
