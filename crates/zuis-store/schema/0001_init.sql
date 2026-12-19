CREATE TABLE profiles (
  name TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  command TEXT NOT NULL,
  description TEXT,
  model TEXT,
  permission_mode TEXT
) STRICT;
CREATE TABLE bots (
  name TEXT PRIMARY KEY,
  profile TEXT NOT NULL,
  home TEXT NOT NULL,
  agent_kind TEXT NOT NULL CHECK (agent_kind = 'terminal'),
  engine TEXT NOT NULL,
  label TEXT NOT NULL,
  expect_process TEXT NOT NULL,
  agent_session TEXT,
  config_dir TEXT,
  config_dir_explicit INTEGER CHECK (config_dir_explicit IN (0, 1)),
  lifecycle TEXT NOT NULL CHECK (lifecycle IN ('created', 'started', 'stopped')),
  epoch INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  CHECK ((config_dir IS NULL) = (config_dir_explicit IS NULL))
) STRICT;
