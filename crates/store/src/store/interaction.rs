use kg_domain::{PendingInteraction, PendingInteractionId, ThreadId, Timestamp};
use rusqlite::params;

use super::found;
use crate::Result;
use crate::column::{Json, Text};

impl super::Store {
    pub fn put_pending_interaction(&self, interaction: &PendingInteraction) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pending_interactions (id, thread_id, title, options, fields, detail, other, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET thread_id = excluded.thread_id,
                title = excluded.title, options = excluded.options,
                fields = excluded.fields, detail = excluded.detail,
                other = excluded.other,
                created_at = excluded.created_at",
            params![
                Text(&interaction.id),
                Text(&interaction.thread_id),
                interaction.title,
                Json(&interaction.options),
                interaction.fields.as_ref().map(Json),
                interaction.detail.as_ref().map(Json),
                interaction.other,
                interaction.created_at.0,
            ],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn pending_interactions(&self, thread_id: &ThreadId) -> Result<Vec<PendingInteraction>> {
        let mut statement = self.conn.prepare(
            "SELECT id, thread_id, title, options, fields, detail, other, created_at
             FROM pending_interactions
             WHERE thread_id = ?1 ORDER BY created_at, rowid",
        )?;
        let interactions = statement
            .query_map([Text(thread_id)], |row| {
                Ok(PendingInteraction {
                    id: row.get::<_, Text<_>>("id")?.0,
                    thread_id: row.get::<_, Text<_>>("thread_id")?.0,
                    title: row.get("title")?,
                    options: row.get::<_, Json<_>>("options")?.0,
                    fields: row
                        .get::<_, Option<Json<Vec<kg_domain::AskField>>>>("fields")?
                        .map(|json| json.0),
                    detail: row
                        .get::<_, Option<Json<kg_domain::ApprovalDetail>>>("detail")?
                        .map(|json| json.0),
                    other: row.get("other")?,
                    created_at: Timestamp(row.get("created_at")?),
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(interactions)
    }

    pub fn delete_pending_interaction(&self, id: &PendingInteractionId) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM pending_interactions WHERE id = ?1", [Text(id)])?;
        found(changed, "pending interaction", id)
    }
}
