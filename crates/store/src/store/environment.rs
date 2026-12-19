use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, ProjectId, ThreadId,
};
use rusqlite::{Connection, OptionalExtension as _, Row, named_params};

use super::thread::owned_threads;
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
        self.conn.execute(
            &super::upsert("environments", ENVIRONMENT_COLUMNS),
            named_params! {
                ":id": Text(&environment.id),
                ":project_id": Text(&environment.project_id),
                ":path": Text(&environment.path),
                ":status": Text(environment.status),
                ":provider": Text(environment.provider),
                ":branch": environment.branch,
                ":base_branch": environment.base_branch,
                ":retire_at": environment.retire_at.map(|at| at.0),
                ":error": environment.error,
            },
        )?;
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
        let mut statement = self.conn.prepare(&format!(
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

    /// The Personal folders that deleting `id` would remove: only `id` and its dependents use each,
    /// and no other thread, project or environment sits in or on it.
    pub fn personal_folders(&self, id: &ThreadId) -> Result<Vec<Environment>> {
        Ok(self
            .personal_folders_of(std::slice::from_ref(id))?
            .into_iter()
            .flat_map(|(_, folders)| folders)
            .collect())
    }

    /// The Personal folders that deleting `ids` together would remove, read from one pass over the
    /// folders and their threads, paired with each thread that takes one. A folder some thread
    /// outside the batch uses is left out, and one the whole batch removes is named under each of
    /// its threads.
    pub fn personal_folders_of(
        &self,
        ids: &[ThreadId],
    ) -> Result<Vec<(ThreadId, Vec<Environment>)>> {
        Folders::load(&self.conn)?.doomed(&self.conn, ids)
    }
}

pub(super) fn removal_pending(conn: &Connection, path: &Path) -> Result<bool> {
    Ok(all_environments(conn)?.iter().any(|environment| {
        environment.status == EnvironmentStatus::Destroyed
            && environment.provider == EnvironmentProvider::Personal
            && path.starts_with(&environment.path)
    }))
}

fn all_environments(conn: &Connection) -> Result<Vec<Environment>> {
    let mut statement = conn.prepare(&format!("SELECT {ENVIRONMENT_COLUMNS} FROM environments"))?;
    let environments = statement
        .query_map([], environment_row)?
        .collect::<Result<_, _>>()?;
    Ok(environments)
}

pub(super) fn personal_folders(conn: &Connection, ids: &[ThreadId]) -> Result<Vec<Environment>> {
    Ok(Folders::load(conn)?
        .doomed(conn, ids)?
        .into_iter()
        .flat_map(|(_, folders)| folders)
        .collect())
}

// The folders and the threads that use them, read once so a batch of deletes does not read them
// again for each thread.
struct Folders {
    environments: Vec<Environment>,
    users: BTreeMap<EnvironmentId, Vec<ThreadId>>,
    projects: Vec<std::path::PathBuf>,
}

impl Folders {
    fn load(conn: &Connection) -> Result<Self> {
        let environments = all_environments(conn)?;
        let mut statement = conn.prepare("SELECT id, environment_id FROM threads")?;
        let mut users: BTreeMap<EnvironmentId, Vec<ThreadId>> = BTreeMap::new();
        for row in statement.query_map([], |row| {
            Ok((
                row.get::<_, Text<_>>("id")?.0,
                row.get::<_, Option<Text<_>>>("environment_id")?
                    .map(|text| text.0),
            ))
        })? {
            let (thread, environment) = row?;
            if let Some(environment) = environment {
                users.entry(environment).or_default().push(thread);
            }
        }
        let mut statement = conn.prepare("SELECT path FROM projects")?;
        let projects = statement
            .query_map([], |row| Ok(row.get::<_, String>("path")?.into()))?
            .collect::<Result<_, _>>()?;
        Ok(Self {
            environments,
            users,
            projects,
        })
    }

    // One decision for the whole batch: a folder is doomed only when every thread that uses it is
    // one the batch deletes, so the question, its check and the deletes agree.
    fn doomed(
        &self,
        conn: &Connection,
        ids: &[ThreadId],
    ) -> Result<Vec<(ThreadId, Vec<Environment>)>> {
        let owned: Vec<(ThreadId, Vec<ThreadId>)> = ids
            .iter()
            .map(|id| Ok((id.clone(), owned_threads(conn, id)?)))
            .collect::<Result<_>>()?;
        let deleting: BTreeSet<ThreadId> = owned
            .iter()
            .flat_map(|(_, threads)| threads.iter().cloned())
            .collect();
        let doomed: Vec<&Environment> = self
            .environments
            .iter()
            .filter(|environment| {
                let users = self.users.get(&environment.id);
                environment.provider == EnvironmentProvider::Personal
                    && users
                        .is_some_and(|users| users.iter().any(|thread| deleting.contains(thread)))
                    && !self.shared(environment, users.map(Vec::as_slice), &deleting)
            })
            .collect();
        Ok(owned
            .into_iter()
            .map(|(id, threads)| {
                let folders = doomed
                    .iter()
                    .filter(|environment| {
                        self.users.get(&environment.id).is_some_and(|users| {
                            users.iter().any(|thread| threads.contains(thread))
                        })
                    })
                    .map(|environment| (*environment).clone())
                    .collect();
                (id, folders)
            })
            .collect())
    }

    fn shared(
        &self,
        folder: &Environment,
        users: Option<&[ThreadId]>,
        deleting: &BTreeSet<ThreadId>,
    ) -> bool {
        users.is_some_and(|users| users.iter().any(|thread| !deleting.contains(thread)))
            || self
                .environments
                .iter()
                .any(|other| other.id != folder.id && other.path.starts_with(&folder.path))
            || self
                .projects
                .iter()
                .any(|path| path.starts_with(&folder.path))
    }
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
