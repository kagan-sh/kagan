use std::collections::BTreeMap;

use kg_domain::{
    Automation, AutomationId, AutomationRun, FAILED_RUNS_LIMIT, ProjectId, RunKind, ThreadId,
    ThreadStatus, Timestamp,
};
use rusqlite::{OptionalExtension as _, Row, params, params_from_iter};

use super::{found, not_found};
use crate::Result;
use crate::column::{Json, Text};

const SELECT: &str =
    "SELECT id, project_id, name, body, program, link, options, environment, time, paused,
     next_at, last_error FROM automations";

impl super::Store {
    pub fn insert_automation(&self, automation: &Automation) -> Result<()> {
        self.conn.execute(
            "INSERT INTO automations
             (id, project_id, name, body, program, link, options, environment, time, paused,
              next_at, last_error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                Text(&automation.id),
                Text(&automation.project_id),
                automation.name,
                automation.body,
                automation.program,
                Text(automation.link),
                Json(&automation.options),
                Json(&automation.environment),
                Json(&automation.time),
                automation.paused,
                automation.next_at.map(|time| time.0),
                automation.last_error,
            ],
        )?;
        Ok(())
    }

    pub fn update_automation(&self, automation: &Automation) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE automations
             SET name = ?2, body = ?3, program = ?4, link = ?5, options = ?6, environment = ?7,
                 time = ?8, next_at = ?9, last_error = NULL
             WHERE id = ?1",
            params![
                Text(&automation.id),
                automation.name,
                automation.body,
                automation.program,
                Text(automation.link),
                Json(&automation.options),
                Json(&automation.environment),
                Json(&automation.time),
                automation.next_at.map(|time| time.0),
            ],
        )?;
        found(changed, "automation", &automation.id)
    }

    pub fn automations(&self, project: Option<&ProjectId>) -> Result<Vec<Automation>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{SELECT} WHERE project_id = coalesce(?1, project_id) ORDER BY name, id"
        ))?;
        let mut automations = statement
            .query_map(params![project.map(Text)], automation_row)?
            .collect::<Result<Vec<_>, _>>()?;
        self.fill_runs(&mut automations)?;
        Ok(automations)
    }

    pub fn due_automations(&self, now: Timestamp) -> Result<Vec<Automation>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{SELECT} WHERE paused = 0 AND next_at <= ?1 ORDER BY next_at, id"
        ))?;
        let mut automations = statement
            .query_map([now.0], automation_row)?
            .collect::<Result<Vec<_>, _>>()?;
        self.fill_runs(&mut automations)?;
        Ok(automations)
    }

    pub fn automation(&self, id: &AutomationId) -> Result<Option<Automation>> {
        let mut automation = self
            .conn
            .prepare_cached(&format!("{SELECT} WHERE id = ?1"))?
            .query_row([Text(id)], automation_row)
            .optional()?;
        if let Some(automation) = &mut automation {
            self.fill_runs(std::slice::from_mut(automation))?;
        }
        Ok(automation)
    }

    // Resuming starts a new streak of runs, so the failures before it no longer count.
    pub fn set_automation_paused(
        &self,
        id: &AutomationId,
        paused: bool,
        at: Timestamp,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE automations
             SET paused = ?2, streak_from = CASE WHEN ?2 THEN streak_from ELSE ?3 END
             WHERE id = ?1",
            params![Text(id), paused, at.0],
        )?;
        found(changed, "automation", id)
    }

    /// Keeps why a manual run could not start.
    pub fn fail_automation(&self, id: &AutomationId, error: &str) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE automations SET last_error = ?2 WHERE id = ?1",
            params![Text(id), error],
        )?;
        found(changed, "automation", id)
    }

    /// Moves the next run and keeps why the last one could not start.
    pub fn postpone_automation(
        &self,
        id: &AutomationId,
        next_at: Timestamp,
        error: &str,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE automations SET next_at = ?2, last_error = ?3 WHERE id = ?1",
            params![Text(id), next_at.0, error],
        )?;
        found(changed, "automation", id)
    }

    pub fn record_automation_run(
        &mut self,
        id: &AutomationId,
        thread_id: &ThreadId,
        at: Timestamp,
        next_at: Option<Timestamp>,
        kind: RunKind,
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = if kind == RunKind::Manual {
            tx.execute(
                "UPDATE automations SET last_error = NULL WHERE id = ?1",
                [Text(id)],
            )?
        } else {
            tx.execute(
                "UPDATE automations SET next_at = ?2, last_error = NULL WHERE id = ?1",
                params![Text(id), next_at.map(|time| time.0)],
            )?
        };
        if changed == 0 {
            return Err(not_found("automation", id));
        }
        tx.execute(
            "INSERT INTO automation_runs (automation_id, thread_id, started_at, manual)
             VALUES (?1, ?2, ?3, ?4)",
            params![Text(id), Text(thread_id), at.0, kind == RunKind::Manual],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_automation(&self, id: &AutomationId) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM automations WHERE id = ?1", [Text(id)])?;
        found(changed, "automation", id)
    }

    // The page draws the last ten runs and the last result of each automation, so a long-lived
    // automation never reads its whole history on every status change. Two queries fill every row.
    fn fill_runs(&self, automations: &mut [Automation]) -> Result<()> {
        if automations.is_empty() {
            return Ok(());
        }
        let ids: Vec<&str> = automations
            .iter()
            .map(|automation| automation.id.0.as_str())
            .collect();
        let placeholders = (1..=ids.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut runs_statement = self.conn.prepare(&format!(
            "SELECT automation_id, thread_id, started_at, manual FROM (
                 SELECT automation_id, thread_id, started_at, manual,
                        ROW_NUMBER() OVER (
                            PARTITION BY automation_id
                            ORDER BY started_at DESC, thread_id DESC
                        ) AS position
                 FROM automation_runs
                 WHERE automation_id IN ({placeholders})
             ) WHERE position <= 10
             ORDER BY automation_id, started_at, thread_id"
        ))?;
        let mut runs: BTreeMap<AutomationId, Vec<AutomationRun>> = BTreeMap::new();
        for row in runs_statement.query_map(params_from_iter(ids.iter().copied()), |row| {
            Ok((
                row.get::<_, Text<AutomationId>>("automation_id")?.0,
                AutomationRun {
                    thread_id: row.get::<_, Text<ThreadId>>("thread_id")?.0,
                    at: Timestamp(row.get("started_at")?),
                    manual: row.get("manual")?,
                },
            ))
        })? {
            let (id, run) = row?;
            runs.entry(id).or_default().push(run);
        }
        let mut failing_statement = self.conn.prepare(&format!(
            "SELECT automation_id, status FROM (
                 SELECT automation_runs.automation_id AS automation_id,
                        threads.status AS status,
                        ROW_NUMBER() OVER (
                            PARTITION BY automation_runs.automation_id
                            ORDER BY automation_runs.started_at DESC,
                                     automation_runs.thread_id DESC
                        ) AS position
                 FROM automation_runs
                 JOIN automations ON automations.id = automation_runs.automation_id
                 JOIN threads ON threads.id = automation_runs.thread_id
                 WHERE automation_runs.automation_id IN ({placeholders})
                   AND automation_runs.started_at >= automations.streak_from
             ) WHERE position <= {FAILED_RUNS_LIMIT}"
        ))?;
        let mut failures: BTreeMap<AutomationId, (usize, bool)> = BTreeMap::new();
        for row in failing_statement.query_map(params_from_iter(ids.iter().copied()), |row| {
            Ok((
                row.get::<_, Text<AutomationId>>("automation_id")?.0,
                row.get::<_, Text<ThreadStatus>>("status")?.0,
            ))
        })? {
            let (id, status) = row?;
            let entry = failures.entry(id).or_insert((0, true));
            entry.0 += 1;
            entry.1 &= status == ThreadStatus::Error;
        }
        for automation in automations {
            automation.runs = runs.remove(&automation.id).unwrap_or_default();
            automation.failing = failures
                .get(&automation.id)
                .is_some_and(|(count, all_error)| *count == FAILED_RUNS_LIMIT && *all_error);
        }
        Ok(())
    }

    pub fn is_automation_thread(&self, thread_id: &ThreadId) -> Result<bool> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT 1 FROM automation_runs WHERE thread_id = ?1 LIMIT 1")?;
        Ok(statement.exists([Text(thread_id)])?)
    }
}

fn automation_row(row: &Row<'_>) -> rusqlite::Result<Automation> {
    Ok(Automation {
        id: row.get::<_, Text<_>>("id")?.0,
        project_id: row.get::<_, Text<_>>("project_id")?.0,
        name: row.get("name")?,
        body: row.get("body")?,
        program: row.get("program")?,
        link: row.get::<_, Text<_>>("link")?.0,
        options: row.get::<_, Json<_>>("options")?.0,
        environment: row.get::<_, Json<_>>("environment")?.0,
        time: row.get::<_, Json<_>>("time")?.0,
        paused: row.get("paused")?,
        next_at: row.get::<_, Option<i64>>("next_at")?.map(Timestamp),
        last_error: row.get("last_error")?,
        runs: Vec::new(),
        failing: false,
    })
}
