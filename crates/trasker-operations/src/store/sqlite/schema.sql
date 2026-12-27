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
    default_status_id TEXT NOT NULL REFERENCES statuses (id) DEFERRABLE INITIALLY DEFERRED,
    is_archived INTEGER NOT NULL,
    -- It only increases, so that no number is given a second time.
    next_task_number INTEGER NOT NULL DEFAULT 1
) STRICT;

-- An archived status stays on its closed tasks. The domain checks that a name is
-- unique, as for a label.
CREATE TABLE statuses (
    id TEXT PRIMARY KEY,
    lane_id TEXT NOT NULL REFERENCES lanes (id),
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    position INTEGER NOT NULL,
    color TEXT,
    description TEXT,
    is_archived INTEGER NOT NULL
) STRICT;

CREATE INDEX statuses_by_lane ON statuses (lane_id, position);

-- The domain checks that a name is unique, as for a label.
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    status TEXT NOT NULL,
    target_at INTEGER,
    is_archived INTEGER NOT NULL
) STRICT;

CREATE TABLE tasks (
    id TEXT PRIMARY KEY,
    lane_id TEXT NOT NULL REFERENCES lanes (id),
    number INTEGER NOT NULL,
    title TEXT NOT NULL,
    description TEXT,
    -- An external actor can write the description of an internal task.
    description_origin TEXT
        CHECK ((description_origin IS NULL) = (description IS NULL)),
    status_id TEXT NOT NULL REFERENCES statuses (id),
    parent_id TEXT REFERENCES tasks (id),
    project_id TEXT REFERENCES projects (id),
    -- From 1 (urgent) to 4 (low): `Priority::rank`.
    priority INTEGER NOT NULL,
    due_at INTEGER,
    -- No assignee, or only an assignee (reserved), or also a `taken_at` (held).
    assignee_id TEXT REFERENCES actors (id),
    assignee_session TEXT CHECK (assignee_session IS NULL OR taken_at IS NOT NULL),
    taken_at INTEGER CHECK (taken_at IS NULL OR assignee_id IS NOT NULL),
    origin TEXT NOT NULL,
    external_ref TEXT UNIQUE,
    created_by TEXT NOT NULL REFERENCES actors (id),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- The last event that changed the content or the status. The commit writes
    -- the task before its events.
    version INTEGER NOT NULL REFERENCES events (number) DEFERRABLE INITIALLY DEFERRED,
    UNIQUE (lane_id, number)
) STRICT;

-- The keys that tasks had before they moved to a different lane. A lane never
-- uses a number again, so an old key never becomes the key of a different task.
CREATE TABLE old_task_keys (
    lane_id TEXT NOT NULL REFERENCES lanes (id),
    number INTEGER NOT NULL,
    task_id TEXT NOT NULL REFERENCES tasks (id),
    PRIMARY KEY (lane_id, number)
) STRICT, WITHOUT ROWID;

-- All keys that find a task.
CREATE VIEW task_keys AS
    SELECT lane_id, number, id AS task_id FROM tasks
    UNION ALL
    SELECT lane_id, number, task_id FROM old_task_keys;

-- The default order in each status. Most tasks are closed, and a list of the
-- open ones does not read them.
CREATE INDEX tasks_by_status ON tasks (status_id, priority, created_at, id);

CREATE INDEX tasks_by_parent ON tasks (parent_id, status_id) WHERE parent_id IS NOT NULL;

CREATE TABLE relations (
    id TEXT PRIMARY KEY,
    type TEXT NOT NULL,
    source_id TEXT NOT NULL REFERENCES tasks (id),
    target_id TEXT NOT NULL REFERENCES tasks (id),
    created_at INTEGER NOT NULL
) STRICT;

-- A pair has one relation of each type, in any direction. But two tasks can
-- mention each other.
CREATE UNIQUE INDEX relations_by_pair
    ON relations (type, min(source_id, target_id), max(source_id, target_id))
    WHERE type <> 'mentions';

CREATE UNIQUE INDEX relations_by_source ON relations (source_id, type, target_id);

CREATE INDEX relations_by_target ON relations (target_id, type, source_id);

CREATE TABLE comments (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks (id),
    -- A top-level comment, because replies have one level.
    parent_id TEXT REFERENCES comments (id),
    body TEXT NOT NULL,
    author_id TEXT NOT NULL REFERENCES actors (id),
    origin TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    edited_at INTEGER,
    -- Only a question has the next values, and then `asked_id` and
    -- `question_state` are never empty.
    asked_id TEXT REFERENCES actors (id),
    asked_session TEXT,
    question_state TEXT,
    -- The writer of this reply decides whose turn it is.
    last_reply_id TEXT REFERENCES comments (id),
    -- The accepted reply. Only an answered question has one.
    answer_id TEXT REFERENCES comments (id)
) STRICT;

CREATE INDEX comments_by_task ON comments (task_id, created_at, id);

CREATE INDEX comments_by_parent ON comments (parent_id, created_at, id)
    WHERE parent_id IS NOT NULL;

CREATE INDEX open_questions_by_task ON comments (task_id, created_at, id)
    WHERE question_state = 'open';

CREATE INDEX open_questions_by_author ON comments (author_id) WHERE question_state = 'open';

CREATE INDEX open_questions_by_asked ON comments (asked_id) WHERE question_state = 'open';

-- An artifact belongs to a task, to one of its comments, or to a project.
CREATE TABLE artifacts (
    id TEXT PRIMARY KEY,
    -- Also for an artifact of a comment, because the task decides the access.
    task_id TEXT REFERENCES tasks (id),
    comment_id TEXT REFERENCES comments (id),
    project_id TEXT REFERENCES projects (id),
    title TEXT NOT NULL,
    -- Either a link, or a file with all of the next values.
    uri TEXT,
    file_name TEXT,
    media_type TEXT,
    size INTEGER,
    -- The name of the file in the artifact store.
    content_hash TEXT,
    usage TEXT NOT NULL,
    kind TEXT,
    origin TEXT NOT NULL,
    replaces_id TEXT REFERENCES artifacts (id),
    created_by TEXT NOT NULL REFERENCES actors (id),
    created_at INTEGER NOT NULL,
    is_archived INTEGER NOT NULL,
    CHECK ((task_id IS NULL) <> (project_id IS NULL)),
    CHECK (comment_id IS NULL OR task_id IS NOT NULL),
    CHECK ((uri IS NULL) <> (content_hash IS NULL)),
    CHECK ((file_name IS NULL) = (content_hash IS NULL)),
    CHECK ((media_type IS NULL) = (content_hash IS NULL)),
    CHECK ((size IS NULL) = (content_hash IS NULL))
) STRICT;

CREATE INDEX artifacts_by_task ON artifacts (task_id, created_at, id) WHERE task_id IS NOT NULL;

CREATE INDEX artifacts_by_comment ON artifacts (comment_id, created_at, id)
    WHERE comment_id IS NOT NULL;

CREATE INDEX artifacts_by_project ON artifacts (project_id, created_at, id)
    WHERE project_id IS NOT NULL;

-- A table of its own, so that a change to a task does not write all its metadata
-- again.
CREATE TABLE task_metadata (
    task_id TEXT NOT NULL REFERENCES tasks (id),
    key TEXT NOT NULL,
    -- JSON. Equal values always have the same text.
    value TEXT NOT NULL,
    PRIMARY KEY (task_id, key)
) STRICT;

CREATE TABLE grants (
    id TEXT PRIMARY KEY,
    actor_id TEXT NOT NULL REFERENCES actors (id),
    level TEXT NOT NULL,
    scope TEXT NOT NULL,
    lane_id TEXT REFERENCES lanes (id),
    project_id TEXT REFERENCES projects (id),
    -- The row stays, because it says who can read the events of the grant.
    is_revoked INTEGER NOT NULL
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

-- The domain checks that a name is unique, because SQLite ignores the case only
-- for ASCII.
CREATE TABLE labels (
    id TEXT PRIMARY KEY,
    lane_id TEXT REFERENCES lanes (id), -- NULL: a label of the workspace
    name TEXT NOT NULL,
    color TEXT,
    description TEXT,
    is_archived INTEGER NOT NULL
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

-- The history of one object.
CREATE INDEX events_by_subject ON events (subject_id, number);

-- The mentions of one actor. `SQLite` uses the index only for exactly these
-- expressions.
CREATE INDEX events_by_mentioned_actor ON events (changes ->> '$.actor.new', number)
    WHERE type = 'comment.mentioned';

-- The commands that a caller can repeat: trasker-domain, events/request.rs. The
-- hash is of the content, and no text of the command is here.
CREATE TABLE requests (
    actor_id TEXT NOT NULL REFERENCES actors (id),
    request_id TEXT NOT NULL,
    content_hash BLOB NOT NULL,
    result_id TEXT NOT NULL,
    saved_at INTEGER NOT NULL,
    PRIMARY KEY (actor_id, request_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX requests_by_time ON requests (saved_at);

-- An archived label stays on its tasks.
CREATE TABLE task_labels (
    task_id TEXT NOT NULL REFERENCES tasks (id),
    label_id TEXT NOT NULL REFERENCES labels (id),
    PRIMARY KEY (task_id, label_id)
) STRICT, WITHOUT ROWID;
