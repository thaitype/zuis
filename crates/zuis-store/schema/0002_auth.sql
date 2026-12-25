CREATE TABLE instance_password (
  only INTEGER PRIMARY KEY CHECK (only = 1),
  hash TEXT NOT NULL,
  changed_at INTEGER NOT NULL
) STRICT;
CREATE TABLE machine_clients (
  name TEXT PRIMARY KEY CHECK (
    length(name) BETWEEN 1 AND 32 AND name GLOB '[a-z]*' AND name NOT GLOB '*[^a-z0-9-]*'
  ),
  secret_sha256 TEXT NOT NULL,
  generation INTEGER NOT NULL CHECK (generation >= 1),
  disabled INTEGER NOT NULL CHECK (disabled IN (0, 1)),
  created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE web_sessions (
  cookie_sha256 TEXT PRIMARY KEY,
  csrf TEXT NOT NULL,
  via TEXT NOT NULL CHECK (via IN ('web-password', 'web-oidc')),
  actor TEXT,
  created_at INTEGER NOT NULL,
  last_used_at INTEGER NOT NULL
) STRICT;
CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at INTEGER NOT NULL,
  via TEXT NOT NULL
    CHECK (via IN ('web-password', 'web-oidc', 'client-local', 'client-oidc', 'setup', 'none')),
  actor TEXT,
  action TEXT NOT NULL,
  target TEXT,
  size INTEGER CHECK (size IS NULL OR size >= 0),
  outcome TEXT NOT NULL
) STRICT;
