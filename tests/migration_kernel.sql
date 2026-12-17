-- MIT. PaperSpine contributors. product_kernel.py, schema 1.2.
CREATE TABLE IF NOT EXISTS schema_meta (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    product_id TEXT NOT NULL,
    schema_version TEXT NOT NULL,
    min_reader_version TEXT NOT NULL,
    max_reader_version TEXT NOT NULL,
    writer_version TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tasks (
    task_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL,
    status TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision >= 0),
    active_run_id TEXT NOT NULL,
    core_root TEXT NOT NULL,
    workspace_root TEXT NOT NULL UNIQUE,
    run_root TEXT NOT NULL UNIQUE,
    material_grants_json TEXT NOT NULL,
    product_manifest_json TEXT NOT NULL,
    state_json TEXT NOT NULL,
    legacy_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS commands (
    command_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
    envelope_json TEXT NOT NULL,
    result_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    command_id TEXT,
    payload_json TEXT NOT NULL,
    occurred_at TEXT NOT NULL,
    PRIMARY KEY(task_id, sequence)
);
CREATE TABLE IF NOT EXISTS outbox (
    task_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    projection_json TEXT NOT NULL,
    delivered_at TEXT,
    last_error TEXT,
    PRIMARY KEY(task_id, sequence),
    FOREIGN KEY(task_id, sequence) REFERENCES events(task_id, sequence) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS artifacts (
    receipt_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
    subject_revision INTEGER NOT NULL,
    artifact_id TEXT NOT NULL,
    artifact_type TEXT NOT NULL,
    path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    receipt_json TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    UNIQUE(task_id, subject_revision, artifact_id)
);
CREATE TABLE IF NOT EXISTS leases (
    task_id TEXT PRIMARY KEY REFERENCES tasks(task_id) ON DELETE CASCADE,
    writer_id TEXT NOT NULL,
    fencing_token INTEGER NOT NULL,
    expires_at REAL NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS migrations (
    migration_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(task_id) ON DELETE CASCADE,
    receipt_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_by_task ON events(task_id, sequence);
CREATE INDEX IF NOT EXISTS artifacts_by_task ON artifacts(task_id, artifact_type, subject_revision);
