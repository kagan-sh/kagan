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
fn an_automation_reads_only_its_last_ten_runs() {
    let mut store = store();
    let automation = saved(AutomationTime::Every { minutes: 15 });
    store.insert_automation(&automation).unwrap();
    for minute in 1..=12 {
        store
            .record_automation_run(
                &automation.id,
                &ThreadId(format!("thr_{minute}")),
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
