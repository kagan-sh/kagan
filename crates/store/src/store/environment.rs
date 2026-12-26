use std::path::Path;

use kg_domain::{Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, ProjectId};
use rusqlite::{Connection, OptionalExtension as _, Row, named_params};

use crate::Result;
use crate::column::Text;

const ENVIRONMENT_COLUMNS: &str =
    "id, project_id, path, status, provider, branch, base_branch, retire_at, error";

impl super::Store {
    pub fn delete_environment(&self, id: &EnvironmentId) -> Result<()> {
        self.conn
            .execute("DELETE FROM environments WHERE id = ?1", [Text(id)])?;
        Ok(())
    }

    pub fn put_environment(&self, environment: &Environment) -> Result<()> {
        let mut statement = self.conn.prepare_cached(
            "INSERT INTO environments (id, project_id, path, status, provider, branch, base_branch, retire_at, error)
             VALUES (:id, :project_id, :path, :status, :provider, :branch, :base_branch, :retire_at, :error)
             ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, path = excluded.path,
                 status = excluded.status, provider = excluded.provider, branch = excluded.branch,
                 base_branch = excluded.base_branch, retire_at = excluded.retire_at,
                 error = excluded.error",
        )?;
        statement.execute(named_params! {
            ":id": Text(&environment.id),
            ":project_id": Text(&environment.project_id),
            ":path": Text(&environment.path),
            ":status": Text(environment.status),
            ":provider": Text(environment.provider),
            ":branch": environment.branch,
            ":base_branch": environment.base_branch,
            ":retire_at": environment.retire_at.map(|at| at.0),
            ":error": environment.error,
        })?;
        Ok(())
    }

    pub fn environment(&self, id: &EnvironmentId) -> Result<Option<Environment>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ENVIRONMENT_COLUMNS} FROM environments WHERE id = ?1"),
                [Text(id)],
                environment_row,
            )
            .optional()?)
    }

    pub fn all_environments(&self) -> Result<Vec<Environment>> {
        all_environments(&self.conn)
    }

    pub fn environments(&self, project_id: &ProjectId) -> Result<Vec<Environment>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {ENVIRONMENT_COLUMNS} FROM environments WHERE project_id = ?1 ORDER BY id"
        ))?;
        let environments = statement
            .query_map([Text(project_id)], environment_row)?
            .collect::<Result<_, _>>()?;
        Ok(environments)
    }

    /// Whether `path` lies in a folder that a delete is removing, so nothing new may attach to it.
    pub fn removal_pending(&self, path: &Path) -> Result<bool> {
        removal_pending(&self.conn, path)
    }
}

pub(super) fn removal_pending(conn: &Connection, path: &Path) -> Result<bool> {
    Ok(all_environments(conn)?.iter().any(|environment| {
        environment.status == EnvironmentStatus::Destroyed
            && environment.provider == EnvironmentProvider::Personal
            && path.starts_with(&environment.path)
    }))
}

pub(super) fn all_environments(conn: &Connection) -> Result<Vec<Environment>> {
    let mut statement =
        conn.prepare_cached(&format!("SELECT {ENVIRONMENT_COLUMNS} FROM environments"))?;
    let environments = statement
        .query_map([], environment_row)?
        .collect::<Result<_, _>>()?;
    Ok(environments)
}

fn environment_row(row: &Row) -> rusqlite::Result<Environment> {
    Ok(Environment {
        id: row.get::<_, Text<_>>("id")?.0,
        project_id: row.get::<_, Text<_>>("project_id")?.0,
        path: row.get::<_, Text<_>>("path")?.0,
        status: row.get::<_, Text<_>>("status")?.0,
        provider: row.get::<_, Text<_>>("provider")?.0,
        branch: row.get("branch")?,
        base_branch: row.get("base_branch")?,
        retire_at: row
            .get::<_, Option<i64>>("retire_at")?
            .map(kg_domain::Timestamp),
        error: row.get("error")?,
    })
}
