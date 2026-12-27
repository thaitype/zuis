# Sourced by bump-version.sh and check-version.sh. Run from the repository root.

SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'

workspace_version() {
  awk '/^\[/ { in_pkg = ($0 == "[workspace.package]") } in_pkg && /^version = / { gsub(/"/, "", $3); print $3; exit }' Cargo.toml
}

internal_dep_versions() {
  sed -nE 's/^(zuis-[a-z-]+) = \{.*version = "([^"]*)".*/\1 \2/p' Cargo.toml
}

lock_versions() {
  awk '/^name = "zuis-/ { gsub(/"/, "", $3); name = $3; next } name && /^version = / { gsub(/"/, "", $3); print name, $3; name = "" }' Cargo.lock
}

web_version() {
  sed -nE 's/^  "version": "([^"]*)".*/\1/p' web/package.json | head -1
}

newest_changelog_version() {
  sed -nE 's/^## \[([0-9][^]]*)\].*/\1/p' CHANGELOG.md | head -1
}

openapi_version() {
  sed -nE 's/^    "version": "([^"]*)".*/\1/p' api/openapi.json | head -1
}

plugin_version() {
  sed -nE 's/^  "version": "([^"]*)".*/\1/p' plugins/zuis/.claude-plugin/plugin.json | head -1
}

marketplace_version() {
  sed -nE 's/^      "version": "([^"]*)".*/\1/p' .claude-plugin/marketplace.json | head -1
}

skill_version() {
  sed -nE 's/^Written for \*\*zuis ([^*]*)\*\*\..*/\1/p' plugins/zuis/skills/zuis/SKILL.md | head -1
}
