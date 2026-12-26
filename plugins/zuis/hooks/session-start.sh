#!/bin/sh
# Prints one instruction inside a bot (zuisd sets ZUIS_BOT for every bot) and nothing
# elsewhere, so the plugin is safe to install for every session of a user.
# The text that says who the bot is, and how to answer, comes from zuisd itself.
[ -n "${ZUIS_BOT:-}" ] || exit 0
cat <<'TEXT'
Load the skill zuis:zuis before you create, start, stop or remove a bot, before you press keys in a bot, when a zuis command refuses or fails, and before you read or change a file of zuis.
TEXT
