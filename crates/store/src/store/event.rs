use kg_domain::{
    Event, EventKind, Order, ProjectId, ThreadId, ThreadOption, Timestamp, ToolStatus,
};
use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use crate::Result;
use crate::column::{Json, Text};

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
            .query_row(
                &format!(
                    "SELECT at FROM events WHERE thread_id = ?1 AND seq = {}",
                    super::latest_start("?1")
                ),
                [Text(id)],
                |row| row.get(0).map(Timestamp),
            )
            .optional()?)
    }

    /// The last `options` event's list, which says what the agent offers and what the person chose.
    pub fn last_options(&self, id: &ThreadId) -> Result<Option<Vec<ThreadOption>>> {
        let kind: Option<Json<EventKind>> = self
            .conn
            .query_row(
                "SELECT kind FROM events INDEXED BY events_options
                 WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'options'
                 ORDER BY seq DESC LIMIT 1",
                [Text(id)],
                |row| row.get("kind"),
            )
            .optional()?;
        match kind.map(|Json(kind)| kind) {
            Some(EventKind::Options { options }) => Ok(Some(options)),
            _ => Ok(None),
        }
    }

    /// The newest `options` event among the threads this provider runs: what the person last chose
    /// with that agent, for a session that has not offered anything yet.
    pub fn latest_options(&self, provider: &str) -> Result<Option<Vec<ThreadOption>>> {
        let kind: Option<Json<EventKind>> = self
            .conn
            .query_row(
                "SELECT kind FROM events INDEXED BY events_options
                 WHERE json_extract(kind, '$.type') = 'options'
                   AND thread_id IN (SELECT id FROM threads WHERE provider = ?1)
                 ORDER BY at DESC, seq DESC LIMIT 1",
                [provider],
                |row| row.get("kind"),
            )
            .optional()?;
        match kind.map(|Json(kind)| kind) {
            Some(EventKind::Options { options }) => Ok(Some(options)),
            _ => Ok(None),
        }
    }

    /// The bytes the event log holds for the threads that are archived now.
    pub fn archived_history_bytes(&self) -> Result<u64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(CAST(kind AS BLOB))), 0) FROM events
             WHERE thread_id IN (SELECT id FROM threads WHERE archived_at IS NOT NULL)",
            [],
            |row| row.get(0),
        )?)
    }

    /// Appends in order after the thread's last event, numbering from 1.
    pub fn append_events(
        &mut self,
        thread_id: &ThreadId,
        at: Timestamp,
        kinds: impl IntoIterator<Item = EventKind>,
    ) -> Result<Vec<Event>> {
        let tx = self.conn.transaction()?;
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
        let direction = match order {
            Order::Asc => "ASC",
            Order::Desc => "DESC",
        };
        let events = self
            .conn
            .prepare(&format!(
                "SELECT thread_id, seq, at, kind FROM events
                 WHERE thread_id = ?1 AND seq > ?2
                   AND (?5 IS NULL OR seq < ?5)
                   AND (?4 IS NULL OR json_extract(kind, '$.type') = ?4)
                 ORDER BY seq {direction} LIMIT ?3"
            ))?
            .query_map(
                params![
                    Text(thread_id),
                    seq.after.unwrap_or(0),
                    limit.map_or(-1, i64::from),
                    kind,
                    seq.before
                ],
                event_row,
            )?
            .filter_map(Result::transpose)
            .collect::<std::result::Result<Vec<_>, _>>()?;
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
        // Every thread's latest start is gathered once. Asked per ending row, as a correlated
        // `MAX`, it walks that thread's log for every ending and no index answers it; the
        // `MATERIALIZED` CTE is what makes the planner reach `events_started`.
        let mut statement = self.conn.prepare(
            "WITH starts AS MATERIALIZED ( \
                 SELECT thread_id, MAX(seq) AS seq FROM events INDEXED BY events_started \
                 WHERE json_extract(kind, '$.type') = 'started' \
                 GROUP BY thread_id \
             ) \
             SELECT thread_id, kind FROM ( \
                 SELECT e.thread_id, e.kind, \
                     ROW_NUMBER() OVER (PARTITION BY e.thread_id ORDER BY e.seq DESC) AS n \
                 FROM events e INDEXED BY events_endings \
                 LEFT JOIN starts s ON s.thread_id = e.thread_id \
                 WHERE json_extract(e.kind, '$.type') IN ('stopped', 'exited', 'failed') \
                     AND e.seq > COALESCE(s.seq, 0) \
              ) WHERE n <= 4 ORDER BY thread_id, n",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Text<_>>(0)?.0,
                row.get::<_, Json<EventKind>>(1)?.0,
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
            |row| Ok(row.get::<_, Text<_>>(0)?.0),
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
    let mut last: u64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM events WHERE thread_id = ?1",
        [Text(thread_id)],
        |row| row.get(0),
    )?;
    let mut events = Vec::new();
    for kind in kinds {
        match kind {
            EventKind::Thought { text, message_id } => {
                if let Some(event) =
                    append_thought(conn, thread_id, last, &text, message_id.as_ref())?
                {
                    events.push(event);
                } else {
                    last += 1;
                    let kind = EventKind::Thought { text, message_id };
                    conn.execute(
                        "INSERT INTO events (thread_id, seq, at, kind) VALUES (?1, ?2, ?3, ?4)",
                        params![Text(thread_id), last, at.0, Json(&kind)],
                    )?;
                    events.push(Event {
                        thread_id: thread_id.clone(),
                        seq: last,
                        at,
                        kind,
                    });
                }
            }
            kind => {
                last += 1;
                conn.execute(
                    "INSERT INTO events (thread_id, seq, at, kind) VALUES (?1, ?2, ?3, ?4)",
                    params![Text(thread_id), last, at.0, Json(&kind)],
                )?;
                events.push(Event {
                    thread_id: thread_id.clone(),
                    seq: last,
                    at,
                    kind,
                });
            }
        }
    }
    // A thread's own clock is its log's, so a watcher reading `updatedAt` can see a log that
    // went quiet without a status change.
    conn.execute(
        "UPDATE threads SET updated_at = MAX(updated_at, ?2) WHERE id = ?1",
        params![Text(thread_id), at.0],
    )?;
    Ok(events)
}

// A thought chunk joins the thread's last row when that row is a thought with the same message
// id, so consecutive chunks share one row while every chunk still reaches the transcript live.
fn append_thought(
    conn: &Connection,
    thread_id: &ThreadId,
    last: u64,
    text: &str,
    message_id: Option<&String>,
) -> Result<Option<Event>> {
    if last == 0 {
        return Ok(None);
    }
    let prior: Option<(u64, i64, Json<EventKind>)> = conn
        .query_row(
            "SELECT seq, at, kind FROM events WHERE thread_id = ?1 AND seq = ?2",
            params![Text(thread_id), last],
            |row| Ok((row.get(0)?, row.get(1)?, row.get("kind")?)),
        )
        .optional()?;
    let Some((
        seq,
        kept,
        Json(EventKind::Thought {
            text: before,
            message_id: same,
        }),
    )) = prior
    else {
        return Ok(None);
    };
    if same.as_ref() != message_id {
        return Ok(None);
    }
    let kind = EventKind::Thought {
        text: before + text,
        message_id: same,
    };
    conn.execute(
        "UPDATE events SET kind = ?1 WHERE thread_id = ?2 AND seq = ?3",
        params![Json(&kind), Text(thread_id), seq],
    )?;
    Ok(Some(Event {
        thread_id: thread_id.clone(),
        seq,
        at: Timestamp(kept),
        kind,
    }))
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
