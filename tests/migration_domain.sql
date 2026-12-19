-- Independent staging layout for event-replay tests. Deliberately permit
-- orphaned rows so checks exercise the reader, even for damaged archives.
CREATE TABLE task_projections (
  task_id TEXT PRIMARY KEY, task_version INTEGER, projection_json TEXT
) STRICT;
CREATE TABLE operation_intents (
  command_id TEXT PRIMARY KEY, command_json TEXT, state_json TEXT
) STRICT;
CREATE TABLE domain_commands (
  command_id TEXT PRIMARY KEY, task_id TEXT
) STRICT;
CREATE TABLE domain_events (
  event_id TEXT PRIMARY KEY, task_id TEXT, sequence INTEGER,
  task_version INTEGER, event_json TEXT
) STRICT;
CREATE INDEX stream_order ON domain_events(task_id, sequence);
