use kg_domain::{Event, EventKind, Order, ProjectId, ThreadId, ThreadOption, Timestamp};
use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use crate::Result;
use crate::column::{Json, Text};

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
                "SELECT kind FROM current_events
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

    pub fn events_after(
        &self,
        thread_id: &ThreadId,
        after_seq: Option<u64>,
        limit: Option<u32>,
        order: Order,
    ) -> Result<Vec<Event>> {
        let direction = match order {
            Order::Asc => "ASC",
            Order::Desc => "DESC",
        };
        // The current log is the table less what a rewind took back. The `current_events` view
        // asks that question per row and finds no index for it, so one read of a busy log scans
        // every later event for every event; the rewinds are read once here instead.
        let rewinds = rewinds(&self.conn, thread_id)?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT thread_id, seq, at, kind FROM events
             WHERE thread_id = ?1 AND seq > ?2 ORDER BY seq {direction}"
        ))?;
        let events = statement
            .query_map(params![Text(thread_id), after_seq.unwrap_or(0)], event_row)?
            .filter(|row| match row {
                Ok(event) => !rewinds.iter().any(|rewind| rewind.holds(event.seq)),
                Err(_) => true,
            })
            .take(limit.map_or(usize::MAX, |limit| limit as usize))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(events)
    }

    /// Newest ending events of the current run, four at most, newest first.
    /// An ending older than the latest start belongs to the previous run.
    pub fn endings(&self) -> Result<Vec<(ThreadId, Vec<EventKind>)>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT thread_id, kind FROM ( \
                SELECT e.thread_id, e.kind, \
                    ROW_NUMBER() OVER (PARTITION BY e.thread_id ORDER BY e.seq DESC) AS n \
                FROM events e \
                WHERE json_extract(e.kind, '$.type') IN ('stopped', 'exited', 'failed') \
                    AND e.seq > COALESCE({}, 0) \
             ) WHERE n <= 4 ORDER BY thread_id, n",
            super::latest_start("e.thread_id")
        ))?;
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
    let last: u64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM events WHERE thread_id = ?1",
        [Text(thread_id)],
        |row| row.get(0),
    )?;
    let mut insert =
        conn.prepare("INSERT INTO events (thread_id, seq, at, kind) VALUES (?1, ?2, ?3, ?4)")?;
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
    Ok(events)
}

fn event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        thread_id: row.get::<_, Text<_>>("thread_id")?.0,
        seq: row.get("seq")?,
        at: Timestamp(row.get("at")?),
        kind: row.get::<_, Json<_>>("kind")?.0,
    })
}

// The seqs a rewind took back: from its `beforeSeq` up to the rewind itself.
struct Rewind {
    since: u64,
    until: u64,
}

impl Rewind {
    fn holds(&self, seq: u64) -> bool {
        (self.since..self.until).contains(&seq)
    }
}

fn rewinds(conn: &Connection, thread_id: &ThreadId) -> Result<Vec<Rewind>> {
    let mut statement = conn.prepare(
        "SELECT seq, json_extract(kind, '$.data.beforeSeq') FROM events
         WHERE thread_id = ?1 AND json_extract(kind, '$.type') = 'rewound'",
    )?;
    let rows = statement.query_map([Text(thread_id)], |row| {
        Ok((row.get::<_, u64>(0)?, row.get::<_, Option<u64>>(1)?))
    })?;
    let mut rewinds = Vec::new();
    for row in rows {
        let (until, since) = row?;
        if let Some(since) = since {
            rewinds.push(Rewind { since, until });
        }
    }
    Ok(rewinds)
}
