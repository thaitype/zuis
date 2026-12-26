CREATE TABLE logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts TEXT NOT NULL,
  via TEXT NOT NULL,
  actor TEXT,
  from_bot TEXT,
  bot TEXT NOT NULL,
  text TEXT NOT NULL,
  state TEXT NOT NULL,
  error TEXT
) STRICT;
CREATE INDEX logs_bot ON logs (bot, id);
CREATE TABLE logs_epoch (
  only INTEGER PRIMARY KEY CHECK (only = 1),
  epoch TEXT NOT NULL
) STRICT;
INSERT INTO logs_epoch (only, epoch) VALUES (1, lower(
  hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || substr(hex(randomblob(2)), 2) || '-'
  || substr('89ab', 1 + abs(random()) % 4, 1) || substr(hex(randomblob(2)), 2) || '-'
  || hex(randomblob(6))
));
