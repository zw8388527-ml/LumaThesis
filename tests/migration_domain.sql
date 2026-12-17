-- MIT. PaperSpine contributors. p1_application.py P1 schema.
CREATE TABLE IF NOT EXISTS domain_commands (
    command_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    command_json TEXT NOT NULL,
    result_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS domain_events (
    event_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    task_version INTEGER NOT NULL,
    event_json TEXT NOT NULL,
    UNIQUE(task_id, sequence),
    UNIQUE(task_id, task_version)
);
CREATE TABLE IF NOT EXISTS task_projections (
    task_id TEXT PRIMARY KEY,
    task_version INTEGER NOT NULL,
    projection_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS operation_intents (
    command_id TEXT PRIMARY KEY,
    command_json TEXT NOT NULL,
    state_json TEXT NOT NULL
);
