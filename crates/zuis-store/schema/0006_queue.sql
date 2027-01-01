-- The queue of 0.8 and what goes with it (@ref SERVER-11, @ref CORE-14).
-- A bot's messages are in the order of `place`. `bot` is not a reference: a
-- message may wait for a bot that has no record yet.
CREATE TABLE send_queue (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot TEXT NOT NULL,
  place INTEGER NOT NULL,
  text TEXT NOT NULL,
  via TEXT NOT NULL,
  actor TEXT,
  from_bot TEXT,
  mode TEXT NOT NULL CHECK (mode IN ('queue', 'steer', 'now')),
  state TEXT NOT NULL CHECK (state IN ('waiting', 'sending')),
  queued_at TEXT NOT NULL
) STRICT;
CREATE INDEX send_queue_bot ON send_queue (bot, place);
CREATE TABLE settings (
  name TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;
ALTER TABLE profiles ADD COLUMN while_working TEXT NOT NULL DEFAULT 'queue' CHECK (while_working IN ('queue', 'steer'));
ALTER TABLE logs ADD COLUMN mode TEXT;
ALTER TABLE logs ADD COLUMN queue_id INTEGER;
ALTER TABLE logs ADD COLUMN queued_at TEXT;
-- What a bot was started with, and whether its agent was seen in this run.
-- `can_steer` is null while it is not known.
ALTER TABLE bots ADD COLUMN while_working TEXT NOT NULL DEFAULT 'queue' CHECK (while_working IN ('queue', 'steer'));
ALTER TABLE bots ADD COLUMN can_steer INTEGER CHECK (can_steer IN (0, 1));
ALTER TABLE bots ADD COLUMN agent_seen INTEGER NOT NULL DEFAULT 0 CHECK (agent_seen IN (0, 1));
-- A bot that was running before the upgrade has had its agent.
UPDATE bots SET agent_seen = 1 WHERE lifecycle = 'started';
