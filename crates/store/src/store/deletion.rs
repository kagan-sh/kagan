use std::collections::{BTreeMap, BTreeSet};

use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, Event, ProjectId, ThreadId,
    Timestamp,
};
use rusqlite::{Connection, params};

use super::environment::all_environments;
use super::not_found;
use crate::column::Text;
use crate::{Error, Result};

const OWNED_THREADS: &str = "WITH RECURSIVE owned(id) AS ( \
    SELECT id FROM threads WHERE id = ?1 \
    UNION SELECT threads.id FROM threads JOIN owned ON threads.lifecycle_owner_thread_id = owned.id)";

impl super::Store {
    pub fn owned_threads(&self, id: &ThreadId) -> Result<Vec<ThreadId>> {
        owned_threads(&self.conn, id)
    }

    /// Deletes every thread of `roots`, their lifecycle dependents and all their history in one
    /// commit, and marks the personal folders the batch destroys. `folders` must be what
    /// `personal_folders` returned for the same batch; if it changed, nothing is deleted. Returns a
    /// `Deleted` event per thread and that thread's project, read before the row goes.
    pub fn delete_threads(
        &mut self,
        roots: &[ThreadId],
        at: Timestamp,
        folders: &[EnvironmentId],
    ) -> Result<Vec<(Event, ProjectId)>> {
        let Some(first) = roots.first() else {
            return Ok(Vec::new());
        };
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let owned_by_root: Vec<(ThreadId, Vec<ThreadId>)> = roots
            .iter()
            .map(|root| Ok((root.clone(), owned_threads(&tx, root)?)))
            .collect::<Result<_>>()?;
        let mut seen = BTreeSet::new();
        let mut owned: Vec<ThreadId> = Vec::new();
        for (_, ids) in &owned_by_root {
            for id in ids {
                if seen.insert(id.clone()) {
                    owned.push(id.clone());
                }
            }
        }
        if owned.is_empty() {
            return Err(not_found("thread", first));
        }
        let found: BTreeSet<EnvironmentId> = Folders::load(&tx)?
            .doomed(&owned_by_root)
            .into_iter()
            .flat_map(|(_, folders)| folders)
            .map(|folder| folder.id)
            .collect();
        let expected: BTreeSet<EnvironmentId> = folders.iter().cloned().collect();
        if found != expected {
            return Err(Error::Conflict(
                "a folder changed while you decided; delete again".into(),
            ));
        }
        let events = super::event::append_deleted(&tx, &owned, at)?;
        for root in roots {
            tx.execute("DELETE FROM threads WHERE id = ?1", [Text(root)])?;
        }
        for folder in &found {
            tx.execute(
                "UPDATE environments SET status = ?2 WHERE id = ?1",
                params![Text(folder), Text(EnvironmentStatus::Destroyed)],
            )?;
        }
        tx.commit()?;
        Ok(events)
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
        let owned: Vec<(ThreadId, Vec<ThreadId>)> = ids
            .iter()
            .map(|id| Ok((id.clone(), owned_threads(&self.conn, id)?)))
            .collect::<Result<_>>()?;
        Ok(Folders::load(&self.conn)?.doomed(&owned))
    }

    pub fn personal_folders_for(
        &self,
        owned: &[(ThreadId, Vec<ThreadId>)],
    ) -> Result<Vec<(ThreadId, Vec<Environment>)>> {
        Ok(Folders::load(&self.conn)?.doomed(owned))
    }
}

fn owned_threads(conn: &Connection, id: &ThreadId) -> Result<Vec<ThreadId>> {
    let mut statement = conn.prepare_cached(&format!("{OWNED_THREADS} SELECT id FROM owned"))?;
    let owned = statement
        .query_map([Text(id)], |row| Ok(row.get::<_, Text<_>>("id")?.0))?
        .collect::<Result<_, _>>()?;
    Ok(owned)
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
    fn doomed(&self, owned: &[(ThreadId, Vec<ThreadId>)]) -> Vec<(ThreadId, Vec<Environment>)> {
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
        owned
            .iter()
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
                (id.clone(), folders)
            })
            .collect()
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
