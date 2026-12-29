use rusqlite::{Error, ErrorCode, Statement as SqlStatement};
use serde_json::Value;

use super::{Request, Statement, execute, in_transaction, open};

const CONTROL: [&str; 8] = [
    "BEGIN",
    "BEGIN IMMEDIATE",
    "COMMIT",
    "END",
    "ROLLBACK",
    "SAVEPOINT s",
    "RELEASE s",
    "ROLLBACK TO s",
];

fn denied(prepared: &rusqlite::Result<SqlStatement<'_>>) -> bool {
    matches!(prepared, Err(Error::SqliteFailure(error, _))
        if error.code == ErrorCode::AuthorizationForStatementDenied)
}

#[test]
fn plugin_statements_cannot_begin_or_end_a_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let mut connection = open(&dir.path().join("database.sqlite3")).unwrap();
    for sql in CONTROL {
        assert!(
            denied(&connection.prepare(sql)),
            "outside a transaction: {sql}"
        );
    }
    for sql in CONTROL {
        let mut refused = false;
        in_transaction(&mut connection, |inside| {
            refused = denied(&inside.prepare(sql));
            Ok(Value::Null)
        })
        .unwrap();
        assert!(refused, "inside a transaction: {sql}");
    }
}

#[test]
fn blob_and_row_limits_refuse_oversized_queries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("database.sqlite3");
    let blob = execute(
        &path,
        Request::Query(Statement {
            sql: "SELECT zeroblob(64 * 1024 * 1024)".into(),
            params: Vec::new(),
        }),
    )
    .unwrap_err();
    assert!(
        blob.to_string().contains("too big") || blob.to_string().contains("too large"),
        "{blob}"
    );
    let rows = execute(
        &path,
        Request::Query(Statement {
            sql: "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 10001) SELECT x FROM n".into(),
            params: Vec::new(),
        }),
    )
    .unwrap_err();
    assert!(rows.to_string().contains("10000"), "{rows}");
}

#[test]
fn blob_results_are_capped_before_json_expansion() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("database.sqlite3");
    let large = execute(
        &path,
        Request::Query(Statement {
            sql: "SELECT zeroblob(4194305) AS a".into(),
            params: Vec::new(),
        }),
    )
    .unwrap_err();
    assert!(large.to_string().contains("too big"), "{large}");
    let cumulative = execute(
        &path,
        Request::Query(Statement {
            sql: "SELECT zeroblob(600000) AS a, zeroblob(600000) AS b".into(),
            params: Vec::new(),
        }),
    )
    .unwrap_err();
    assert!(cumulative.to_string().contains("limit"), "{cumulative}");
    let small = execute(
        &path,
        Request::Query(Statement {
            sql: "SELECT zeroblob(16) AS a, 'ok' AS b".into(),
            params: Vec::new(),
        }),
    )
    .unwrap();
    let row = &small.as_array().unwrap()[0];
    assert_eq!(row["a"].as_array().unwrap().len(), 16);
    assert_eq!(row["b"], "ok");
}

#[test]
fn a_runaway_recursive_query_is_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("database.sqlite3");
    let started = std::time::Instant::now();
    let error = execute(
        &path,
        Request::Query(Statement {
            sql: "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n".into(),
            params: Vec::new(),
        }),
    )
    .unwrap_err();
    assert!(error.to_string().contains("interrupt"), "{error}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "runaway query took {:?}",
        started.elapsed()
    );
}
