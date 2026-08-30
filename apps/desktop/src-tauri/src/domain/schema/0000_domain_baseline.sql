CREATE TABLE domain_migrations (
  id TEXT PRIMARY KEY NOT NULL,
  applied_at_ms INTEGER NOT NULL
);

CREATE TABLE libraries (
  id TEXT PRIMARY KEY NOT NULL,
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  created_at_ms INTEGER NOT NULL
);

CREATE TABLE actors (
  id TEXT PRIMARY KEY NOT NULL,
  installation_id TEXT NOT NULL UNIQUE,
  created_at_ms INTEGER NOT NULL
);

CREATE TABLE accepted_commands (
  id TEXT PRIMARY KEY NOT NULL,
  library_id TEXT NOT NULL REFERENCES libraries(id),
  actor_id TEXT NOT NULL REFERENCES actors(id),
  command_kind TEXT NOT NULL,
  idempotency_key TEXT NOT NULL,
  canonical_payload TEXT NOT NULL,
  result_json TEXT,
  accepted_at_ms INTEGER NOT NULL,
  completed_at_ms INTEGER,
  UNIQUE (library_id, actor_id, command_kind, idempotency_key)
);

CREATE TABLE rebuild_roots (
  id TEXT PRIMARY KEY NOT NULL,
  library_id TEXT NOT NULL REFERENCES libraries(id),
  canonical_path TEXT NOT NULL,
  ordinal INTEGER NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending', 'running', 'needs_attention', 'complete', 'removed')),
  cursor_json TEXT,
  error_json TEXT,
  UNIQUE (library_id, canonical_path),
  UNIQUE (library_id, ordinal)
);

CREATE TABLE rebuild_file_observations (
  id TEXT PRIMARY KEY NOT NULL,
  rebuild_root_id TEXT NOT NULL REFERENCES rebuild_roots(id),
  canonical_path TEXT NOT NULL,
  filesystem_identity TEXT,
  size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
  modified_at_ms INTEGER NOT NULL,
  sha256 TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('stable', 'deferred', 'problem')),
  UNIQUE (rebuild_root_id, canonical_path)
);

CREATE INDEX accepted_commands_lookup
  ON accepted_commands(library_id, actor_id, command_kind, idempotency_key);
CREATE INDEX rebuild_roots_work
  ON rebuild_roots(library_id, state, ordinal);
CREATE INDEX rebuild_observations_identity
  ON rebuild_file_observations(rebuild_root_id, filesystem_identity);
