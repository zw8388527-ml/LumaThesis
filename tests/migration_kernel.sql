-- Synthetic registry for exercising the legacy 1.2 reader. Only expose the
-- columns consumed by the importer. Simulate a registry copied with its WAL.
PRAGMA journal_mode = WAL;
PRAGMA wal_autocheckpoint = 0;
PRAGMA foreign_keys = ON;

CREATE TABLE schema_meta (
  singleton INTEGER PRIMARY KEY,
  product_id TEXT COLLATE NOCASE NOT NULL,
  schema_version TEXT DEFAULT '1.2',
  writer_version TEXT DEFAULT '1.2',
  min_reader_version TEXT DEFAULT '1.2',
  max_reader_version TEXT DEFAULT '1.2'
);

CREATE TABLE tasks (
  task_id TEXT PRIMARY KEY,
  revision INTEGER DEFAULT 0,
  status TEXT DEFAULT 'created',
  host TEXT DEFAULT 'codex',
  active_run_id TEXT DEFAULT 'run-a',
  title TEXT NOT NULL,
  description TEXT,
  workspace_root TEXT UNIQUE NOT NULL,
  run_root TEXT UNIQUE NOT NULL,
  state_json TEXT NOT NULL,
  material_grants_json TEXT DEFAULT '[]',
  product_manifest_json TEXT DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;

CREATE TABLE events (
  task_id TEXT REFERENCES tasks,
  sequence INTEGER CHECK(sequence > 0),
  revision INTEGER CHECK(revision >= 0),
  event_type TEXT,
  command_id TEXT,
  payload_json TEXT,
  occurred_at TEXT,
  PRIMARY KEY(task_id, sequence)
) WITHOUT ROWID;

CREATE TABLE commands (command_id TEXT PRIMARY KEY, task_id TEXT REFERENCES tasks);

CREATE TABLE artifacts (
  receipt_id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks,
  subject_revision INTEGER,
  artifact_id TEXT,
  artifact_type TEXT,
  path TEXT,
  sha256 TEXT CHECK(length(sha256) = 64),
  receipt_json TEXT,
  recorded_at TEXT,
  UNIQUE(task_id, artifact_id, subject_revision)
) STRICT;
