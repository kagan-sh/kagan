use std::collections::BTreeSet;

use kg_domain::{
    Event, EventKind, Order, ProjectId, ThreadId, ThreadOption, Timestamp, ToolStatus,
};
use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use crate::Result;
use crate::column::{Json, Text};

fn options(kind: Option<Json<EventKind>>) -> Option<Vec<ThreadOption>> {
    match kind.map(|Json(kind)| kind) {
        Some(EventKind::Options { options }) => Some(options),
        _ => None,
    }
}

pub(crate) fn last_started_sql() -> String {
    format!(
        "SELECT at FROM events WHERE thread_id = ?1 AND seq = {}",
        super::latest_start("?1")
    )
}

pub(crate) fn last_options_sql() -> String {
    format!(
        "SELECT kind FROM events INDEXED BY events_options
         WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'options'
           AND {}
         ORDER BY seq DESC LIMIT 1",
        super::not_rewound("events")
    )
}

pub(crate) fn latest_options_sql() -> String {
    format!(
        "SELECT kind FROM events INDEXED BY events_options
         WHERE json_extract(kind, '$.type') = 'options'
           AND thread_id IN (SELECT id FROM threads WHERE provider = ?1)
           AND {}
         ORDER BY at DESC, seq DESC LIMIT 1",
        super::not_rewound("events")
    )
}

pub(crate) fn events_sql(kind: Option<&str>, order: Order) -> String {
    let direction = match order {
        Order::Asc => "ASC",
        Order::Desc => "DESC",
    };
    // The current log is the table less what a rewind took back. The rewinds are gathered
    // once here instead of per row, so one read of a busy log does not scan every later
    // event for every event.
    match kind {
        Some(_) => format!(
            "WITH rewinds AS MATERIALIZED (
                 SELECT json_extract(kind, '$.data.beforeSeq') AS since, seq AS until
                 FROM events INDEXED BY events_rewinds
                 WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'rewound'
             )
             SELECT thread_id, seq, at, kind FROM events INDEXED BY events_thread_type_seq
             WHERE thread_id = ?1 AND seq > ?2
               AND (?3 IS NULL OR seq < ?3)
               AND json_extract(kind, '$.type') = ?4
               AND NOT EXISTS (
                   SELECT 1 FROM rewinds WHERE events.seq >= since AND events.seq < until
               )
             ORDER BY seq {direction} LIMIT ?5"
        ),
        None => format!(
            "WITH rewinds AS MATERIALIZED (
                 SELECT json_extract(kind, '$.data.beforeSeq') AS since, seq AS until
                 FROM events INDEXED BY events_rewinds
                 WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'rewound'
             )
             SELECT thread_id, seq, at, kind FROM events
             WHERE thread_id = ?1 AND seq > ?2
               AND (?3 IS NULL OR seq < ?3)
               AND NOT EXISTS (
                   SELECT 1 FROM rewinds WHERE events.seq >= since AND events.seq < until
               )
             ORDER BY seq {direction} LIMIT ?4"
        ),
    }
}

pub(crate) fn endings_sql() -> String {
    // Every thread's latest start is gathered once. Asked per ending row, as a correlated
    // `MAX`, it walks that thread's log for every ending and no index answers it; the
    // `MATERIALIZED` CTE is what makes the planner reach `events_started`.
    format!(
        "WITH starts AS MATERIALIZED ( \
             SELECT thread_id, MAX(seq) AS seq FROM events INDEXED BY events_started \
             WHERE json_extract(kind, '$.type') = 'started' AND {} \
             GROUP BY thread_id \
         ) \
         SELECT thread_id, kind FROM ( \
             SELECT e.thread_id, e.kind, \
                 ROW_NUMBER() OVER (PARTITION BY e.thread_id ORDER BY e.seq DESC) AS n \
             FROM events e INDEXED BY events_endings \
             LEFT JOIN starts s ON s.thread_id = e.thread_id \
             WHERE json_extract(e.kind, '$.type') IN ('stopped', 'exited', 'failed') \
                 AND e.seq > COALESCE(s.seq, 0) \
                 AND {} \
          ) WHERE n <= 4 ORDER BY thread_id, n",
        super::not_rewound("events"),
        super::not_rewound("e")
    )
}

/// The part of a log a read asks for: after a seq, before one, or between both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeqRange {
    pub after: Option<u64>,
    pub before: Option<u64>,
}

impl SeqRange {
    /// The whole log.
    pub const ALL: Self = Self {
        after: None,
        before: None,
    };

    /// The log after one seq.
    #[must_use]
    pub const fn after(seq: u64) -> Self {
        Self {
            after: Some(seq),
            before: None,
        }
    }

    /// The log before one seq.
    #[must_use]
    pub const fn before(seq: u64) -> Self {
        Self {
            after: None,
            before: Some(seq),
        }
    }
}

/// A turn no `turn.ended` follows: when the thread was last seen, and the calls still open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTurn {
    /// The time of the thread's newest event.
    pub last_at: Timestamp,
    /// The ids of the calls whose newest `tool` event leaves them pending or in progress.
    pub calls: Vec<String>,
}

impl super::Store {
    pub fn last_started(&self, id: &ThreadId) -> Result<Option<Timestamp>> {
        Ok(self
            .conn
            .prepare_cached(&last_started_sql())?
            .query_row([Text(id)], |row| row.get("at").map(Timestamp))
            .optional()?)
    }

    /// The last `options` event's list, which says what the agent offers and what the person chose.
    pub fn last_options(&self, id: &ThreadId) -> Result<Option<Vec<ThreadOption>>> {
        let kind: Option<Json<EventKind>> = self
            .conn
            .prepare_cached(&last_options_sql())?
            .query_row([Text(id)], |row| row.get("kind"))
            .optional()?;
        Ok(options(kind))
    }

    /// The newest `options` event among the threads this provider runs: what the person last chose
    /// with that agent, for a session that has not offered anything yet.
    pub fn latest_options(&self, provider: &str) -> Result<Option<Vec<ThreadOption>>> {
        let kind: Option<Json<EventKind>> = self
            .conn
            .prepare_cached(&latest_options_sql())?
            .query_row([provider], |row| row.get("kind"))
            .optional()?;
        Ok(options(kind))
    }

    /// The bytes the event log holds for the threads it names.
    pub fn archived_history_bytes_in(&self, ids: &BTreeSet<ThreadId>) -> Result<u64> {
        let mut total: u64 = 0;
        let ordered: Vec<&ThreadId> = ids.iter().collect();
        for chunk in ordered.chunks(500) {
            if chunk.is_empty() {
                continue;
            }
            let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            let sql = format!(
                "SELECT COALESCE(SUM(LENGTH(CAST(kind AS BLOB))), 0) AS bytes FROM events WHERE thread_id IN ({placeholders})"
            );
            let mut statement = self.conn.prepare(&sql)?;
            total += statement.query_row(
                rusqlite::params_from_iter(chunk.iter().map(|id| id.0.as_str())),
                |row| row.get::<_, u64>("bytes"),
            )?;
        }
        Ok(total)
    }

    pub fn thread_project_id(&self, thread_id: &ThreadId) -> Result<Option<ProjectId>> {
        Ok(self
            .conn
            .prepare_cached("SELECT project_id FROM threads WHERE id = ?1")?
            .query_row([Text(thread_id)], |row| {
                Ok(row.get::<_, Text<_>>("project_id")?.0)
            })
            .optional()?)
    }

    /// Appends in order after the thread's last event, numbering from 1.
    pub fn append_events(
        &mut self,
        thread_id: &ThreadId,
        at: Timestamp,
        kinds: impl IntoIterator<Item = EventKind>,
    ) -> Result<Vec<Event>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let events = append_events(&tx, thread_id, at, kinds)?;
        tx.commit()?;
        Ok(events)
    }

    /// The log between two seqs, of one event type when `kind` names it, limited and ordered.
    pub fn events(
        &self,
        thread_id: &ThreadId,
        seq: SeqRange,
        limit: Option<u32>,
        order: Order,
        kind: Option<&str>,
    ) -> Result<Vec<Event>> {
        let sql = events_sql(kind, order);
        let mut statement = self.conn.prepare_cached(&sql)?;
        let limit = limit.map_or(-1, i64::from);
        let events = match kind {
            Some(kind) => statement
                .query_map(
                    params![
                        Text(thread_id),
                        seq.after.unwrap_or(0),
                        seq.before,
                        kind,
                        limit
                    ],
                    event_row,
                )?
                .filter_map(Result::transpose)
                .collect::<std::result::Result<Vec<_>, _>>()?,
            None => statement
                .query_map(
                    params![Text(thread_id), seq.after.unwrap_or(0), seq.before, limit],
                    event_row,
                )?
                .filter_map(Result::transpose)
                .collect::<std::result::Result<Vec<_>, _>>()?,
        };
        Ok(events)
    }

    /// The turn no `turn.ended` follows, with the calls it left open; `None` when it ended.
    /// A quit writes neither the turn's end nor the end of its calls, so the next open closes
    /// them.
    pub fn open_turn(&self, thread_id: &ThreadId) -> Result<Option<OpenTurn>> {
        let newest = |kind: Option<&str>| -> Result<Option<Event>> {
            Ok(self
                .events(thread_id, SeqRange::ALL, Some(1), Order::Desc, kind)?
                .into_iter()
                .next())
        };
        let Some(last) = newest(None)? else {
            return Ok(None);
        };
        let Some(start) = newest(Some("turn.started"))? else {
            return Ok(None);
        };
        if newest(Some("turn.ended"))?.is_some_and(|end| end.seq > start.seq) {
            return Ok(None);
        }
        let mut statuses = std::collections::BTreeMap::new();
        for event in self.events(
            thread_id,
            SeqRange::after(start.seq),
            None,
            Order::Asc,
            Some("tool"),
        )? {
            if let EventKind::Tool(call) = event.kind
                && let Some(status) = call.status
            {
                statuses.insert(call.id, status);
            }
        }
        let calls = statuses
            .into_iter()
            .filter(|(id, status)| {
                !id.is_empty() && matches!(status, ToolStatus::Pending | ToolStatus::InProgress)
            })
            .map(|(id, _)| id)
            .collect();
        Ok(Some(OpenTurn {
            last_at: last.at,
            calls,
        }))
    }

    /// Newest ending events of the current run, four at most, newest first.
    /// An ending older than the latest start belongs to the previous run.
    pub fn endings(&self) -> Result<Vec<(ThreadId, Vec<EventKind>)>> {
        let mut statement = self.conn.prepare_cached(&endings_sql())?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Text<_>>("thread_id")?.0,
                row.get::<_, Json<EventKind>>("kind")?.0,
            ))
        })?;
        let mut grouped: Vec<(ThreadId, Vec<EventKind>)> = Vec::new();
        for row in rows {
            let (id, kind) = row?;
            if let Some((last, kinds)) = grouped.last_mut()
                && *last == id
            {
                kinds.push(kind);
            } else {
                grouped.push((id, vec![kind]));
            }
        }
        Ok(grouped)
    }
}

pub(super) fn copy_conversation(
    tx: &Transaction<'_>,
    to: &ThreadId,
    from: &ThreadId,
    before: Option<u64>,
) -> Result<u64> {
    let copied = tx.execute(
        &format!(
            "INSERT INTO events (thread_id, seq, at, kind)
             SELECT ?1, (SELECT COALESCE(MAX(seq), 0) FROM events WHERE thread_id = ?1)
                 + ROW_NUMBER() OVER (ORDER BY seq), at, kind
             FROM events
             WHERE thread_id = ?2 AND (?3 IS NULL OR seq < ?3)
               AND json_extract(kind, '$.type') IN ('message', 'thought', 'tool',
                 'tool.started', 'tool.ended', 'plan', 'notice', 'answered',
                 'turn.started', 'turn.ended')
               AND {}",
            super::not_rewound("events")
        ),
        params![Text(to), Text(from), before],
    )?;
    Ok(copied as u64)
}

pub(super) fn append_deleted(
    tx: &Transaction,
    ids: &[ThreadId],
    at: Timestamp,
) -> Result<Vec<(Event, ProjectId)>> {
    let mut events = Vec::new();
    for id in ids {
        let project_id: ProjectId = tx.query_row(
            "SELECT project_id FROM threads WHERE id = ?1",
            [Text(id)],
            |row| Ok(row.get::<_, Text<_>>("project_id")?.0),
        )?;
        events.extend(
            append_events(tx, id, at, [EventKind::Deleted])?
                .into_iter()
                .map(|event| (event, project_id.clone())),
        );
    }
    Ok(events)
}

pub(super) fn append_events(
    conn: &Connection,
    thread_id: &ThreadId,
    at: Timestamp,
    kinds: impl IntoIterator<Item = EventKind>,
) -> Result<Vec<Event>> {
    let last: u64 = conn
        .prepare_cached("SELECT COALESCE(MAX(seq), 0) AS seq FROM events WHERE thread_id = ?1")?
        .query_row([Text(thread_id)], |row| row.get("seq"))?;
    let mut insert = conn
        .prepare_cached("INSERT INTO events (thread_id, seq, at, kind) VALUES (?1, ?2, ?3, ?4)")?;
    let events = (last + 1..)
        .zip(kinds)
        .map(|(seq, kind)| {
            insert.execute(params![Text(thread_id), seq, at.0, Json(&kind)])?;
            Ok(Event {
                thread_id: thread_id.clone(),
                seq,
                at,
                kind,
            })
        })
        .collect::<Result<_>>()?;
    drop(insert);
    // A thread's own clock is its log's, so a watcher reading `updatedAt` can see a log that
    // went quiet without a status change.
    conn.prepare_cached("UPDATE threads SET updated_at = MAX(updated_at, ?2) WHERE id = ?1")?
        .execute(params![Text(thread_id), at.0])?;
    Ok(events)
}

fn event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Event>> {
    let raw: String = row.get("kind")?;
    let kind = match serde_json::from_str::<EventKind>(&raw) {
        Ok(kind) => kind,
        Err(error) if error.is_data() => return Ok(None),
        Err(error) => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            ));
        }
    };
    Ok(Some(Event {
        thread_id: row.get::<_, Text<_>>("thread_id")?.0,
        seq: row.get("seq")?,
        at: Timestamp(row.get("at")?),
        kind,
    }))
}
