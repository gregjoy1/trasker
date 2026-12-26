-- An identifier is a UUID as text. A time is in milliseconds since 1970, UTC.

CREATE TABLE store (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    history_id TEXT NOT NULL
) STRICT;

CREATE TABLE workspace (
    only_row INTEGER PRIMARY KEY DEFAULT 1 CHECK (only_row = 1),
    id TEXT NOT NULL,
    name TEXT NOT NULL
) STRICT;

CREATE TABLE actors (
    id TEXT PRIMARY KEY,
    handle TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    origin TEXT NOT NULL,
    state TEXT NOT NULL
) STRICT;

CREATE TABLE lanes (
    id TEXT PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    description TEXT,
    -- The commit writes the lane before its statuses.
    default_status_id TEXT NOT NULL REFERENCES statuses (id) DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE TABLE statuses (
    id TEXT PRIMARY KEY,
    lane_id TEXT NOT NULL REFERENCES lanes (id),
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    position INTEGER NOT NULL
) STRICT;

CREATE INDEX statuses_by_lane ON statuses (lane_id, position);

CREATE TABLE grants (
    id TEXT PRIMARY KEY,
    actor_id TEXT NOT NULL REFERENCES actors (id),
    level TEXT NOT NULL,
    scope TEXT NOT NULL,
    lane_id TEXT REFERENCES lanes (id)
) STRICT;

CREATE INDEX grants_by_actor ON grants (actor_id);

CREATE TABLE tokens (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    actor_id TEXT NOT NULL REFERENCES actors (id),
    kind TEXT NOT NULL,
    secret_hash BLOB NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER,
    revoked_at INTEGER
) STRICT;

CREATE TABLE labels (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT
) STRICT;

-- AUTOINCREMENT, so that no number is given a second time.
CREATE TABLE events (
    number INTEGER PRIMARY KEY AUTOINCREMENT,
    format_version INTEGER NOT NULL,
    id TEXT NOT NULL UNIQUE,
    occurred_at INTEGER NOT NULL,
    actor_id TEXT NOT NULL REFERENCES actors (id),
    session TEXT,
    token_id TEXT REFERENCES tokens (id),
    token_kind TEXT,
    type TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    lanes TEXT NOT NULL, -- a JSON list of identifiers
    changes TEXT NOT NULL, -- JSON: events/format.rs
    caused_by TEXT,
    request_id TEXT
) STRICT;
