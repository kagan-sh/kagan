use kg_domain::{Attachment, QueuedMessage, ThreadId};
use rusqlite::named_params;

use crate::Result;
use crate::column::{Json, Text};

impl super::Store {
    /// Every waiting message, oldest first in each thread, ordered by thread.
    pub fn queued_messages(&self) -> Result<Vec<(ThreadId, QueuedMessage)>> {
        let mut statement = self.conn.prepare(
            "SELECT thread_id, message, text, attachments FROM queued_messages
             ORDER BY thread_id, position",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Text<ThreadId>>("thread_id")?.0,
                QueuedMessage {
                    id: row.get("message")?,
                    text: row.get("text")?,
                    attachments: row.get::<_, Json<Vec<Attachment>>>("attachments")?.0,
                    origin: None,
                },
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Replaces the waiting messages of one thread with `rows`, in the order they send.
    pub fn save_queued(&mut self, thread_id: &ThreadId, rows: &[QueuedMessage]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM queued_messages WHERE thread_id = :thread_id",
            named_params! { ":thread_id": Text(thread_id) },
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO queued_messages (thread_id, message, text, position, attachments)
                 VALUES (:thread_id, :message, :text, :position, :attachments)",
            )?;
            for (position, row) in (0_i64..).zip(rows) {
                insert.execute(named_params! {
                    ":thread_id": Text(thread_id),
                    ":message": row.id,
                    ":text": &row.text,
                    ":position": position,
                    ":attachments": Json(&row.attachments),
                })?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
