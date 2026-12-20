use std::fmt::Display;
use std::io::Read as _;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use kg_domain::AutomationTime;

mod automation;
mod environment;
mod event;
mod interaction;
mod plugin;
mod project;
mod queue;
mod saved_program;
mod saved_prompt;
mod screen;
mod section;
mod setting;
mod thread;

pub use event::{OpenTurn, SeqRange};
pub use screen::ScreenRow;
pub use thread::Seed;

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
];

// An automation now holds a time, an environment and agent options, so the table is rebuilt once
// and its old minutes and time columns go with the old shape. The runs are copied to a table with
// no foreign key first, so dropping the old automations table cannot cascade them away.
fn rebuild_automations(conn: &Connection) -> Result<()> {
    // Migrations apply by position, so a build that ran this Step at an earlier index can open
    // with a lower user_version and run it again; the rebuilt table already has its time.
    if crate::has_column(conn, "automations", "time")? {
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

pub struct Store {
    pub(crate) conn: Connection,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

// Two builds shipped different migrations at the same index. This drops the thread columns that
// one of their histories left behind, and only the ones still present.
fn repair_thread_columns(conn: &Connection) -> Result<()> {
    for column in ["model", "reasoning_level"] {
        if crate::has_column(conn, "threads", column)? {
            conn.execute_batch(&format!("ALTER TABLE threads DROP COLUMN {column}"))?;
        }
    }
    Ok(())
}

// Events, screens and attachments live in these files, so they are for this user only. SQLite
// gives the WAL and shm files the database's mode, and an existing database is tightened here
// because earlier versions made it with the umask.
#[cfg(unix)]
fn private_database(path: &Path) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

    if path == Path::new(":memory:") {
        return Ok(());
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    for file in [path.to_owned(), beside(path, "-wal"), beside(path, "-shm")] {
        if file.exists() {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn beside(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    std::path::PathBuf::from(name)
}

// Reads the SQLite file header, so a file that is not kagan's is refused before SQLite opens it.
fn refuse_unknown(path: &Path) -> Result<()> {
    let mut header = Vec::with_capacity(100);
    std::fs::File::open(path)?
        .take(100)
        .read_to_end(&mut header)?;
    if header.is_empty() {
        return Ok(());
    }
    let foreign = || Error::Foreign {
        path: path.to_owned(),
    };
    if header.len() < 100 || !header.starts_with(b"SQLite format 3\0") {
        return Err(foreign());
    }
    let field = |at: usize| {
        i32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (schema_cookie, version, application) = (field(40), field(60), field(68));
    if application != APPLICATION_ID {
        return match (version, schema_cookie) {
            (0, 0) => Ok(()),
            _ => Err(foreign()),
        };
    }
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let found: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let understood = i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX);
    if found > understood {
        return Err(Error::Future { found, understood });
    }
    Ok(())
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            refuse_unknown(path)?;
        }
        #[cfg(unix)]
        private_database(path)?;
        let mut conn = Connection::open(path)?;
        conn.pragma_update_and_check(None, "journal_mode", "wal", |_| Ok(()))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        crate::migrate(&mut conn, MIGRATIONS.iter().copied())?;
        Ok(Self { conn })
    }
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// The database's size in bytes, as SQLite counts its pages.
    pub fn bytes(&self) -> Result<u64> {
        let pages: u64 = self
            .conn
            .pragma_query_value(None, "page_count", |row| row.get(0))?;
        let size: u64 = self
            .conn
            .pragma_query_value(None, "page_size", |row| row.get(0))?;
        Ok(pages * size)
    }

    /// Rewrites the file, so the pages a delete freed go back to the file system. It needs about
    /// the file's own size in free disk, and it cannot run inside a transaction.
    pub fn vacuum(&mut self) -> Result<()> {
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }
}

// An insert of `columns` into `table` with `:column` placeholders that replaces the row with the
// same `id`.
fn upsert(table: &str, columns: &str) -> String {
    let names: Vec<&str> = columns.split(", ").collect();
    let values = names
        .iter()
        .map(|name| format!(":{name}"))
        .collect::<Vec<_>>();
    let updates = names
        .iter()
        .filter(|name| **name != "id")
        .map(|name| format!("{name} = excluded.{name}"))
        .collect::<Vec<_>>();
    format!(
        "INSERT INTO {table} ({columns}) VALUES ({}) ON CONFLICT(id) DO UPDATE SET {}",
        values.join(", "),
        updates.join(", ")
    )
}

// The `seq` of the latest `started` event of the thread named by the SQL expression `thread`.
fn latest_start(thread: &str) -> String {
    format!(
        "(SELECT MAX(start.seq) FROM events AS start INDEXED BY events_started \
         WHERE start.thread_id = {thread} \
         AND json_extract(start.kind, '$.type') = 'started' AND {})",
        not_rewound("start")
    )
}

// The rows a rewind took back: its range opens at `beforeSeq` and closes at its own seq.
// `INDEXED BY` makes a dropped index fail here instead of quietly scanning the log.
fn not_rewound(row: &str) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM events AS rewind INDEXED BY events_rewinds \
         WHERE rewind.thread_id = {row}.thread_id \
         AND json_extract(rewind.kind, '$.type') = 'rewound' \
         AND {row}.seq >= json_extract(rewind.kind, '$.data.beforeSeq') \
         AND {row}.seq < rewind.seq)"
    )
}

fn found(changed: usize, what: &'static str, id: &impl Display) -> Result<()> {
    if changed == 0 {
        Err(not_found(what, id))
    } else {
        Ok(())
    }
}

fn not_found(what: &'static str, id: &impl Display) -> Error {
    Error::NotFound {
        what,
        id: id.to_string(),
    }
}
