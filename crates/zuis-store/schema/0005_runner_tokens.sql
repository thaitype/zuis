-- The token a runner proves itself with (RUNNER-1): only its sha256 is kept,
-- one row for each bot, and a new token at each start replaces the old one.
CREATE TABLE runner_tokens (
  bot TEXT PRIMARY KEY REFERENCES bots (name) ON DELETE CASCADE,
  sha256 BLOB NOT NULL UNIQUE,
  made_at TEXT NOT NULL
) STRICT;
