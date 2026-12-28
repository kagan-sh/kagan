use kg_domain::{
    Automation, AutomationId, AutomationRun, AutomationTime, EnvironmentSpec, OptionChoice,
    ProjectId, RunKind, ThreadId, ThreadStatus, Timestamp,
};

use super::{store, thread};

fn saved(time: AutomationTime) -> Automation {
    Automation {
        id: AutomationId("auto_1".into()),
        project_id: ProjectId("prj_1".into()),
        name: "Morning".into(),
        body: "ping".into(),
        program: "claude".into(),
        link: kg_domain::Link::Terminal,
        options: vec![OptionChoice {
            id: "model".into(),
            value: "opus".into(),
        }],
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        },
        time,
        paused: false,
        next_at: Some(Timestamp(5)),
        last_error: None,
        runs: Vec::new(),
        failing: false,
    }
}

#[test]
fn an_automation_keeps_its_environment_options_and_runs_and_goes_with_its_project() {
    let mut store = store();
    let automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .record_automation_run(
            &automation.id,
            &ThreadId("thr_1".into()),
            Timestamp(5),
            Some(Timestamp(9)),
            RunKind::Scheduled,
        )
        .unwrap();
    let loaded = store.automation(&automation.id).unwrap().unwrap();
    assert_eq!(loaded.time, AutomationTime::Every { minutes: 15 });
    assert_eq!(loaded.environment, automation.environment);
    assert_eq!(loaded.options, automation.options);
    assert_eq!(
        loaded.runs,
        vec![AutomationRun {
            thread_id: ThreadId("thr_1".into()),
            at: Timestamp(5),
            manual: false,
        }]
    );
    assert_eq!(loaded.next_at, Some(Timestamp(9)));

    store
        .set_automation_paused(&automation.id, true, Timestamp(2))
        .unwrap();
    assert!(store.automation(&automation.id).unwrap().unwrap().paused);

    store
        .delete_project(&ProjectId("prj_1".into()), Timestamp(1))
        .unwrap();
    assert!(store.automations(None).unwrap().is_empty());
}

#[test]
fn a_manual_run_does_not_move_the_next_run() {
    let mut store = store();
    let automation = saved(AutomationTime::Daily { hour: 9, minute: 0 });
    store.insert_automation(&automation).unwrap();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .record_automation_run(
            &automation.id,
            &ThreadId("thr_1".into()),
            Timestamp(5),
            None,
            RunKind::Manual,
        )
        .unwrap();
    let loaded = store.automation(&automation.id).unwrap().unwrap();
    assert_eq!(loaded.next_at, Some(Timestamp(5)));
    assert!(loaded.runs[0].manual);
}

#[test]
fn an_update_replaces_the_name_text_time_environment_and_options() {
    let store = store();
    let mut automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    automation.name = "Evening".into();
    automation.body = "report".into();
    automation.program = "codex".into();
    automation.options.clear();
    automation.environment = EnvironmentSpec::ProjectDefault;
    automation.time = AutomationTime::Weekdays {
        hour: 18,
        minute: 30,
    };
    automation.next_at = Some(Timestamp(99));
    store.update_automation(&automation).unwrap();
    let loaded = store.automation(&automation.id).unwrap().unwrap();
    assert_eq!(loaded.name, "Evening");
    assert_eq!(loaded.body, "report");
    assert_eq!(loaded.program, "codex");
    assert!(loaded.options.is_empty());
    assert_eq!(loaded.environment, EnvironmentSpec::ProjectDefault);
    assert_eq!(
        loaded.time,
        AutomationTime::Weekdays {
            hour: 18,
            minute: 30
        }
    );
    assert_eq!(loaded.next_at, Some(Timestamp(99)));
}

#[test]
fn a_listed_automation_keeps_its_own_runs_and_failure_streak() {
    let mut store = store();
    let mut first = saved(AutomationTime::Every { minutes: 15 });
    first.id = AutomationId("auto_first".into());
    let mut second = saved(AutomationTime::Every { minutes: 30 });
    second.id = AutomationId("auto_second".into());
    second.name = "Evening".into();
    store.insert_automation(&first).unwrap();
    store.insert_automation(&second).unwrap();
    let add_run = |store: &mut crate::Store,
                   automation: &AutomationId,
                   thread_id: &str,
                   at: i64,
                   status: ThreadStatus| {
        store.put_thread(&thread(thread_id, at)).unwrap();
        store
            .set_thread_status(&ThreadId(thread_id.into()), status, Timestamp(at))
            .unwrap();
        store
            .record_automation_run(
                automation,
                &ThreadId(thread_id.into()),
                Timestamp(at),
                None,
                RunKind::Scheduled,
            )
            .unwrap();
    };
    for at in 1..=12 {
        let status = if at >= 10 {
            ThreadStatus::Error
        } else {
            ThreadStatus::Idle
        };
        add_run(
            &mut store,
            &first.id,
            &format!("thr_first_{at}"),
            at,
            status,
        );
    }
    for (at, status) in [
        (1, ThreadStatus::Error),
        (2, ThreadStatus::Error),
        (3, ThreadStatus::Idle),
    ] {
        add_run(
            &mut store,
            &second.id,
            &format!("thr_second_{at}"),
            at,
            status,
        );
    }
    let loaded = store.automations(None).unwrap();
    let loaded_first = loaded.iter().find(|row| row.id == first.id).unwrap();
    assert_eq!(loaded_first.runs.len(), 10);
    assert_eq!(loaded_first.runs.first().unwrap().at, Timestamp(3));
    assert_eq!(loaded_first.runs.last().unwrap().at, Timestamp(12));
    assert!(loaded_first.failing);
    let loaded_second = loaded.iter().find(|row| row.id == second.id).unwrap();
    assert_eq!(loaded_second.runs.len(), 3);
    assert!(!loaded_second.failing);

    let mut due = saved(AutomationTime::Every { minutes: 15 });
    due.id = second.id.clone();
    due.next_at = Some(Timestamp(1));
    store.update_automation(&due).unwrap();
    let due = store.due_automations(Timestamp(10)).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, second.id);
    assert_eq!(due[0].runs, loaded_second.runs);
    assert!(!due[0].failing);
}

#[test]
fn only_unpaused_automations_that_are_due_are_loaded() {
    let store = store();
    let mut due = saved(AutomationTime::Every { minutes: 1 });
    due.id = AutomationId("auto_due".into());
    due.next_at = Some(Timestamp(5));
    let mut paused = saved(AutomationTime::Every { minutes: 1 });
    paused.id = AutomationId("auto_paused".into());
    paused.paused = true;
    paused.next_at = Some(Timestamp(5));
    let mut later = saved(AutomationTime::Every { minutes: 1 });
    later.id = AutomationId("auto_later".into());
    later.next_at = Some(Timestamp(50));
    for automation in [&due, &paused, &later] {
        store.insert_automation(automation).unwrap();
    }
    let rows = store.due_automations(Timestamp(10)).unwrap();
    let ids: Vec<_> = rows.into_iter().map(|row| row.id).collect();
    assert_eq!(ids, vec![due.id]);
}

// A run counts as failed when its thread ended in an error. Three failed runs in a row are a
// failing automation; a run that did not fail breaks the row, and a resume starts a new streak.
#[test]
fn the_failure_streak_is_the_last_three_runs_since_the_last_resume() {
    let mut store = store();
    let automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    let mut run = |n: i64, status: ThreadStatus| {
        let id = format!("thr_{n}");
        store.put_thread(&thread(&id, n)).unwrap();
        store
            .set_thread_status(&ThreadId(id.clone()), status, Timestamp(n))
            .unwrap();
        store
            .record_automation_run(
                &automation.id,
                &ThreadId(id),
                Timestamp(n),
                None,
                RunKind::Scheduled,
            )
            .unwrap();
        store.automation(&automation.id).unwrap().unwrap().failing
    };
    assert!(!run(1, ThreadStatus::Error));
    assert!(!run(2, ThreadStatus::Error));
    assert!(
        !run(3, ThreadStatus::Idle),
        "a run that did not fail breaks the streak"
    );
    assert!(!run(4, ThreadStatus::Error));
    assert!(!run(5, ThreadStatus::Error));
    assert!(
        run(6, ThreadStatus::Error),
        "the last three runs all failed"
    );
    store
        .set_automation_paused(&automation.id, false, Timestamp(7))
        .unwrap();
    assert!(
        !store.automation(&automation.id).unwrap().unwrap().failing,
        "a resume starts a new streak"
    );
}

#[test]
fn a_failed_start_is_kept_until_a_run_starts() {
    let mut store = store();
    let automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    store
        .postpone_automation(&automation.id, Timestamp(9), "no such program")
        .unwrap();
    let failed = store.automation(&automation.id).unwrap().unwrap();
    assert_eq!(failed.last_error.as_deref(), Some("no such program"));
    assert_eq!(failed.next_at, Some(Timestamp(9)));

    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .record_automation_run(
            &automation.id,
            &ThreadId("thr_1".into()),
            Timestamp(10),
            Some(Timestamp(20)),
            RunKind::Scheduled,
        )
        .unwrap();
    assert!(
        store
            .automation(&automation.id)
            .unwrap()
            .unwrap()
            .last_error
            .is_none()
    );
}

#[test]
fn due_automations_uses_the_due_index_and_skips_paused_or_future_rows() {
    let store = store();
    let mut due = saved(AutomationTime::Every { minutes: 15 });
    due.next_at = Some(Timestamp(5));
    store.insert_automation(&due).unwrap();
    let mut paused = saved(AutomationTime::Every { minutes: 15 });
    paused.id = AutomationId("auto_paused".into());
    paused.paused = true;
    paused.next_at = Some(Timestamp(5));
    store.insert_automation(&paused).unwrap();
    let mut future = saved(AutomationTime::Every { minutes: 15 });
    future.id = AutomationId("auto_future".into());
    future.next_at = Some(Timestamp(50));
    store.insert_automation(&future).unwrap();

    let rows = store.due_automations(Timestamp(5)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, due.id);

    let plan = store
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT id FROM automations
             WHERE paused = 0 AND next_at <= ?1 ORDER BY next_at, id",
        )
        .unwrap()
        .query_map([5_i64], |row| row.get::<_, String>("detail"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        plan.iter().any(|line| line.contains("automations_due")),
        "{plan:?}"
    );
}

#[test]
fn an_automation_reads_only_its_last_ten_runs() {
    let mut store = store();
    let automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    for minute in 1..=12 {
        let id = format!("thr_{minute}");
        store.put_thread(&thread(&id, minute)).unwrap();
        store
            .record_automation_run(
                &automation.id,
                &ThreadId(id),
                Timestamp(minute),
                Some(Timestamp(minute + 1)),
                RunKind::Scheduled,
            )
            .unwrap();
    }
    let loaded = store.automation(&automation.id).unwrap().unwrap();
    assert_eq!(loaded.runs.len(), 10, "a long history is read to ten");
    assert_eq!(
        loaded.runs[0].at,
        Timestamp(3),
        "the ten newest, oldest first"
    );
    assert_eq!(loaded.runs[9].at, Timestamp(12), "the newest stays last");
}
