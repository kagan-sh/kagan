use kg_domain::AutomationTime;
use rusqlite::Connection;

use crate::{Error, Result};

// Marks a file this schema made, so a pre-release file is never mistaken for one.
pub(crate) const APPLICATION_ID: i32 = 0x6b67_6e31;

// `Guarded` skips its SQL when `column` already exists: a conflicting build may have added it.
// `Step` runs code for a change that is more than one statement.
#[derive(Clone, Copy)]
pub(crate) enum Migration<'a> {
    Sql(&'a str),
    Guarded {
        sql: &'a str,
        table: &'static str,
        column: &'static str,
    },
    Step(fn(&Connection) -> Result<()>),
}

pub(crate) const MIGRATIONS: &[Migration<'static>] = &[
    Migration::Sql(
        r"
PRAGMA application_id = 1801940529;
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL,
    git_remote_url TEXT
);
CREATE TABLE environments (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    status TEXT NOT NULL,
    provider TEXT NOT NULL DEFAULT 'project',
    branch TEXT,
    base_branch TEXT,
    retire_at INTEGER,
    error TEXT
);
CREATE INDEX environments_project ON environments(project_id);
CREATE TABLE sections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL
);
CREATE TABLE threads (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    environment_id TEXT REFERENCES environments(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL DEFAULT '',
    reasoning_level TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    visibility TEXT NOT NULL,
    parent_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    lifecycle_owner_thread_id TEXT REFERENCES threads(id) ON DELETE CASCADE,
    section_id TEXT REFERENCES sections(id) ON DELETE SET NULL,
    pinned INTEGER NOT NULL,
    last_read_at INTEGER,
    latest_attention_at INTEGER NOT NULL,
    archived_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    title_locked INTEGER NOT NULL DEFAULT 0,
    done INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX threads_project_created ON threads(project_id, created_at);
CREATE INDEX threads_created ON threads(created_at);
CREATE INDEX threads_parent ON threads(parent_thread_id);
CREATE INDEX threads_lifecycle_owner ON threads(lifecycle_owner_thread_id);
CREATE INDEX threads_section ON threads(section_id);
CREATE TABLE events (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    PRIMARY KEY (thread_id, seq)
) WITHOUT ROWID;
CREATE TRIGGER events_no_update BEFORE UPDATE ON events
BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
CREATE TRIGGER events_no_delete BEFORE DELETE ON events
WHEN EXISTS (SELECT 1 FROM threads WHERE id = OLD.thread_id)
BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
CREATE INDEX events_rewinds ON events(thread_id, seq)
WHERE json_extract(kind, '$.type') = 'rewound';
CREATE VIEW current_events AS
SELECT event.* FROM events event WHERE NOT EXISTS (
    SELECT 1 FROM events rewind WHERE rewind.thread_id = event.thread_id
    AND json_extract(rewind.kind, '$.type') = 'rewound'
    AND event.seq >= json_extract(rewind.kind, '$.data.beforeSeq')
    AND event.seq < rewind.seq
);
CREATE TABLE pending_interactions (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    options TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX pending_interactions_thread ON pending_interactions(thread_id);
CREATE TABLE thread_metadata (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    plugin_id TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (thread_id, plugin_id)
) WITHOUT ROWID;
CREATE TABLE terminal_screens (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    started_seq INTEGER NOT NULL,
    cols INTEGER NOT NULL,
    rows INTEGER NOT NULL,
    replay BLOB NOT NULL,
    history_dropped INTEGER NOT NULL,
    screen_kept INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE plugins (
    id TEXT PRIMARY KEY,
    root TEXT NOT NULL,
    source TEXT NOT NULL,
    commit_id TEXT,
    enabled INTEGER NOT NULL,
    approved TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE plugin_values (
    plugin_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (plugin_id, key)
) WITHOUT ROWID;
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
",
    ),
    Migration::Sql("ALTER TABLE threads ADD COLUMN conversation TEXT;"),
    Migration::Sql(
        "ALTER TABLE threads DROP COLUMN model; ALTER TABLE threads DROP COLUMN reasoning_level;",
    ),
    Migration::Guarded {
        sql: r"
ALTER TABLE projects ADD COLUMN sort INTEGER NOT NULL DEFAULT 0;
UPDATE projects SET sort = (
    SELECT COUNT(*) FROM projects AS other
    WHERE other.kind = projects.kind
      AND (other.name < projects.name
        OR (other.name = projects.name AND other.id < projects.id))
);
",
        table: "projects",
        column: "sort",
    },
    Migration::Guarded {
        sql: "ALTER TABLE pending_interactions ADD COLUMN fields TEXT;",
        table: "pending_interactions",
        column: "fields",
    },
    Migration::Step(repair_thread_columns),
    Migration::Sql("ALTER TABLE plugins ADD COLUMN skills TEXT NOT NULL DEFAULT '[]';"),
    Migration::Sql("ALTER TABLE threads ADD COLUMN quiet INTEGER NOT NULL DEFAULT 0;"),
    Migration::Sql("ALTER TABLE threads ADD COLUMN notify TEXT NOT NULL DEFAULT 'default';"),
    Migration::Sql(
        "UPDATE settings SET value = CASE WHEN value = 'false' THEN '\"off\"' ELSE '\"all\"' END WHERE key = 'notify';",
    ),
    Migration::Sql("ALTER TABLE projects ADD COLUMN program TEXT;"),
    Migration::Sql(
        r"
CREATE TABLE saved_prompts (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    starred INTEGER NOT NULL
) WITHOUT ROWID;
",
    ),
    Migration::Sql(
        r"
CREATE TABLE automations (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    body TEXT NOT NULL,
    program TEXT NOT NULL,
    minutes INTEGER,
    at INTEGER,
    paused INTEGER NOT NULL,
    next_at INTEGER,
    CHECK ((minutes IS NOT NULL AND at IS NULL) OR (minutes IS NULL AND at IS NOT NULL)),
    CHECK (minutes IS NULL OR (minutes >= 1 AND minutes <= 1440))
);
CREATE INDEX automations_project ON automations(project_id);
CREATE TABLE automation_runs (
    automation_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    PRIMARY KEY (automation_id, thread_id)
);
",
    ),
    Migration::Sql(
        r"
CREATE TABLE saved_programs (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    line TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
",
    ),
    Migration::Sql("ALTER TABLE automations ADD COLUMN last_error TEXT;"),
    Migration::Sql("ALTER TABLE automations ADD COLUMN streak_from INTEGER NOT NULL DEFAULT 0;"),
    Migration::Sql("ALTER TABLE threads ADD COLUMN link TEXT NOT NULL DEFAULT 'terminal';"),
    Migration::Sql(
        r"
CREATE TABLE queued_messages (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    message INTEGER NOT NULL,
    text TEXT NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (thread_id, message)
) WITHOUT ROWID;
",
    ),
    Migration::Sql(
        "ALTER TABLE queued_messages ADD COLUMN attachments TEXT NOT NULL DEFAULT '[]';",
    ),
    Migration::Guarded {
        sql: "ALTER TABLE pending_interactions ADD COLUMN detail TEXT;",
        table: "pending_interactions",
        column: "detail",
    },
    Migration::Guarded {
        sql: "ALTER TABLE pending_interactions ADD COLUMN other INTEGER NOT NULL DEFAULT 0;",
        table: "pending_interactions",
        column: "other",
    },
    Migration::Step(rebuild_automations),
    // The reads that ask for one kind of event (`endings`, `latest_start`, `last_options`,
    // `latest_options`) index that kind alone, so a log of thoughts and tool output costs them
    // nothing. `events_rewinds` taught the planner nothing about these, so each read names its
    // index with `INDEXED BY` and a dropped one fails instead of scanning. `IF NOT EXISTS` covers
    // a database whose `user_version` an earlier build left below this migration.
    Migration::Sql(
        r"
CREATE INDEX IF NOT EXISTS events_started ON events(thread_id, seq)
    WHERE json_extract(kind, '$.type') = 'started';
CREATE INDEX IF NOT EXISTS events_endings ON events(thread_id, seq)
    WHERE json_extract(kind, '$.type') IN ('stopped', 'exited', 'failed');
CREATE INDEX IF NOT EXISTS events_options ON events(thread_id, seq)
    WHERE json_extract(kind, '$.type') = 'options';
",
    ),
    Migration::Sql(
        r"
DROP VIEW IF EXISTS current_events;
DROP INDEX IF EXISTS events_rewinds;
",
    ),
    Migration::Guarded {
        sql: "ALTER TABLE threads ADD COLUMN forks INTEGER NOT NULL DEFAULT 0;",
        table: "threads",
        column: "forks",
    },
    Migration::Guarded {
        sql: "ALTER TABLE threads ADD COLUMN fork_from TEXT;",
        table: "threads",
        column: "fork_from",
    },
    Migration::Sql(
        r"
CREATE TABLE IF NOT EXISTS fork_points (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    conversation TEXT NOT NULL,
    cursor TEXT NOT NULL,
    PRIMARY KEY (thread_id, seq)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS events_rewinds ON events(thread_id, seq)
    WHERE json_extract(kind, '$.type') = 'rewound';
",
    ),
    Migration::Guarded {
        sql: "ALTER TABLE saved_programs ADD COLUMN acp INTEGER NOT NULL DEFAULT 0;",
        table: "saved_programs",
        column: "acp",
    },
    Migration::Guarded {
        sql: "ALTER TABLE saved_programs ADD COLUMN icon TEXT;",
        table: "saved_programs",
        column: "icon",
    },
    Migration::Guarded {
        sql: "ALTER TABLE queued_messages ADD COLUMN origin TEXT;",
        table: "queued_messages",
        column: "origin",
    },
    Migration::Sql(
        r"
CREATE INDEX IF NOT EXISTS automation_runs_thread ON automation_runs(thread_id);
CREATE INDEX IF NOT EXISTS automation_runs_started
    ON automation_runs(automation_id, started_at DESC, thread_id DESC);
CREATE INDEX IF NOT EXISTS threads_environment ON threads(environment_id);
CREATE INDEX IF NOT EXISTS threads_conversation ON threads(conversation);
CREATE INDEX IF NOT EXISTS threads_provider ON threads(provider);
",
    ),
    Migration::Sql(
        r"
CREATE INDEX IF NOT EXISTS automations_due ON automations(next_at, id)
    WHERE paused = 0 AND next_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS events_thread_type_seq
    ON events(thread_id, json_extract(kind, '$.type'), seq);
",
    ),
    Migration::Guarded {
        sql: "ALTER TABLE threads ADD COLUMN resting INTEGER NOT NULL DEFAULT 0;",
        table: "threads",
        column: "resting",
    },
    Migration::Sql(
        r"
UPDATE threads SET resting = 1
WHERE id IN (
    SELECT json_each.value
    FROM settings, json_each(settings.value)
    WHERE settings.key = 'resume-threads'
      AND json_valid(settings.value)
      AND json_each.type = 'text'
);
DELETE FROM settings WHERE key = 'resume-threads';
",
    ),
    Migration::Sql(
        r"
ALTER TABLE terminal_screens RENAME TO terminal_screens_without_rowid;
CREATE TABLE terminal_screens (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    started_seq INTEGER NOT NULL,
    cols INTEGER NOT NULL,
    rows INTEGER NOT NULL,
    replay BLOB NOT NULL,
    history_dropped INTEGER NOT NULL,
    screen_kept INTEGER NOT NULL
);
INSERT INTO terminal_screens
    (thread_id, started_seq, cols, rows, replay, history_dropped, screen_kept)
SELECT thread_id, started_seq, cols, rows, replay, history_dropped, screen_kept
FROM terminal_screens_without_rowid;
DROP TABLE terminal_screens_without_rowid;
",
    ),
    Migration::Sql(
        r"
CREATE TABLE automation_runs_new (
    automation_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL,
    manual INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (automation_id, thread_id)
);
INSERT INTO automation_runs_new (automation_id, thread_id, started_at, manual)
SELECT automation_id, thread_id, started_at, manual FROM automation_runs
WHERE thread_id IN (SELECT id FROM threads);
DROP TABLE automation_runs;
ALTER TABLE automation_runs_new RENAME TO automation_runs;
CREATE INDEX IF NOT EXISTS automation_runs_thread ON automation_runs(thread_id);
CREATE INDEX IF NOT EXISTS automation_runs_started
    ON automation_runs(automation_id, started_at DESC, thread_id DESC);
",
    ),
];

#[cfg(test)]
pub(crate) fn migrations_fingerprint(migrations: &[Migration<'_>]) -> String {
    use sha2::{Digest as _, Sha256};

    let mut hasher = Sha256::new();
    for (index, migration) in migrations.iter().enumerate() {
        hasher.update(b"\0migration\0");
        hasher.update((index as u64).to_le_bytes());
        match migration {
            Migration::Sql(sql) => {
                hasher.update(b"sql\0");
                hasher.update(sql.as_bytes());
            }
            Migration::Guarded { sql, table, column } => {
                hasher.update(b"guarded\0");
                hasher.update(table.as_bytes());
                hasher.update(b"\0");
                hasher.update(column.as_bytes());
                hasher.update(b"\0");
                hasher.update(sql.as_bytes());
            }
            Migration::Step(step) => {
                let name = if std::ptr::fn_addr_eq(
                    *step,
                    repair_thread_columns as fn(&Connection) -> Result<()>,
                ) {
                    "repair_thread_columns"
                } else if std::ptr::fn_addr_eq(
                    *step,
                    rebuild_automations as fn(&Connection) -> Result<()>,
                ) {
                    "rebuild_automations"
                } else {
                    "unknown"
                };
                hasher.update(b"step\0");
                hasher.update(name.as_bytes());
            }
        }
    }
    kg_domain::hex::encode(&hasher.finalize())
}

// An automation now holds a time, an environment and agent options, so the table is rebuilt once
// and its old minutes and time columns go with the old shape. The runs are copied to a table with
// no foreign key first, so dropping the old automations table cannot cascade them away.
fn rebuild_automations(conn: &Connection) -> Result<()> {
    // Migrations apply by position, so a build that ran this Step at an earlier index can open
    // with a lower user_version and run it again; the rebuilt table already has its time.
    if has_column(conn, "automations", "time")? {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE automations_new (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             name TEXT NOT NULL,
             body TEXT NOT NULL,
             program TEXT NOT NULL,
             link TEXT NOT NULL DEFAULT 'terminal',
             options TEXT NOT NULL DEFAULT '[]',
             environment TEXT NOT NULL DEFAULT '{\"kind\":\"project-default\"}',
             time TEXT NOT NULL,
             paused INTEGER NOT NULL,
             next_at INTEGER,
             last_error TEXT,
             streak_from INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE automation_runs_copy (
             automation_id TEXT NOT NULL,
             thread_id TEXT NOT NULL,
             started_at INTEGER NOT NULL
         );
         INSERT INTO automation_runs_copy SELECT automation_id, thread_id, started_at
             FROM automation_runs;",
    )?;
    let mut rows = conn.prepare("SELECT id, minutes, at FROM automations")?;
    let old = rows
        .query_map([], |row| {
            Ok((
                row.get::<_, String>("id")?,
                row.get::<_, Option<u16>>("minutes")?,
                row.get::<_, Option<i64>>("at")?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, minutes, at) in old {
        let time = match (minutes, at) {
            (Some(minutes), _) => AutomationTime::Every { minutes },
            (None, Some(at)) => AutomationTime::Once {
                at: kg_domain::Timestamp(at),
            },
            (None, None) => {
                return Err(Error::Conflict(format!(
                    "automation {id} has no time to carry over"
                )));
            }
        };
        conn.execute(
            "INSERT INTO automations_new
             (id, project_id, name, body, program, time, paused, next_at, last_error, streak_from)
             SELECT id, project_id, name, body, program, ?2, paused, next_at, last_error,
                    streak_from
             FROM automations WHERE id = ?1",
            rusqlite::params![
                id,
                serde_json::to_string(&time).map_err(|error| Error::Conflict(error.to_string()))?
            ],
        )?;
    }
    conn.execute_batch(
        "DROP TABLE automation_runs;
         DROP TABLE automations;
         ALTER TABLE automations_new RENAME TO automations;
         CREATE INDEX automations_project ON automations(project_id);
         CREATE TABLE automation_runs (
             automation_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
             thread_id TEXT NOT NULL,
             started_at INTEGER NOT NULL,
             manual INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (automation_id, thread_id)
         );
         INSERT INTO automation_runs (automation_id, thread_id, started_at)
             SELECT automation_id, thread_id, started_at FROM automation_runs_copy;
         DROP TABLE automation_runs_copy;",
    )?;
    Ok(())
}

// Two builds shipped different migrations at the same index. This drops the thread columns that
// one of their histories left behind, and only the ones still present.
fn repair_thread_columns(conn: &Connection) -> Result<()> {
    for column in ["model", "reasoning_level"] {
        if has_column(conn, "threads", column)? {
            conn.execute_batch(&format!("ALTER TABLE threads DROP COLUMN {column}"))?;
        }
    }
    Ok(())
}

pub(crate) fn migrate<'a>(
    conn: &mut Connection,
    migrations: impl IntoIterator<Item = Migration<'a>>,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let applied: usize = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let mut version = applied;
    for migration in migrations.into_iter().skip(applied) {
        match migration {
            Migration::Sql(sql) => tx.execute_batch(sql)?,
            Migration::Guarded { sql, table, column } => {
                if !has_column(&tx, table, column)? {
                    tx.execute_batch(sql)?;
                }
            }
            Migration::Step(step) => step(&tx)?,
        }
        version += 1;
    }
    if version != applied {
        tx.pragma_update(None, "user_version", version)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |row| row.get(0),
    )?)
}
