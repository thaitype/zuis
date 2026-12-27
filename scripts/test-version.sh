#!/usr/bin/env bash
# Tests of bump-version.sh and check-version.sh, on a throwaway copy of the working tree.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

failures=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1" >&2; failures=$((failures + 1)); }

fresh() {
  rm -rf "$tmp/repo" && mkdir "$tmp/repo"
  (cd "$root" && git ls-files -co --exclude-standard -z | tar -cf - --null -T -) | tar -xf - -C "$tmp/repo"
  cd "$tmp/repo"
  git init -q
  git -c user.name=t -c user.email=ci add -A
  git -c user.name=t -c user.email=ci commit -q -m base
}

refuses() { # name, expected text, command...
  local name=$1 text=$2 out
  shift 2
  if out=$("$@" 2>&1); then bad "$name: succeeded"; elif grep -q "$text" <<<"$out"; then ok "$name"; else bad "$name: said '$out'"; fi
}

fresh
current=$(awk '/^\[workspace.package\]/ { p = 1 } p && /^version = / { gsub(/"/, "", $3); print $3; exit }' Cargo.toml)

scripts/check-version.sh >/dev/null && ok "check passes on the repository" || bad "check fails on the repository"

refuses "not a version" "is not a version" scripts/bump-version.sh 1.2
refuses "v prefix" "is not a version" scripts/bump-version.sh v9.9.9
refuses "same version" "not greater" scripts/bump-version.sh "$current"
refuses "lower version" "not greater" scripts/bump-version.sh 0.0.1
refuses "10 sorts above 9" "not greater" scripts/bump-version.sh 0.0.9

echo dirty >>README.md
refuses "dirty tree" "not clean" scripts/bump-version.sh 9.9.9
git checkout -q README.md

prev=$(sed -nE 's/^## \[([0-9][^]]*)\].*/\1/p' CHANGELOG.md | head -1)
scripts/bump-version.sh 9.9.9 >/dev/null || { bad "bump failed"; exit 1; }
grep -q '^version = "9.9.9"' Cargo.toml && ok "workspace version" || bad "workspace version"
# The workspace version and every internal dependency, whatever its name (zuis-runner-proto has a hyphen).
[[ $(grep -c 'version = "9.9.9"' Cargo.toml) == $(( $(grep -c '^zuis-[a-z-]* = {' Cargo.toml) + 1 )) ]] && ok "internal dependencies" || bad "internal dependencies"
grep -q '"version": "9.9.9"' web/package.json && ok "web version" || bad "web version"
[[ $(grep -A1 '^name = "zuis-' Cargo.lock | grep -c 'version = "9.9.9"') == $(grep -c '^name = "zuis-' Cargo.lock) ]] && ok "Cargo.lock" || bad "Cargo.lock"
grep -q '"version": "9.9.9"' api/openapi.json && ok "OpenAPI document" || bad "OpenAPI document"
grep -q '"version": "9.9.9"' plugins/zuis/.claude-plugin/plugin.json && ok "plugin manifest" || bad "plugin manifest"
grep -q '"version": "9.9.9"' .claude-plugin/marketplace.json && ok "marketplace manifest" || bad "marketplace manifest"
grep -q '^Written for \*\*zuis 9.9.9\*\*\.' plugins/zuis/skills/zuis/SKILL.md && ok "the skill" || bad "the skill"
grep -q "^## \[9.9.9\] - $(date -u +%F)$" CHANGELOG.md && ok "changelog heading" || bad "changelog heading"
grep -q "^\[9.9.9\]: .*compare/v${prev}\.\.\.v9.9.9" CHANGELOG.md && ok "release link" || bad "release link"
[[ $(grep -m1 '^## \[' CHANGELOG.md) == '## [Unreleased]' ]] && ok "new Unreleased" || bad "new Unreleased"
scripts/check-version.sh >/dev/null && ok "check passes after the bump" || bad "check fails after the bump"

# Each place that holds the version must make the check fail on its own.
fails() { # name, then a command that spoils one place
  local name=$1
  git checkout -q .
  eval "$2"
  if scripts/check-version.sh >/dev/null 2>&1; then bad "check passes with $name wrong"; else ok "check catches $name"; fi
  git checkout -q .
}
git -c user.name=t -c user.email=ci commit -q -am bumped
fails "web/package.json" "perl -pi -e 's/\"version\": \"9.9.9\"/\"version\": \"9.9.8\"/' web/package.json"
fails "an internal dependency" "perl -pi -e 's/^(zuis-api = .*version = \")9.9.9/\${1}9.9.8/' Cargo.toml"
fails "an internal dependency with a hyphen in its name" "perl -pi -e 's/^(zuis-runner-proto = .*version = \")9.9.9/\${1}9.9.8/' Cargo.toml"
fails "Cargo.lock" "perl -0pi -e 's/^version = \"9.9.9\"/version = \"9.9.8\"/m' Cargo.lock"
fails "api/openapi.json" "perl -0pi -e 's/^(    \"version\": \")9.9.9/\${1}9.9.8/m' api/openapi.json"
fails "the plugin manifest" "perl -pi -e 's/\"version\": \"9.9.9\"/\"version\": \"9.9.8\"/' plugins/zuis/.claude-plugin/plugin.json"
fails "the marketplace manifest" "perl -pi -e 's/\"version\": \"9.9.9\"/\"version\": \"9.9.8\"/' .claude-plugin/marketplace.json"
fails "the version line of the skill" "perl -pi -e 's/^(Written for \\*\\*zuis )9.9.9/\${1}9.9.8/' plugins/zuis/skills/zuis/SKILL.md"
fails "the changelog" "perl -pi -e 's/^## \\[9.9.9\\]/## [9.9.8]/' CHANGELOG.md"
fails "a changelog heading above the version" "perl -0pi -e 's/^## \\[Unreleased\\]/## [9.9.10]\\n\\n## [Unreleased]/m' CHANGELOG.md"

git tag v9.9.9
git checkout -q -b other HEAD~1
git -c user.name=t -c user.email=ci commit -q --allow-empty -m other
refuses "tag outside the history" "not in the history" scripts/check-version.sh --tags
git checkout -q -
scripts/check-version.sh --tags >/dev/null && ok "tag in the history" || bad "tag in the history"

[[ $failures == 0 ]] && echo "all passed"
exit "$failures"
