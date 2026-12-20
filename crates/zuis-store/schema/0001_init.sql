CREATE TABLE profiles (
  name TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  command TEXT NOT NULL,
  description TEXT,
  model TEXT,
  permission_mode TEXT
) STRICT;
CREATE TABLE teams (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  position INTEGER NOT NULL
) STRICT;
CREATE TABLE team_members (
  bot TEXT PRIMARY KEY REFERENCES bots (name) ON DELETE CASCADE,
  team TEXT NOT NULL REFERENCES teams (id) ON DELETE CASCADE,
  position INTEGER NOT NULL
) STRICT;
CREATE TABLE teams_revision (
  only INTEGER PRIMARY KEY CHECK (only = 1),
  rev INTEGER NOT NULL
) STRICT;
CREATE TABLE bots (
  name TEXT PRIMARY KEY,
  profile TEXT NOT NULL,
  home TEXT NOT NULL,
  provider TEXT NOT NULL CHECK (provider = 'terminal'),
  kind TEXT NOT NULL,
  engine TEXT NOT NULL,
  label TEXT NOT NULL,
  expect_process TEXT NOT NULL,
  agent_session TEXT,
  config_dir TEXT,
  config_dir_explicit INTEGER CHECK (config_dir_explicit IN (0, 1)),
  lifecycle TEXT NOT NULL CHECK (lifecycle IN ('created', 'started', 'stopped')),
  epoch INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  last_active_at TEXT,
  CHECK ((config_dir IS NULL) = (config_dir_explicit IS NULL))
) STRICT;
