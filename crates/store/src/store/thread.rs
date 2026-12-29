use std::collections::{BTreeSet, HashMap};

use kg_domain::{
    Conversation, Cursor, EnvironmentId, EnvironmentStatus, Event, EventKind, ForkSource, Forks,
    Metadata, PluginId, ProjectId, SectionId, Thread, ThreadId, ThreadMark, ThreadNotify,
    ThreadStatus, Timestamp,
};
use rusqlite::{Connection, OptionalExtension as _, Row, named_params, params};
use serde_json::Value;

use super::event::append_events;
use super::{found, not_found};
use crate::column::{Json, Text};
use crate::{Error, Result};

const THREAD_COLUMNS: &str = "id, project_id, environment_id, title, provider, link, status, \
    visibility, parent_thread_id, lifecycle_owner_thread_id, section_id, pinned, last_read_at, \
    latest_attention_at, archived_at, created_at, updated_at, title_locked, done, quiet, notify";

// A parent thread is archived with the threads nested under it, which the sidebar draws, and
// with its lifecycle dependents. Delete keeps its narrower OWNED_THREADS.
const ARCHIVED_THREADS: &str = "WITH RECURSIVE archived(id) AS ( \
    SELECT id FROM threads WHERE id = ?1 \
    UNION SELECT threads.id FROM threads JOIN archived \
      ON threads.lifecycle_owner_thread_id = archived.id \
      OR threads.parent_thread_id = archived.id)";

#[derive(Debug)]
pub struct Seed {
    pub from: ThreadId,
    pub before: Option<u64>,
    pub fork: ForkSource,
}

impl super::Store {
    pub fn put_thread(&self, thread: &Thread) -> Result<()> {
        put_thread(&self.conn, thread)
    }

    /// Recovers one thread in one commit: its record, its own events, the questions it held, and each
    /// parent notice. If any write fails, none is kept, so the next start retries the whole thread.
    pub fn recover_thread(
        &mut self,
        thread: &Thread,
        at: Timestamp,
        own: impl IntoIterator<Item = EventKind>,
        notices: impl IntoIterator<Item = (ThreadId, EventKind)>,
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        put_thread(&tx, thread)?;
        tx.execute(
            "DELETE FROM pending_interactions WHERE thread_id = ?1",
            [Text(&thread.id)],
        )?;
        append_events(&tx, &thread.id, at, own)?;
        for (parent, kind) in notices {
            append_events(&tx, &parent, at, [kind])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Attaches a new thread to a ready environment with its metadata and first events in one commit.
    pub fn create_thread(
        &mut self,
        thread: &Thread,
        metadata: Option<&Metadata>,
        kinds: impl IntoIterator<Item = EventKind>,
        seed: Option<&Seed>,
    ) -> Result<Vec<Event>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let environment = thread.environment_id.as_ref().ok_or_else(|| {
            Error::Conflict("environment must be ready and belong to this project".into())
        })?;
        let folder: std::path::PathBuf = match seed {
            Some(seed) => tx
                .query_row(
                    "SELECT e.path FROM environments e \
                     WHERE e.id = ?1 AND e.status = ?3 \
                     AND (e.project_id = ?2 OR EXISTS (SELECT 1 FROM threads s WHERE s.id = ?4 AND s.environment_id = e.id))",
                    params![
                        Text(environment),
                        Text(&thread.project_id),
                        Text(EnvironmentStatus::Ready),
                        Text(&seed.from)
                    ],
                    |row| Ok(row.get::<_, Text<_>>("path")?.0),
                )
                .optional()?,
            None => tx
                .query_row(
                    "SELECT path FROM environments WHERE id = ?1 AND project_id = ?2 AND status = ?3",
                    params![
                        Text(environment),
                        Text(&thread.project_id),
                        Text(EnvironmentStatus::Ready)
                    ],
                    |row| Ok(row.get::<_, Text<_>>("path")?.0),
                )
                .optional()?,
        }
        .ok_or_else(|| {
            Error::Conflict("environment must be ready and belong to this project".into())
        })?;
        if super::environment::removal_pending(&tx, &folder)? {
            return Err(Error::Conflict("that folder is being removed".into()));
        }
        tx.execute(
            "UPDATE environments SET retire_at = NULL WHERE id = ?1",
            [Text(environment)],
        )?;
        put_thread(&tx, thread)?;
        if let Some(metadata) = metadata {
            set_thread_metadata(&tx, &thread.id, &metadata.plugin_id, &metadata.value)?;
        }
        let mut events = Vec::new();
        if let Some(seed) = seed {
            events.extend(append_events(
                &tx,
                &thread.id,
                thread.created_at,
                [EventKind::Created],
            )?);
            super::event::copy_conversation(&tx, &thread.id, &seed.from, seed.before)?;
            events.extend(append_events(&tx, &thread.id, thread.created_at, kinds)?);
            tx.execute(
                "UPDATE threads SET fork_from = ?2 WHERE id = ?1",
                params![Text(&thread.id), Json(&seed.fork)],
            )?;
        } else {
            events.extend(append_events(&tx, &thread.id, thread.created_at, kinds)?);
        }
        tx.commit()?;
        Ok(events)
    }

    pub fn thread(&self, id: &ThreadId) -> Result<Option<Thread>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {THREAD_COLUMNS} FROM threads WHERE id = ?1"
            ))?
            .query_row([Text(id)], thread_row)
            .optional()?)
    }

    /// Every thread, visible or hidden, archived or live, newest first by `created_at`.
    pub fn all_threads(&self) -> Result<Vec<Thread>> {
        self.threads(None, None, None, None)
    }

    pub fn threads(
        &self,
        project_id: Option<&kg_domain::ProjectId>,
        archived: Option<bool>,
        limit: Option<u32>,
        before: Option<Timestamp>,
    ) -> Result<Vec<Thread>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {THREAD_COLUMNS} FROM threads
             WHERE (?1 IS NULL OR project_id = ?1)
               AND (?2 IS NULL OR (archived_at IS NOT NULL) = ?2)
               AND (?3 IS NULL OR created_at < ?3)
             ORDER BY created_at DESC, id DESC
             LIMIT ?4"
        ))?;
        let threads = statement
            .query_map(
                params![
                    Text(project_id),
                    archived,
                    before.map(|at| at.0),
                    limit.map_or(-1, i64::from),
                ],
                thread_row,
            )?
            .collect::<Result<_, _>>()?;
        Ok(threads)
    }

    pub fn set_thread_status(
        &self,
        id: &ThreadId,
        status: ThreadStatus,
        at: Timestamp,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET status = ?2, updated_at = ?3,
                latest_attention_at = CASE
                    WHEN ?2 = ?4 AND status IN (?5, ?6) THEN ?3
                    ELSE latest_attention_at END
             WHERE id = ?1",
            params![
                Text(id),
                Text(status),
                at.0,
                Text(ThreadStatus::Error),
                Text(ThreadStatus::Active),
                Text(ThreadStatus::Starting)
            ],
        )?;
        found(changed, "thread", id)
    }

    pub fn conversation(&self, id: &ThreadId) -> Result<Option<Conversation>> {
        let conversation: Option<Text<Option<Conversation>>> = self
            .conn
            .query_row(
                "SELECT conversation FROM threads WHERE id = ?1",
                [Text(id)],
                |row| row.get("conversation"),
            )
            .optional()?;
        conversation
            .map(|Text(conversation)| conversation)
            .ok_or_else(|| not_found("thread", id))
    }

    pub fn set_conversation(&self, id: &ThreadId, conversation: &Conversation) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET conversation = ?2 WHERE id = ?1",
            params![Text(id), Text(conversation)],
        )?;
        found(changed, "thread", id)
    }

    pub fn conversation_ids(&self) -> Result<Vec<Conversation>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT conversation FROM threads WHERE conversation IS NOT NULL")?;
        let ids = statement
            .query_map([], |row| Ok(row.get::<_, Text<_>>("conversation")?.0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Sets the conversation when this start is still current, the row is still running, and the
    /// column is still `expect`. An id another thread holds is left where it is.
    pub fn claim_conversation(
        &mut self,
        id: &ThreadId,
        conversation: &Conversation,
        expect: Option<Conversation>,
        since: Timestamp,
    ) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            &format!(
                "UPDATE threads SET conversation = ?1, fork_from = NULL
             WHERE id = ?2
               AND status IN (?5, ?6)
               AND ((?3 IS NULL AND conversation IS NULL) OR conversation = ?3)
               AND NOT EXISTS (
                 SELECT 1 FROM threads AS other
                 WHERE other.conversation = ?1 AND other.id != ?2
               )
               AND (SELECT at FROM events WHERE thread_id = ?2 AND seq = {}) = ?4",
                super::latest_start("?2")
            ),
            params![
                Text(conversation),
                Text(id),
                Text(expect),
                since.0,
                Text(ThreadStatus::Active),
                Text(ThreadStatus::Starting)
            ],
        )?;
        if changed == 1 {
            tx.execute(
                "DELETE FROM fork_points WHERE thread_id = ?1 AND conversation != ?2",
                params![Text(id), Text(conversation)],
            )?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    pub fn fork_from(&self, id: &ThreadId) -> Result<Option<ForkSource>> {
        let source: Option<Option<Json<ForkSource>>> = self
            .conn
            .query_row(
                "SELECT fork_from FROM threads WHERE id = ?1",
                [Text(id)],
                |row| row.get("fork_from"),
            )
            .optional()?;
        match source {
            None => Err(not_found("thread", id)),
            Some(source) => Ok(source.map(|Json(source)| source)),
        }
    }

    pub fn set_forks(&self, id: &ThreadId, forks: bool) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET forks = ?2 WHERE id = ?1",
            params![Text(id), forks],
        )?;
        found(changed, "thread", id)
    }

    pub fn put_fork_point(
        &self,
        id: &ThreadId,
        seq: u64,
        conversation: &Conversation,
        cursor: &Cursor,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO fork_points (thread_id, seq, conversation, cursor) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(thread_id, seq) DO UPDATE SET conversation = excluded.conversation,
               cursor = excluded.cursor",
            params![Text(id), seq, Text(conversation), Text(cursor)],
        )?;
        Ok(())
    }

    pub fn drop_fork_point(&self, id: &ThreadId, seq: u64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM fork_points WHERE thread_id = ?1 AND seq = ?2",
            params![Text(id), seq],
        )?;
        Ok(())
    }

    pub fn replace_fork_points(
        &mut self,
        id: &ThreadId,
        conversation: &Conversation,
        points: &[(u64, Cursor)],
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM fork_points WHERE thread_id = ?1", [Text(id)])?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO fork_points (thread_id, seq, conversation, cursor)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (seq, cursor) in points {
            insert.execute(params![Text(id), seq, Text(conversation), Text(cursor)])?;
        }
        drop(insert);
        tx.commit()?;
        Ok(())
    }

    pub fn fork_cursor(&self, id: &ThreadId, seq: u64) -> Result<Option<Cursor>> {
        Ok(self
            .conn
            .query_row(
                "SELECT fork_points.cursor FROM fork_points JOIN threads
                   ON threads.id = fork_points.thread_id
                 WHERE fork_points.thread_id = ?1 AND fork_points.seq = ?2
                   AND fork_points.conversation = threads.conversation
                   AND threads.forks != 0",
                params![Text(id), seq],
                |row| row.get::<_, Text<Cursor>>("cursor"),
            )
            .optional()?
            .map(|Text(cursor)| cursor))
    }

    pub fn forks_all(&self) -> Result<HashMap<ThreadId, Forks>> {
        let mut forks: HashMap<ThreadId, Forks> = HashMap::new();
        let mut statement = self.conn.prepare_cached(
            "SELECT threads.id, threads.forks, fork_points.seq FROM threads
             LEFT JOIN fork_points ON fork_points.thread_id = threads.id
               AND fork_points.conversation = threads.conversation
             ORDER BY threads.id, fork_points.seq",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Text<ThreadId>>("id")?.0,
                row.get::<_, bool>("forks")?,
                row.get::<_, Option<u64>>("seq")?,
            ))
        })?;
        for row in rows {
            let (id, advertised, seq) = row?;
            let entry = forks.entry(id).or_insert_with(|| {
                if advertised {
                    Forks::Session {
                        before: BTreeSet::new(),
                    }
                } else {
                    Forks::None
                }
            });
            if advertised
                && let Forks::Session { before } = entry
                && let Some(seq) = seq
            {
                before.insert(seq);
            }
        }
        Ok(forks)
    }

    pub fn set_notify(&self, id: &ThreadId, level: ThreadNotify) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET notify = ?2 WHERE id = ?1",
            params![Text(id), Text(level)],
        )?;
        found(changed, "thread", id)
    }

    pub fn set_pinned(&self, id: &ThreadId, pinned: bool) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET pinned = ?2 WHERE id = ?1",
            params![Text(id), pinned],
        )?;
        found(changed, "thread", id)
    }

    pub fn resting_threads(&self) -> Result<Vec<ThreadId>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT id FROM threads WHERE resting != 0 ORDER BY id")?;
        let ids = statement
            .query_map([], |row| Ok(row.get::<_, Text<_>>("id")?.0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn set_thread_resting(&self, id: &ThreadId, resting: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE threads SET resting = ?2 WHERE id = ?1",
            params![Text(id), resting],
        )?;
        Ok(())
    }

    pub fn set_resting_threads(&self, ids: &[ThreadId]) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute("UPDATE threads SET resting = 0 WHERE resting != 0", [])?;
        for id in ids {
            tx.execute("UPDATE threads SET resting = 1 WHERE id = ?1", [Text(id)])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_title(&self, id: &ThreadId, title: &str) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET title = ?2, title_locked = 1 WHERE id = ?1",
            params![Text(id), title],
        )?;
        found(changed, "thread", id)
    }

    pub fn set_thread_project(
        &self,
        id: &ThreadId,
        project_id: &ProjectId,
        at: Timestamp,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET project_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![Text(id), Text(project_id), at.0],
        )?;
        found(changed, "thread", id)
    }

    pub fn set_thread_parent(
        &self,
        id: &ThreadId,
        parent: Option<&ThreadId>,
        section: Option<&SectionId>,
    ) -> Result<Thread> {
        let changed = self.conn.execute(
            "UPDATE threads SET parent_thread_id = ?2, section_id = COALESCE(?3, section_id) WHERE id = ?1",
            params![Text(id), Text(parent), section.map(Text)],
        )?;
        found(changed, "thread", id)?;
        self.thread(id)?.ok_or_else(|| not_found("thread", id))
    }

    pub fn set_thread_project_and_environment(
        &self,
        id: &ThreadId,
        project_id: &ProjectId,
        environment_id: &EnvironmentId,
        at: Timestamp,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET project_id = ?2, environment_id = ?3, conversation = NULL, \
                updated_at = ?4 WHERE id = ?1",
            params![Text(id), Text(project_id), Text(environment_id), at.0],
        )?;
        found(changed, "thread", id)
    }

    pub fn set_title_once(&self, id: &ThreadId, title: &str) -> Result<bool> {
        let locked = self
            .conn
            .query_row(
                "SELECT title_locked FROM threads WHERE id = ?1",
                [Text(id)],
                |row| row.get("title_locked"),
            )
            .optional()?;
        let Some(locked) = locked else {
            return Err(not_found("thread", id));
        };
        if locked {
            return Ok(false);
        }
        self.set_title(id, title)?;
        Ok(true)
    }

    pub fn mark_read(&self, id: &ThreadId, at: Timestamp) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET last_read_at = ?2, done = 0 WHERE id = ?1",
            params![Text(id), at.0],
        )?;
        found(changed, "thread", id)
    }

    pub fn set_attention(&self, id: &ThreadId, at: Timestamp) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET latest_attention_at = ?2 WHERE id = ?1",
            params![Text(id), at.0],
        )?;
        found(changed, "thread", id)
    }

    pub fn mark_done(&self, id: &ThreadId) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE threads SET done = 1 WHERE id = ?1",
            params![Text(id)],
        )?;
        found(changed, "thread", id)
    }

    /// Archives the thread, its lifecycle dependents and the threads nested under it; returns an
    /// `Archived` event per thread it archived.
    pub fn archive_thread(&mut self, id: &ThreadId, at: Timestamp) -> Result<Vec<Event>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count: i64 = tx.query_row(
            &format!("{ARCHIVED_THREADS} SELECT COUNT(*) AS count FROM archived"),
            [Text(id)],
            |row| row.get("count"),
        )?;
        if count == 0 {
            return Err(not_found("thread", id));
        }
        let mut statement = tx.prepare(&format!(
            "{ARCHIVED_THREADS} UPDATE threads SET archived_at = ?2
             WHERE id IN archived AND archived_at IS NULL RETURNING id"
        ))?;
        let archived: Vec<ThreadId> = statement
            .query_map(params![Text(id), at.0], |row| {
                Ok(row.get::<_, Text<_>>("id")?.0)
            })?
            .collect::<Result<_, _>>()?;
        drop(statement);
        let mut events = Vec::new();
        for id in &archived {
            events.extend(append_events(&tx, id, at, [EventKind::Archived])?);
        }
        tx.commit()?;
        Ok(events)
    }

    pub fn unarchive_thread(&mut self, id: &ThreadId, at: Timestamp) -> Result<Vec<Event>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE threads SET archived_at = NULL WHERE id = ?1 AND archived_at IS NOT NULL",
            [Text(id)],
        )?;
        if changed == 0 {
            found(
                tx.query_row(
                    "SELECT COUNT(*) AS count FROM threads WHERE id = ?1",
                    [Text(id)],
                    |row| row.get("count"),
                )?,
                "thread",
                id,
            )?;
            return Ok(Vec::new());
        }
        tx.execute("UPDATE environments SET retire_at = NULL WHERE id = (SELECT environment_id FROM threads WHERE id = ?1)", [Text(id)])?;
        let events = append_events(&tx, id, at, [EventKind::Unarchived])?;
        tx.commit()?;
        Ok(events)
    }

    pub fn thread_metadata(&self, id: &ThreadId, plugin_id: &PluginId) -> Result<Option<Value>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM thread_metadata WHERE thread_id = ?1 AND plugin_id = ?2",
                params![Text(id), Text(plugin_id)],
                |row| Ok(row.get::<_, Json<_>>("value")?.0),
            )
            .optional()?)
    }

    pub fn set_thread_metadata(
        &self,
        id: &ThreadId,
        plugin_id: &PluginId,
        value: &Value,
    ) -> Result<()> {
        set_thread_metadata(&self.conn, id, plugin_id, value)
    }
}

fn set_thread_metadata(
    conn: &Connection,
    id: &ThreadId,
    plugin_id: &PluginId,
    value: &Value,
) -> Result<()> {
    conn.execute(
        "INSERT INTO thread_metadata (thread_id, plugin_id, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(thread_id, plugin_id) DO UPDATE SET value = excluded.value",
        params![Text(id), Text(plugin_id), Json(value)],
    )?;
    Ok(())
}

fn thread_row(row: &Row) -> rusqlite::Result<Thread> {
    Ok(Thread {
        id: row.get::<_, Text<_>>("id")?.0,
        project_id: row.get::<_, Text<_>>("project_id")?.0,
        environment_id: row.get::<_, Text<_>>("environment_id")?.0,
        title: row.get("title")?,
        provider: row.get("provider")?,
        link: row.get::<_, Text<_>>("link")?.0,
        status: row.get::<_, Text<_>>("status")?.0,
        visibility: row.get::<_, Text<_>>("visibility")?.0,
        parent_thread_id: row.get::<_, Text<_>>("parent_thread_id")?.0,
        lifecycle_owner_thread_id: row.get::<_, Text<_>>("lifecycle_owner_thread_id")?.0,
        section_id: row.get::<_, Text<_>>("section_id")?.0,
        pinned: row.get("pinned")?,
        last_read_at: row.get::<_, Option<i64>>("last_read_at")?.map(Timestamp),
        latest_attention_at: Timestamp(row.get("latest_attention_at")?),
        mark: if row.get("done")? {
            ThreadMark::Done
        } else {
            ThreadMark::None
        },
        archived_at: row.get::<_, Option<i64>>("archived_at")?.map(Timestamp),
        created_at: Timestamp(row.get("created_at")?),
        updated_at: Timestamp(row.get("updated_at")?),
        title_locked: row.get("title_locked")?,
        quiet: row.get("quiet")?,
        notify: row.get::<_, Text<_>>("notify")?.0,
    })
}

fn put_thread(conn: &Connection, thread: &Thread) -> Result<()> {
    let mut statement = conn.prepare_cached(
        "INSERT INTO threads (id, project_id, environment_id, title, provider, link, status,
             visibility, parent_thread_id, lifecycle_owner_thread_id, section_id, pinned,
             last_read_at, latest_attention_at, archived_at, created_at, updated_at, title_locked,
             done, quiet, notify)
         VALUES (:id, :project_id, :environment_id, :title, :provider, :link, :status,
             :visibility, :parent_thread_id, :lifecycle_owner_thread_id, :section_id, :pinned,
             :last_read_at, :latest_attention_at, :archived_at, :created_at, :updated_at,
             :title_locked, :done, :quiet, :notify)
         ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id,
             environment_id = excluded.environment_id, title = excluded.title,
             provider = excluded.provider, link = excluded.link, status = excluded.status,
             visibility = excluded.visibility, parent_thread_id = excluded.parent_thread_id,
             lifecycle_owner_thread_id = excluded.lifecycle_owner_thread_id,
             section_id = excluded.section_id, pinned = excluded.pinned,
             last_read_at = excluded.last_read_at,
             latest_attention_at = excluded.latest_attention_at,
             archived_at = excluded.archived_at, created_at = excluded.created_at,
             updated_at = excluded.updated_at, title_locked = excluded.title_locked,
             done = excluded.done, quiet = excluded.quiet, notify = excluded.notify",
    )?;
    statement.execute(named_params! {
        ":id": Text(&thread.id),
        ":project_id": Text(&thread.project_id),
        ":environment_id": Text(&thread.environment_id),
        ":title": thread.title,
        ":provider": thread.provider,
        ":link": Text(thread.link),
        ":status": Text(thread.status),
        ":visibility": Text(thread.visibility),
        ":parent_thread_id": Text(&thread.parent_thread_id),
        ":lifecycle_owner_thread_id": Text(&thread.lifecycle_owner_thread_id),
        ":section_id": Text(&thread.section_id),
        ":pinned": thread.pinned,
        ":last_read_at": thread.last_read_at.map(|at| at.0),
        ":latest_attention_at": thread.latest_attention_at.0,
        ":archived_at": thread.archived_at.map(|at| at.0),
        ":created_at": thread.created_at.0,
        ":updated_at": thread.updated_at.0,
        ":title_locked": thread.title_locked,
        ":done": thread.mark == ThreadMark::Done,
        ":quiet": thread.quiet,
        ":notify": Text(thread.notify),
    })?;
    Ok(())
}
