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

# perl, not sed -i: the same command line works with GNU and BSD (macOS) tools.
export NEW=$new DAY=$(date -u +%F)
perl -0pi -e 's/(\[workspace\.package\]\nversion = ")[^"]*"/$1$ENV{NEW}"/' Cargo.toml
perl -pi -e 's/^(zuis-[a-z-]+ = \{.*version = ")[^"]*"/$1$ENV{NEW}"/' Cargo.toml
perl -0pi -e 's/^(  "version": ")[^"]*"/$1$ENV{NEW}"/m' web/package.json
perl -0pi -e 's/^(    "version": ")[^"]*"/$1$ENV{NEW}"/m' api/openapi.json
perl -0pi -e 's/^(  "version": ")[^"]*"/$1$ENV{NEW}"/m' plugins/zuis/.claude-plugin/plugin.json
perl -0pi -e 's/^(      "version": ")[^"]*"/$1$ENV{NEW}"/m' .claude-plugin/marketplace.json
perl -pi -e 's/^(Written for \*\*zuis )[^*]*(\*\*\.)/$1$ENV{NEW}$2/' plugins/zuis/skills/zuis/SKILL.md
perl -0pi -e 's/^## \[Unreleased\].*$/## [Unreleased]\n\n## [$ENV{NEW}] - $ENV{DAY}/m' CHANGELOG.md

repo=$(sed -nE 's#^\[Unreleased\]: (https://[^ ]*)/compare/.*#\1#p' CHANGELOG.md)
if [[ -n $repo ]]; then
  if [[ -n $prev ]]; then link="compare/v$prev...v$new"; else link="tree/v$new"; fi
  export REPO=$repo LINK=$link
  perl -pi -e 's|^\[Unreleased\]: .*|[Unreleased]: $ENV{REPO}/compare/v$ENV{NEW}...HEAD\n[$ENV{NEW}]: $ENV{REPO}/$ENV{LINK}|' CHANGELOG.md
fi

cargo update --workspace --quiet
scripts/check-version.sh
