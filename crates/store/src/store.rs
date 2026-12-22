use std::fmt::Display;
use std::io::Read as _;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

mod automation;
mod deletion;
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

use crate::schema::{APPLICATION_ID, MIGRATIONS, migrate};
use crate::{Error, Result};

pub struct Store {
    pub(crate) conn: Connection,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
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
        migrate(&mut conn, MIGRATIONS.iter().copied())?;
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
