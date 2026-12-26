#!/usr/bin/env bash
# Fails when the version is not the same everywhere it is written.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib-version.sh

want=$(workspace_version)
bad=0
fail() { echo "error: $*" >&2; bad=1; }

[[ $want =~ $SEMVER ]] || fail "workspace version '$want' is not X.Y.Z"

deps=$(internal_dep_versions)
[[ -n $deps ]] || fail "no zuis crates in [workspace.dependencies]"
while read -r name v; do
  [[ -z $name || $v == "$want" ]] || fail "$name in [workspace.dependencies] is $v, workspace is $want"
done <<<"$deps"

lock=$(lock_versions)
[[ -n $lock ]] || fail "no zuis packages in Cargo.lock"
while read -r name v; do
  [[ -z $name || $v == "$want" ]] || fail "$name in Cargo.lock is $v, workspace is $want"
done <<<"$lock"

web=$(web_version)
[[ $web == "$want" ]] || fail "web/package.json is '$web', workspace is $want"

api=$(openapi_version)
[[ $api == "$want" ]] || fail "api/openapi.json is '$api', workspace is $want"

plugin=$(plugin_version)
[[ $plugin == "$want" ]] || fail "plugins/zuis/.claude-plugin/plugin.json is '$plugin', workspace is $want"

market=$(marketplace_version)
[[ $market == "$want" ]] || fail ".claude-plugin/marketplace.json is '$market', workspace is $want"

skill=$(skill_version)
[[ $skill == "$want" ]] || fail "the version line of plugins/zuis/skills/zuis/SKILL.md is '$skill', workspace is $want"

newest=$(newest_changelog_version)
[[ $newest == "$want" ]] || fail "newest CHANGELOG.md version is '$newest', workspace is $want"
grep -q "^\[$want\]: " CHANGELOG.md || fail "CHANGELOG.md has no [$want]: link at the bottom"
if grep -q '^## \[' CHANGELOG.md; then
  first=$(grep -m1 '^## \[' CHANGELOG.md)
  [[ $first == '## [Unreleased]'* || $first == "## [$want]"* ]] ||
    fail "CHANGELOG.md starts with '$first', expected [Unreleased] or [$want]"
fi

if [[ ${1:-} == --tags ]]; then
  tag=$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' | grep -v -e '-' | sort -V | tail -1 || true)
  if [[ -n $tag ]] && ! git merge-base --is-ancestor "$tag" HEAD; then
    fail "$tag is not in the history of this branch; merge the release without squashing, or record it with: git merge -s ours $tag"
  fi
fi

[[ $bad == 0 ]] && echo "version $want agrees everywhere"
exit "$bad"
