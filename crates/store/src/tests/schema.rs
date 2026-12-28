use kg_domain::ProjectId;
use rusqlite::OptionalExtension as _;

use super::{id, store, thread};
use crate::schema::Migration;
use crate::{Error, Store};

const HISTORICAL_MIGRATIONS: usize = 36;

#[test]
fn the_historical_migrations_are_hash_locked() {
    let locked = &crate::schema::MIGRATIONS[..HISTORICAL_MIGRATIONS];
    assert_eq!(
        crate::schema::migrations_fingerprint(locked),
        "5033a770a9767316278e6f480cf3bef465f06866e49bf5e7f56d3f65e428bdab"
    );
}

#[test]
fn the_resume_setting_moves_to_the_resting_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let resting = crate::schema::MIGRATIONS
        .iter()
        .position(|migration| {
            matches!(
                migration,
                Migration::Guarded {
                    table: "threads",
                    column: "resting",
                    ..
                }
            )
        })
        .expect("the resting migration");
    crate::schema::migrate(
        &mut conn,
        crate::schema::MIGRATIONS[..resting].iter().copied(),
    )
    .unwrap();
    insert_project(&conn);
    for id in ["thr_1", "thr_2"] {
        insert_thread(&conn, id);
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('resume-threads', ?1)",
        [r#"["thr_1","thr_gone"]"#],
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    assert!(crate::schema::has_column(&store.conn, "threads", "resting").unwrap());
    assert_eq!(store.resting_threads().unwrap(), vec![id("thr_1")]);
    assert_eq!(store.setting("resume-threads").unwrap(), None);
}

#[test]
fn terminal_screens_is_a_rowid_table_and_keeps_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let rebuild = crate::schema::MIGRATIONS
        .iter()
        .position(|migration| {
            matches!(migration, Migration::Sql(sql) if sql.contains("ALTER TABLE terminal_screens RENAME"))
        })
        .expect("the terminal screens migration");
    crate::schema::migrate(
        &mut conn,
        crate::schema::MIGRATIONS[..rebuild].iter().copied(),
    )
    .unwrap();
    insert_project(&conn);
    insert_thread(&conn, "thr_1");
    conn.execute(
        "INSERT INTO events (thread_id, seq, at, kind) VALUES ('thr_1', 1, 1, '{\"type\":\"started\"}')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO terminal_screens (thread_id, started_seq, cols, rows, replay, history_dropped, screen_kept) VALUES ('thr_1', 1, 80, 24, X'616263', 0, 1)",
        [],
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    let sql: String = store
        .conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'terminal_screens'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!sql.to_uppercase().contains("WITHOUT ROWID"));
    assert_eq!(
        store.screen_replay(&id("thr_1")).unwrap(),
        Some(b"abc".to_vec())
    );
}

#[test]
fn automation_runs_cascade_when_their_thread_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let rebuild = crate::schema::MIGRATIONS
        .iter()
        .position(|migration| {
            matches!(migration, Migration::Sql(sql) if sql.contains("CREATE TABLE automation_runs_new"))
        })
        .expect("the automation runs migration");
    crate::schema::migrate(
        &mut conn,
        crate::schema::MIGRATIONS[..rebuild].iter().copied(),
    )
    .unwrap();
    insert_project(&conn);
    insert_thread(&conn, "thr_1");
    let time = serde_json::to_string(&kg_domain::AutomationTime::Every { minutes: 30 }).unwrap();
    conn.execute(
        "INSERT INTO automations (id, project_id, name, body, program, time, paused) VALUES ('auto_1', 'prj_1', 'Every', 'ping', 'claude', ?1, 0)",
        [time],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO automation_runs (automation_id, thread_id, started_at) VALUES ('auto_1', 'thr_1', 1), ('auto_1', 'thr_gone', 2)",
        [],
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    let count = |store: &Store| -> i64 {
        store
            .conn
            .query_row("SELECT COUNT(*) FROM automation_runs", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(count(&store), 1, "an orphaned run is dropped");
    store
        .conn
        .execute("DELETE FROM threads WHERE id = 'thr_1'", [])
        .unwrap();
    assert_eq!(count(&store), 0, "a thread delete cascades to its runs");
}

// The migrations the release branch shipped before the ask card: the prefix before the Other
// column. Migrations apply by position, so a released database is a prefix, not a filtered list.
fn released() -> Vec<Migration<'static>> {
    let other = crate::schema::MIGRATIONS
        .iter()
        .position(|migration| {
            matches!(
                migration,
                Migration::Guarded { column, .. } if *column == "other"
            )
        })
        .expect("the Other column migration");
    crate::schema::MIGRATIONS[..other].to_vec()
}

fn insert_project(conn: &rusqlite::Connection) {
    conn.execute(
        "INSERT INTO projects (id, kind, name, path) VALUES ('prj_1', 'standard', 'kagan', '/code/kagan')",
        [],
    )
    .unwrap();
}

fn insert_thread(conn: &rusqlite::Connection, id: &str) {
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES (?1, 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
        [id],
    )
    .unwrap();
}

fn assert_current(store: &Store) {
    assert_eq!(
        store.schema_version().unwrap(),
        i64::try_from(crate::schema::MIGRATIONS.len()).unwrap()
    );
}

fn assert_every_30(store: &Store) {
    let every = store
        .automation(&kg_domain::AutomationId("auto_every".into()))
        .unwrap()
        .unwrap();
    assert_eq!(every.time, kg_domain::AutomationTime::Every { minutes: 30 });
}

fn assert_events_rewinds_index(store: &Store) {
    let index: Option<String> = store
        .conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE name = 'events_rewinds'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(index.as_deref(), Some("events_rewinds"));
}

#[test]
fn the_released_schema_upgrades_and_keeps_a_pending_interaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn, released()).unwrap();
    insert_project(&conn);
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO pending_interactions (id, thread_id, title, options, created_at) VALUES ('pi_1', 'thr_1', 'Ship it?', '[]', 2)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_current(&store);
    let open = store.pending_interactions(&id("thr_1")).unwrap();
    assert_eq!(open.len(), 1, "the question survived the upgrade");
    assert!(
        !open[0].other,
        "a question from before the Other row does not offer it"
    );
    let asked = kg_domain::PendingInteraction {
        other: true,
        ..open[0].clone()
    };
    store.put_pending_interaction(&asked).unwrap();
    assert!(store.pending_interactions(&id("thr_1")).unwrap()[0].other);
}

#[test]
fn conflicting_schema_five_keeps_threads_and_accepts_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let migrations = &crate::schema::MIGRATIONS;
    let Migration::Sql(first) = migrations[0] else {
        panic!("the first migration is SQL");
    };
    let initial = first
        .replace("model TEXT NOT NULL DEFAULT ''", "model TEXT NOT NULL")
        .replace(
            "reasoning_level TEXT NOT NULL DEFAULT ''",
            "reasoning_level TEXT NOT NULL",
        );
    crate::schema::migrate(
        &mut conn,
        [
            Migration::Sql(&initial),
            migrations[1],
            migrations[3],
            migrations[4],
        ],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 5).unwrap();
    insert_project(&conn);
    conn.execute("INSERT INTO threads (id, project_id, title, provider, model, reasoning_level, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 'existing', 'codex', '', '', 'idle', 'visible', 0, 1, 1, 1)", []).unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(store.thread(&id("thr_1")).unwrap().is_some());
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().link,
        kg_domain::Link::Terminal,
        "a thread from before the link column is a terminal thread"
    );
    store.put_thread(&thread("thr_2", 2)).unwrap();
    assert!(store.thread(&id("thr_2")).unwrap().is_some());
    drop(store);
}

#[test]
fn conflicting_earlier_schemas_upgrade_without_repeating_columns() {
    let migrations = &crate::schema::MIGRATIONS;
    for (name, earlier) in [
        ("sort", vec![migrations[0], migrations[1], migrations[3]]),
        ("fields", vec![migrations[0], migrations[1], migrations[4]]),
        (
            "both",
            vec![migrations[0], migrations[1], migrations[3], migrations[4]],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("{name}.sqlite3"));
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        crate::schema::migrate(&mut conn, earlier).unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        assert_current(&store);
        insert_project(&store.conn);
        store.put_thread(&thread("thr_1", 1)).unwrap();
        drop(store);
    }
}

#[test]
fn a_schema_one_database_gains_the_conversation_and_keeps_its_threads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn, crate::schema::MIGRATIONS[..1].iter().copied()).unwrap();
    conn.execute(
        "INSERT INTO projects (id, kind, name, path, git_remote_url) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![
            "prj_1",
            "standard",
            "kagan",
            "/code/kagan",
            Option::<String>::None
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
        [],
    )
    .unwrap();
    let store = Store { conn };
    assert_eq!(store.schema_version().unwrap(), 1);
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_current(&store);
    assert!(store.thread(&id("thr_1")).unwrap().is_some());
    assert_eq!(store.conversation(&id("thr_1")).unwrap(), None);
    assert_eq!(
        store
            .project(&ProjectId("prj_1".into()))
            .unwrap()
            .unwrap()
            .sort,
        0
    );
    drop(store);
}
#[test]
fn a_future_schema_is_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let side = dir.path().join("notes.txt");
    std::fs::write(&side, "keep").unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE canary (id INTEGER); INSERT INTO canary VALUES (1);")
        .unwrap();
    conn.pragma_update(None, "application_id", crate::schema::APPLICATION_ID)
        .unwrap();
    conn.pragma_update(None, "user_version", 999i64).unwrap();
    drop(conn);
    let Err(error) = Store::open(&path) else {
        panic!("a newer schema was opened");
    };
    let Error::Future { found, understood } = error else {
        panic!("{error}");
    };
    assert_eq!(found, 999);
    assert!(understood < found);
    let conn =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 999);
    let journal: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "delete");
    let canary: i64 = conn
        .query_row("SELECT id FROM canary", [], |row| row.get(0))
        .unwrap();
    assert_eq!(canary, 1);
    assert_eq!(std::fs::read_to_string(&side).unwrap(), "keep");
    assert!(!dir.path().join("kagan.sqlite3-wal").exists());
    drop(conn);
}

#[test]
fn a_new_database_is_current_schema_and_marked_as_kagan() {
    let store = store();
    assert_current(&store);
    let application: i32 = store
        .conn
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .unwrap();
    assert_eq!(application, crate::schema::APPLICATION_ID);
}

#[test]
fn a_new_database_commits_with_normal_sync_and_lookup_indexes() {
    let store = Store::open(":memory:").unwrap();
    let synchronous: i64 = store
        .conn
        .pragma_query_value(None, "synchronous", |row| row.get(0))
        .unwrap();
    assert_eq!(synchronous, 1);
    assert_indexes(
        &store,
        &[
            "automation_runs_thread",
            "automation_runs_started",
            "threads_environment",
            "threads_conversation",
            "threads_provider",
        ],
    );
}

fn assert_indexes(store: &Store, names: &[&str]) {
    for name in names {
        let found: Option<String> = store
            .conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(found.as_deref(), Some(*name));
    }
}

#[test]
fn the_fork_migration_adds_columns_table_and_index() {
    let store = store();
    assert!(crate::schema::has_column(&store.conn, "threads", "forks").unwrap());
    assert!(crate::schema::has_column(&store.conn, "threads", "fork_from").unwrap());
    for name in ["fork_points", "events_rewinds"] {
        let found: Option<String> = store
            .conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(found.as_deref(), Some(name));
    }
}

#[test]
fn a_pre_release_database_is_refused_with_its_path_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    for version in [1i64, 14] {
        let path = dir.path().join(format!("v{version}.sqlite3"));
        let conn = rusqlite::Connection::open(&path).unwrap();
        if version == 14 {
            conn.pragma_update_and_check(None, "journal_mode", "wal", |_| Ok(()))
                .unwrap();
        }
        conn.execute_batch("CREATE TABLE threads (id TEXT); INSERT INTO threads VALUES ('thr_1');")
            .unwrap();
        conn.pragma_update(None, "user_version", version).unwrap();
        drop(conn);
        let before = std::fs::read(&path).unwrap();
        let Err(error) = Store::open(&path) else {
            panic!("a pre-release schema {version} was opened");
        };
        assert!(matches!(error, Error::Foreign { .. }), "{error}");
        assert_eq!(
            error.to_string(),
            format!(
                "{} is not a kagan database, so kagan did not open it. Nothing was changed. Move it out of that folder, or set KG_DATA_DIR to a different folder",
                path.display()
            )
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        std::fs::remove_file(&path).unwrap();
    }
}

#[test]
fn another_file_is_refused_unchanged_and_an_empty_one_is_built() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.sqlite3");
    let conn = rusqlite::Connection::open(&other).unwrap();
    conn.execute_batch("CREATE TABLE projects (id TEXT); INSERT INTO projects VALUES ('mine');")
        .unwrap();
    drop(conn);
    let text = dir.path().join("notes.sqlite3");
    std::fs::write(&text, "not a database").unwrap();
    for path in [&other, &text] {
        let before = std::fs::read(path).unwrap();
        let Err(error) = Store::open(path) else {
            panic!("{} was opened", path.display());
        };
        assert_eq!(
            error.to_string(),
            format!(
                "{} is not a kagan database, so kagan did not open it. Nothing was changed. Move it out of that folder, or set KG_DATA_DIR to a different folder",
                path.display()
            )
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    let empty = dir.path().join("empty.sqlite3");
    std::fs::write(&empty, "").unwrap();
    assert_eq!(
        Store::open(&empty).unwrap().schema_version().unwrap(),
        i64::try_from(crate::schema::MIGRATIONS.len()).unwrap()
    );
}

#[test]
fn a_failed_migration_leaves_the_previous_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let error = crate::schema::migrate(
        &mut conn,
        [
            Migration::Sql("CREATE TABLE keep_me (id INTEGER);"),
            Migration::Sql("NOT SQL"),
        ],
    );
    assert!(error.is_err());
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 0);
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'keep_me'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn an_old_notify_switch_becomes_a_level_and_threads_default() {
    fn migrated(stored: Option<&str>) -> (Option<String>, String) {
        use rusqlite::OptionalExtension as _;
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        let before = crate::schema::MIGRATIONS
            .iter()
            .position(|migration| {
                matches!(migration, Migration::Sql(sql) if sql.contains("ADD COLUMN notify"))
            })
            .unwrap();
        crate::schema::migrate(
            &mut conn,
            crate::schema::MIGRATIONS[..before].iter().copied(),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO projects (id, kind, name, path, git_remote_url) VALUES ('prj_1', 'standard', 'kagan', '/code/kagan', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
            [],
        )
        .unwrap();
        if let Some(stored) = stored {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('notify', ?1)",
                [stored],
            )
            .unwrap();
        }
        crate::schema::migrate(&mut conn, crate::schema::MIGRATIONS.iter().copied()).unwrap();
        let value = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'notify'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        let level = conn
            .query_row("SELECT notify FROM threads WHERE id = 'thr_1'", [], |row| {
                row.get(0)
            })
            .unwrap();
        (value, level)
    }
    assert_eq!(
        migrated(Some("false")),
        (Some("\"off\"".to_owned()), "default".to_owned())
    );
    assert_eq!(
        migrated(Some("true")),
        (Some("\"all\"".to_owned()), "default".to_owned())
    );
    assert_eq!(migrated(None), (None, "default".to_owned()));
}

#[test]
fn a_main_line_version_three_database_reaches_the_latest_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn, crate::schema::MIGRATIONS[..3].iter().copied()).unwrap();
    conn.execute(
        "INSERT INTO projects (id, kind, name, path, git_remote_url) VALUES ('prj_1', 'standard', 'kagan', '/code/kagan', NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_current(&store);
    assert!(store.thread(&id("thr_1")).unwrap().is_some());
    assert_eq!(
        store
            .project(&ProjectId("prj_1".into()))
            .unwrap()
            .unwrap()
            .sort,
        0
    );
    store.put_thread(&thread("thr_2", 2)).unwrap();
    assert!(store.thread(&id("thr_2")).unwrap().is_some());
}

// An automation saved before the page existed has minutes or one time, and no environment. The
// one migration converts it to the time it now stores and keeps its run.
#[test]
fn an_old_automation_gains_its_time_environment_and_run_kind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let migrations = crate::schema::MIGRATIONS;
    // The schema just before the automations table is rebuilt.
    let rebuild = migrations
        .iter()
        .rposition(|migration| matches!(migration, Migration::Step(_)))
        .unwrap();
    crate::schema::migrate(&mut conn, migrations[..rebuild].iter().copied()).unwrap();
    insert_project(&conn);
    conn.execute(
        "INSERT INTO automations (id, project_id, name, body, program, minutes, paused, next_at)
         VALUES ('auto_every', 'prj_1', 'Every', 'ping', 'claude', 30, 0, 7)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO automations (id, project_id, name, body, program, at, paused, next_at)
         VALUES ('auto_once', 'prj_1', 'Once', 'ping', 'codex', 99, 1, 99)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at)
         VALUES ('thr_1', 'prj_1', 'Every', 'claude', 'idle', 'visible', 0, 1, 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO automation_runs (automation_id, thread_id, started_at)
         VALUES ('auto_every', 'thr_1', 5)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    let every = store
        .automation(&kg_domain::AutomationId("auto_every".into()))
        .unwrap()
        .unwrap();
    assert_eq!(every.time, kg_domain::AutomationTime::Every { minutes: 30 });
    assert_eq!(
        every.environment,
        kg_domain::EnvironmentSpec::ProjectDefault
    );
    assert!(every.options.is_empty());
    assert_eq!(
        every.runs,
        vec![kg_domain::AutomationRun {
            thread_id: id("thr_1"),
            at: kg_domain::Timestamp(5),
            manual: false,
        }]
    );
    assert_eq!(every.next_at, Some(kg_domain::Timestamp(7)));
    let once = store
        .automation(&kg_domain::AutomationId("auto_once".into()))
        .unwrap()
        .unwrap();
    assert_eq!(
        once.time,
        kg_domain::AutomationTime::Once {
            at: kg_domain::Timestamp(99)
        }
    );
    assert!(once.paused);
}

// A database the release branch made has twenty migrations and the automations table from before
// the rebuild. The rebuild Step now sits after them, so opening that database reaches it instead
// of skipping it by user_version.
#[test]
fn a_release_database_gains_the_automations_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn, released()).unwrap();
    insert_project(&conn);
    conn.execute(
        "INSERT INTO automations (id, project_id, name, body, program, minutes, paused, next_at)
         VALUES ('auto_every', 'prj_1', 'Every', 'ping', 'claude', 30, 0, 7)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_current(&store);
    assert_every_30(&store);
}

// The automations lane ran the rebuild at an earlier index, so its database has the new table at
// user_version 20. The Step now runs after that version and must find the table already rebuilt.
#[test]
fn a_database_with_a_rebuilt_automations_table_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn, crate::schema::MIGRATIONS.iter().copied()).unwrap();
    insert_project(&conn);
    let time = serde_json::to_string(&kg_domain::AutomationTime::Every { minutes: 30 }).unwrap();
    conn.execute(
        "INSERT INTO automations (id, project_id, name, body, program, time, paused, next_at)
         VALUES ('auto_every', 'prj_1', 'Every', 'ping', 'claude', ?1, 0, 7)",
        [time],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 20).unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_current(&store);
    assert_every_30(&store);
    assert_events_rewinds_index(&store);
    assert!(
        store.endings().unwrap().is_empty(),
        "the rewound index is back after the drop step"
    );
}

// A database from before the fork lane has threads and a rewind but no fork columns. Opening it
// runs the fork migrations: the columns default, the rewind index is back, and the rewind still
// hides what it took back.
#[test]
fn a_pre_fork_database_gains_fork_support_and_keeps_rewind_filtering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let migrations = crate::schema::MIGRATIONS;
    let cut = migrations
        .iter()
        .position(|migration| {
            matches!(
                migration,
                Migration::Sql(sql) if sql.contains("DROP VIEW IF EXISTS current_events")
            )
        })
        .expect("the rewind drop migration");
    crate::schema::migrate(&mut conn, migrations[..=cut].iter().copied()).unwrap();
    insert_project(&conn);
    conn.execute(
        "INSERT INTO threads (id, project_id, title, provider, status, visibility, pinned, latest_attention_at, created_at, updated_at) VALUES ('thr_1', 'prj_1', 't', 'claude-code', 'idle', 'visible', 0, 1, 1, 1)",
        [],
    )
    .unwrap();
    for (seq, kind) in [
        (1, r#"{"type":"created"}"#),
        (
            2,
            r#"{"type":"message","data":{"role":"user","text":"hi"}}"#,
        ),
        (3, r#"{"type":"rewound","data":{"beforeSeq":2}}"#),
    ] {
        conn.execute(
            "INSERT INTO events (thread_id, seq, at, kind) VALUES ('thr_1', ?1, ?1, ?2)",
            rusqlite::params![seq, kind],
        )
        .unwrap();
    }
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_current(&store);
    assert!(crate::schema::has_column(&store.conn, "threads", "forks").unwrap());
    assert!(crate::schema::has_column(&store.conn, "threads", "fork_from").unwrap());
    assert_events_rewinds_index(&store);
    assert_eq!(store.fork_from(&id("thr_1")).unwrap(), None);
    assert_eq!(
        store.forks_all().unwrap(),
        [(id("thr_1"), kg_domain::Forks::None)]
            .into_iter()
            .collect()
    );
    let seqs = store
        .events(
            &id("thr_1"),
            crate::SeqRange::ALL,
            None,
            kg_domain::Order::Asc,
            None,
        )
        .unwrap()
        .into_iter()
        .map(|event| event.seq)
        .collect::<Vec<_>>();
    assert_eq!(seqs, [1, 3]);
    assert!(store.endings().unwrap().is_empty());
}

#[test]
fn the_due_and_event_type_indexes_exist() {
    let store = store();
    assert_indexes(&store, &["automations_due", "events_thread_type_seq"]);
}

#[test]
fn open_sets_busy_timeout_journal_size_limit_and_cache_size() {
    let store = Store::open(":memory:").unwrap();
    let timeout: i64 = store
        .conn
        .pragma_query_value(None, "busy_timeout", |row| row.get(0))
        .unwrap();
    let journal: i64 = store
        .conn
        .pragma_query_value(None, "journal_size_limit", |row| row.get(0))
        .unwrap();
    let cache: i64 = store
        .conn
        .pragma_query_value(None, "cache_size", |row| row.get(0))
        .unwrap();
    assert_eq!(timeout, 5000);
    assert_eq!(journal, 67_108_864);
    assert_eq!(cache, -16_000);
}

#[cfg(unix)]
#[test]
fn opening_a_database_keeps_it_and_its_wal_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    std::fs::write(&path, []).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

    let store = Store::open(&path).unwrap();
    // A write makes SQLite create the WAL and shm files beside the database.
    store
        .set_setting("probe", &serde_json::json!(true))
        .unwrap();

    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let file = std::path::PathBuf::from(name);
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600,
            "{}",
            file.display()
        );
    }
}
